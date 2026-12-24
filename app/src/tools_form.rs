use std::collections::BTreeMap;

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::dialog::DialogId;
use gpui_component::{ActiveTheme, Disableable, WindowExt, h_flex, v_flex};
use protocol::{Account, AccountTool, ToolAccess, ToolChoice};

use crate::components::toast;
use crate::i18n::tr;
use crate::labels;
use crate::state::Overview;

/// A dialog to choose the tools of an account that colleagues can use.
pub struct ToolsForm {
    overview: Entity<Overview>,
    id: String,
    tools: Vec<AccountTool>,
    is_saving: bool,
    error: Option<String>,
    dialog: Option<DialogId>,
}

impl ToolsForm {
    pub fn open(
        overview: Entity<Overview>,
        plugin: &str,
        account: &Account,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = labels::account(plugin, &account.name);
        let form = cx.new(|_| Self {
            overview,
            id: account.id.clone(),
            tools: account.tools.clone(),
            is_saving: false,
            error: None,
            dialog: None,
        });
        let content = form.clone();
        let dialog = window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(title.clone())
                .w(px(560.0))
                .overlay_closable(false)
                // The form closes it once saved.
                .on_ok(|_, _, _| false)
                .child(content.clone())
        });
        form.update(cx, |form, _| form.dialog = Some(dialog));
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_saving {
            return;
        }
        let used = self.tools.iter();
        let used = used.filter(|tool| tool.access != ToolAccess::Off);
        let tools: BTreeMap<_, _> = used.map(|tool| (tool.name.clone(), tool.access)).collect();
        let id = self.id.clone();
        let saved = self.overview.update(cx, |overview, cx| {
            overview.choose_tools(id, ToolChoice { tools }, cx)
        });
        self.is_saving = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            // Fails if the dialog was closed: this is saved anyway.
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_saving = false;
                match saved {
                    Ok(()) => {
                        this.close(window, cx);
                        toast(tr!("tools-saved"), window, cx);
                    }
                    Err(error) => this.error = Some(labels::error(&error)),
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

    /// Whether it can be used and, if so, whether this needs an approval.
    fn tool(&self, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let tool = &self.tools[index];
        let choose = |checked: ToolAccess, unchecked: ToolAccess| {
            cx.listener(move |this: &mut Self, is_checked: &bool, _, cx| {
                this.tools[index].access = match is_checked {
                    true => checked,
                    false => unchecked,
                };
                cx.notify();
            })
        };
        let used = Checkbox::new(("tool", index))
            .label(tool.name.clone())
            .checked(tool.access != ToolAccess::Off)
            .on_change(choose(ToolAccess::Ask, ToolAccess::Off));
        let free = Checkbox::new(("tool-free", index))
            .label(tr!("tool-free"))
            .checked(tool.access == ToolAccess::Always)
            .on_change(choose(ToolAccess::Always, ToolAccess::Ask));
        let description = (!tool.description.is_empty()).then(|| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tool.description.clone())
        });
        let free = (tool.access != ToolAccess::Off).then(|| {
            h_flex().child(
                div()
                    .debug_selector(move || format!("tool-free-{index}"))
                    .child(free),
            )
        });
        v_flex()
            // The list scrolls instead of squeezing them.
            .flex_none()
            .gap_1()
            .child(
                h_flex().child(
                    div()
                        .debug_selector(move || format!("tool-{index}"))
                        .child(used),
                ),
            )
            .child(v_flex().pl_6().gap_2().children(description).children(free))
    }
}

impl Render for ToolsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The buttons stay visible under a long list.
        let height = window.viewport_size().height * 0.5;
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .id("tools")
                    .max_h(height)
                    .overflow_y_scroll()
                    .gap_4()
                    .children((0..self.tools.len()).map(|index| self.tool(index, cx))),
            )
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_sm().text_color(cx.theme().warning).child(error)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel-tools")
                            .debug_selector(|| "cancel-tools".into())
                            .label(tr!("cancel"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    )
                    .child(
                        Button::new("save-tools")
                            .debug_selector(|| "save-tools".into())
                            .primary()
                            .label(tr!("save"))
                            .disabled(self.is_saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}
