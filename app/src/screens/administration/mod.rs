mod appearance;
mod connectors;
mod leaves;
mod settings;
mod sites;
mod spending;

use std::sync::Arc;

use client::{Api, Error};
use gpui::{
    AppContext, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, Styled, Task, Window, div, px,
};
use gpui_component::button::Button;
use gpui_component::scroll::ScrollableElement;
use gpui_component::tab::{Tab, TabBar};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use protocol::Administration;

use appearance::AppearanceTab;

use crate::app_view::{LanguageChanged, SignOut};
use crate::components::{confirm, error_alert, toast, toast_error, top_bar};
use crate::i18n::tr;
use crate::route::Navigate;
use crate::state::releases::releases;
use crate::state::{Live, Missions, Overview};
use crate::theme::scaled;

/// The parts of the screen, each in its tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Spending,
    Leaves,
    Connectors,
    Sites,
    Appearance,
    Settings,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::Spending,
        Self::Leaves,
        Self::Connectors,
        Self::Sites,
        Self::Appearance,
        Self::Settings,
    ];

    /// Identifies its tab.
    fn id(self) -> &'static str {
        match self {
            Self::Spending => "tab-spending",
            Self::Leaves => "tab-leaves",
            Self::Connectors => "tab-connectors",
            Self::Sites => "tab-sites",
            Self::Appearance => "tab-appearance",
            Self::Settings => "tab-settings",
        }
    }

    fn name(self) -> String {
        match self {
            Self::Spending => tr!("tab-spending"),
            Self::Leaves => tr!("tab-leaves"),
            Self::Connectors => tr!("tab-connectors"),
            Self::Sites => tr!("tab-sites"),
            Self::Appearance => tr!("tab-appearance"),
            Self::Settings => tr!("tab-settings"),
        }
    }

    fn icon(self) -> Icon {
        let name = match self {
            Self::Spending => "chart-column",
            Self::Leaves => "tree-palm",
            Self::Connectors => "plug",
            Self::Sites => "globe",
            Self::Appearance => "palette",
            Self::Settings => "sliders-horizontal",
        };
        Icon::default().path(format!("icons/{name}.svg"))
    }
}

/// What concerns all colleagues: what they cost, and the settings of the server.
pub struct AdministrationScreen {
    section: Section,
    overview: Entity<Overview>,
    /// To name colleagues.
    missions: Entity<Missions>,
    /// The address of the API.
    server: SharedString,
    /// The plugin being tested.
    testing: Option<String>,
    appearance: Entity<AppearanceTab>,
}

impl EventEmitter<Navigate> for AdministrationScreen {}
impl EventEmitter<SignOut> for AdministrationScreen {}
impl EventEmitter<LanguageChanged> for AdministrationScreen {}

impl AdministrationScreen {
    pub fn new(
        api: Arc<dyn Api>,
        live: &Entity<Live>,
        missions: Entity<Missions>,
        server: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let overview = cx.new(|cx| Overview::new(api, live, cx));
        cx.observe(&overview, |_, _, cx| cx.notify()).detach();
        cx.observe(&missions, |_, _, cx| cx.notify()).detach();
        if let Some(releases) = releases(cx) {
            cx.observe(&releases, |_, _, cx| cx.notify()).detach();
        }
        Self {
            section: Section::Spending,
            overview,
            missions,
            server,
            testing: None,
            appearance: cx.new(|cx| AppearanceTab::new(window, cx)),
        }
    }

    /// Says once something is done, or why it is not.
    fn report(
        saved: Task<Result<(), Error>>,
        done: String,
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
                    .child(tr!("administration")),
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
                            .label(tr!("sign-out-ask"))
                            .on_click(cx.listener(|_, _, window, cx| {
                                let this = cx.entity();
                                confirm(
                                    tr!("sign-out-question"),
                                    tr!("sign-out-help"),
                                    tr!("sign-out"),
                                    move |_, cx| this.update(cx, |_, cx| cx.emit(SignOut)),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
    }

    fn tabs(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let selected = Section::ALL.iter().position(|one| *one == self.section);
        let tabs = Section::ALL.map(|section| {
            Tab::new()
                .debug_selector(move || section.id().into())
                .prefix(div().pr_1().child(section.icon().small()))
                .label(section.name())
        });
        // Beside the sidebar.
        let width = window.viewport_size().width - px(248.0);
        let is_narrow = width < scaled(630.0).to_pixels(window.rem_size());
        TabBar::new("sections")
            .underline()
            // To reach those that do not fit.
            .menu(is_narrow)
            .flex_none()
            .px_6()
            .children(tabs)
            .selected_index(selected.unwrap_or_default())
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                if let Some(section) = Section::ALL.get(*index) {
                    this.section = *section;
                    cx.notify();
                }
            }))
    }

    fn content(&self, known: &Administration, cx: &Context<Self>) -> Div {
        let content = match self.section {
            Section::Spending => self.spending(known, cx),
            Section::Leaves => self.leaves(known, cx),
            Section::Connectors => self.connectors(known, cx),
            Section::Sites => Self::sites(known, cx),
            Section::Appearance => div(),
            Section::Settings => Self::settings(known, cx),
        };
        content.w_full().max_w(px(760.0))
    }
}

fn title(text: String) -> impl IntoElement {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

impl Render for AdministrationScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overview = self.overview.read(cx);
        let is_loading = overview.known().is_none() && overview.error().is_none();
        let content = match self.section {
            // It needs no server.
            Section::Appearance => v_flex().child(self.appearance.clone()),
            _ => v_flex()
                .gap_4()
                .children(overview.error().map(error_alert))
                .children(is_loading.then(|| tr!("loading")))
                .children(overview.known().map(|known| self.content(known, cx))),
        };
        v_flex()
            .size_full()
            .child(top_bar(self.header(cx).into_any_element(), cx))
            .child(self.tabs(window, cx))
            .child(
                // Each part has its own scroll position.
                div().id(self.section.id()).flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .p_6()
                        .child(content)
                        .overflow_y_scrollbar(),
                ),
            )
    }
}
