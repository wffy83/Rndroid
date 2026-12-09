// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original ULocale name conversion. The shared ULocale owner must provide its
//! actual KeyTypeData dependency and name/default caches; this private rlib owns
//! neither cache and has no unknown-key-only replacement for the data owner.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{for_locale, language_tag};
use native_locale_client::{FieldsError, LocaleValue};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Required original KeyTypeData calls. None means a real lookup miss, whereas
/// Err carries resource loading/format/cleanup failure without suppressing it.
/// There is deliberately no default implementation or synthetic mapping table.
pub trait NameContext {
    type Error;
    fn to_legacy_key(&mut self, key: &str) -> Result<Option<Vec<u16>>, Self::Error>;
    fn to_legacy_type(&mut self, key: &[u16], value: &str)
        -> Result<Option<Vec<u16>>, Self::Error>;
    /// Original ULocale.nameCache, never KeyTypeData-owned state.
    fn normalized_name(&mut self, input: &[u16]) -> Arc<Vec<u16>>;
}

#[derive(Debug)]
pub enum ForLocaleError<E> {
    Fields(FieldsError),
    KeyType(E),
}

fn legacy_key<D: NameContext>(data: &mut D, key: &str) -> Result<Option<Vec<u16>>, D::Error> {
    Ok(data.to_legacy_key(key)?.or_else(|| {
        (!key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric()))
            .then(|| key.to_ascii_lowercase().to_utf16_vec())
    }))
}

fn legacy_type<D: NameContext>(
    data: &mut D,
    key: &[u16],
    value: &str,
) -> Result<Option<Vec<u16>>, D::Error> {
    Ok(data
        .to_legacy_type(key, value)?
        .or_else(|| legacy_type_fallback(value)))
}

/// ICU4J's fallback differs from ICU4C: lowercase and no '+' in unknown types.
pub fn legacy_type_fallback(value: &str) -> Option<Vec<u16>> {
    // The ULocale fallback follows the actual data lookup, not before it.
    // Equivalent to [0-9a-zA-Z]+([_/\-][0-9a-zA-Z]+)*, including empty parts.
    value
        .split(['_', '/', '-'])
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| value.to_ascii_lowercase().to_utf16_vec())
}

fn append_pair(id: &mut Vec<u16>, first: &mut bool, key: &[u16], value: &[u16]) {
    id.push(if *first { 64 } else { 59 });
    *first = false;
    id.extend_from_slice(key);
    id.push(61);
    id.extend_from_slice(value);
}

/// JDKLocaleHelper.toULocale after reading original libcore Locale fields.
/// Callers keep that original Locale as the forLocale cache key and value.locale;
/// the returned normalized name is not a replacement for either object.
pub fn for_locale_name<D: NameContext>(
    locale: &LocaleValue,
    data: &mut D,
) -> Result<Arc<Vec<u16>>, ForLocaleError<D::Error>> {
    let for_locale::PreparedLocale { mut base, keywords } =
        for_locale::prepare(locale).map_err(ForLocaleError::Fields)?;
    let mut first = true;
    // Source order is the raw key order, not re-sorted legacy key order. This
    // matters if two raw keys map to one legacy key: LocaleIDParser keeps first.
    for (key, value) in keywords {
        let (key, value) = if key.len() != 1 {
            let key = legacy_key(data, &key)
                .map_err(ForLocaleError::KeyType)?
                .expect("original Locale extension keys have a well-formed legacy fallback");
            let value = legacy_type(data, &key, if value.is_empty() { "yes" } else { &value })
                .map_err(ForLocaleError::KeyType)?
                .unwrap_or_else(|| "null".to_utf16_vec());
            (key, value)
        } else {
            (key.to_utf16_vec(), value.to_utf16_vec())
        };
        append_pair(&mut base, &mut first, &key, &value);
    }
    get_name(&base, data).map_err(ForLocaleError::KeyType)
}

/// ULocale.forLanguageTag -> getInstance. Its Unicode va rule and keyword
/// sorting differ from JDKLocaleHelper.toULocale and must not be merged with it.
pub fn for_language_tag<D: NameContext>(
    input: &[u16],
    data: &mut D,
) -> Result<Arc<Vec<u16>>, D::Error> {
    let language_tag::Tag {
        mut base,
        has_variant,
        extensions,
        attributes,
        keywords,
    } = language_tag::parse(input);
    let mut legacy = BTreeMap::new();
    // LocaleExtensions.getKeys iterates sorted singletons ('x' is moved last
    // only by its separate language-tag rendering operation).
    // Only Unicode conversion has data-owner calls; other singletons cannot
    // collide with its multi-character keys or the attribute keyword.
    for (key, value) in keywords {
        let mapped_key = legacy_key(data, &key)?
            .expect("validated Unicode key has a well-formed legacy fallback");
        let raw_key: Vec<u16> = key.to_utf16_vec();
        let mapped_value = legacy_type(
            data,
            &raw_key,
            if value.is_empty() { "yes" } else { &value },
        )?
        .expect("validated Unicode type has a well-formed legacy fallback");
        if mapped_key == [118, 97] && mapped_value == [112, 111, 115, 105, 120] && !has_variant {
            base.extend("_POSIX".encode_utf16());
        } else {
            legacy.insert(mapped_key, mapped_value);
        }
    }
    if !attributes.is_empty() {
        legacy.insert(
            "attribute".to_utf16_vec(),
            attributes
                .into_iter()
                .collect::<Vec<_>>()
                .join("-")
                .to_utf16_vec(),
        );
    }
    for (key, value) in extensions {
        legacy.insert(vec![u16::from(key)], value.to_utf16_vec());
    }
    let mut first = true;
    for (key, value) in legacy {
        append_pair(&mut base, &mut first, &key, &value);
    }
    // Original getInstance constructs a new ULocale, thus runs getName again.
    get_name(&base, data)
}

fn shortest_subtag(input: &[u16]) -> usize {
    let mut length = input.len();
    let mut reset = true;
    let mut current = 0;
    for c in input {
        if !matches!(c, 95 | 45) {
            if reset {
                reset = false;
                current = 0;
            }
            current += 1;
        } else {
            if current != 0 && current < length {
                length = current;
            }
            reset = true;
        }
    }
    // Preserve AOSP's omission of a final unterminated subtag from the minimum.
    length
}
fn equal_ascii(input: &[u16], text: &str) -> bool {
    input.len() == text.len()
        && input
            .iter()
            .zip(text.bytes())
            .all(|(a, b)| *a <= 127 && (*a as u8).eq_ignore_ascii_case(&b))
}

/// Stateless control flow of ULocale.getName. The original shared nameCache
/// surrounds LocaleIDParser normalization at the eventual ULocale owner entry;
/// it is not placed in this reusable code or copied into resource consumers.
pub fn get_name<D: NameContext>(input: &[u16], data: &mut D) -> Result<Arc<Vec<u16>>, D::Error> {
    let converted;
    let name = if !input.contains(&64) && shortest_subtag(input) == 1 {
        let mut bcp = input.to_vec();
        if input.contains(&95) && !matches!(input.get(1), Some(95 | 45)) {
            for c in &mut bcp {
                if *c == 95 {
                    *c = 45;
                }
            }
        }
        converted = for_language_tag(&bcp, data)?;
        if converted.is_empty() {
            input
        } else {
            converted.as_slice()
        }
    } else if equal_ascii(input, "root") {
        &[]
    } else if input.len() >= 3
        && equal_ascii(&input[..3], "und")
        && (input.len() == 3 || matches!(input[3], 95 | 45))
    {
        &input[3..]
    } else {
        input
    };
    Ok(data.normalized_name(name))
}
