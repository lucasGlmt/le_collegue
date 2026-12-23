use std::collections::BTreeMap;
use std::sync::Arc;

use client::{Api, Error};
use gpui::{
    AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::scroll::ScrollableElement;
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use protocol::{
    Administration, ColleagueSpending, DaySpending, MissionSpending, Plugin, PluginStatus,
};

use crate::app_view::SignOut;
use crate::cap_form::CapForm;
use crate::components::{Bar, bar_chart, confirm, error_alert, meter, toast, toast_error, top_bar};
use crate::labels;
use crate::plugin_form::PluginForm;
use crate::route::{Navigate, Route};
use crate::state::{Live, Missions, Overview};

/// Missions beyond these ones cost less.
const MAX_MISSIONS: usize = 5;

/// What concerns all colleagues: what they cost, and the settings of the server.
pub struct AdministrationScreen {
    overview: Entity<Overview>,
    /// To name colleagues.
    missions: Entity<Missions>,
    /// The address of the API.
    server: SharedString,
    /// The plugin being tested.
    testing: Option<String>,
}

impl EventEmitter<Navigate> for AdministrationScreen {}
impl EventEmitter<SignOut> for AdministrationScreen {}

impl AdministrationScreen {
    pub fn new(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        missions: Entity<Missions>,
        server: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let overview = cx.new(|cx| Overview::new(api, live, cx));
        cx.observe(&overview, |_, _, cx| cx.notify()).detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        Self {
            overview,
            missions,
            server,
            testing: None,
        }
    }

    fn month(&self, known: &Administration, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let month = known.month;
        v_flex()
            .gap_1()
            .child(title("Ce mois-ci"))
            .child(
                div()
                    .text_3xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(labels::money(month.cost)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(labels::requests(&month)),
            )
            .children(
                (month.unpriced > 0 || known.setup.price.is_none()).then(|| {
                    div()
                        .text_sm()
                        .text_color(theme.warning)
                        .child(labels::UNKNOWN_PRICE)
                }),
            )
    }

    fn colleague(
        &self,
        index: usize,
        spending: &ColleagueSpending,
        has_price: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let missions = self.missions.read(cx);
        let name = match spending.colleague_id {
            None => "Collègues supprimés".into(),
            Some(id) => missions
                .colleague_name(id)
                .unwrap_or("Collègue inconnu")
                .to_owned(),
        };
        let cost = spending.spent.cost;
        let cap = spending.cap;
        let is_reached = cap.is_some_and(|cap| cost >= cap);
        let amount = match cap {
            Some(cap) => format!("{} sur {}", labels::money(cost), labels::money(cap)),
            None => labels::money(cost),
        };
        let button = spending.colleague_id.map(|id| {
            let name = name.clone();
            Button::new(("cap", index))
                .debug_selector(move || format!("cap-{index}"))
                .small()
                .label("Plafond…")
                // It would have no effect.
                .disabled(!has_price && cap.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    CapForm::open(this.overview.clone(), (id, &name), cap, window, cx);
                }))
        });

        h_flex()
            .py_3()
            .gap_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_4()
                            .child(div().min_w_0().truncate().child(name))
                            .child(div().flex_none().child(amount)),
                    )
                    .children(cap.map(|cap| meter(cost, cap, cx)))
                    .children(is_reached.then(|| {
                        div()
                            .text_sm()
                            .text_color(theme.warning)
                            .child("Plafond atteint : arrêté jusqu'au mois prochain")
                    })),
            )
            .child(
                h_flex()
                    .w(px(96.0))
                    .flex_none()
                    .justify_end()
                    .children(button),
            )
    }

    fn mission(
        index: usize,
        spending: &MissionSpending,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let hover = theme.list_hover;
        let id = spending.mission_id;
        h_flex()
            .id(("costly", index))
            .debug_selector(move || format!("costly-{index}"))
            .py_3()
            .gap_4()
            .justify_between()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Navigate(Route::Mission(id)))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(spending.objective.lines().next().unwrap_or("").to_owned()),
            )
            .child(div().flex_none().child(labels::money(spending.spent.cost)))
    }

    fn site(index: usize, site: &str, cx: &Context<Self>) -> impl IntoElement + use<> {
        let name = site.to_owned();
        h_flex()
            .py_3()
            .gap_4()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().min_w_0().truncate().child(name.clone()))
            .child(
                Button::new(("distrust", index))
                    .debug_selector(move || format!("distrust-{index}"))
                    .flex_none()
                    .small()
                    .label("Retirer…")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let (this, site) = (cx.entity(), name.clone());
                        confirm(
                            format!("Retirer {name} ?"),
                            labels::distrust(&name),
                            "Retirer",
                            move |window, cx| {
                                let site = site.clone();
                                this.update(cx, |this, cx| this.distrust(site, window, cx));
                            },
                            window,
                            cx,
                        );
                    })),
            )
    }

    fn distrust(&self, site: String, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self
            .overview
            .update(cx, |overview, cx| overview.distrust_site(site, cx));
        Self::report(saved, "Site retiré.", window, cx);
    }

    /// Says once something is done, or why it is not.
    fn report(
        saved: Task<Result<(), Error>>,
        done: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the screen was closed: this is saved anyway.
            let _ = this.update_in(cx, |_, window, cx| match saved {
                Ok(()) => toast(done, window, cx),
                Err(error) => toast_error(&error, window, cx),
            });
        })
        .detach();
    }

    fn plugin(
        &self,
        index: usize,
        plugin: &Plugin,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let color = match plugin.status {
            PluginStatus::ToLink { .. } | PluginStatus::Failed { .. } => theme.warning,
            _ => theme.muted_foreground,
        };
        let button = |name: &'static str, label: &'static str| {
            Button::new((name, index))
                .debug_selector(move || format!("{name}-{index}"))
                .small()
                .label(label)
        };
        let link = match &plugin.status {
            // Not another kind of address, which could open any program.
            PluginStatus::ToLink { url, .. } if url.starts_with("https://") => {
                let url = url.clone();
                Some(
                    button("link", "Relier")
                        .primary()
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            }
            _ => None,
        };
        let buttons = if plugin.status == PluginStatus::Off {
            let (overview, plugin) = (self.overview.clone(), plugin.clone());
            vec![
                button("set-up", "Configurer…").on_click(move |_, window, cx| {
                    PluginForm::open(overview.clone(), plugin.clone(), window, cx);
                }),
            ]
        } else {
            let id = plugin.id.clone();
            let test = button("test", "Tester")
                .disabled(self.testing.as_ref() == Some(&id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.test(id.clone(), window, cx);
                }));
            let (id, name) = (plugin.id.clone(), plugin.name.clone());
            let remove =
                button("remove", "Retirer…").on_click(cx.listener(move |_, _, window, cx| {
                    let (this, id) = (cx.entity(), id.clone());
                    confirm(
                        format!("Retirer {name} ?"),
                        labels::REMOVE_PLUGIN,
                        "Retirer",
                        move |window, cx| {
                            let id = id.clone();
                            this.update(cx, |this, cx| {
                                let removed = this
                                    .overview
                                    .update(cx, |overview, cx| overview.remove_plugin(id, cx));
                                Self::report(removed, "Connecteur retiré.", window, cx);
                            });
                        },
                        window,
                        cx,
                    );
                }));
            link.into_iter().chain([test, remove]).collect()
        };
        h_flex()
            .py_3()
            .gap_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(plugin.name.clone())
                    .child(
                        div()
                            .text_sm()
                            .text_color(color)
                            .child(labels::plugin(plugin)),
                    ),
            )
            .child(h_flex().flex_none().gap_2().children(buttons))
    }

    fn test(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.testing = Some(id.clone());
        cx.notify();
        let tested = self.overview.update(cx, |overview, cx| {
            overview.test_plugin(id, BTreeMap::new(), cx)
        });
        cx.spawn_in(window, async move |this, cx| {
            let tested = tested.await;
            // Fails if the screen was closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.testing = None;
                match tested {
                    Ok(text) => toast(text, window, cx),
                    Err(error) => toast_error(&error, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn setup(known: &Administration, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let lines = labels::setup(known).map(|(name, value)| {
            h_flex()
                .items_start()
                .gap_4()
                .child(
                    div()
                        .w(px(180.0))
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().child(value))
        });
        v_flex()
            .gap_2()
            .child(title("Serveur"))
            .children(lines)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(labels::SETUP_HELP),
            )
    }

    /// The title, and which API this is about.
    fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .w_full()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Administration"),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.server.clone()),
                    )
                    .child(
                        Button::new("sign-out")
                            .debug_selector(|| "sign-out".into())
                            .flex_none()
                            .small()
                            .label("Se déconnecter…")
                            .on_click(cx.listener(|_, _, window, cx| {
                                let this = cx.entity();
                                confirm(
                                    "Se déconnecter ?",
                                    labels::SIGN_OUT,
                                    "Se déconnecter",
                                    move |_, cx| this.update(cx, |_, cx| cx.emit(SignOut)),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
    }

    fn content(&self, known: &Administration, cx: &Context<Self>) -> impl IntoElement + use<> {
        let has_price = known.setup.price.is_some();
        let colleagues: Vec<_> = known
            .colleagues
            .iter()
            .enumerate()
            .map(|(index, spending)| self.colleague(index, spending, has_price, cx))
            .collect();
        let costly = known.missions.iter().take(MAX_MISSIONS).enumerate();
        let missions: Vec<_> = costly
            .map(|(index, spending)| Self::mission(index, spending, cx))
            .collect();

        let plugins: Vec<_> = known
            .plugins
            .iter()
            .enumerate()
            .map(|(index, plugin)| self.plugin(index, plugin, cx))
            .collect();
        let sites: Vec<_> = known
            .sites
            .iter()
            .enumerate()
            .map(|(index, site)| Self::site(index, site, cx))
            .collect();

        v_flex()
            .w_full()
            .max_w(px(760.0))
            .gap_8()
            .child(self.month(known, cx))
            .child(
                v_flex()
                    .gap_2()
                    .child(title("30 derniers jours"))
                    .child(days(&known.days, cx)),
            )
            .children((!colleagues.is_empty()).then(|| {
                v_flex()
                    .child(title("Par collègue, ce mois-ci"))
                    .children(colleagues)
            }))
            .children((!missions.is_empty()).then(|| {
                v_flex()
                    .child(title("Missions les plus coûteuses, ce mois-ci"))
                    .children(missions)
            }))
            .children(
                (!plugins.is_empty())
                    .then(|| v_flex().child(title("Connecteurs")).children(plugins)),
            )
            .children((!sites.is_empty()).then(|| {
                v_flex()
                    .child(title("Sites toujours autorisés"))
                    .children(sites)
            }))
            .child(Self::setup(known, cx))
    }
}

fn title(text: &'static str) -> impl IntoElement {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

fn days(days: &[DaySpending], cx: &Context<AdministrationScreen>) -> impl IntoElement + use<> {
    let highest = days.iter().map(|day| day.spent.cost).max().unwrap_or(0);
    // Today is the last one, on the server.
    let today = days.last().map(|day| day.date).unwrap_or_default();
    let name = |day: Option<&DaySpending>| {
        day.map(|day| labels::day(day.date, today))
            .unwrap_or_default()
    };
    let ends = (name(days.first()), name(days.last()));
    let bars = days
        .iter()
        .map(|day| Bar {
            value: day.spent.cost,
            details: format!(
                "{} : {}",
                labels::day(day.date, today),
                labels::money(day.spent.cost)
            ),
        })
        .collect();
    bar_chart(
        bars,
        format!("Maximum : {}", labels::money(highest)),
        ends,
        cx,
    )
}

impl Render for AdministrationScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overview = self.overview.read(cx);
        let is_loading = overview.known().is_none() && overview.error().is_none();
        v_flex()
            .size_full()
            .child(top_bar(self.header(cx).into_any_element(), cx))
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .p_6()
                        .gap_4()
                        .children(overview.error().map(error_alert))
                        .children(is_loading.then_some("Chargement…"))
                        .children(overview.known().map(|known| self.content(known, cx)))
                        .overflow_y_scrollbar(),
                ),
            )
    }
}
