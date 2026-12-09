// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless String lower SDK. The original CaseMapper/Locale owners and ICU
//! engine remain shared; this client carries no default state or case algorithm.
#![deny(missing_docs)]
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::ffi::c_void;
type Receive = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool;
extern "C" {
    fn native_string_lowercase_locale_sdk(input: *const u16, length: usize,
        locale: *const c_void, receive: Receive, context: *mut c_void, same: *mut bool) -> *mut c_void;
    fn native_string_lowercase_default_sdk(input: *const u16, length: usize,
        receive: Receive, context: *mut c_void, same: *mut bool) -> *mut c_void;
    fn native_string_uppercase_locale_sdk(input: *const u16, length: usize,
        locale: *const c_void, receive: Receive, context: *mut c_void, same: *mut bool) -> *mut c_void;
    fn native_string_uppercase_default_sdk(input: *const u16, length: usize,
        receive: Receive, context: *mut c_void, same: *mut bool) -> *mut c_void;
}
// API: M:java.lang.String#toLowerCase(), M:java.lang.String#toLowerCase(java.util.Locale), M:java.lang.String#toUpperCase(java.util.Locale)
unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) -> bool {
    let output = &mut *context.cast::<Vec<u16>>();
    if output.try_reserve_exact(length).is_err() { return false; }
    if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(units, length)); }
    true
}
fn result(failure: *mut c_void, same: bool, value: Vec<u16>)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    if !failure.is_null() { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    else { Ok(if same { None } else { Some(value) }) }
}
/// Original String.toLowerCase(Locale). None locale takes the original NPE;
/// a successful None output means the original String identity is unchanged.
pub fn lowercase_locale(input: &[u16], locale: Option<&LocaleValue>)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    let mut output = Vec::<u16>::new();
    let mut same = false;
    let failure = unsafe { native_string_lowercase_locale_sdk(input.as_ptr(), input.len(),
        locale.map_or(std::ptr::null(), LocaleValue::as_raw), receive,
        (&mut output as *mut Vec<u16>).cast(), &mut same) };
    result(failure, same, output)
}
/// Original no-argument String.toLowerCase, not a client-side Locale default cache.
/// A successful None output preserves the original String identity.
pub fn lowercase_default(input: &[u16]) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let mut output = Vec::<u16>::new();
    let mut same = false;
    let failure = unsafe { native_string_lowercase_default_sdk(input.as_ptr(), input.len(),
        receive, (&mut output as *mut Vec<u16>).cast(), &mut same) };
    result(failure, same, output)
}
/// Original String.toUpperCase(Locale) for the actual first-code-point consumer.
/// A successful None output retains the original String value; null locale throws.
pub fn uppercase_locale(input: &[u16], locale: Option<&LocaleValue>)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    let mut output = Vec::<u16>::new();
    let mut same = false;
    let failure = unsafe { native_string_uppercase_locale_sdk(input.as_ptr(), input.len(),
        locale.map_or(std::ptr::null(), LocaleValue::as_raw), receive,
        (&mut output as *mut Vec<u16>).cast(), &mut same) };
    result(failure, same, output)
}

/// Original String.toUpperCase(), with the one actual Locale.getDefault lookup in its owner.
/// None preserves the original String identity, not an empty upper-case result.
pub fn uppercase_default(input: &[u16]) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let mut output = Vec::new();
    let mut same = false;
    let failure = unsafe { native_string_uppercase_default_sdk(input.as_ptr(), input.len(),
        receive, (&mut output as *mut Vec<u16>).cast(), &mut same) };
    result(failure, same, output)
}
