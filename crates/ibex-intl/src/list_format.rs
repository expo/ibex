//! `Intl.ListFormat` over the compiled CLDR list patterns.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — phase 4 of the opt-in icu4x Intl

use crate::{IntlError, resolve_locale};
use icu_list::{
    ListFormatter, ListFormatterPreferences,
    options::{ListFormatterOptions, ListLength},
    parts,
};
use std::fmt::{self, Write};
use writeable::{Part, PartsWrite, Writeable};

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum ListType {
    #[default]
    Conjunction,
    Disjunction,
    Unit,
}

impl ListType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conjunction => "conjunction",
            Self::Disjunction => "disjunction",
            Self::Unit => "unit",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Conjunction, Self::Disjunction, Self::Unit]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub enum ListStyle {
    #[default]
    Long,
    Short,
    Narrow,
}

impl ListStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Long => "long",
            Self::Short => "short",
            Self::Narrow => "narrow",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Long, Self::Short, Self::Narrow]
            .into_iter()
            .find(|v| v.as_str() == s)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ListFormatOptions {
    pub kind: ListType,
    pub style: ListStyle,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedListFormatOptions {
    pub locale: String,
    pub kind: ListType,
    pub style: ListStyle,
}

pub struct ListJoiner {
    resolved: ResolvedListFormatOptions,
    formatter: ListFormatter,
}

impl ListJoiner {
    pub fn try_new(
        requested_locales: &[String],
        default_locale: &str,
        opts: ListFormatOptions,
    ) -> Result<Self, IntlError> {
        let (locale, locale_str) =
            resolve_locale(requested_locales, default_locale).map_err(IntlError::Range)?;
        let prefs = ListFormatterPreferences::from(&locale);
        let length = ListFormatterOptions::default().with_length(match opts.style {
            ListStyle::Long => ListLength::Wide,
            ListStyle::Short => ListLength::Short,
            ListStyle::Narrow => ListLength::Narrow,
        });
        let formatter = match opts.kind {
            ListType::Conjunction => ListFormatter::try_new_and(prefs, length),
            ListType::Disjunction => ListFormatter::try_new_or(prefs, length),
            ListType::Unit => ListFormatter::try_new_unit(prefs, length),
        }
        .map_err(|e| IntlError::Range(format!("ListFormat init failed: {e}")))?;
        Ok(Self {
            resolved: ResolvedListFormatOptions {
                locale: locale_str,
                kind: opts.kind,
                style: opts.style,
            },
            formatter,
        })
    }

    /// Canonical serialization key for bounded caching & snapshot reconstruction.
    pub fn to_cache_key(&self) -> String {
        let r = &self.resolved;
        format!("{}|{}|{}", r.locale, r.kind.as_str(), r.style.as_str())
    }

    /// Reconstruct a `ListJoiner` from a canonical cache key.
    pub fn from_cache_key(key: &str) -> Result<Self, IntlError> {
        let mut parts = key.split('|');
        let locale = parts.next().unwrap_or_default();
        let kind = parts.next().and_then(ListType::parse);
        let style = parts.next().and_then(ListStyle::parse);
        let (Some(kind), Some(style)) = (kind, style) else {
            return Err(IntlError::Range("invalid ListFormat key".into()));
        };
        Self::try_new(
            &[locale.to_string()],
            locale,
            ListFormatOptions { kind, style },
        )
    }

    pub fn resolved_options(&self) -> &ResolvedListFormatOptions {
        &self.resolved
    }

    /// The texts around the items of a list. The caller joins the items, because a JavaScript
    /// string can hold lone surrogates and ICU4X accepts only valid Unicode. Of the items, only
    /// `last` can change a text: Spanish has "Juan y Ana" and "Juan e Isabel".
    pub fn literals(&self, count: usize, last: &str) -> ListLiterals {
        // Four items use every pattern. The items of a longer list repeat the middle one.
        let shown = count.min(4);
        let items = (1..=shown).map(|i| if i == shown { last } else { "" });
        let mut sink = LiteralSink::default();
        // The sink never fails.
        let _ = self.formatter.format(items).write_to_parts(&mut sink);
        let mut texts = sink.literals.into_iter();
        ListLiterals {
            count,
            before: texts.next().unwrap_or_default(),
            after: texts.next_back().unwrap_or_default(),
            end: texts.next_back().unwrap_or_default(),
            start: texts.next().unwrap_or_default(),
            middle: texts.next().unwrap_or_default(),
        }
    }
}

/// The literal texts of a list with `count` items. All of them are empty for one item.
pub struct ListLiterals {
    count: usize,
    before: String,
    start: String,
    middle: String,
    end: String,
    after: String,
}

impl ListLiterals {
    /// The text before the first item.
    pub fn before(&self) -> &str {
        &self.before
    }

    /// The text after the item at `index`.
    pub fn after(&self, index: usize) -> &str {
        match self.count - index {
            1 => &self.after,
            2 => &self.end,
            _ if index == 0 => &self.start,
            _ => &self.middle,
        }
    }
}

/// Collects the literal parts of a formatted list, also the empty ones.
#[derive(Default)]
struct LiteralSink {
    literals: Vec<String>,
    in_literal: bool,
}

impl Write for LiteralSink {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.in_literal
            && let Some(text) = self.literals.last_mut()
        {
            text.push_str(s);
        }
        Ok(())
    }
}

impl PartsWrite for LiteralSink {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut f: impl FnMut(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        if part == parts::LITERAL {
            self.literals.push(String::new());
            self.in_literal = true;
        }
        let res = f(self);
        self.in_literal = false;
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joiner(locale: &str, kind: &str, style: &str) -> ListJoiner {
        let opts = ListFormatOptions {
            kind: ListType::parse(kind).unwrap(),
            style: ListStyle::parse(style).unwrap(),
        };
        ListJoiner::try_new(&[locale.into()], "en-US", opts).unwrap()
    }

    fn join(list: &ListJoiner, items: &[&str]) -> String {
        let literals = list.literals(items.len(), items.last().unwrap_or(&""));
        let mut out = literals.before().to_string();
        for (i, item) in items.iter().enumerate() {
            out.push_str(item);
            out.push_str(literals.after(i));
        }
        out
    }

    #[test]
    fn joins_lists_of_every_length() {
        let en = joiner("en", "conjunction", "long");
        assert_eq!(join(&en, &[]), "");
        assert_eq!(join(&en, &["a"]), "a");
        assert_eq!(join(&en, &["a", "b"]), "a and b");
        assert_eq!(join(&en, &["a", "b", "c"]), "a, b, and c");
        assert_eq!(join(&en, &["a", "b", "c", "d"]), "a, b, c, and d");
        assert_eq!(
            join(&en, &["a", "b", "c", "d", "e", "f"]),
            "a, b, c, d, e, and f"
        );
    }

    #[test]
    fn follows_the_type_style_and_locale() {
        let abc = ["a", "b", "c"];
        for (locale, kind, style, expected) in [
            ("en", "conjunction", "short", "a, b, & c"),
            ("en", "conjunction", "narrow", "a, b, c"),
            ("en", "disjunction", "long", "a, b, or c"),
            ("en", "unit", "narrow", "a b c"),
            ("en-GB", "conjunction", "long", "a, b and c"),
            ("de", "disjunction", "long", "a, b oder c"),
            ("ja", "conjunction", "long", "a、b、c"),
            ("zh-Hant", "conjunction", "long", "a、b和c"),
        ] {
            assert_eq!(
                join(&joiner(locale, kind, style), &abc),
                expected,
                "{locale} {kind} {style}"
            );
        }
        let es = joiner("es", "conjunction", "long");
        assert_eq!(join(&es, &["Juan", "Ana"]), "Juan y Ana");
        assert_eq!(join(&es, &["Juan", "Isabel"]), "Juan e Isabel");
    }

    #[test]
    fn cache_key_round_trip() {
        let list = joiner("pt-pt", "disjunction", "short");
        assert_eq!(list.to_cache_key(), "pt-PT|disjunction|short");
        let rebuilt = ListJoiner::from_cache_key(&list.to_cache_key()).unwrap();
        assert_eq!(rebuilt.resolved_options(), list.resolved_options());
        assert!(ListJoiner::from_cache_key("en|x|long").is_err());
    }
}
