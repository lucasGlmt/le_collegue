use std::rc::Rc;

use gpui::{Anchor, App, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Sizable, h_flex};
use gpui_kit_assets::IconName;
use protocol::Model;

use crate::i18n::tr;
use crate::labels;

/// What is relied on unless something else is chosen, by the id of a model. `None` is the
/// one of the server.
#[derive(Debug, Clone, Copy)]
pub enum Usual<'a> {
    /// For a colleague.
    Server,
    /// For a mission or a conversation.
    Colleague(Option<&'a str>),
}

/// Told the id of the model that is chosen, or `None` for the usual one.
pub type Choose = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;

/// A button that shows the model in use, and lets the human choose another. `None` if there
/// is nothing to choose.
pub fn model_menu(
    id: &'static str,
    chosen: Option<&str>,
    usual: Usual<'_>,
    models: &[Model],
    choose: Choose,
) -> Option<impl IntoElement + use<>> {
    if models.len() < 2 && chosen.is_none() {
        return None;
    }
    let find = |id: &str| models.iter().find(|model| model.id == id);
    let default = models.iter().find(|model| model.is_default);
    let base = match usual {
        Usual::Colleague(Some(id)) => find(id).or(default),
        _ => default,
    };
    let base = base.map_or_else(String::new, |model| model.name.clone());
    let current = match chosen {
        None => base.clone(),
        Some(id) => match find(id) {
            Some(model) => model.name.clone(),
            // Its provider was removed from the server, which uses the usual one.
            None => tr!("model-unavailable", name = id),
        },
    };
    let usual = match usual {
        Usual::Server => tr!("model-default", name = base.as_str()),
        Usual::Colleague(_) => tr!("model-usual", name = base.as_str()),
    };

    let chosen = chosen.map(str::to_owned);
    let models = models.to_vec();
    Some(
        Button::new(id)
            .debug_selector(|| "model".into())
            .ghost()
            .small()
            .icon(IconName::Cpu)
            .label(current)
            .dropdown_caret(true)
            .tooltip(tr!("model-choose"))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                let item = |id: Option<&Model>, selector: String, name: String| {
                    let choose = Rc::clone(&choose);
                    let price = id.and_then(|model| model.price);
                    let price = price.map(|price| {
                        let input = labels::money(price.input);
                        let output = labels::money(price.output);
                        tr!("model-price", input = input, output = output)
                    });
                    let id = id.map(|model| model.id.clone());
                    let is_chosen = id == chosen;
                    let label = name.clone();
                    PopupMenuItem::element(move |_, cx| {
                        let selector = selector.clone();
                        h_flex()
                            .debug_selector(move || selector)
                            .w_full()
                            .gap_6()
                            .justify_between()
                            .child(name.clone())
                            .children(price.clone().map(|price| {
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(price)
                            }))
                    })
                    .accessibility_label(label)
                    .checked(is_chosen)
                    .on_click(move |_, window, cx| choose(id.clone(), window, cx))
                };
                let mut menu = menu
                    .min_w(px(280.0))
                    .max_h(px(460.0))
                    .scrollable(true)
                    .item(item(None, "model-usual".into(), usual.clone()));
                // Those of a provider may not follow each other: the default one comes first.
                let mut providers: Vec<&str> = Vec::new();
                for model in &models {
                    if !providers.contains(&model.provider.as_str()) {
                        providers.push(&model.provider);
                    }
                }
                for provider in providers {
                    menu = menu.separator().label(labels::provider(provider));
                    for model in models.iter().filter(|model| model.provider == provider) {
                        let selector = format!("model-{}", model.id);
                        menu = menu.item(item(Some(model), selector, model.name.clone()));
                    }
                }
                menu.separator().label(tr!("model-prices"))
            }),
    )
}
