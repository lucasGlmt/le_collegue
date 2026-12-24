//! What links colleagues to other services.

use std::collections::BTreeMap;

use gpui::{
    Context, Div, Hsla, InteractiveElement, ParentElement, SharedString, Styled, Window, div,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use protocol::{Account, Administration, Plugin, PluginStatus, ToolAccess};

use super::AdministrationScreen;
use crate::account_form::AccountForm;
use crate::components::{confirm, toast, toast_error};
use crate::i18n::{language, tr};
use crate::labels;
use crate::plugin_form::PluginForm;
use crate::tools_form::ToolsForm;

impl AdministrationScreen {
    pub(super) fn connectors(&self, known: &Administration, cx: &Context<Self>) -> Div {
        let plugins = known.plugins.iter().enumerate();
        v_flex().children(plugins.map(|(index, plugin)| self.plugin(index, plugin, cx)))
    }

    /// Its accounts, or what it is for if it has none.
    fn plugin(&self, index: usize, plugin: &Plugin, cx: &Context<Self>) -> Div {
        let block = v_flex()
            .py_3()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border);
        if plugin.accounts.is_empty() {
            let description = plugin.description.get(language().code()).to_owned();
            let color = cx.theme().muted_foreground;
            let set_up = self.form_button(
                "set-up",
                index,
                tr!("plugin-set-up"),
                plugin,
                plugin.has_choice,
            );
            return block.child(row(
                plugin.name.clone(),
                [(description, color)],
                vec![set_up],
            ));
        }
        let accounts = plugin.accounts.iter().enumerate();
        let accounts = accounts.map(|(position, account)| {
            let key = match position {
                0 => index.to_string(),
                _ => format!("{index}-{position}"),
            };
            self.account(&key, plugin, account, cx)
        });
        let add = plugin.has_many.then(|| {
            let label = tr!("account-add");
            let button = self.form_button("add-account", index, label, plugin, true);
            h_flex().child(button)
        });
        block.children(accounts).children(add)
    }

    /// Opens the form of a plugin, for its first account or for one more.
    fn form_button(
        &self,
        name: &'static str,
        index: usize,
        label: String,
        plugin: &Plugin,
        is_new: bool,
    ) -> Button {
        let (overview, plugin) = (self.overview.clone(), plugin.clone());
        Button::new((name, index))
            .debug_selector(move || format!("{name}-{index}"))
            .small()
            .label(label)
            .on_click(move |_, window, cx| {
                PluginForm::open(overview.clone(), plugin.clone(), is_new, window, cx);
            })
    }

    fn account(&self, key: &str, plugin: &Plugin, account: &Account, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let color = match account.status {
            PluginStatus::Off | PluginStatus::ToLink { .. } | PluginStatus::Failed { .. } => {
                theme.warning
            }
            _ => theme.muted_foreground,
        };
        let title = labels::account(&plugin.name, &account.name);
        let button = |name: &'static str, label: String| {
            let id = format!("{name}-{key}");
            Button::new(SharedString::from(id.clone()))
                .debug_selector(move || id)
                .small()
                .label(label)
        };
        let mut buttons = Vec::new();
        // Not another kind of address, which could open any program.
        if let PluginStatus::ToLink { url, .. } = &account.status
            && url.starts_with("https://")
        {
            let url = url.clone();
            buttons.push(
                button("link", tr!("plugin-link"))
                    .primary()
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        if !account.tools.is_empty() {
            let overview = self.overview.clone();
            let (title, account) = (plugin.name.clone(), account.clone());
            buttons.push(
                button("choose-tools", tr!("tools")).on_click(move |_, window, cx| {
                    ToolsForm::open(overview.clone(), &title, &account, window, cx);
                }),
            );
        }
        if plugin.has_many {
            let (overview, missions) = (self.overview.clone(), self.missions.clone());
            let (title, account) = (plugin.name.clone(), account.clone());
            buttons.push(button("change-account", tr!("account-change")).on_click(
                move |_, window, cx| {
                    let (overview, missions) = (overview.clone(), missions.clone());
                    AccountForm::open(overview, &missions, &title, account.clone(), window, cx);
                },
            ));
        }
        let id = account.id.clone();
        buttons.push(
            button("test", tr!("test"))
                .disabled(self.testing.as_ref() == Some(&id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.test(id.clone(), window, cx);
                })),
        );
        let (id, name) = (account.id.clone(), title.clone());
        buttons.push(button("remove", tr!("remove-ask")).on_click(cx.listener(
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
        )));

        let status = (labels::plugin_status(&account.status), color);
        let access = account.colleagues.as_ref().map(|allowed| {
            let colleagues = self.missions.read(cx).colleagues().iter();
            let names: Vec<_> = colleagues
                .filter(|colleague| allowed.contains(&colleague.id))
                .map(|colleague| colleague.name.as_str())
                .collect();
            let text = match names.is_empty() {
                true => tr!("account-for-nobody"),
                false => tr!("account-for", names = names.join(", ")),
            };
            (text, theme.muted_foreground)
        });
        let used = account.tools.iter();
        let used = used.filter(|tool| tool.access != ToolAccess::Off).count();
        let tools = (!account.tools.is_empty()).then(|| match used {
            0 => (tr!("tools-used", count = 0), theme.warning),
            _ => (tr!("tools-used", count = used), theme.muted_foreground),
        });
        let lines = std::iter::once(status).chain(tools).chain(access);
        row(title, lines, buttons)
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

/// A name, lines that describe it, and buttons.
fn row(name: String, lines: impl IntoIterator<Item = (String, Hsla)>, buttons: Vec<Button>) -> Div {
    let lines = lines
        .into_iter()
        .map(|(text, color)| div().text_sm().text_color(color).child(text));
    h_flex()
        .gap_4()
        .child(v_flex().flex_1().min_w_0().child(name).children(lines))
        .child(h_flex().flex_none().gap_2().children(buttons))
}
