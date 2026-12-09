// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shared SubtypeLocaleUtils used by input-method and spell-checker metadata.
use native_locale_client::LocaleValue;

/// Original nullable locale construction; empty input does not read a default Locale.
pub fn construct_locale_from_string(locale: &[u16]) -> Option<LocaleValue> {
    if locale.is_empty() {
        return None;
    }
    // Java String.split("_", 3), including trailing empties and the unsplit tail.
    let mut parts = locale.splitn(3, |unit| *unit == u16::from(b'_'));
    let language = parts
        .next()
        .expect("nonempty locale has its first component");
    let filipino = [u16::from(b'f'), u16::from(b'i'), u16::from(b'l')];
    let language = if language == [u16::from(b't'), u16::from(b'l')] {
        &filipino[..]
    } else {
        language
    };
    let country = parts.next().unwrap_or_default();
    let variant = parts.next().unwrap_or_default();
    #[cfg(native_framework_libcore)]
    let locale = crate::locale_value_from_parts(language, country, variant);
    #[cfg(not(native_framework_libcore))]
    let locale = LocaleValue::from_parts(language, country, variant);
    Some(locale)
}
