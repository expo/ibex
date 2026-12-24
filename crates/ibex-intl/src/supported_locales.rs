//! The languages that the compiled CLDR data covers.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — a language without data is not supported

use crate::get_canonical_locales;
use icu_datetime::provider::names::{DatetimeNamesMonthGregorianV1, DatetimeNamesWeekdayV1};
use icu_decimal::provider::DecimalSymbolsV1;
use icu_list::provider::ListAndV1;
use icu_locale::Locale;
use icu_plurals::provider::PluralsCardinalV1;
use icu_provider::prelude::*;

/// ECMA-402 `SupportedLocales`: the canonical `requested` tags that have data.
pub fn supported_locales(requested: &[String]) -> Result<Vec<String>, String> {
    let mut tags = get_canonical_locales(requested)?;
    tags.retain(|tag| parse_supported(tag).is_some());
    Ok(tags)
}

/// Parse a canonical tag, if there is data for its language.
pub(crate) fn parse_supported(tag: &str) -> Option<Locale> {
    let locale: Locale = tag.parse().ok()?;
    let language = locale.id.language;
    (!language.is_unknown() && has_data(&Locale::from((language, None, None)))).then_some(locale)
}

/// Each kind of data leaves out the languages that are equal to the root: `ja` has no plural
/// rules, and `en` has no weekday names. So a language has data if any kind has it.
fn has_data(language: &Locale) -> bool {
    let datetime = icu_datetime::provider::Baked;
    finds::<DatetimeNamesMonthGregorianV1>(&datetime, language, "4")
        || finds::<DatetimeNamesWeekdayV1>(&datetime, language, "4")
        || finds::<ListAndV1>(&icu_list::provider::Baked, language, "W")
        || finds::<PluralsCardinalV1>(&icu_plurals::provider::Baked, language, "")
        || finds::<DecimalSymbolsV1>(&icu_decimal::provider::Baked, language, "")
}

fn finds<M: DataMarker>(
    provider: &impl DataProvider<M>,
    language: &Locale,
    attributes: &'static str,
) -> bool {
    let locale = M::make_locale(language.into());
    let id = DataIdentifierBorrowed::for_marker_attributes_and_locale(
        DataMarkerAttributes::from_str_or_panic(attributes),
        &locale,
    );
    let request = DataRequest {
        id,
        ..Default::default()
    };
    // The response names a locale only if the provider had to fall back to it.
    provider
        .load(request)
        .is_ok_and(|res| res.metadata.locale.is_none_or(|found| !found.is_unknown()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_languages_that_have_data() {
        let supported = |tags: &[&str]| {
            let tags: Vec<String> = tags.iter().map(ToString::to_string).collect();
            supported_locales(&tags).unwrap().join(",")
        };
        let kept = "en,en-US,ja,he,nb,sr-ME,zh-TW,pt-PT,de-u-nu-latn,qu,rw,en-ZZ,pa-PK";
        assert_eq!(supported(&kept.split(',').collect::<Vec<_>>()), kept);
        assert_eq!(
            supported(&["gsw", "xx", "zxx", "und", "und-US", "tlhingan"]),
            ""
        );
        assert_eq!(supported(&["iw", "gv", "he"]), "he");
        assert!(supported_locales(&["e_n".into()]).is_err());
    }
}
