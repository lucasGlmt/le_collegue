use std::collections::BTreeMap;

use client::Error;
use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, div, px,
};
use gpui_component::alert::Alert;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::dialog::DialogId;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use protocol::{NewAccount, Plugin, PluginSetting, SettingKind};

use crate::components::toast;
use crate::i18n::{language, tr};
use crate::labels;
use crate::state::Overview;

/// A dialog to fill in the settings of an account of a plugin, drawn from what this one
/// describes.
pub struct PluginForm {
    overview: Entity<Overview>,
    plugin: Plugin,
    /// The name of the account, unless it is the first one.
    name: Option<Entity<InputState>>,
    fields: Vec<(PluginSetting, Entity<InputState>)>,
    is_busy: bool,
    /// What the last test or save said.
    outcome: Option<Result<String, String>>,
    dialog: Option<DialogId>,
}

impl PluginForm {
    /// Opens the dialog, for the first account or for one `more`.
    pub fn open(
        overview: Entity<Overview>,
        plugin: Plugin,
        more: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = plugin.name.clone();
        let form = cx.new(|cx| Self::new(overview, plugin, more, window, cx));
        let content = form.clone();
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .w(px(460.0))
                .overlay_closable(false)
                // The form closes it once saved.
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
        form.update(cx, |form, cx| {
            form.dialog = Some(dialog);
            let first = form.fields.first().map(|(_, field)| field);
            if let Some(field) = form.name.as_ref().or(first) {
                field.update(cx, |field, cx| field.focus(window, cx));
            }
        });
    }

    fn new(
        overview: Entity<Overview>,
        plugin: Plugin,
        more: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = more.then(|| Self::field(window, cx));
        let mut fields = Vec::new();
        for setting in &plugin.settings {
            let field = Self::field(window, cx);
            if setting.kind == SettingKind::Secret {
                field.update(cx, |field, cx| field.set_masked(true, window, cx));
            }
            fields.push((setting.clone(), field));
        }
        Self {
            overview,
            plugin,
            name,
            fields,
            is_busy: false,
            outcome: None,
            dialog: None,
        }
    }

    fn field(window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let field = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.save(window, cx),
            InputEvent::Change => {
                this.outcome = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        field
    }

    /// The name of the account, blank if it is missing. `None` for the first one.
    fn name(&self, cx: &App) -> Option<String> {
        let name = self.name.as_ref()?;
        Some(name.read(cx).value().trim().to_owned())
    }

    /// `None` if something is missing.
    fn values(&self, cx: &App) -> Option<BTreeMap<String, String>> {
        let mut values = BTreeMap::new();
        for (setting, field) in &self.fields {
            let value = field.read(cx).value().trim().to_owned();
            if !value.is_empty() {
                values.insert(setting.key.clone(), value);
            } else if !setting.is_optional {
                return None;
            }
        }
        Some(values)
    }

    fn test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(values) = self.values(cx).filter(|_| !self.is_busy) else {
            return;
        };
        let id = self.plugin.id.clone();
        let tested = self
            .overview
            .update(cx, |overview, cx| overview.test_plugin(id, values, cx));
        self.run(
            tested,
            |this, text, _, _| this.outcome = Some(Ok(text.get(language().code()).into())),
            window,
            cx,
        );
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(values) = self.values(cx).filter(|_| !self.is_busy) else {
            return;
        };
        let id = self.plugin.id.clone();
        let name = self.name(cx);
        if name.as_ref().is_some_and(String::is_empty) {
            return;
        }
        let title = labels::account(&self.plugin.name, name.as_deref().unwrap_or_default());
        let saved = self.overview.update(cx, |overview, cx| match name {
            Some(name) => overview.add_account(id, NewAccount { name, values }, cx),
            None => overview.set_up_plugin(id, values, cx),
        });
        self.run(
            saved,
            move |this, (), window, cx| {
                this.close(window, cx);
                toast(tr!("plugin-saved", name = title.as_str()), window, cx);
            },
            window,
            cx,
        );
    }

    fn run<T: 'static>(
        &mut self,
        task: gpui::Task<Result<T, Error>>,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_busy = true;
        self.outcome = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // Fails if the dialog was closed.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match result {
                    Ok(value) => done(this, value, window, cx),
                    Err(error) => this.outcome = Some(Err(labels::error(&error))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog.take() {
            window.close_dialog_by_id(dialog, cx);
        }
    }
}

impl Render for PluginForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let is_disabled = self.is_busy || self.values(cx).is_none();
        let is_unnamed = self.name(cx).is_some_and(|name| name.is_empty());
        let name = self.name.as_ref().map(|name| {
            v_flex().gap_1().child(tr!("account-name")).child(
                div()
                    .debug_selector(|| "account-name".into())
                    .child(Input::new(name).disabled(self.is_busy)),
            )
        });
        let language = language().code();
        let fields = self.fields.iter().map(|(setting, field)| {
            let input = Input::new(field).disabled(self.is_busy);
            let input = match setting.kind {
                SettingKind::Secret => input.mask_toggle(),
                SettingKind::Text => input,
            };
            let key = setting.key.clone();
            let label = setting.label.get(language);
            let label = match setting.is_optional {
                true => tr!("setting-optional", label = label),
                false => label.to_owned(),
            };
            v_flex()
                .gap_1()
                .child(label)
                .child(
                    div()
                        .debug_selector(move || format!("setting-{key}"))
                        .child(input),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(setting.help.get(language).to_owned()),
                )
        });
        v_flex()
            .gap_4()
            .children(name)
            .children(fields)
            .children(self.outcome.clone().map(|outcome| match outcome {
                Ok(text) => Alert::success("plugin-outcome", text),
                Err(error) => Alert::error("plugin-outcome", error),
            }))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Button::new("test-settings")
                            .debug_selector(|| "test-settings".into())
                            .label(tr!("test"))
                            .disabled(is_disabled)
                            .on_click(cx.listener(|this, _, window, cx| this.test(window, cx))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("cancel-plugin")
                                    .debug_selector(|| "cancel-plugin".into())
                                    .label(tr!("cancel"))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.close(window, cx)),
                                    ),
                            )
                            .child(
                                Button::new("save-plugin")
                                    .debug_selector(|| "save-plugin".into())
                                    .primary()
                                    .label(tr!("save"))
                                    .disabled(is_disabled || is_unnamed)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    ),
                            ),
                    ),
            )
    }
}
