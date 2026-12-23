//! What links colleagues to other services.

use std::collections::BTreeMap;

use gpui::{Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use protocol::{Administration, Plugin, PluginStatus};

use super::AdministrationScreen;
use crate::components::{confirm, toast, toast_error};
use crate::i18n::{language, tr};
use crate::labels;
use crate::plugin_form::PluginForm;

impl AdministrationScreen {
    pub(super) fn connectors(&self, known: &Administration, cx: &Context<Self>) -> Div {
        let plugins = known.plugins.iter().enumerate();
        v_flex().children(plugins.map(|(index, plugin)| self.plugin(index, plugin, cx)))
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
        let button = |name: &'static str, label: String| {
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
                    button("link", tr!("plugin-link"))
                        .primary()
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            }
            _ => None,
        };
        let buttons = if plugin.status == PluginStatus::Off {
            let (overview, plugin) = (self.overview.clone(), plugin.clone());
            vec![
                button("set-up", tr!("plugin-set-up")).on_click(move |_, window, cx| {
                    PluginForm::open(overview.clone(), plugin.clone(), window, cx);
                }),
            ]
        } else {
            let id = plugin.id.clone();
            let test = button("test", tr!("test"))
                .disabled(self.testing.as_ref() == Some(&id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.test(id.clone(), window, cx);
                }));
            let (id, name) = (plugin.id.clone(), plugin.name.clone());
            let remove = button("remove", tr!("remove-ask")).on_click(cx.listener(
                move |_, _, window, cx| {
                    let (this, id) = (cx.entity(), id.clone());
                    confirm(
                        tr!("remove-question", name = name.as_str()),
                        tr!("plugin-remove-help"),
                        tr!("remove"),
                        move |window, cx| {
                            let id = id.clone();
                            this.update(cx, |this, cx| {
                                let removed = this
                                    .overview
                                    .update(cx, |overview, cx| overview.remove_plugin(id, cx));
                                Self::report(removed, tr!("plugin-removed"), window, cx);
                            });
                        },
                        window,
                        cx,
                    );
                },
            ));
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
                    Ok(text) => toast(text.get(language().code()).to_owned(), window, cx),
                    Err(error) => toast_error(&error, window, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
