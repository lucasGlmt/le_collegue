//! The sites that colleagues read without asking.

use gpui::{Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window, div};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme, Sizable, h_flex, v_flex};
use protocol::Administration;

use super::{AdministrationScreen, title};
use crate::components::confirm;
use crate::i18n::tr;

impl AdministrationScreen {
    pub(super) fn sites(known: &Administration, cx: &Context<Self>) -> Div {
        let sites = known.sites.iter().enumerate();
        v_flex()
            .child(title(tr!("sites")))
            .children(known.sites.is_empty().then(|| {
                div()
                    .py_3()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("sites-none"))
            }))
            .children(sites.map(|(index, site)| Self::site(index, site, cx)))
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
                    .label(tr!("remove-ask"))
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let (this, site) = (cx.entity(), name.clone());
                        confirm(
                            tr!("remove-question", name = name.as_str()),
                            tr!("site-remove-help", site = name.as_str()),
                            tr!("remove"),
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
        Self::report(saved, tr!("site-removed"), window, cx);
    }
}
