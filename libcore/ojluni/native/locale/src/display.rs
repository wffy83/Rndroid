// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Android Locale.getDisplayName assembly over the four mature ICU
//! component peers. Defaults remain in libcore; no ICU default or APP cache is used.
use super::{default_initialization::Error, DefaultResult, Locale};
use std::{ffi::{c_char, c_void}, sync::Arc};

extern "C" {
    fn native_locale_root_case(input: *const u16, length: usize, upper: bool,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void) -> i32;
    fn native_locale_display_component(target: *const c_char, target_length: usize,
        display: *const c_char, display_length: usize, component: u8,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void) -> i32;
}
fn failure(code: i32) -> Error {
    Error { code, detail: 0,
        #[cfg(native_icu_date_core)]
        original: match code {
            3 => native_throwable_reference_sdk::null_pointer()
                .map_or_else(|failure| failure.into_original(), |value| value.into_original()),
            4 => native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|failure| failure.into_original(), |value| value.into_original()),
            _ => native_block_guard_abi::Failure::success(),
        },
    }
}
fn append(output: &mut Vec<u16>, text: &[u16]) -> Result<(), Error> {
    output.try_reserve(text.len()).map_err(|_| failure(4))?;
    output.extend_from_slice(text);
    Ok(())
}
fn copy(text: &[u16]) -> Result<Vec<u16>, Error> {
    let mut result = Vec::new();
    append(&mut result, text)?;
    Ok(result)
}
// ABI-INTEROP: CaseMapperNative_toLowerCase, CaseMapperNative_toUpperCase, LocaleNative_getDisplayLanguageNative, LocaleNative_getDisplayScriptNative, LocaleNative_getDisplayCountryNative, LocaleNative_getDisplayVariantNative
unsafe extern "C" fn receive(context: *mut c_void, data: *const u16, length: usize) -> bool {
    let output = &mut *context.cast::<Vec<u16>>();
    let text = if length == 0 { &[][..] } else { std::slice::from_raw_parts(data, length) };
    if output.try_reserve(text.len()).is_err() { return false; }
    output.extend_from_slice(text);
    true
}
fn root_case(text: &[u16], upper: bool) -> Result<Vec<u16>, Error> {
    let mut result = Vec::new();
    let code = unsafe { native_locale_root_case(text.as_ptr(), text.len(), upper,
        receive, (&mut result as *mut Vec<u16>).cast()) };
    if code == 0 { Ok(result) } else { Err(failure(4)) }
}
fn ascii_alpha(text: &[u16], min: usize, max: usize) -> bool {
    (min..=max).contains(&text.len()) && text.iter()
        .all(|unit| (65..=90).contains(unit) || (97..=122).contains(unit))
}
fn ascii_alphanumeric(text: &[u16]) -> bool {
    text.iter().all(|unit| (48..=57).contains(unit)
        || (65..=90).contains(unit) || (97..=122).contains(unit))
}
fn valid_variant(text: &[u16]) -> bool {
    // String.replace('-', '_').split("_") drops trailing empty pieces. Keep
    // interior/leading empties and the original vacuous all-delimiter case.
    let mut pieces: Vec<_> = text.split(|unit| *unit == 45 || *unit == 95).collect();
    while pieces.last().map_or(false, |piece| piece.is_empty()) { pieces.pop(); }
    pieces.into_iter().all(|piece| ascii_alphanumeric(piece)
        && ((5..=8).contains(&piece.len())
            || (piece.len() == 4 && (48..=57).contains(&piece[0]))))
}
fn icu_component(value: &Locale, display: Option<&Locale>, component: u8)
    -> Result<Option<Vec<u16>>, Error> {
    // Original LocaleNative wrapper evaluates this.toLanguageTag before
    // inLocale.toLanguageTag, whose null dereference occurs only on this path.
    let target = value.to_language_tag();
    let display = display.ok_or_else(|| failure(3))?.to_language_tag();
    let mut result = Vec::new();
    let code = unsafe { native_locale_display_component(target.as_ptr().cast(), target.len(),
        display.as_ptr().cast(), display.len(), component, receive,
        (&mut result as *mut Vec<u16>).cast()) };
    match code { 0 => Ok(Some(result)), 1 => Ok(None), _ => Err(failure(4)) }
}
fn component(value: &Locale, display: Option<&Locale>, kind: u8, raw: &[u16])
    -> Result<Option<Vec<u16>>, Error> {
    if raw.is_empty() { return Ok(Some(Vec::new())); }
    if kind == 0 {
        let normalized = root_case(raw, false)?;
        if !ascii_alpha(&normalized, 2, 3) || normalized == [117, 110, 100] {
            return copy(raw).map(Some);
        }
    } else if kind == 2 {
        let normalized = root_case(raw, true)?;
        if !(ascii_alpha(&normalized, 2, 2)
            || (normalized.len() == 3 && normalized.iter().all(|unit| (48..=57).contains(unit)))) {
            return copy(raw).map(Some);
        }
    } else if kind == 3 && !valid_variant(raw) {
        // Original IllformedLocaleException is caught internally here, before
        // ICU or its display-argument dereference.
        return copy(raw).map(Some);
    }
    let mut result = icu_component(value, display, kind)?;
    if result.is_none() {
        let fallback: Arc<Locale> = if kind == 1 { super::category_value(0)? }
            else { super::default_value()? };
        result = icu_component(value, Some(&fallback), kind)?;
    }
    if kind == 3 {
        // Original result.isEmpty dereference is before the final raw-code fallback.
        let text = result.as_ref().ok_or_else(|| failure(3))?;
        if text.is_empty() { return copy(raw).map(Some); }
    }
    Ok(result)
}
fn display_name(value: &Locale, display: Option<&Locale>) -> Result<Vec<u16>, Error> {
    let variant = value.variant();
    let mut result = Vec::new();
    let mut count = 0;
    for (kind, raw) in [(0, value.language()), (1, value.script()),
        (2, value.country()), (3, variant)] {
        if raw.is_empty() { continue; }
        // Original punctuation is committed before each script/country/variant query.
        if kind != 0 {
            if count == 1 { append(&mut result, &[32, 40])?; }
            else if (kind == 2 && count == 2) || (kind == 3 && (count == 2 || count == 3)) {
                append(&mut result, &[44])?;
            }
        }
        let text = component(value, display, kind, raw)?.ok_or_else(|| failure(3))?;
        append(&mut result, if text.is_empty() { raw } else { &text })?;
        count += 1;
    }
    if count > 1 { append(&mut result, &[41])?; }
    Ok(result)
}

/// Original getDisplayName(Locale), preserving sequential component and fallback reads.
/// # Safety
/// value is a live borrowed Locale handle; display is live or the original null argument.
/// Receiver borrows the result synchronously and cannot unwind or retain the span.
// API: M:java.util.Locale#getDisplayName(java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_locale_value_display_name(value: *const c_void,
    display: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    context: *mut c_void) -> DefaultResult {
    let value = &*value.cast::<Arc<Locale>>();
    let display = display.cast::<Arc<Locale>>().as_ref().map(Arc::as_ref);
    match display_name(value, display) {
        Ok(text) => {
            if !receive(context, text.as_ptr(), text.len()) {
                return super::retained_result(Err(failure(4)));
            }
            DefaultResult { code: 0, detail: 0, value: std::ptr::null_mut(),
                #[cfg(native_icu_date_core)]
                original: native_block_guard_abi::Failure::success() }
        }
        Err(error) => super::retained_result(Err(error)),
    }
}
