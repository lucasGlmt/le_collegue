//! The language of the app.
//!
//! All that is shown is in `i18n/<language>/app.ftl`, in the format of
//! <https://projectfluent.org>, and read with [`tr!`]. To add a language, translate
//! a copy of the English file, then add it to [`Language`].

use std::path::PathBuf;
use std::sync::{LazyLock, OnceLock};

use i18n_embed::LanguageLoader;
use i18n_embed::fluent::FluentLanguageLoader;
use rust_embed::RustEmbed;

/// A text in the current language: `tr!("cap-title", name = name)`. This does not
/// compile if it does not exist in English, or if a value is missing.
macro_rules! tr {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {
        i18n_embed_fl::fl!($crate::i18n::loader(), $key $(, $name = $value)*)
    };
}
pub(crate) use tr;

/// Its name is the same in all languages.
pub const APP_NAME: &str = "Le Collègue";

#[derive(RustEmbed)]
#[folder = "i18n"]
struct Files;

/// A language that the app speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    French,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::French];

    /// As in the names of folders.
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::French => "fr",
        }
    }

    /// Its own name, for those who only read this one.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::French => "Français",
        }
    }

    /// Reads `fr`, `fr-CA` or `fr_FR.UTF-8`.
    fn parse(locale: &str) -> Option<Self> {
        let code = locale.split(['-', '_', '.']).next()?;
        Self::ALL
            .into_iter()
            .find(|language| code.eq_ignore_ascii_case(language.code()))
    }

    fn of_system() -> Self {
        sys_locale::get_locales()
            .find_map(|locale| Self::parse(&locale))
            .unwrap_or(Self::English)
    }
}

/// In the same order as [`Language::ALL`]. Each one falls back to English.
static LOADERS: LazyLock<[FluentLanguageLoader; 2]> = LazyLock::new(|| {
    Language::ALL.map(|language| {
        let english = Language::English.code().parse().expect("a valid code");
        let wanted = language.code().parse().expect("a valid code");
        let loader = FluentLanguageLoader::new("app", english);
        loader
            .load_languages(&Files, &[wanted])
            .expect("checked by the tests");
        // Invisible characters around values, for texts that mix directions.
        loader.set_use_isolating(false);
        loader
    })
});

/// What the human chose, or `None` for the language of the system.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Current {
    choice: Option<Language>,
    system: Option<Language>,
}

#[cfg(not(test))]
mod current {
    use std::sync::RwLock;

    use super::Current;

    static CURRENT: RwLock<Current> = RwLock::new(Current {
        choice: None,
        system: None,
    });

    pub fn get() -> Current {
        *CURRENT.read().unwrap_or_else(|error| error.into_inner())
    }

    pub fn set(current: Current) {
        *CURRENT.write().unwrap_or_else(|error| error.into_inner()) = current;
    }
}

/// One for each test, as they run at the same time.
#[cfg(test)]
mod current {
    use std::cell::Cell;

    use super::Current;

    thread_local! {
        static CURRENT: Cell<Current> = const {
            Cell::new(Current { choice: None, system: None })
        };
    }

    pub fn get() -> Current {
        CURRENT.get()
    }

    pub fn set(current: Current) {
        CURRENT.set(current);
    }
}

/// Where the choice is kept. Nothing is kept if this is not set.
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Finds the language to use. The choice of the human is only kept if
/// `is_remembered`.
pub fn init(is_remembered: bool) {
    let mut choice = None;
    if is_remembered && let Some(folder) = dirs::config_dir() {
        // As for the keychain, development has its own.
        let name = if cfg!(debug_assertions) {
            "le-collegue-dev"
        } else {
            "le-collegue"
        };
        let file = FILE.get_or_init(|| folder.join(name).join("language"));
        let saved = std::fs::read_to_string(file).unwrap_or_default();
        choice = Language::parse(saved.trim());
    }
    current::set(Current {
        choice,
        system: Some(Language::of_system()),
    });
    tell_components();
}

/// Changes the language, `None` being the one of the system. What is already shown
/// must be drawn again.
///
/// # Errors
///
/// If the choice could not be kept for the next time.
pub fn choose(choice: Option<Language>) -> std::io::Result<()> {
    current::set(Current {
        choice,
        ..current::get()
    });
    tell_components();
    let Some(file) = FILE.get() else {
        return Ok(());
    };
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, choice.map_or("", Language::code))
}

/// What the human chose, or `None` for the language of the system.
pub fn choice() -> Option<Language> {
    current::get().choice
}

pub fn language() -> Language {
    let current = current::get();
    current
        .choice
        .or(current.system)
        .unwrap_or(Language::English)
}

/// Those of the library have their own texts.
fn tell_components() {
    gpui_component::set_locale(language().code());
}

/// Used by [`tr!`].
pub fn loader() -> &'static FluentLanguageLoader {
    &LOADERS[language() as usize]
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use fluent_syntax::ast::Entry;
    use fluent_syntax::parser;

    use super::*;

    /// The texts of a language by key, each with the values that it uses.
    fn texts(language: Language) -> BTreeMap<String, BTreeSet<String>> {
        let path = format!("{}/app.ftl", language.code());
        let file = Files::get(&path).expect("no file for this language");
        let content = std::str::from_utf8(&file.data).unwrap().to_owned();
        let resource = parser::parse(content).expect("this file is malformed");
        let mut texts = BTreeMap::new();
        for entry in resource.body {
            let Entry::Message(message) = entry else {
                continue;
            };
            let key = message.id.name.clone();
            // Simpler than walking through all kinds of expressions.
            let text = format!("{:?}", message.value);
            let values = text
                .split("VariableReference { id: Identifier { name: \"")
                .skip(1)
                .map(|rest| rest.split('"').next().unwrap().to_owned())
                .collect();
            let old = texts.insert(key.clone(), values);
            assert!(old.is_none(), "{path}: {key} is there twice");
        }
        texts
    }

    /// All the code of the app but this file.
    fn code() -> Vec<(String, String)> {
        fn visit(folder: &Path, code: &mut Vec<(String, String)>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, code);
                } else if !path.ends_with("i18n.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let shown = text.split("#[cfg(test)]").next().unwrap().to_owned();
                    code.push((path.display().to_string(), shown));
                }
            }
        }
        let mut code = Vec::new();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        visit(&root, &mut code);
        code
    }

    #[test]
    fn languages_have_the_same_texts() {
        let english = texts(Language::English);
        assert!(
            english["cap-title"].contains("name"),
            "values are not found"
        );
        for language in Language::ALL {
            let texts = texts(language);
            for (key, values) in &english {
                let translated = texts.get(key);
                assert_eq!(translated, Some(values), "{language:?}: {key}");
            }
            for key in texts.keys() {
                assert!(english.contains_key(key), "{language:?}: unknown {key}");
            }
        }
    }

    #[test]
    fn all_texts_are_used() {
        let code = code();
        for key in texts(Language::English).keys() {
            let used = format!("\"{key}\"");
            let is_used = code.iter().any(|(_, text)| text.contains(&used));
            assert!(is_used, "{key} is not used: remove it");
        }
    }

    /// Finds texts given directly to what shows them.
    #[test]
    fn no_text_is_in_the_code() {
        const SHOWN_BY: [&str; 12] = [
            ".child(",
            ".label(",
            ".tooltip(",
            ".placeholder(",
            ".title(",
            "title(",
            "toast(",
            "toast_warning(",
            "confirm(",
            "format!(",
            "Some(",
            "=> ",
        ];
        for (path, text) in code() {
            for (number, line) in text.lines().enumerate() {
                let line = line.trim();
                if line.starts_with("//") {
                    continue;
                }
                let is_prose = |text: &str| {
                    // Only values and signs, put together.
                    if !text.replace("{}", "").contains(char::is_alphabetic) {
                        return false;
                    }
                    let has_words = text.split(' ').filter(|word| word.len() > 1).count() > 1;
                    !text.is_ascii() || has_words || text.starts_with(char::is_uppercase)
                };
                let literal = SHOWN_BY.iter().find_map(|start| {
                    let (_, rest) = line.split_once(&format!("{start}\""))?;
                    rest.split('"').next()
                });
                let literal = literal.filter(|text| is_prose(text));
                assert_eq!(literal, None, "{path}:{}: use tr!", number + 1);
            }
        }
    }

    #[test]
    fn languages_of_systems_are_known() {
        for locale in ["fr", "fr-CA", "fr_FR.UTF-8", "FR"] {
            assert_eq!(Language::parse(locale), Some(Language::French));
        }
        assert_eq!(Language::parse("en-US"), Some(Language::English));
        for locale in ["", "de-DE", "french"] {
            assert_eq!(Language::parse(locale), None);
        }
    }

    #[test]
    fn texts_are_in_the_chosen_language() {
        assert_eq!(tr!("requests", count = 1), "1 request to the model");
        choose(Some(Language::French)).unwrap();
        assert_eq!(tr!("cancel"), "Annuler");
        assert_eq!(tr!("requests", count = 0), "Aucune requête au modèle");
        assert_eq!(tr!("requests", count = 1), "1 requête au modèle");
        assert_eq!(tr!("requests", count = 1234), "1234 requêtes au modèle");
        let one = tr!("delete-help", missions = 1);
        assert!(one.contains("supprimés. Sa mission"), "{one}");
        let none = tr!("delete-help", missions = 0);
        assert!(none.ends_with("supprimés."), "{none}");
    }
}
