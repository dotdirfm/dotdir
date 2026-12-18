//! Fluent catalogs for DotDir and native extension workers.
pub use fluent_bundle::FluentArgs;
use fluent_bundle::{FluentResource, concurrent::FluentBundle};
use std::sync::OnceLock;
use unic_langid::LanguageIdentifier;

static LOCALE: OnceLock<String> = OnceLock::new();

/// The desktop sets this once at startup, before starting native workers.
pub fn initialize(locale: &str) {
    let _ = LOCALE.set(normalize(locale));
}

fn normalize(locale: &str) -> String {
    locale
        .replace('_', "-")
        .parse::<LanguageIdentifier>()
        .map_or_else(|_| "en".into(), |id| id.to_string())
}

pub fn locale() -> &'static str {
    LOCALE.get_or_init(|| normalize(&std::env::var("DOTDIR_LOCALE").unwrap_or_default()))
}

type Bundle = FluentBundle<FluentResource>;
pub struct Catalog(Vec<Bundle>);

impl Catalog {
    /// Most specific locale first, then parent languages and finally English.
    pub fn new(locale: &str, english: &str, translations: &[(&str, &str)]) -> Self {
        let tag = normalize(locale);
        let mut candidates =
            std::iter::successors(Some(tag.as_str()), |s| s.rsplit_once('-').map(|p| p.0))
                .take_while(|s| *s != "en")
                .collect::<Vec<_>>();
        if candidates.contains(&"zh-Hans") || tag == "zh" || tag == "zh-SG" {
            candidates.insert(candidates.len() - 1, "zh-CN");
        }
        let bundles = candidates
            .into_iter()
            .filter_map(|lang| {
                translations
                    .iter()
                    .find(|(id, _)| lang.eq_ignore_ascii_case(id))
                    .copied()
            })
            .chain([("en", english)])
            .filter_map(|(lang, src)| {
                let mut bundle = Bundle::new_concurrent(vec![lang.parse().ok()?]);
                // DotDir escapes bidi controls in untrusted filenames and UI labels.
                // Do not inject invisible control characters around Fluent arguments.
                bundle.set_use_isolating(false);
                let resource = FluentResource::try_new(src.to_owned()).ok()?;
                bundle.add_resource(resource).ok()?;
                Some(bundle)
            })
            .collect();
        Self(bundles)
    }

    pub fn format(&self, key: &str, args: &FluentArgs<'_>) -> String {
        self.0
            .iter()
            .find_map(|bundle| {
                let pattern = bundle.get_message(key)?.value()?;
                let mut errors = vec![];
                let text = bundle.format_pattern(pattern, Some(args), &mut errors);
                errors.is_empty().then(|| text.into_owned())
            })
            .unwrap_or_else(|| key.into())
    }
}

/// Declare a crate-local catalog in the crate root. English alone is sufficient.
#[macro_export]
macro_rules! catalog {
    ($($lang:literal),* $(,)?) => {
        static MESSAGES: std::sync::LazyLock<$crate::Catalog> = std::sync::LazyLock::new(|| {
            $crate::Catalog::new($crate::locale(), include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/en.ftl")),
                &[$(($lang,include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/", $lang, ".ftl")))),*])
        });
    }
}

/// Look up a message in the calling crate's catalog. Use numeric values for counts.
#[macro_export]
macro_rules! tr {
    ($key:literal $(, $name:ident = $value:expr)* $(,)?) => {{
        #[allow(unused_mut)]
        let mut args = $crate::FluentArgs::new();
        $(args.set(stringify!($name), $value);)*
        crate::MESSAGES.format($key, &args)
    }};
}

// Static labels are used by native menus and controls that borrow their
// titles. The display locale stays fixed until the application restarts.
#[macro_export]
macro_rules! tr_static {
    ($key:literal) => {{
        static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        TEXT.get_or_init(|| crate::MESSAGES.format($key, &$crate::FluentArgs::new()))
            .as_str()
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tab_arguments_do_not_add_directional_controls() {
        let catalog = Catalog::new("en", "tab = { $name } (deleted)", &[]);
        let mut args = FluentArgs::new();
        args.set("name", "parser.rs");
        assert_eq!(catalog.format("tab", &args), "parser.rs (deleted)");
    }

    #[test]
    fn parent_locale_and_message_fallback() {
        let ru = Catalog::new(
            "ru_RU",
            "a = A\nb = B\nc = C",
            &[("ru", "a = А\nb = { $missing }")],
        );
        let args = FluentArgs::new();
        assert_eq!(ru.format("a", &args), "А");
        assert_eq!(ru.format("b", &args), "B");
        assert_eq!(ru.format("c", &args), "C");
        for (id, expected) in [
            ("zh-Hans-CN", "好"),
            ("zh-CN", "好"),
            ("zh-Hant-TW", "OK"),
            ("fr", "OK"),
        ] {
            assert_eq!(
                Catalog::new(id, "ok = OK", &[("zh-CN", "ok = 好")]).format("ok", &args),
                expected
            );
        }
    }
    #[test]
    fn numeric_plural_rules() {
        let catalog = Catalog::new(
            "ru",
            "items = Items",
            &[(
                "ru",
                "items = { $n ->\n    [one] один\n    [few] несколько\n   *[other] много\n}",
            )],
        );
        for (n, expected) in [(1, "один"), (3, "несколько"), (5, "много")] {
            let mut args = FluentArgs::new();
            args.set("n", n);
            assert_eq!(catalog.format("items", &args), expected);
        }
    }
}
