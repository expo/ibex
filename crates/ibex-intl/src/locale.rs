//! `Intl.Locale`: read, build and expand canonical locale tags.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — phase 5 of the opt-in icu4x Intl

use crate::{IntlError, get_canonical_locales};
use icu_locale::{
    Direction, LanguageIdentifier, Locale, LocaleDirectionality, LocaleExpander,
    extensions::unicode::{Key, Value, key},
    subtags::{Variants, language, script},
};
use writeable::Writeable;

/// The getters of `Intl.Locale.prototype`, sorted by name.
pub const LOCALE_FIELDS: [&str; 12] = [
    "baseName",
    "calendar",
    "caseFirst",
    "collation",
    "firstDayOfWeek",
    "hourCycle",
    "language",
    "numberingSystem",
    "numeric",
    "region",
    "script",
    "variants",
];

/// The names of the days that `firstDayOfWeek` accepts as numbers. Sunday is 0 and 7.
const WEEKDAYS: [&str; 8] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The Unicode extension key of an option.
fn extension_key(name: &str) -> Option<Key> {
    Some(match name {
        "calendar" => key!("ca"),
        "caseFirst" => key!("kf"),
        "collation" => key!("co"),
        "firstDayOfWeek" => key!("fw"),
        "hourCycle" => key!("hc"),
        "numberingSystem" => key!("nu"),
        "numeric" => key!("kn"),
        _ => return None,
    })
}

fn invalid(name: &str, value: &str) -> IntlError {
    IntlError::Range(format!("Invalid {name} value: {value}"))
}

fn canonical(tag: String) -> Result<String, IntlError> {
    let mut tags = get_canonical_locales(&[tag]).map_err(IntlError::Range)?;
    Ok(tags.remove(0))
}

/// `tag` must be canonical. A tag with a language of 5 to 8 letters is valid, but ICU4X cannot
/// represent it.
fn parse(tag: &str) -> Result<Locale, IntlError> {
    tag.parse()
        .map_err(|_| IntlError::Range(format!("Unsupported language tag: {tag}")))
}

/// Assume English if there are no likely subtags: `und` gives `en-Latn-US` and `und-150` gives
/// `en-Latn-150`, but ICU4X leaves them unchanged.
fn assume_english(expander: &LocaleExpander, id: &mut LanguageIdentifier) {
    let mut likely = id.clone();
    expander.maximize(&mut likely);
    if likely.language.is_unknown() {
        id.language = language!("en");
    }
}

/// The locale of `new Intl.Locale(tag, options)`. The caller sets each option when it reads it, so
/// a value that is not valid stops the constructor before it reads the next option.
pub struct LocaleBuilder(Locale);

impl LocaleBuilder {
    pub fn new(tag: String) -> Result<Self, IntlError> {
        parse(&canonical(tag)?).map(Self)
    }

    /// Set an option with one of the names of [`LOCALE_FIELDS`] other than `baseName`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), IntlError> {
        let error = |_| invalid(name, value);
        let id = &mut self.0.id;
        match name {
            "language" => id.language = value.parse().map_err(error)?,
            "script" => id.script = Some(value.parse().map_err(error)?),
            "region" => id.region = Some(value.parse().map_err(error)?),
            "variants" => {
                let mut variants = Variants::new();
                for variant in value.split('-') {
                    if !variants.push(variant.parse().map_err(error)?) {
                        return Err(invalid(name, value));
                    }
                }
                id.variants = variants;
            }
            _ => {
                let known = match name {
                    "hourCycle" => matches!(value, "h11" | "h12" | "h23" | "h24"),
                    "caseFirst" => matches!(value, "upper" | "lower" | "false"),
                    _ => true,
                };
                let value = match value.as_bytes() {
                    [day @ b'0'..=b'7'] if name == "firstDayOfWeek" => {
                        WEEKDAYS[usize::from(day - b'0')]
                    }
                    _ => value,
                };
                // ICU4X also accepts subtags of two characters.
                let known = known && value.split('-').all(|subtag| subtag.len() >= 3);
                let key = extension_key(name).filter(|_| known);
                let key = key.ok_or_else(|| invalid(name, value))?;
                let value = Value::try_from_str(value).map_err(error)?;
                self.0.extensions.unicode.keywords.set(key, value);
            }
        }
        Ok(())
    }

    /// The canonical tag.
    pub fn finish(self) -> Result<String, IntlError> {
        canonical(self.0.write_to_string().into_owned())
    }
}

/// The value of one of [`LOCALE_FIELDS`]. `numeric` is empty or "true" if it is on.
pub fn locale_field(tag: &str, name: &str) -> Result<Option<String>, IntlError> {
    let locale = parse(tag)?;
    let id = &locale.id;
    Ok(match name {
        "baseName" => Some(id.write_to_string().into_owned()),
        "language" => Some(id.language.to_string()),
        "script" => id.script.map(|s| s.to_string()),
        "region" => id.region.map(|r| r.to_string()),
        "variants" => (!id.variants.is_empty()).then(|| id.variants.to_string()),
        _ => extension_key(name)
            .and_then(|key| locale.extensions.unicode.keywords.get(&key))
            .map(|value| value.write_to_string().into_owned()),
    })
}

/// Add the likely subtags, or remove them.
pub fn expand_locale(tag: &str, maximize: bool) -> Result<String, IntlError> {
    let mut locale = parse(tag)?;
    let expander = LocaleExpander::new_extended();
    assume_english(&expander, &mut locale.id);
    if maximize {
        expander.maximize(&mut locale.id);
    } else {
        expander.minimize(&mut locale.id);
    }
    Ok(locale.write_to_string().into_owned())
}

/// The text direction, "ltr" or "rtl", if it is known.
pub fn locale_direction(tag: &str) -> Result<Option<&'static str>, IntlError> {
    let mut id = parse(tag)?.id;
    if id.script == Some(script!("Zzzz")) {
        return Ok(None);
    }
    assume_english(&LocaleExpander::new_extended(), &mut id);
    Ok(match LocaleDirectionality::new_extended().get(&id) {
        Some(Direction::LeftToRight) => Some("ltr"),
        Some(Direction::RightToLeft) => Some("rtl"),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(tag: &str, options: &[(&str, &str)]) -> Result<String, IntlError> {
        let mut locale = LocaleBuilder::new(tag.to_string())?;
        for (name, value) in options {
            locale.set(name, value)?;
        }
        locale.finish()
    }

    #[test]
    fn options_change_the_canonical_tag() {
        for (tag, options, expected) in [
            ("EN-us-u-kn-false", &[][..], "en-US-u-kn-false"),
            ("und-Armn-SU", &[("language", "ru")], "ru-Armn-AM"),
            (
                "sr-Latn-RS",
                &[("script", "cyrl"), ("region", "me")],
                "sr-Cyrl-ME",
            ),
            ("sl-rozaj", &[("variants", "fonipa-1994")], "sl-1994-fonipa"),
            (
                "en-u-ca-gregory-nu-arab",
                &[("calendar", "buddhist")],
                "en-u-ca-buddhist-nu-arab",
            ),
            (
                "en",
                &[("numeric", "true"), ("hourCycle", "h23")],
                "en-u-hc-h23-kn",
            ),
            ("en", &[("firstDayOfWeek", "0")], "en-u-fw-sun"),
            ("en", &[("firstDayOfWeek", "7")], "en-u-fw-sun"),
        ] {
            assert_eq!(build(tag, options).unwrap(), expected, "{tag} {options:?}");
        }
    }

    #[test]
    fn invalid_options_are_range_errors() {
        for (name, value) in [
            ("language", ""),
            ("language", "en-US"),
            ("script", "Cyr"),
            ("region", "USA"),
            ("variants", ""),
            ("variants", "fonipa-fonipa"),
            ("calendar", ""),
            ("calendar", "ab"),
            ("collation", "phonebk-x"),
            ("firstDayOfWeek", "8"),
            ("firstDayOfWeek", "+1"),
            ("hourCycle", "h25"),
            ("caseFirst", "true"),
            ("numberingSystem", "latn latn"),
        ] {
            let result = build("en", &[(name, value)]);
            assert!(
                matches!(result, Err(IntlError::Range(_))),
                "{name}: {value}"
            );
        }
        assert!(build("en_US", &[]).is_err());
        assert!(build("abcdefgh", &[]).is_err());
    }

    #[test]
    fn fields_come_from_the_tag() {
        let tag = "sl-Latn-SI-1994-biske-u-co-phonebk-kn-nu-latn";
        let fields = LOCALE_FIELDS.map(|name| locale_field(tag, name).unwrap());
        assert_eq!(
            fields.each_ref().map(Option::as_deref),
            [
                Some("sl-Latn-SI-1994-biske"),
                None,
                None,
                Some("phonebk"),
                None,
                None,
                Some("sl"),
                Some("latn"),
                Some(""),
                Some("SI"),
                Some("Latn"),
                Some("1994-biske"),
            ]
        );
    }

    #[test]
    fn likely_subtags_and_direction() {
        for (tag, max, min, direction) in [
            ("en-u-kn", "en-Latn-US-u-kn", "en-u-kn", Some("ltr")),
            ("zh-Hant", "zh-Hant-TW", "zh-TW", Some("ltr")),
            ("ar-EG", "ar-Arab-EG", "ar", Some("rtl")),
            ("und", "en-Latn-US", "en", Some("ltr")),
            ("und-150", "en-Latn-150", "en-150", Some("ltr")),
            ("und-Hebr", "he-Hebr-IL", "he", Some("rtl")),
            ("en-Zzzz", "en-Latn-US", "en", None),
        ] {
            assert_eq!(expand_locale(tag, true).unwrap(), max, "{tag}");
            assert_eq!(expand_locale(tag, false).unwrap(), min, "{tag}");
            assert_eq!(locale_direction(tag).unwrap(), direction, "{tag}");
        }
    }
}
