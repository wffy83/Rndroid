// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ULocale.JDKLocaleHelper.toULocale's field/keyword preparation from the
//! original libcore Locale. Legacy key/type conversion and getName follow this
//! preparation; these intermediate fields are not a completed ULocale value.

use native_locale_client::{Extension, Fields, FieldsError, LocaleValue};
use std::collections::BTreeMap;

/// Original ID prefix and sorted raw keys, before legacy mapping/getName.
pub(super) struct PreparedLocale {
    /// Original language/script/country/variant concatenation, preserving UTF-16.
    pub base: Vec<u16>,
    /// Non-Unicode singleton values, Unicode keys/types, and the attribute keyword.
    /// Keys are still the originals; do not reorder after conversion to legacy keys.
    pub keywords: BTreeMap<String, String>,
}

fn equals(value: &[u16], text: &str) -> bool {
    value.iter().copied().eq(text.encode_utf16())
}
fn append_field(base: &mut Vec<u16>, field: &[u16]) -> Result<(), FieldsError> {
    if !field.is_empty() {
        base.try_reserve(field.len().saturating_add(1))
            .map_err(|_| FieldsError::Allocation)?;
        base.push(95);
        base.extend_from_slice(field);
    }
    Ok(())
}

/// Reads the original Locale owner, not a toLanguageTag round trip. The caller
/// retains `locale` as the original forLocale cache key/ULocale.locale identity.
pub(super) fn prepare(locale: &LocaleValue) -> Result<PreparedLocale, FieldsError> {
    let Fields {
        mut language,
        script,
        country,
        mut variant,
        extensions,
    } = locale.fields()?;
    let mut keywords = BTreeMap::new();
    let mut attributes = String::new();
    for field in extensions {
        match field {
            Extension::Other { key, value } => {
                keywords.insert(char::from(key).to_string(), value);
            }
            Extension::Attribute(value) => {
                attributes
                    .try_reserve(value.len().saturating_add(1))
                    .map_err(|_| FieldsError::Allocation)?;
                if !attributes.is_empty() {
                    attributes.push('-');
                }
                attributes.push_str(&value);
            }
            Extension::Keyword { key, value } if key == "va" => {
                let mut combined = Vec::new();
                combined
                    .try_reserve(value.len().saturating_add(variant.len()).saturating_add(1))
                    .map_err(|_| FieldsError::Allocation)?;
                combined.extend(value.encode_utf16());
                if !variant.is_empty() {
                    combined.push(95);
                    combined.extend_from_slice(&variant);
                }
                variant = combined;
            }
            Extension::Keyword { key, value } => {
                keywords.insert(key, value);
            }
        }
    }
    if equals(&language, "no") && equals(&country, "NO") && equals(&variant, "NY") {
        language = vec![110, 110];
        variant.clear();
    }
    let mut base = language;
    append_field(&mut base, &script)?;
    append_field(&mut base, &country)?;
    if !variant.is_empty() {
        if country.is_empty() {
            base.try_reserve(1).map_err(|_| FieldsError::Allocation)?;
            base.push(95);
        }
        append_field(&mut base, &variant)?;
    }
    if !attributes.is_empty() {
        keywords.insert("attribute".to_owned(), attributes);
    }
    Ok(PreparedLocale { base, keywords })
}
