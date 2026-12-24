//! `Intl.PluralRules` over the compiled CLDR cardinal and ordinal rules.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — phase 3 of the opt-in icu4x Intl

use crate::{
    IntlError, decimal_from_f64, resolve_fraction_digits, resolve_locale, round_to_fraction_digits,
};
use icu_locale::Locale;
use icu_plurals::{PluralCategory, PluralOperands, PluralRules, PluralRulesPreferences};

#[derive(Clone, Debug, Default)]
pub struct PluralRulesOptions {
    pub ordinal: bool,
    pub minimum_fraction_digits: Option<u8>,
    pub maximum_fraction_digits: Option<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPluralRulesOptions {
    pub locale: String,
    pub ordinal: bool,
    pub minimum_fraction_digits: u8,
    pub maximum_fraction_digits: u8,
}

pub struct PluralSelector {
    resolved: ResolvedPluralRulesOptions,
    rules: PluralRules,
}

fn category_name(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

impl PluralSelector {
    pub fn try_new(
        requested_locales: &[String],
        default_locale: &str,
        opts: PluralRulesOptions,
    ) -> Result<Self, IntlError> {
        let (locale, locale_str) =
            resolve_locale(requested_locales, default_locale).map_err(IntlError::Range)?;
        let (min_frac, max_frac) = resolve_fraction_digits(
            (opts.minimum_fraction_digits, opts.maximum_fraction_digits),
            (0, 3),
        )?;
        // CLDR keys plural rules by language, and by region only for European Portuguese. The
        // ICU4X fallback also uses the script, so it finds no rules for `sr-Latn` or `sr-ME`.
        let (language, region) = (locale.id.language, locale.id.region);
        let region = region.filter(|r| language.as_str() == "pt" && r.as_str() == "PT");
        let prefs = PluralRulesPreferences::from(&Locale::from((language, None, region)));
        let rules = if opts.ordinal {
            PluralRules::try_new_ordinal(prefs)
        } else {
            PluralRules::try_new_cardinal(prefs)
        }
        .map_err(|e| IntlError::Range(format!("PluralRules init failed: {e}")))?;
        Ok(Self {
            resolved: ResolvedPluralRulesOptions {
                locale: locale_str,
                ordinal: opts.ordinal,
                minimum_fraction_digits: min_frac,
                maximum_fraction_digits: max_frac,
            },
            rules,
        })
    }

    /// Canonical serialization key for bounded caching & snapshot reconstruction.
    pub fn to_cache_key(&self) -> String {
        let r = &self.resolved;
        format!(
            "{}|{}|{}|{}",
            r.locale,
            u8::from(r.ordinal),
            r.minimum_fraction_digits,
            r.maximum_fraction_digits
        )
    }

    /// Reconstruct a `PluralSelector` from a canonical cache key.
    pub fn from_cache_key(key: &str) -> Result<Self, IntlError> {
        let parts: Vec<&str> = key.split('|').collect();
        let [locale, ordinal @ ("0" | "1"), min_f, max_f] = parts[..] else {
            return Err(IntlError::Range("invalid PluralRules key".into()));
        };
        Self::try_new(
            &[locale.to_string()],
            locale,
            PluralRulesOptions {
                ordinal: ordinal == "1",
                minimum_fraction_digits: min_f.parse().ok(),
                maximum_fraction_digits: max_f.parse().ok(),
            },
        )
    }

    pub fn resolved_options(&self) -> &ResolvedPluralRulesOptions {
        &self.resolved
    }

    /// The categories that this locale uses, in CLDR order.
    pub fn categories(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.rules.categories().map(category_name)
    }

    /// The category of `value` as it is formatted. Visible fraction digits change the result:
    /// in English, "1" is `one` and "1.0" is `other`.
    pub fn select(&self, value: f64) -> &'static str {
        if !value.is_finite() {
            return "other";
        }
        let digits = (
            self.resolved.minimum_fraction_digits,
            self.resolved.maximum_fraction_digits,
        );
        let dec = round_to_fraction_digits(decimal_from_f64(value.abs()), 0, digits);
        category_name(self.rules.category_for(PluralOperands::from(&dec)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selector(locale: &str, ordinal: bool, digits: (Option<u8>, Option<u8>)) -> PluralSelector {
        PluralSelector::try_new(
            &[locale.to_string()],
            "en-US",
            PluralRulesOptions {
                ordinal,
                minimum_fraction_digits: digits.0,
                maximum_fraction_digits: digits.1,
            },
        )
        .unwrap()
    }

    fn select(rules: &PluralSelector, values: &[f64]) -> String {
        let names: Vec<_> = values.iter().map(|v| rules.select(*v)).collect();
        names.join(" ")
    }

    #[test]
    fn cardinal_and_ordinal_pinned_cldr_goldens() {
        let none = (None, None);
        let ar = selector("ar", false, none);
        assert_eq!(
            select(&ar, &[0.0, 1.0, 2.0, 3.0, 11.0, 100.0]),
            "zero one two few many other"
        );
        assert_eq!(
            ar.categories().collect::<Vec<_>>().join(" "),
            "zero one two few many other"
        );
        for (locale, ordinal, values, expected) in [
            (
                "en",
                false,
                &[0.0, 1.0, -1.0, 2.0, 1.5][..],
                "other one one other other",
            ),
            (
                "en",
                true,
                &[1.0, 2.0, 3.0, 4.0, 11.0, 12.0, 13.0, 21.0, 22.0, 103.0],
                "one two few other other other other one two few",
            ),
            (
                "pl",
                false,
                &[1.0, 2.0, 5.0, 12.0, 22.0, 1.5],
                "one few many many few other",
            ),
            (
                "fr",
                false,
                &[0.0, 1.5, 2.0, 1e6, 1e21],
                "one one other many many",
            ),
            ("ja", false, &[1.0], "other"),
            ("sr-Latn", false, &[1.0, 2.0, 5.0], "one few other"),
            ("sr-ME", false, &[1.0, 2.0, 5.0], "one few other"),
            ("pt", false, &[0.0, 1.0, 2.0], "one one other"),
            ("pt-AO", false, &[0.0, 1.0, 2.0], "one one other"),
            ("pt-PT", false, &[0.0, 1.0, 2.0], "other one other"),
        ] {
            assert_eq!(select(&selector(locale, ordinal, none), values), expected);
        }
    }

    #[test]
    fn visible_fraction_digits_and_rounding_change_the_category() {
        assert_eq!(selector("en", false, (Some(1), None)).select(1.0), "other");
        assert_eq!(selector("en", false, (None, None)).select(1.0004), "one");
        let whole = selector("en", false, (None, Some(0)));
        assert_eq!(select(&whole, &[1.4, 0.5, 1.5]), "one one other");
        assert_eq!(
            select(&whole, &[f64::NAN, f64::INFINITY, f64::NEG_INFINITY]),
            "other other other"
        );
    }

    #[test]
    fn cache_key_round_trips_and_bad_options_fail() {
        let rules = selector("PL-pl", true, (Some(2), None));
        let again = PluralSelector::from_cache_key(&rules.to_cache_key()).unwrap();
        assert_eq!(again.resolved_options(), rules.resolved_options());
        assert_eq!(rules.resolved_options().locale, "pl-PL");
        assert_eq!(rules.resolved_options().maximum_fraction_digits, 3);
        assert!(PluralSelector::from_cache_key("en|2|0|3").is_err());
        let bad = PluralRulesOptions {
            minimum_fraction_digits: Some(4),
            maximum_fraction_digits: Some(1),
            ..Default::default()
        };
        assert!(matches!(
            PluralSelector::try_new(&[], "en", bad),
            Err(IntlError::Range(_))
        ));
    }
}
