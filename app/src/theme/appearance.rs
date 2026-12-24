//! What the human chose, as JSON.
//!
//! The file is kept as it was read: a key that this version does not know, or a value that
//! it can't use, stays there for the version that can. Each key is optional. To add
//! one, read it in a method of [`Appearance`], with what to use without it.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use super::themes::ThemeId;
use crate::storage;

/// To be raised if the meaning of a key changes.
const VERSION: u32 = 1;

pub const DEFAULT_SIZE: f32 = 15.0;
/// Smaller texts can't be read, larger ones don't fit in the smallest window.
pub const SIZES: std::ops::RangeInclusive<f32> = 12.0..=20.0;

/// See the [module](self).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Appearance(Map<String, Value>);

impl Appearance {
    /// Reads JSON. `None` if this is something else.
    pub fn parse(text: &str) -> Option<Self> {
        match serde_json::from_str(text) {
            Ok(Value::Object(keys)) => Some(Self(keys)),
            _ => None,
        }
    }

    pub fn to_json(&self) -> String {
        let mut keys = self.0.clone();
        keys.entry("version").or_insert_with(|| json!(VERSION));
        format!("{:#}\n", Value::Object(keys))
    }

    fn get(&self, path: &[&str]) -> Option<&Value> {
        let (first, rest) = path.split_first()?;
        rest.iter()
            .try_fold(self.0.get(*first)?, |value, key| value.get(key))
    }

    /// Without a value, what the app uses by default.
    fn set(&mut self, section: Option<&str>, key: &str, value: Option<Value>) {
        let keys = match section {
            None => &mut self.0,
            Some(section) => {
                let section = self.0.entry(section).or_insert_with(|| json!({}));
                if !section.is_object() {
                    *section = json!({});
                }
                section.as_object_mut().expect("it was just checked")
            }
        };
        match value {
            Some(value) => keys.insert(key.into(), value),
            None => keys.remove(key),
        };
    }

    pub fn theme(&self) -> ThemeId {
        let id = self.get(&["theme"]).and_then(Value::as_str);
        id.and_then(ThemeId::parse).unwrap_or_default()
    }

    pub fn set_theme(&mut self, theme: ThemeId) {
        self.set(None, "theme", Some(json!(theme.id())));
    }

    /// `None` for the one of the system.
    pub fn font(&self) -> Option<&str> {
        let family = self.get(&["font", "family"])?.as_str()?.trim();
        (!family.is_empty()).then_some(family)
    }

    pub fn set_font(&mut self, family: Option<&str>) {
        self.set(Some("font"), "family", family.map(|family| json!(family)));
    }

    pub fn font_size(&self) -> f32 {
        let size = self.get(&["font", "size"]).and_then(Value::as_f64);
        #[allow(clippy::cast_possible_truncation)] // A few pixels.
        size.map_or(DEFAULT_SIZE, |size| {
            (size as f32).clamp(*SIZES.start(), *SIZES.end())
        })
    }

    pub fn set_font_size(&mut self, size: f32) {
        self.set(Some("font"), "size", Some(json!(size)));
    }

    /// The color of buttons and links, `None` for the one of the theme.
    pub fn accent(&self) -> Option<u32> {
        parse_color(self.get(&["colors", "accent"])?.as_str()?)
    }

    pub fn set_accent(&mut self, color: Option<u32>) {
        let color = color.map(|color| json!(color_code(color)));
        self.set(Some("colors"), "accent", color);
    }

    /// Goes back to what the app uses by default. Only for what can be chosen here.
    pub fn reset(&mut self) {
        self.set(None, "theme", None);
        self.set(Some("font"), "family", None);
        self.set(Some("font"), "size", None);
        self.set_accent(None);
    }
}

/// Reads `#2f5fe0`, with or without its sign.
pub fn parse_color(code: &str) -> Option<u32> {
    let code = code.trim();
    let digits = code.strip_prefix('#').unwrap_or(code);
    let is_color = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_color.then(|| u32::from_str_radix(digits, 16).ok())?
}

pub fn color_code(color: u32) -> String {
    format!("#{color:06x}")
}

/// Reads what was chosen. A file that is not JSON is put aside, not to be lost.
pub(super) fn load(file: &PathBuf) -> Appearance {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Appearance::default();
    };
    Appearance::parse(&text).unwrap_or_else(|| {
        let mut aside = file.clone();
        aside.as_mut_os_string().push(".invalid");
        let _ = std::fs::rename(file, aside);
        Appearance::default()
    })
}

pub(super) fn save(file: &std::path::Path, appearance: &Appearance) -> std::io::Result<()> {
    storage::write(file, &appearance.to_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_values_only_lose_themselves() {
        let read = |text: &str| Appearance::parse(text).unwrap();
        assert_eq!(read("{}"), Appearance::default());
        let some = read(
            r##"{ "theme": "from_the_future", "font": { "family": 3, "size": 99 },
                 "colors": { "accent": "#7C3AED" } }"##,
        );
        assert_eq!(some.theme(), ThemeId::ClassicDark);
        assert_eq!((some.font(), some.font_size()), (None, 20.0));
        assert_eq!(some.accent(), Some(0x7c_3a_ed));
        let other = read(r#"{ "theme": "catppuccin_mocha", "font": 3, "colors": "red" }"#);
        assert_eq!(other.theme(), ThemeId::CatppuccinMocha);
        assert_eq!((other.font_size(), other.accent()), (DEFAULT_SIZE, None));
        for text in ["", "[]", "{", "theme"] {
            assert_eq!(Appearance::parse(text), None);
        }
        for code in ["#12345", "#+12345", "red", "", "#éaaaa"] {
            assert_eq!(parse_color(code), None);
        }
    }

    #[test]
    fn unknown_keys_are_kept() {
        let text =
            r#"{ "version": 2, "mono_font": { "family": "Menlo" }, "font": { "weight": 500 } }"#;
        let mut appearance = Appearance::parse(text).unwrap();
        appearance.set_font(Some("Inter"));
        appearance.set_accent(Some(0xff));
        let saved = Appearance::parse(&appearance.to_json()).unwrap();
        assert_eq!((saved.font(), saved.accent()), (Some("Inter"), Some(0xff)));
        appearance.reset();
        let saved = appearance.to_json();
        for kept in ["\"version\": 2", "Menlo", "500"] {
            assert!(saved.contains(kept), "{saved}");
        }
        assert!(!saved.contains("Inter"));
    }

    #[test]
    fn choices_are_kept_in_a_file() {
        let folder = std::env::temp_dir().join(format!("app-test-{}", uuid::Uuid::new_v4()));
        let file = folder.join("appearance.json");
        assert_eq!(load(&file), Appearance::default());
        let mut appearance = Appearance::default();
        appearance.set_theme(ThemeId::ClassicWhite);
        save(&file, &appearance).unwrap();
        assert_eq!(load(&file).theme(), ThemeId::ClassicWhite);

        std::fs::write(&file, "not json").unwrap();
        assert_eq!(load(&file), Appearance::default());
        let aside = folder.join("appearance.json.invalid");
        assert_eq!(std::fs::read_to_string(aside).unwrap(), "not json");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
