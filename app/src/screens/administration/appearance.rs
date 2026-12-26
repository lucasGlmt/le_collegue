//! How the app looks on this computer.

use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use gpui_component::button::Button;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::searchable_list::SearchableVec;
use gpui_component::select::{Select, SelectEvent, SelectState};
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName;

use super::title;
use crate::components::toast_warning;
use crate::i18n::tr;
use crate::theme::{self, ACCENTS, Appearance, DEFAULT_SIZE, Preview, SIZES};

pub struct AppearanceTab {
    fonts: Entity<SelectState<SearchableVec<String>>>,
    /// The code of the accent.
    accent: Entity<InputState>,
    previews: [Preview; 12],
}

impl AppearanceTab {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = SearchableVec::new(theme::fonts(cx));
        let fonts = cx.new(|cx| SelectState::new(known, None, window, cx).searchable(true));
        cx.subscribe_in(&fonts, window, |this, _, event, window, cx| {
            let SelectEvent::Confirm(font) = event;
            let font = font.clone();
            this.change(|it| it.set_font(font.as_deref()), window, cx);
        })
        .detach();
        let accent = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&accent, window, |this, accent, event, window, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(color) = theme::parse_color(&accent.read(cx).value())
            {
                this.change(|it| it.set_accent(Some(color)), window, cx);
            }
        })
        .detach();
        let this = Self {
            fonts,
            accent,
            previews: theme::previews(),
        };
        this.show_choices(window, cx);
        this
    }

    /// Puts in the fields what is chosen now.
    fn show_choices(&self, window: &mut Window, cx: &mut Context<Self>) {
        let appearance = theme::appearance(cx);
        self.fonts.update(cx, |fonts, cx| match appearance.font() {
            Some(font) => fonts.set_selected_value(&font.to_owned(), window, cx),
            None => fonts.set_selected_index(None, window, cx),
        });
        let code = appearance.accent().map(theme::color_code);
        self.accent.update(cx, |accent, cx| {
            let own = self.accent_of(&appearance).map(theme::color_code);
            accent.set_placeholder(own.unwrap_or_default(), window, cx);
            accent.set_value(code.unwrap_or_default(), window, cx);
        });
    }

    /// The accent of the theme itself.
    fn accent_of(&self, chosen: &Appearance) -> Option<u32> {
        let preview = self.previews.iter().find(|it| it.id == chosen.theme())?;
        Some(theme::to_hex(preview.accent))
    }

    fn change(
        &self,
        edit: impl FnOnce(&mut Appearance),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if theme::change(edit, cx).is_err() {
            toast_warning(tr!("appearance-unsaved"), window, cx);
        }
        cx.notify();
    }

    fn themes(&self, chosen: &Appearance, cx: &Context<Self>) -> impl IntoElement + use<> {
        let cards = self.previews.iter().map(|preview| {
            let id = preview.id;
            let is_chosen = id == chosen.theme();
            let current = cx.theme();
            let border = if is_chosen {
                current.ring
            } else {
                current.border
            };
            let bubble = |width: f32| div().h(px(10.0)).w(px(width)).rounded(px(4.0));
            let sample = h_flex()
                .h(px(76.0))
                .items_stretch()
                .rounded(px(6.0))
                .overflow_hidden()
                .border_1()
                .border_color(preview.border)
                .bg(preview.background)
                .child(
                    v_flex()
                        .w(px(48.0))
                        .p_2()
                        .gap_2()
                        .bg(preview.sidebar)
                        .children([26.0, 30.0, 20.0].map(|width| {
                            let line = div().h(px(4.0)).w(px(width)).rounded_full();
                            line.bg(preview.text)
                        })),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .p_2()
                        .gap_2()
                        .child(bubble(80.0).bg(preview.message))
                        .child(
                            h_flex()
                                .justify_end()
                                .child(bubble(64.0).bg(preview.accent)),
                        )
                        .child(bubble(100.0).bg(preview.message)),
                );
            v_flex()
                .id(id.id())
                .debug_selector(move || format!("theme-{}", id.id()))
                .w(px(210.0))
                .p_2()
                .gap_2()
                .rounded_lg()
                .border_2()
                .border_color(border)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(|it| it.set_theme(id), window, cx);
                    this.show_choices(window, cx);
                }))
                .child(sample)
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().min_w_0().truncate().text_sm().child(id.name()))
                        .children(is_chosen.then(|| {
                            let check = Icon::new(IconName::Check).small().flex_none();
                            check.text_color(current.ring)
                        })),
                )
        });
        h_flex().flex_wrap().gap_3().children(cards)
    }

    fn size(chosen: &Appearance, cx: &Context<Self>) -> impl IntoElement + use<> {
        let size = chosen.font_size();
        let button = |id: &'static str, icon: IconName, tooltip: String, size: f32| {
            Button::new(id)
                .debug_selector(move || id.into())
                .icon(icon)
                .tooltip(tooltip)
                .disabled(!SIZES.contains(&size))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change(|it| it.set_font_size(size), window, cx);
                }))
        };
        h_flex()
            .gap_2()
            .child(button(
                "font-smaller",
                IconName::Minus,
                tr!("font-smaller"),
                size - 1.0,
            ))
            .child(
                h_flex()
                    .w(theme::scaled(36.0))
                    .justify_center()
                    .child(size.to_string()),
            )
            .child(button(
                "font-larger",
                IconName::Plus,
                tr!("font-larger"),
                size + 1.0,
            ))
    }

    fn accents(&self, chosen: &Appearance, cx: &Context<Self>) -> impl IntoElement + use<> {
        let own = self.previews.iter().find(|it| it.id == chosen.theme());
        let own = own.map(|preview| (None, preview.accent));
        let same = self.accent_of(chosen);
        let others = ACCENTS.into_iter().filter(|color| Some(*color) != same);
        let others = others.map(|color| (Some(color), rgb(color).into()));
        let swatches = own.into_iter().chain(others).enumerate();
        let swatches: Vec<_> = swatches
            .map(|(index, (accent, color))| {
                let is_chosen = accent == chosen.accent();
                let ring = cx.theme().foreground;
                let border = if is_chosen { ring } else { ring.opacity(0.0) };
                div()
                    .id(("accent", index))
                    .debug_selector(move || format!("accent-{index}"))
                    .p(px(3.0))
                    .border_2()
                    .border_color(border)
                    .rounded_full()
                    .cursor_pointer()
                    .child(div().size(px(22.0)).rounded_full().bg(color))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.change(|it| it.set_accent(accent), window, cx);
                        this.show_choices(window, cx);
                    }))
            })
            .collect();
        h_flex().flex_wrap().gap_2().children(swatches).child(
            div()
                .debug_selector(|| "accent-code".into())
                .w(theme::scaled(120.0))
                .child(Input::new(&self.accent)),
        )
    }
}

impl Render for AppearanceTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = theme::appearance(cx);
        let section = |name: String, content: gpui::AnyElement| {
            v_flex().gap_3().child(title(name)).child(content)
        };
        let missing = chosen.font().filter(|font| !theme::is_installed(font, cx));
        let missing = missing.map(|font| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr!("font-missing", name = font))
        });
        let font = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_4()
                    .flex_wrap()
                    .child(
                        div()
                            .debug_selector(|| "fonts".into())
                            .w(theme::scaled(280.0))
                            .child(
                                Select::new(&self.fonts)
                                    .placeholder(tr!("font-system"))
                                    .search_placeholder(tr!("search"))
                                    .cleanable(true),
                            ),
                    )
                    .child(Self::size(&chosen, cx)),
            )
            .children(missing);
        v_flex()
            .gap_8()
            .child(section(
                tr!("theme"),
                self.themes(&chosen, cx).into_any_element(),
            ))
            .child(section(tr!("font"), font.into_any_element()))
            .child(section(
                tr!("accent"),
                self.accents(&chosen, cx).into_any_element(),
            ))
            .child(
                h_flex().child(
                    Button::new("reset-appearance")
                        .debug_selector(|| "reset-appearance".into())
                        .label(tr!("reset"))
                        .disabled(is_default(&chosen))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.change(Appearance::reset, window, cx);
                            this.show_choices(window, cx);
                        })),
                ),
            )
    }
}

fn is_default(chosen: &Appearance) -> bool {
    let is_same_size = (chosen.font_size() - DEFAULT_SIZE).abs() < f32::EPSILON;
    chosen.theme() == theme::ThemeId::default()
        && chosen.font().is_none()
        && is_same_size
        && chosen.accent().is_none()
}
