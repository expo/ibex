//! `Intl.Collator`: the options of a collator. The comparison comes from the host, or from ICU4X
//! with the feature `collator-data`, because the data for all languages is large.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — phase 6 of the opt-in icu4x Intl

use crate::{DefaultLocale, IntlError, resolve_locale};
use icu_locale::{Locale, extensions::unicode::key};
#[cfg(feature = "collator-data")]
use std::borrow::Cow;
use std::cmp::Ordering;

/// Which differences between two strings count.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum Sensitivity {
    /// `a` is equal to `á` and `A`.
    Base,
    /// `a` is equal to `A`.
    Accent,
    /// `a` is equal to `á`.
    Case,
    #[default]
    Variant,
}

impl Sensitivity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Accent => "accent",
            Self::Case => "case",
            Self::Variant => "variant",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Base, Self::Accent, Self::Case, Self::Variant]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

/// Whether `a` or `A` is first when two strings have no other difference.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum CaseFirst {
    Upper,
    Lower,
    /// The order of the language, which is lowercase first.
    #[default]
    False,
}

impl CaseFirst {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::False => "false",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Upper, Self::Lower, Self::False]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CollatorOptions {
    pub search: bool,
    /// The result of [`CollatorOptions::parse_collation`].
    pub collation: Option<String>,
    pub numeric: Option<bool>,
    pub case_first: Option<CaseFirst>,
    pub sensitivity: Sensitivity,
    pub ignore_punctuation: Option<bool>,
}

impl CollatorOptions {
    /// The canonical form of the option `collation`, or an error if it is not a Unicode locale
    /// extension type.
    pub fn parse_collation(name: &str) -> Result<String, IntlError> {
        if is_type(name) {
            Ok(name.to_ascii_lowercase())
        } else {
            Err(IntlError::Range(format!("Invalid collation: {name}")))
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedCollatorOptions {
    pub locale: String,
    pub search: bool,
    pub sensitivity: Sensitivity,
    pub ignore_punctuation: bool,
    /// `None` is the default order of the language.
    pub collation: Option<String>,
    pub numeric: bool,
    pub case_first: CaseFirst,
}

/// The orders that a language has in addition to its default. All languages have `emoji` and `eor`.
fn has_collation(language: &str, collation: &str) -> bool {
    let special: &[&str] = match language {
        "ar" => &["compat"],
        "bn" | "es" | "fi" | "kn" | "sv" | "vi" => &["trad"],
        "de" => &["phonebk"],
        "ja" | "ko" => &["unihan"],
        "si" => &["dict"],
        "zh" => &["pinyin", "stroke", "unihan", "zhuyin"],
        _ => &[],
    };
    matches!(collation, "emoji" | "eor") || special.contains(&collation)
}

/// A Unicode locale extension type: parts of 3 to 8 letters or digits.
fn is_type(text: &str) -> bool {
    text.split('-').all(|part| {
        (3..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// The value of an option, and whether the locale keeps its extension keyword. An option replaces
/// a different value of the locale.
fn select<T: PartialEq>(option: Option<T>, keyword: Option<T>) -> (Option<T>, bool) {
    let kept = keyword.is_some() && (option.is_none() || option == keyword);
    (option.or(keyword), kept)
}

impl ResolvedCollatorOptions {
    pub fn try_new(
        requested_locales: &[String],
        default_locale: &dyn DefaultLocale,
        opts: CollatorOptions,
    ) -> Result<Self, IntlError> {
        let (locale, _) =
            resolve_locale(requested_locales, default_locale).map_err(IntlError::Range)?;
        let keywords = &locale.extensions.unicode.keywords;
        let language = locale.id.language;
        // Another order is only for sorting.
        let sorts = |name: &String| !opts.search && has_collation(language.as_str(), name);
        let (collation, keep_co) = select(
            opts.collation.filter(sorts),
            keywords
                .get(&key!("co"))
                .map(ToString::to_string)
                .filter(sorts),
        );
        let (case_first, keep_kf) = select(
            opts.case_first,
            keywords
                .get(&key!("kf"))
                .and_then(|value| CaseFirst::parse(&value.to_string())),
        );
        let numeric =
            keywords
                .get(&key!("kn"))
                .and_then(|value| match value.to_string().as_str() {
                    "" | "true" => Some(true),
                    "false" => Some(false),
                    _ => None,
                });
        let (numeric, keep_kn) = select(opts.numeric, numeric);

        let mut kept = Locale::from(locale.id.clone());
        for (key, keep) in [
            (key!("co"), keep_co),
            (key!("kf"), keep_kf),
            (key!("kn"), keep_kn),
        ] {
            if let Some(value) = keywords.get(&key).filter(|_| keep) {
                kept.extensions.unicode.keywords.set(key, value.clone());
            }
        }
        Ok(Self {
            locale: kept.to_string(),
            search: opts.search,
            sensitivity: opts.sensitivity,
            // The defaults of a language are only for sorting.
            ignore_punctuation: opts
                .ignore_punctuation
                .unwrap_or(language.as_str() == "th" && !opts.search),
            collation,
            numeric: numeric.unwrap_or(false),
            case_first: case_first.unwrap_or(match language.as_str() {
                "da" | "mt" if !opts.search => CaseFirst::Upper,
                _ => CaseFirst::False,
            }),
        })
    }

    /// Canonical serialization key for bounded caching & snapshot reconstruction.
    pub fn to_cache_key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.locale,
            self.search,
            self.sensitivity.as_str(),
            self.ignore_punctuation,
            self.collation.as_deref().unwrap_or_default(),
            self.numeric,
            self.case_first.as_str(),
        )
    }

    /// Reconstruct the options from a canonical cache key.
    pub fn from_cache_key(key: &str) -> Result<Self, IntlError> {
        let parse = || {
            let mut parts = key.split('|');
            let resolved = Self {
                locale: parts.next()?.to_string(),
                search: parts.next()?.parse().ok()?,
                sensitivity: Sensitivity::parse(parts.next()?)?,
                ignore_punctuation: parts.next()?.parse().ok()?,
                collation: parts
                    .next()
                    .map(|name| (!name.is_empty()).then(|| name.into()))?,
                numeric: parts.next()?.parse().ok()?,
                case_first: CaseFirst::parse(parts.next()?)?,
            };
            parts.next().is_none().then_some(resolved)
        };
        parse().ok_or_else(|| IntlError::Range("invalid Collator key".into()))
    }

    /// The tag of the language and its order, without the other options: `de-AT-u-co-phonebk`. The
    /// order for searching is `search`.
    pub fn language_tag(&self) -> String {
        let id = self.locale.split("-u-").next().unwrap_or_default();
        let search = self.search.then_some("search");
        match search.or(self.collation.as_deref()) {
            Some(name) => format!("{id}-u-co-{name}"),
            None => id.to_string(),
        }
    }
}

/// Compares strings in the order of a language.
pub trait Collate: Send {
    fn compare(&self, left: &[u16], right: &[u16]) -> Ordering;
}

/// The languages that keep the root order of ASCII text. `cs` is not here, because `ch` is a letter
/// after `h`, and `sr` is not here, because `sr-Latn` changes the order.
#[rustfmt::skip]
const ASCII_LANGUAGES: &[&str] = &[
    "af", "am", "ar", "as", "be", "bg", "bn", "ca", "de", "el", "en", "eo", "es", "eu", "fa", "fi",
    "fr", "ga", "gd", "gl", "gu", "he", "hi", "hy", "ia", "id", "is", "it", "ja", "ka", "kk", "km",
    "kn", "ko", "ku", "ky", "lb", "lo", "mk", "ml", "mn", "mr", "ms", "my", "ne", "nl", "or",
    "pa", "pl", "ps", "pt", "rm", "ro", "ru", "si", "sl", "so", "sv", "sw", "ta", "te", "tk", "ug",
    "uk", "ur", "vi", "wo", "xh", "zh", "zu",
];

/// The order of printable ASCII text in [`ASCII_LANGUAGES`]. It gives the result of the collator
/// without a call to it, which is slow if the collator is in the platform.
#[derive(Copy, Clone, Debug)]
pub struct AsciiOrder {
    numeric: bool,
    ignore_case: bool,
}

/// The primary weights of the root collation. A character without a weight is 0.
const ASCII_WEIGHTS: [u8; 256] = {
    let order = b" _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789abcdefghijklmnopqrstuvwxyz";
    let mut weights = [0; 256];
    let mut i = 0;
    while i < order.len() {
        weights[order[i] as usize] = i as u8 + 1;
        weights[order[i].to_ascii_uppercase() as usize] = i as u8 + 1;
        i += 1;
    }
    weights
};

impl AsciiOrder {
    /// Compare two Latin-1 strings. `None` means that only the collator can compare them.
    pub fn compare(self, left: &[u8], right: &[u8]) -> Option<Ordering> {
        let weigh = |c: u8| match ASCII_WEIGHTS[c as usize] {
            0 => None,
            _ if self.numeric && c.is_ascii_digit() => None,
            weight => Some(weight),
        };
        let mut case = Ordering::Equal;
        for (&a, &b) in left.iter().zip(right) {
            let order = weigh(a)?.cmp(&weigh(b)?);
            if order.is_ne() {
                return Some(order);
            }
            // Lowercase is first.
            case = case.then(b.cmp(&a));
        }
        // The first character after the common part must have a weight, or it does not count.
        if let Some(&c) = left.get(right.len()).or(right.get(left.len())) {
            weigh(c)?;
            return Some(left.len().cmp(&right.len()));
        }
        Some(if self.ignore_case {
            Ordering::Equal
        } else {
            case
        })
    }
}

impl ResolvedCollatorOptions {
    /// The order of ASCII text, if the language and the options do not change it.
    pub fn ascii_order(&self) -> Option<AsciiOrder> {
        let id = self.locale.parse::<Locale>().ok()?.id;
        let same = ASCII_LANGUAGES.contains(&id.language.as_str())
            // `en-US-posix` has the order of the code points.
            && id.variants.is_empty()
            && self.collation.is_none()
            && !self.ignore_punctuation
            && self.case_first != CaseFirst::Upper;
        same.then_some(AsciiOrder {
            numeric: self.numeric,
            ignore_case: matches!(self.sensitivity, Sensitivity::Base | Sensitivity::Accent),
        })
    }
}

/// The collation of ICU4X, with compiled CLDR data.
#[cfg(feature = "collator-data")]
pub struct IcuCollator(icu_collator::CollatorBorrowed<'static>);

#[cfg(feature = "collator-data")]
impl IcuCollator {
    pub fn try_new(resolved: &ResolvedCollatorOptions) -> Result<Self, IntlError> {
        use icu_collator::{
            Collator, CollatorPreferences,
            options::{AlternateHandling, CaseLevel, CollatorOptions, Strength},
            preferences::{CollationCaseFirst, CollationNumericOrdering},
        };
        let error =
            |e: &dyn std::fmt::Display| IntlError::Range(format!("Collator init failed: {e}"));
        let tag = resolved.language_tag();
        // ICU4X has no data for searching, so it gets the default order. In German, a search puts
        // `ä` with `ae`, which is the order of the phone book.
        let tag = match tag.strip_suffix("-u-co-search") {
            Some(id) if id == "de" || id.starts_with("de-") => format!("{id}-u-co-phonebk"),
            Some(id) => id.to_string(),
            None => tag,
        };
        let locale: Locale = tag.parse().map_err(|e| error(&e))?;
        let mut prefs = CollatorPreferences::from(&locale);
        prefs.numeric_ordering = Some(match resolved.numeric {
            true => CollationNumericOrdering::True,
            false => CollationNumericOrdering::False,
        });
        prefs.case_first = Some(match resolved.case_first {
            CaseFirst::Upper => CollationCaseFirst::Upper,
            CaseFirst::Lower => CollationCaseFirst::Lower,
            CaseFirst::False => CollationCaseFirst::False,
        });
        let (strength, case_level) = match resolved.sensitivity {
            Sensitivity::Base => (Strength::Primary, CaseLevel::Off),
            Sensitivity::Accent => (Strength::Secondary, CaseLevel::Off),
            Sensitivity::Case => (Strength::Primary, CaseLevel::On),
            Sensitivity::Variant => (Strength::Tertiary, CaseLevel::Off),
        };
        let mut options = CollatorOptions::default();
        options.strength = Some(strength);
        options.case_level = Some(case_level);
        options.alternate_handling = Some(match resolved.ignore_punctuation {
            true => AlternateHandling::Shifted,
            false => AlternateHandling::NonIgnorable,
        });
        Collator::try_new(prefs, options)
            .map(Self)
            .map_err(|e| error(&e))
    }
}

/// The longest run of marks that ICU4X gets. It is the limit of the Stream-Safe Text Format in
/// UAX #15, and longer than the runs in any language.
#[cfg(feature = "collator-data")]
const MAX_MARKS: usize = 30;

/// The longest common prefix that ICU4X gets.
#[cfg(feature = "collator-data")]
const MAX_PREFIX: usize = 256;

#[cfg(feature = "collator-data")]
const CLASSES: icu_normalizer::properties::CanonicalCombiningClassMapBorrowed<'static> =
    icu_normalizer::properties::CanonicalCombiningClassMapBorrowed::new();

/// ICU4X 2.4 keeps the characters that it reads ahead in a buffer, and moves the whole buffer for
/// each one. So its time is quadratic for a long run of marks, and for a long common prefix without
/// a place where a comparison can start, such as `เกเกเก` in Thai. It gets no such text here.
#[cfg(feature = "collator-data")]
impl Collate for IcuCollator {
    fn compare(&self, left: &[u16], right: &[u16]) -> Ordering {
        let [mut left, mut right] = [left, right].map(split_marks);
        let prefix = left.get(..=MAX_PREFIX);
        if prefix.is_some() && prefix == right.get(..=MAX_PREFIX) {
            // No collation gives a weight to these characters, but now there is no common prefix.
            left.to_mut().insert(0, 1);
            right.to_mut().insert(0, 2);
        }
        self.0.compare_utf16(&left, &right)
    }
}

/// Puts U+034F, which has no weight, after each [`MAX_MARKS`] marks of a longer run. The marks are
/// in the canonical order first, so canonically equivalent texts stay equal.
#[cfg(feature = "collator-data")]
fn split_marks(text: &[u16]) -> Cow<'_, [u16]> {
    if !may_have_long_run(text) {
        return Cow::Borrowed(text);
    }
    let chars = char::decode_utf16(text.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'));
    let mut result = Vec::with_capacity(text.len() + text.len() / MAX_MARKS);
    let mut marks = 0;
    for c in icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize_iter(chars) {
        if CLASSES.get_u8(c) == 0 {
            marks = 0;
        } else if marks == MAX_MARKS {
            result.push(0x34F);
            marks = 1;
        } else {
            marks += 1;
        }
        result.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    Cow::Owned(result)
}

/// Without a long run of units that can be marks, the decomposed text has no run of more than
/// [`MAX_MARKS`] marks: a letter has at most 3 marks of its own, and a mark is at most 2 marks.
#[cfg(feature = "collator-data")]
fn may_have_long_run(text: &[u16]) -> bool {
    const RUN: usize = (MAX_MARKS - 3) / 2 + 1;
    // The three vowels consist of marks, but are not in a class.
    let can_be_mark = |unit: u16| {
        unit >= 0x300
            && (CLASSES.get32_u8(unit.into()) != 0
                || matches!(unit, 0xF73 | 0xF75 | 0xF81 | 0xD800..=0xDFFF))
    };
    let mut start = 0;
    while let Some(units) = text.get(start..start + RUN) {
        match units.iter().rposition(|&unit| !can_be_mark(unit)) {
            Some(i) => start += i + 1,
            None => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(locale: &str, opts: CollatorOptions) -> ResolvedCollatorOptions {
        let resolved =
            ResolvedCollatorOptions::try_new(&[locale.to_string()], &"en-US", opts).unwrap();
        let rebuilt = ResolvedCollatorOptions::from_cache_key(&resolved.to_cache_key());
        assert_eq!(rebuilt.as_ref(), Ok(&resolved));
        resolved
    }

    #[test]
    fn options_replace_the_keywords_of_the_locale() {
        let numeric = |on| CollatorOptions {
            numeric: Some(on),
            ..Default::default()
        };
        let upper = || CollatorOptions {
            case_first: Some(CaseFirst::Upper),
            ..Default::default()
        };
        let order = |name: &str| CollatorOptions {
            collation: Some(CollatorOptions::parse_collation(name).unwrap()),
            ..Default::default()
        };
        let search = || CollatorOptions {
            search: true,
            ..Default::default()
        };
        // The locale, the order, `numeric` and `caseFirst`.
        for (locale, opts, expected) in [
            (
                "de-u-co-phonebk",
                CollatorOptions::default(),
                "de-u-co-phonebk phonebk false false",
            ),
            (
                "en-u-co-phonebk",
                CollatorOptions::default(),
                "en - false false",
            ),
            (
                "de-u-co-search",
                CollatorOptions::default(),
                "de - false false",
            ),
            ("de-u-co-phonebk", search(), "de - false false"),
            ("de-u-co-phonebk", order("eor"), "de eor false false"),
            (
                "de-u-co-phonebk",
                order("PHONEBK"),
                "de-u-co-phonebk phonebk false false",
            ),
            (
                "de-u-co-phonebk",
                order("pinyin"),
                "de-u-co-phonebk phonebk false false",
            ),
            (
                "en-u-kf-upper-kn-true",
                CollatorOptions::default(),
                "en-u-kf-upper-kn - true upper",
            ),
            ("en-u-kn", numeric(false), "en - false false"),
            ("en-u-kn", numeric(true), "en-u-kn - true false"),
            (
                "en-u-kn-false",
                CollatorOptions::default(),
                "en-u-kn-false - false false",
            ),
            ("en-u-kf-lower", upper(), "en - false upper"),
            (
                "de-u-ka-shifted-ks-level1-nu-latn",
                CollatorOptions::default(),
                "de - false false",
            ),
            ("da", CollatorOptions::default(), "da - false upper"),
            ("da", search(), "da - false false"),
        ] {
            let r = resolve(locale, opts);
            let order = r.collation.as_deref().unwrap_or("-");
            let shown = format!(
                "{} {order} {} {}",
                r.locale,
                r.numeric,
                r.case_first.as_str()
            );
            assert_eq!(shown, expected, "{locale}");
        }
        assert!(resolve("th", CollatorOptions::default()).ignore_punctuation);
        assert!(!resolve("th", search()).ignore_punctuation);
        assert_eq!(
            resolve("de-AT", order("phonebk")).language_tag(),
            "de-AT-u-co-phonebk"
        );
        assert_eq!(resolve("pl", search()).language_tag(), "pl-u-co-search");
        for name in ["", "ab", "phonebook", "a_b", "abc-"] {
            assert!(CollatorOptions::parse_collation(name).is_err(), "{name}");
        }
        for key in [
            "",
            "en|false|base|false||false",
            "en|false|x|false||false|false",
        ] {
            assert!(
                ResolvedCollatorOptions::from_cache_key(key).is_err(),
                "{key}"
            );
        }
    }

    #[cfg(feature = "collator-data")]
    #[test]
    fn sorts_in_the_order_of_the_language() {
        let sort = |locale: &str, opts: CollatorOptions, words: &str| {
            let collator = IcuCollator::try_new(&resolve(locale, opts)).unwrap();
            let mut words: Vec<Vec<u16>> = words
                .split(' ')
                .map(|w| w.encode_utf16().collect())
                .collect();
            words.sort_by(|a, b| collator.compare(a, b));
            words
                .iter()
                .map(|w| String::from_utf16_lossy(w))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let plain = CollatorOptions::default;
        // The expected orders are those of Node 26.
        assert_eq!(
            sort("pl", plain(), "zebra łoś lody ćma cytryna Auto auto"),
            "auto Auto cytryna ćma lody łoś zebra"
        );
        assert_eq!(sort("de", plain(), "z ä a"), "a ä z");
        assert_eq!(sort("sv", plain(), "z ä a"), "a z ä");
        assert_eq!(sort("da", plain(), "a A b"), "A a b");
        assert_eq!(sort("de", plain(), "Äa Ad"), "Äa Ad");
        assert_eq!(sort("de-u-co-phonebk", plain(), "Äa Ad"), "Ad Äa");
        assert_eq!(sort("en-u-kn", plain(), "f10 f2 f1"), "f1 f2 f10");
        let search = || CollatorOptions {
            search: true,
            ..Default::default()
        };
        assert_eq!(sort("de", search(), "Äa Ad"), "Ad Äa");
        assert_eq!(sort("sv", search(), "z ä a"), "a z ä");
        for language in ASCII_LANGUAGES {
            assert_eq!(sort(language, search(), "b a"), "a b");
        }
        let equal = |a: &str, b: &str, sensitivity, ignore_punctuation| {
            let opts = CollatorOptions {
                sensitivity,
                ignore_punctuation,
                ..Default::default()
            };
            let collator = IcuCollator::try_new(&resolve("en", opts)).unwrap();
            let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
            collator.compare(&units(a), &units(b)).is_eq()
        };
        use Sensitivity::*;
        let equals = |s| [("a", "á"), ("a", "A"), ("a", "b")].map(|(a, b)| equal(a, b, s, None));
        assert_eq!(equals(Base), [true, true, false]);
        assert_eq!(equals(Accent), [false, true, false]);
        assert_eq!(equals(Case), [true, false, false]);
        assert_eq!(equals(Variant), [false, false, false]);
        assert!(equal("a-b", "ab", Variant, Some(true)) && !equal("a-b", "ab", Variant, None));
        // Canonically equivalent.
        assert!(equal("\u{e9}", "e\u{301}", Variant, None));
    }

    #[cfg(feature = "collator-data")]
    #[test]
    fn long_texts_need_linear_time() {
        let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        let numeric = CollatorOptions {
            numeric: Some(true),
            ..Default::default()
        };
        let start = std::time::Instant::now();
        for (locale, opts, first, repeated, last) in [
            ("en", CollatorOptions::default(), "a", "\u{301}", "x"),
            ("en", CollatorOptions::default(), "", "\u{301}\u{323}", ""),
            ("en", CollatorOptions::default(), "", "\u{344}\u{f73}", ""),
            ("th", CollatorOptions::default(), "", "เก", ""),
            ("hu", CollatorOptions::default(), "", "dzs", ""),
            ("en", numeric, "", "7", ""),
        ] {
            let collator = IcuCollator::try_new(&resolve(locale, opts)).unwrap();
            let text = format!("{first}{}{last}", repeated.repeat(200_000));
            let order = collator.compare(&units(&text), &units(&format!("{text}y")));
            assert!(order.is_lt(), "{locale} {repeated:?}");
        }
        // A quadratic time is more than a minute.
        assert!(start.elapsed().as_secs() < 30);
    }

    #[cfg(feature = "collator-data")]
    #[test]
    fn long_runs_of_marks_keep_the_order() {
        let compare = |a: &str, b: &str| {
            let collator = IcuCollator::try_new(&resolve("en", CollatorOptions::default()));
            let [a, b] = [a, b].map(|s| s.encode_utf16().collect::<Vec<_>>());
            collator.unwrap().compare(&a, &b)
        };
        for count in [MAX_MARKS - 1, MAX_MARKS, MAX_MARKS + 1, 100] {
            let run = "\u{301}".repeat(count);
            // Canonically equivalent: the mark below is always the first one.
            let [below, above] = [format!("a\u{323}{run}"), format!("á{}\u{323}", &run[2..])];
            assert!(compare(&below, &above).is_eq(), "{count}");
            assert!(compare(&format!("a{run}"), &format!("a{run}\u{301}")).is_lt());
            assert!(compare(&format!("a{run}b"), &format!("a{run}\u{301}a")).is_gt());
        }
        let is_changed = |text: &str| {
            let text = text.encode_utf16().collect::<Vec<_>>();
            split_marks(&text) != text
        };
        assert!(!is_changed(&"e\u{302}\u{323}".repeat(100)));
        assert!(is_changed(&"\u{301}".repeat(MAX_MARKS + 1)));
    }

    #[cfg(feature = "collator-data")]
    #[test]
    fn ascii_order_is_the_order_of_the_collator() {
        use Ordering::Equal;
        let ascii = || (0x20..0x7f_u8).map(char::from);
        let mut texts: Vec<String> = ascii().map(String::from).collect();
        texts.extend(ascii().flat_map(|a| ascii().map(move |b| format!("{a}{b}"))));
        texts.push(String::new());
        let default = CollatorOptions::default;
        let compare =
            |order: AsciiOrder, a: &str, b: &str| order.compare(a.as_bytes(), b.as_bytes());
        let check = |locale: &str, opts: CollatorOptions, texts: &mut [String]| {
            let resolved = resolve(locale, opts);
            assert_eq!(resolved.locale, locale);
            let order = resolved.ascii_order().unwrap();
            texts.sort_by(|a, b| compare(order, a, b).unwrap());
            let collator = IcuCollator::try_new(&resolved).unwrap();
            // Two total orders are equal if they agree on all adjacent texts.
            for pair in texts.windows(2) {
                let [a, b] = [&pair[0], &pair[1]].map(|s| s.encode_utf16().collect::<Vec<_>>());
                let expected = Some(collator.compare(&a, &b));
                assert_eq!(
                    compare(order, &pair[0], &pair[1]),
                    expected,
                    "{locale} {pair:?}"
                );
            }
        };
        for language in ASCII_LANGUAGES {
            check(language, default(), &mut texts);
        }
        for locale in ["zh-Hant-TW", "fr-CA", "de-AT"] {
            check(locale, default(), &mut texts);
        }
        for sensitivity in [Sensitivity::Base, Sensitivity::Accent, Sensitivity::Case] {
            let opts = CollatorOptions {
                sensitivity,
                ..default()
            };
            check("en", opts, &mut texts);
        }

        let order = |locale: &str, opts| resolve(locale, opts).ascii_order();
        for locale in [
            "cs",
            "da",
            "sr-Latn",
            "th",
            "en-US-posix",
            "en-u-kf-upper",
            "en-u-co-emoji",
        ] {
            assert!(order(locale, default()).is_none(), "{locale}");
        }
        let shifted = CollatorOptions {
            ignore_punctuation: Some(true),
            ..default()
        };
        assert!(order("en", shifted).is_none());

        let plain = order("en", default()).unwrap();
        let numeric = order("en-u-kn", default()).unwrap();
        assert_eq!(compare(numeric, "ab", "aB"), Some(Ordering::Less));
        assert_eq!(compare(numeric, "a2", "a10"), None);
        // The collator ignores a soft hyphen and a control character.
        for text in [b"a\xad", b"a\x01", b"a\xe9"] {
            assert_eq!(plain.compare(b"a", text), None);
            assert_eq!(plain.compare(text, b"a"), None);
            assert_eq!(plain.compare(text, text), None);
            assert_eq!(plain.compare(text, b"b"), Some(Ordering::Less));
        }
        assert_eq!(plain.compare(b"", b""), Some(Equal));
    }
}
