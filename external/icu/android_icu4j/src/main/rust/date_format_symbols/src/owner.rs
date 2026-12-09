// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICU4J DateFormatSymbols(GregorianCalendar.class, Locale), backed by the shared ICU4C engine.
//! Reached array getters only; no new default locale, resource cache, or mutable-symbols surface.
#![allow(missing_docs)]
#[cfg(not(native_icu_date_core))]
mod full {
use native_icu_ulocale_abi as locale;
use native_icu_date_format_symbols_abi::View;
use native_icu_resource_bundle_client::{Access, Error as ResourceError};
use std::{ffi::{c_char, c_void, CString}, mem::MaybeUninit, ptr};
extern "C" {
    fn native_icu_date_symbols_engine_create(name: *const c_char, error: *mut i32) -> *mut c_void;
    fn native_icu_date_symbols_engine_strings(object: *const c_void, kind: i32, context: i32,
        width: i32, receiver: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32, i32, *const u16, i32) -> bool) -> i32;
    fn native_icu_date_symbols_engine_release(object: *mut c_void);
}
struct Outcome { locale: *mut c_void, engine: *mut c_void, code: i32, detail: i32,
    resources: Access, resource_error: Option<ResourceError> }
/// # Safety
/// locale_value is a non-null shared Locale handle, borrowed throughout construction.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_symbols_gregorian(locale_value: *const c_void) -> *mut c_void {
    let mut out = Box::new(Outcome { locale: locale::native_icu_ulocale_for_locale(locale_value),
        engine: ptr::null_mut(), code: 0, detail: 0,
        resources: Access::default(), resource_error: None });
    let mut v = MaybeUninit::uninit(); locale::native_icu_ulocale_view(out.locale, v.as_mut_ptr());
    let v = v.assume_init();
    if v.code != 0 { out.code = 1; out.detail = v.code; }
    else { out.resource_error = (|| -> Result<(), ResourceError> {
        let requested = std::slice::from_raw_parts(v.name.data, v.name.length);
        // Explicit locale alone does not suppress ICU4C's default-locale resource fallback.
        // Keep that selection in the original Bundle/ULocale owners, then reuse ICU4C data.
        let root = out.resources.open(requested, 0)?;
        let mut selected = out.resources.locale_id(root)?;
        if let Some(at) = requested.iter().position(|c| *c == 64) {
            selected.try_reserve(requested.len() - at).map_err(|_| ResourceError::Allocation)?;
            selected.extend_from_slice(&requested[at..]);
        }
        let name = String::from_utf16(&selected)
            .ok().and_then(|s| CString::new(s).ok());
        if let Some(name) = name {
            out.engine = native_icu_date_symbols_engine_create(name.as_ptr(), &mut out.detail);
            if out.detail > 0 { out.code = 3; }
        } else { out.code = 2; }
        Ok(())
    })().err(); }
    out.resources.finish();
    Box::into_raw(out).cast()
}
/// # Safety
/// Result remains live; output is writable. Its source is borrowed until release.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_symbols_view(result: *const c_void, output: *mut View) {
    let r = &*result.cast::<Outcome>();
    let mut view = View { code: r.code, detail: r.detail, query_code: 0,
        source: if r.code == 1 { r.locale } else { ptr::null() } };
    match &r.resource_error {
        Some(ResourceError::Bundle(p)) => { view.code = 4; view.source = *p; },
        Some(ResourceError::Query { code, detail }) => { view.code = 5; view.query_code = *code; view.detail = *detail; },
        Some(ResourceError::Allocation) => view.code = 6,
        None => (),
    }
    *output = view;
}
/// # Safety
/// Result is successful and live; receiver copies borrowed text synchronously without releasing
/// the outcome. kind=0 AM/PM, 1 months, 2 weekdays, 3 eras; context/width are original ICU enums.
/// This copy-out corresponds to the original defensive array copies, not mutable internal arrays.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_symbols_strings(result: *const c_void, kind: i32,
    context: i32, width: i32, receiver: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, i32, i32, *const u16, i32) -> bool) -> i32 {
    let r = &*result.cast::<Outcome>();
    native_icu_date_symbols_engine_strings(r.engine, kind, context, width, receiver, emit)
}
/// # Safety
/// Result is exclusively borrowed; transfer the original ICUBinary error to its original consumer.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_symbols_take_error(result: *mut c_void) -> *mut c_void {
    let r = &*result.cast::<Outcome>();
    if let Some(e) = &r.resource_error { e.take_data_error() }
    else { locale::native_icu_ulocale_take_data_error(r.locale) }
}
/// # Safety
/// Result is exclusively borrowed; handle returned original failures before requesting the next step.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_symbols_cleanup_next(result: *mut c_void,
    failure: *mut locale::Failure) -> bool {
    let r = &mut *result.cast::<Outcome>();
    r.resources.cleanup(failure) || locale::native_icu_ulocale_cleanup_next(r.locale, failure)
}
/// # Safety
/// Result is exclusively owned. True consumes it; otherwise drain original errors/cleanup first.
#[no_mangle]
pub unsafe extern "C" fn native_icu_date_symbols_release(result: *mut c_void) -> bool {
    let p = result.cast::<Outcome>();
    if !(*p).resources.drained() || !locale::native_icu_ulocale_result_drained((*p).locale) { return false; }
    (*p).resources.release();
    assert!(locale::native_icu_ulocale_result_release((*p).locale));
    if !(*p).engine.is_null() { native_icu_date_symbols_engine_release((*p).engine); }
    drop(Box::from_raw(p)); true
}
}

#[cfg(native_icu_date_core)]
mod selected {
    use native_block_guard_abi as guard;
    use native_icu_date_format_symbols_abi::{Failure, Strings, View};
    use native_icu_ulocale_owner::{date_locale_name, date_resource_locale, DateLocaleError};
    use native_locale_client::LocaleValue;
    use std::{ffi::{c_char, c_void, CString}, mem::MaybeUninit, ptr};
    extern "C" {
        fn native_icu_date_symbols_engine_create(name: *const c_char, status: *mut i32) -> *mut c_void;
        fn native_icu_date_symbols_engine_strings(object: *const c_void, kind: i32,
            context: i32, width: i32, receiver: *mut c_void, emit: Strings) -> i32;
        fn native_icu_date_symbols_engine_release(object: *mut c_void);
    }
    struct Outcome {
        engine: *mut c_void,
        diagnostic: Option<DateLocaleError>,
        failure: MaybeUninit<guard::Failure>,
        has_failure: bool,
        transferred: bool,
    }
    /// Same selected DateFormatSymbols allocation, for same-I18n date consumers.
    pub struct DateSymbols(*mut c_void);
    impl DateSymbols {
        /// Original Gregorian symbols for the selected Locale.US constructor.
        pub fn for_locale(locale: &LocaleValue) -> Result<Self, DateLocaleError> {
            unsafe {
                let result = native_icu_date_symbols_gregorian(locale.as_raw());
                let mut view = MaybeUninit::uninit();
                native_icu_date_symbols_view(result, view.as_mut_ptr());
                let view = view.assume_init();
                if view.code == 0 { return Ok(Self(result)); }
                let error = if view.code == 100 {
                    let original = native_icu_date_symbols_take_error(result).cast::<guard::Failure>();
                    if original.is_null() { DateLocaleError::icu(-1, &[]) }
                    else { DateLocaleError::from_original(ptr::read(original)) }
                } else { DateLocaleError::icu(view.detail, &[]) };
                native_icu_date_symbols_release(result);
                Err(error)
            }
        }
        /// Original selected array getter. The returned immutable UTF-16 values
        /// belong to its caller; no converter, cache, or default state is copied.
        pub fn strings(&self, kind: i32, context: i32, width: i32)
            -> Result<Vec<Vec<u16>>, DateLocaleError> {
            // ABI-INTEROP: DateFormatSymbols::getMonths, DateFormatSymbols::getWeekdays, DateFormatSymbols::getAmPmStrings, DateFormatSymbols::getEras
            unsafe extern "C" fn receive(context: *mut c_void, index: i32, count: i32,
                text: *const u16, length: i32) -> bool {
                let values = &mut *context.cast::<Vec<Vec<u16>>>();
                if index == 0 && values.try_reserve_exact(count as usize).is_err() { return false; }
                let mut value = Vec::new();
                if value.try_reserve_exact(length as usize).is_err() { return false; }
                if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(text, length as usize)); }
                values.push(value);
                true
            }
            let mut values = Vec::new();
            let engine = unsafe { (*self.0.cast::<Outcome>()).engine };
            let status = unsafe { native_icu_date_symbols_engine_strings(engine, kind, context,
                width, (&mut values as *mut Vec<Vec<u16>>).cast(), receive) };
            if status == 7 {
                return Err(DateLocaleError::from_original(native_throwable_reference_sdk::out_of_memory()
                    .map_or_else(|error| error.into_original(), |value| value.into_original())));
            }
            if status > 0 { return Err(DateLocaleError::icu(status, &[])); }
            Ok(values)
        }
    }
    impl Drop for DateSymbols {
        fn drop(&mut self) { unsafe { native_icu_date_symbols_release(self.0); } }
    }
    impl Outcome {
        fn fail(&mut self, mut error: DateLocaleError) {
            if self.has_failure && !self.transferred {
                let previous = unsafe { self.failure.assume_init_read() };
                if let Some(destroy) = previous.destroy { unsafe { destroy(previous.payload); } }
            }
            self.has_failure = false; self.transferred = false;
            if let Some(original) = error.take_original_failure() {
                self.failure.write(original);
                self.has_failure = true;
            }
            self.diagnostic = Some(error);
        }
    }
    impl Drop for Outcome {
        fn drop(&mut self) {
            unsafe {
                if !self.engine.is_null() { native_icu_date_symbols_engine_release(self.engine); }
                if self.has_failure && !self.transferred {
                    let original = self.failure.assume_init_read();
                    if let Some(destroy) = original.destroy { destroy(original.payload); }
                }
            }
        }
    }
    // ABI-EXISTING: original DateFormatSymbols(GregorianCalendar.class, Locale) outcome.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_date_symbols_gregorian(locale: *const c_void) -> *mut c_void {
        let mut result = Box::new(Outcome { engine: ptr::null_mut(), diagnostic: None,
            failure: MaybeUninit::uninit(), has_failure: false, transferred: false });
        let initialize = (|| {
            let locale = LocaleValue::clone_borrowed(locale);
            let name = date_locale_name(&locale)?;
            let name = date_resource_locale(&name)?;
            let name = CString::new(String::from_utf16_lossy(&name))
                .map_err(|_| DateLocaleError::icu(1, &name))?;
            let mut status = 0;
            result.engine = native_icu_date_symbols_engine_create(name.as_ptr(), &mut status);
            if status > 0 { return Err(DateLocaleError::icu(status, &[])); }
            Ok(())
        })();
        if let Err(error) = initialize { result.fail(error); }
        Box::into_raw(result).cast()
    }
    // ABI-EXISTING: source borrows the same outcome; code100 means real guard::Failure.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_date_symbols_view(result: *const c_void, output: *mut View) {
        let result = &*result.cast::<Outcome>();
        *output = View { code: if result.has_failure { 100 }
                else if result.diagnostic.is_some() { 3 } else { 0 },
            detail: result.diagnostic.as_ref().map_or(0, |e| e.code), query_code: 0,
            source: if result.has_failure && !result.transferred { result.failure.as_ptr().cast() }
                else { ptr::null() } };
    }
    // ABI-EXISTING: original defensive array copy; retain its actual allocation failure.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_date_symbols_strings(result: *const c_void, kind: i32,
        context: i32, width: i32, receiver: *mut c_void, emit: Strings) -> i32 {
        let engine = (*result.cast::<Outcome>()).engine;
        let status = native_icu_date_symbols_engine_strings(engine, kind, context, width, receiver, emit);
        if status > 0 { (&mut *result.cast_mut().cast::<Outcome>()).fail(DateLocaleError::icu(status, &[])); }
        status
    }
    // ABI-EXISTING: pointer is borrowed until release; caller reads it once before release.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_date_symbols_take_error(result: *mut c_void) -> *mut c_void {
        let result = &mut *result.cast::<Outcome>();
        if !result.has_failure || result.transferred { return ptr::null_mut(); }
        result.transferred = true;
        result.failure.as_mut_ptr().cast()
    }
    // ABI-EXISTING: ICU4C delete has no Cleaner/fallible-close interface.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_date_symbols_cleanup_next(_result: *mut c_void,
        _failure: *mut Failure) -> bool { false }
    // ABI-EXISTING: delete the owned ICU4C object and release an untransferred original once.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_date_symbols_release(result: *mut c_void) -> bool {
        drop(Box::from_raw(result.cast::<Outcome>())); true
    }
}
#[cfg(native_icu_date_core)]
pub use selected::DateSymbols;
