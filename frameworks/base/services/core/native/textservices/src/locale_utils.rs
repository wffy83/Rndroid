// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextServices LocaleUtils fallback order; libcore owns every Locale value.
use native_framework::native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;

fn locale(language: &[u16], country: &[u16], variant: &[u16]) -> LocaleValue {
    LocaleValue::from_parts(language, country, variant)
}
/// Original getSuitableLocalesForSpellChecker, including English's distinct no-country order.
pub(super) fn suitable(system: Option<&LocaleValue>) -> Result<Vec<LocaleValue>, CallbackFailure> {
    let mut variant_locale = None;
    let mut country_locale = None;
    let mut language_locale = None;
    if let Some(system) = system {
        let language = system.language().map_err(CallbackFailure::new)?;
        let country = system.country().map_err(CallbackFailure::new)?;
        let variant = system.variant().map_err(CallbackFailure::new)?;
        if !language.is_empty() && !country.is_empty() && !variant.is_empty() {
            variant_locale = Some(locale(&language, &country, &variant));
        }
        if !language.is_empty() && !country.is_empty() {
            country_locale = Some(locale(&language, &country, &[]));
        }
        if !language.is_empty() {
            language_locale = Some(locale(&language, &[], &[]));
        }
    }
    let en = locale(&[101, 110], &[], &[]);
    let us = locale(&[101, 110], &[85, 83], &[]);
    let gb = locale(&[101, 110], &[71, 66], &[]);
    let mut output = Vec::new();
    if let Some(value) = variant_locale {
        output.push(value);
    }
    if language_locale.as_ref() == Some(&en) {
        if let Some(country) = country_locale {
            let is_us = country == us;
            let is_gb = country == gb;
            output.push(country);
            if !is_us {
                output.push(us);
            }
            if !is_gb {
                output.push(gb);
            }
            output.push(en);
        } else {
            output.push(en);
            output.push(us);
            output.push(gb);
        }
    } else {
        if let Some(value) = country_locale {
            output.push(value);
        }
        if let Some(value) = language_locale {
            output.push(value);
        }
        output.push(us);
        output.push(gb);
        output.push(en);
    }
    Ok(output)
}
