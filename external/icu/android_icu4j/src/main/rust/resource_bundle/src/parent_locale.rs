// Copyright (C) 2022 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundle's CLDR parent selection, after original ULocale field decoding.
use super::{
    fallback_data::{DEFAULT_SCRIPTS, PARENTS},
    loading::OpenType,
};

fn equal(input: &[u16], text: &str) -> bool {
    input.iter().copied().eq(text.bytes().map(u16::from))
}
fn lookup<'a>(key: &[u16], table: &'a [(&str, &str)]) -> Option<&'a str> {
    table
        .iter()
        .find(|(name, _)| equal(key, name))
        .map(|(_, value)| *value)
}
fn append(language: &[u16], suffix: &[u16]) -> Vec<u16> {
    let mut name = language.to_vec();
    name.push(95);
    name.extend_from_slice(suffix);
    name
}
fn default_script(language: &[u16], region: Option<&[u16]>) -> Vec<u16> {
    // Java concatenation with null forms the literal "null", not an empty region.
    let null = [110, 117, 108, 108];
    let combined = append(language, region.unwrap_or(&null));
    lookup(&combined, DEFAULT_SCRIPTS)
        .or_else(|| lookup(language, DEFAULT_SCRIPTS))
        .unwrap_or("Latn")
        .encode_utf16()
        .collect()
}

/// The raw-variant early return precedes construction of new ULocale(name).
/// Return Some(None) for the original terminal null, not "keep decoding".
/// The caller must skip raw-variant parsing when name already ends with '_'.
pub(super) fn variant_parent(name: &[u16], raw_variant: &[u16]) -> Option<Option<Vec<u16>>> {
    if name.last() == Some(&95) || !raw_variant.is_empty() {
        Some(
            name.iter()
                .rposition(|unit| *unit == 95)
                .map(|i| name[..i].to_vec()),
        )
    } else {
        None
    }
}

/// Preserve the explicit parent table's terminal root result.
pub(super) fn explicit_parent(name: &[u16]) -> Option<Option<Vec<u16>>> {
    lookup(name, PARENTS).map(|parent| {
        if parent == "root" {
            None
        } else {
            Some(parent.encode_utf16().collect())
        }
    })
}

/// Called after the original explicit-parent check and, only for the region
/// branch, ULocale.getScript(origName). Neither source getter is eagerly moved.
/// language/script/region are from new ULocale(name), while original_script is
/// static ULocale.getScript(origName). These are intentionally distinct inputs.
pub(super) fn parent(
    language: &[u16],
    script: &[u16],
    region: &[u16],
    original_script: &[u16],
    open: OpenType,
) -> Option<Vec<u16>> {
    if !script.is_empty() && !region.is_empty() {
        Some(append(
            language,
            if default_script(language, Some(region)) == script {
                region
            } else {
                script
            },
        ))
    } else if !region.is_empty() {
        let selected = if !original_script.is_empty() {
            original_script.to_vec()
        } else {
            default_script(language, Some(region))
        };
        Some(append(language, &selected))
    } else if !script.is_empty()
        && (open != OpenType::LocaleDefaultRoot || default_script(language, None) == script)
    {
        Some(language.to_vec())
    } else {
        None
    }
}
