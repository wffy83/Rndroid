// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached ICU4J DateTimePatternGenerator operation through shared ICU4C and original ULocale.
#![allow(missing_docs)]
// The existing engine receiver is shared by the original full and selected Native paths.
// Its storage and borrow contract remain the same Vec<u16>; no new C callback is needed.
unsafe extern "C" fn copy_pattern(context: *mut std::ffi::c_void, value: *const u16,
    length: i32) -> bool {
    if length < 0 { return false; }
    let output = &mut *context.cast::<Vec<u16>>();
    if output.try_reserve(length as usize).is_err() { return false; }
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(value, length as usize)); }
    true
}
#[cfg(not(native_icu_date_core))]
mod full {
use super::copy_pattern;
use native_icu_date_pattern_abi::{Span, View};
use native_icu_resource_bundle_client::{Access, Error as ResourceError};
use native_icu_ulocale_abi as locale;
use std::{ffi::{c_char, c_void, CString}, mem::MaybeUninit, ptr};

extern "C" {
    fn native_icu_date_pattern_engine_best(locale: *const c_char, resource_locale: *const c_char,
        skeleton: *const u16,
        length: i32, before_best: Option<extern "C" fn()>, skip_standard: bool, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, i32) -> bool) -> i32;
    fn native_icu_date_pattern_engine_long_time(locale: *const c_char, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, i32) -> bool) -> i32;
}

struct Outcome {
    locale: *mut c_void,
    pattern: Vec<u16>,
    code: i32,
    detail: i32,
    resources: Access,
    resource_error: Option<ResourceError>,
}

/// # Safety
/// locale_value is a live, non-null libcore Locale handle borrowed throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_pattern_generate(locale_value: *const c_void,
    skeleton: *const u16, length: usize, mode: i32,
    before_best: Option<extern "C" fn()>) -> *mut c_void {
    let mut out = Box::new(Outcome {
        locale: locale::native_icu_ulocale_for_locale(locale_value),
        pattern: Vec::new(), code: 0, detail: 0,
        resources: Access::default(), resource_error: None,
    });
    let mut v = MaybeUninit::uninit();
    locale::native_icu_ulocale_view(out.locale, v.as_mut_ptr());
    let v = v.assume_init();
    if v.code != 0 { out.code = 1; out.detail = v.code; }
    else { out.resource_error = (|| -> Result<(), ResourceError> {
        let requested = std::slice::from_raw_parts(v.name.data, v.name.length);
        // ICU4C's fallback must not silently choose its own global default locale.
        let root = out.resources.open(requested, 0)?;
        let mut selected = out.resources.locale_id(root)?;
        if let Some(at) = requested.iter().position(|unit| *unit == 64) {
            selected.try_reserve(requested.len() - at).map_err(|_| ResourceError::Allocation)?;
            selected.extend_from_slice(&requested[at..]);
        }
        let name = String::from_utf16(&selected).ok().and_then(|s| CString::new(s).ok());
        if let Some(name) = name {
            out.detail = match mode {
                0 if length <= i32::MAX as usize => native_icu_date_pattern_engine_best(
                    name.as_ptr(), ptr::null(), skeleton, length as i32, before_best, false,
                    (&mut out.pattern as *mut Vec<u16>).cast(), copy_pattern),
                1 => native_icu_date_pattern_engine_long_time(name.as_ptr(),
                    (&mut out.pattern as *mut Vec<u16>).cast(), copy_pattern),
                _ => 1, // U_ILLEGAL_ARGUMENT_ERROR; reached callers only use modes 0/1.
            };
            if out.detail > 0 { out.code = 3; }
        } else { out.code = 2; }
        Ok(())
    })().err(); }
    out.resources.finish();
    Box::into_raw(out).cast()
}

/// # Safety
/// Result remains live while its borrowed spans and original error source are inspected.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_pattern_view(result: *const c_void, output: *mut View) {
    let r = &*result.cast::<Outcome>();
    let mut locale_view = MaybeUninit::uninit();
    locale::native_icu_ulocale_view(r.locale, locale_view.as_mut_ptr());
    let locale_view = locale_view.assume_init();
    let mut view = View { code: r.code, detail: r.detail, query_code: 0,
        source: if r.code == 1 { r.locale } else { ptr::null() },
        pattern: Span { data: r.pattern.as_ptr(), length: r.pattern.len() },
        language: Span { data: locale_view.language.data, length: locale_view.language.length },
        region: Span { data: locale_view.region.data, length: locale_view.region.length },
    };
    match &r.resource_error {
        Some(ResourceError::Bundle(source)) => { view.code = 4; view.source = *source; },
        Some(ResourceError::Query { code, detail }) => {
            view.code = 5; view.query_code = *code; view.detail = *detail;
        },
        Some(ResourceError::Allocation) => view.code = 6,
        None => (),
    }
    *output = view;
}

/// # Safety
/// Result is exclusively borrowed; transfer the original ICUBinary failure once.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_pattern_take_error(result: *mut c_void) -> *mut c_void {
    let r = &*result.cast::<Outcome>();
    if let Some(error) = &r.resource_error { error.take_data_error() }
    else { locale::native_icu_ulocale_take_data_error(r.locale) }
}

/// # Safety
/// Handle each original failure before requesting another cleanup step.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_pattern_cleanup_next(result: *mut c_void,
    failure: *mut locale::Failure) -> bool {
    let r = &mut *result.cast::<Outcome>();
    r.resources.cleanup(failure) || locale::native_icu_ulocale_cleanup_next(r.locale, failure)
}

/// # Safety
/// All original errors and cleanup steps must have been drained before release.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_pattern_release(result: *mut c_void) -> bool {
    let r = result.cast::<Outcome>();
    if !(*r).resources.drained() || !locale::native_icu_ulocale_result_drained((*r).locale) {
        return false;
    }
    (*r).resources.release();
    assert!(locale::native_icu_ulocale_result_release((*r).locale));
    drop(Box::from_raw(r));
    true
}
}

#[cfg(not(native_icu_date_core))]
pub use full::*;

/// Same-platform pattern requests use the original shared ULocale owner and ICU4C engine.
/// This selected path has no ResourceBundle/Java Cleaner objects or private C result bridge.
#[cfg(native_icu_date_core)]
pub fn best_pattern(locale: &native_locale_client::LocaleValue, skeleton: &[u16],
    before_best: Option<extern "C" fn()>)
    -> Result<Vec<u16>, native_icu_ulocale_owner::DateLocaleError> {
    let name = native_icu_ulocale_owner::date_locale_name(locale)?;
    best_pattern_for_name(&name, skeleton, before_best, false)
}

/// # Safety
/// The original Locale and skeleton are borrowed through this synchronous request.
// API: M:android.icu.text.DateTimePatternGenerator#getBestPattern(String)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_pattern_sdk_best(
    locale: *const std::ffi::c_void, skeleton: *const u16, length: usize,
    context: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize) -> bool,
) -> *mut std::ffi::c_void {
    use native_icu_ulocale_owner::DateLocaleError;
    let locale = native_locale_client::LocaleValue::clone_borrowed(locale);
    let skeleton = if length == 0 { &[] } else { std::slice::from_raw_parts(skeleton, length) };
    let result = best_pattern(&locale, skeleton, None).and_then(|pattern| {
        if receive(context, pattern.as_ptr(), pattern.len()) { Ok(()) }
        else { Err(DateLocaleError::icu(7, skeleton)) }
    });
    result.err().map_or(std::ptr::null_mut(), |error| error.into_callback_failure().into_owned_handle())
}

/// Original generator request for a canonical ULocale, with its resource default supplied
/// by the ULocale owner rather than ICU4C's unrelated process-global default.
#[cfg(native_icu_date_core)]
pub fn best_pattern_for_name(name: &[u16], skeleton: &[u16],
    before_best: Option<extern "C" fn()>, skip_standard: bool)
    -> Result<Vec<u16>, native_icu_ulocale_owner::DateLocaleError> {
    use native_icu_ulocale_owner::{date_resource_locale, DateLocaleError};
    use std::ffi::{c_char, c_void, CString};
    extern "C" {
        fn native_icu_date_pattern_engine_best(locale: *const c_char, resource_locale: *const c_char,
            skeleton: *const u16,
            length: i32, before_best: Option<extern "C" fn()>, skip_standard: bool,
            context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, i32) -> bool) -> i32;
    }
    // The resource/default locale and the generator's requested language/region are
    // separate identities. GENERAL fallback must not replace requested hour policy.
    let resource = date_resource_locale(name)?;
    let name8 = CString::new(String::from_utf16_lossy(name))
        .map_err(|_| DateLocaleError::icu(-1, name))?;
    let resource8 = CString::new(String::from_utf16_lossy(&resource))
        .map_err(|_| DateLocaleError::icu(-1, name))?;
    let length = i32::try_from(skeleton.len()).map_err(|_| DateLocaleError::icu(7, name))?;
    let mut result = Vec::<u16>::new();
    let status = unsafe { native_icu_date_pattern_engine_best(name8.as_ptr(), resource8.as_ptr(),
        skeleton.as_ptr(),
        length, before_best, skip_standard, (&mut result as *mut Vec<u16>).cast(), copy_pattern) };
    if status > 0 { Err(DateLocaleError::icu(status, name)) } else { Ok(result) }
}
