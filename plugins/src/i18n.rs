//! The texts of the plugins, in `i18n/<language>/plugins.ftl`.

use std::sync::LazyLock;

use i18n_embed::LanguageLoader;
use i18n_embed::fluent::FluentLanguageLoader;
use rust_embed::RustEmbed;

/// English comes first: other languages fall back to it.
const LANGUAGES: [&str; 2] = ["en", "fr"];

#[derive(RustEmbed)]
#[folder = "i18n"]
struct Files;

/// One for each language, in the same order.
pub static LOADERS: LazyLock<[(&str, FluentLanguageLoader); 2]> = LazyLock::new(|| {
    LANGUAGES.map(|language| {
        let english = LANGUAGES[0].parse().expect("a valid code");
        let wanted = language.parse().expect("a valid code");
        let loader = FluentLanguageLoader::new("plugins", english);
        loader
            .load_languages(&Files, &[wanted])
            .expect("checked by the tests");
        // Invisible characters around values, for texts that mix directions.
        loader.set_use_isolating(false);
        (language, loader)
    })
});

/// A [`Text`](protocol::Text) in all languages: `text!("telegram-linked", bot = bot)`.
macro_rules! text {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {{
        let mut text = protocol::Text::untranslated("");
        for (language, loader) in crate::i18n::LOADERS.iter() {
            text = text.with(language, i18n_embed_fl::fl!(loader, $key $(, $name = $value)*));
        }
        text
    }};
}
pub(crate) use text;

/// The same as [`text!`], as an error.
macro_rules! problem {
    ($($arguments:tt)*) => {
        crate::Problem(crate::i18n::text!($($arguments)*))
    };
}
pub(crate) use problem;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn languages_have_the_same_texts() {
        let keys = LANGUAGES.map(|language| {
            let file = Files::get(&format!("{language}/plugins.ftl")).unwrap();
            let text = String::from_utf8(file.data.to_vec()).unwrap();
            let keys = text.lines().filter_map(|line| {
                let (key, text) = line.split_once(" = ")?;
                let values = text.split("{ $").skip(1);
                let values: BTreeSet<_> = values
                    .map(|rest| rest.split(' ').next().unwrap().to_owned())
                    .collect();
                (!key.starts_with('#')).then(|| (key.to_owned(), values))
            });
            keys.collect::<BTreeSet<_>>()
        });
        assert!(keys[0].len() > 10);
        assert_eq!(keys[0], keys[1]);
    }
}
