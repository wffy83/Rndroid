// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! String.toLowerCase's SDK adapters inside the original core-libart product.
use super::native_case_mapper::lower::{to_lower_case, LowerError};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::ffi::c_void;

fn null_locale() -> CallbackFailure {
    let message: Vec<u16> = "Attempt to invoke virtual method 'java.lang.String java.util.Locale.getLanguage()' on a null object reference"
        .encode_utf16().collect();
    native_throwable_sdk::null_pointer_message(Some(&message))
}

fn lower_failure(error: LowerError) -> CallbackFailure {
    match error {
        LowerError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        // Opaque Native ICU/protocol failures are not assigned a guessed Java class.
        error => CallbackFailure::new(error),
    }
}
/// Original String uppercase operation within the same platform cohort. The
/// CaseMapper algorithm and failure producer remain in this shared owner.
pub fn uppercase(input: &[u16], locale: &LocaleValue) -> Result<Option<Vec<u16>>, CallbackFailure> {
    super::native_case_mapper::to_upper_case_locale(input, locale).map_err(lower_failure)
}
/// Original locale-sensitive String.toLowerCase on the shared CaseMapper.
pub fn lowercase(input: &[u16], locale: &LocaleValue) -> Result<Option<Vec<u16>>, CallbackFailure> {
    to_lower_case(input, locale).map_err(lower_failure)
}
/// Original no-locale String.toLowerCase; the same Core default Locale and CaseMapper.
pub fn lowercase_default(input: &[u16]) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let locale = LocaleValue::default_value().map_err(default_failure)?;
    lowercase(input, &locale)
}
fn default_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            // SAFETY: Transfer the same original owner payload/readout/print and
            // destructor, retained by Locale's existing failure lease.
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload,
                    destroy: original.destroy, describe: original.describe },
                thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}
type Receive = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool;
unsafe fn complete(input: &[u16], locale: &LocaleValue, receive: Receive,
    context: *mut c_void, same: *mut bool) -> Result<(), CallbackFailure> {
    match lowercase(input, locale)? {
        None => { same.write(true); Ok(()) },
        Some(value) => {
            if !receive(context, value.as_ptr(), value.len()) {
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
            same.write(false);
            Ok(())
        },
    }
}
/// # Safety
/// Input is a live String UTF-16 span (null permitted only at length zero).
/// Non-null locale is this Locale owner's retained immutable capability.
/// receive/context and same are valid until return; callbacks never unwind.
/// Returned non-null failure transfers one shared Runtime reference to the caller.
// API: M:java.lang.String#toLowerCase(java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_string_lowercase_locale_sdk(input: *const u16,
    length: usize, locale: *const c_void, receive: Receive, context: *mut c_void,
    same: *mut bool) -> *mut c_void {
    let result = (|| {
        // Original CaseMapper reads locale.getLanguage before examining the String.
        if locale.is_null() { return Err(null_locale()); }
        let locale = LocaleValue::clone_borrowed(locale);
        let input = if length == 0 { &[][..] }
            else { std::slice::from_raw_parts(input, length) };
        complete(input, &locale, receive, context, same)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
/// # Safety
/// Same span/output/callback contract as the Locale overload; this method reads
/// the same original Locale default once before entering CaseMapper.
// API: M:java.lang.String#toLowerCase()
#[no_mangle]
pub unsafe extern "C" fn native_string_lowercase_default_sdk(input: *const u16,
    length: usize, receive: Receive, context: *mut c_void, same: *mut bool) -> *mut c_void {
    let result = (|| {
        let locale = LocaleValue::default_value().map_err(default_failure)?;
        let input = if length == 0 { &[][..] }
            else { std::slice::from_raw_parts(input, length) };
        complete(input, &locale, receive, context, same)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}

/// # Safety
/// Same original String/Locale and synchronous output lifetime contract as the
/// lower Locale overload. Failure transfers one shared owned Runtime reference.
// API: M:java.lang.String#toUpperCase(java.util.Locale)
#[no_mangle]
pub unsafe extern "C" fn native_string_uppercase_locale_sdk(input: *const u16,
    length: usize, locale: *const c_void, receive: Receive, context: *mut c_void,
    same: *mut bool) -> *mut c_void {
    let result = (|| {
        if locale.is_null() { return Err(null_locale()); }
        let locale = LocaleValue::clone_borrowed(locale);
        let input = if length == 0 { &[][..] } else { std::slice::from_raw_parts(input, length) };
        match uppercase(input, &locale)? {
            None => same.write(true),
            Some(value) => {
                if !receive(context, value.as_ptr(), value.len()) {
                    return Err(native_throwable_sdk::out_of_memory_failure());
                }
                same.write(false);
            }
        }
        Ok(())
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}

/// Original no-argument String.toUpperCase: default Locale first, then the same CaseMapper.
/// # Safety
/// input borrows its declared UTF-16 span; receive/context/same are valid until return.
/// A nonnull returned failure transfers one retained original Runtime failure.
// API: M:java.lang.String#toUpperCase()
#[no_mangle]
pub unsafe extern "C" fn native_string_uppercase_default_sdk(input: *const u16,
    length: usize, receive: Receive, context: *mut c_void, same: *mut bool) -> *mut c_void {
    let result = (|| {
        let locale = LocaleValue::default_value().map_err(default_failure)?;
        let input = if length == 0 { &[][..] } else { std::slice::from_raw_parts(input, length) };
        match uppercase(input, &locale)? {
            None => same.write(true),
            Some(value) => {
                if !receive(context, value.as_ptr(), value.len()) {
                    return Err(native_throwable_sdk::out_of_memory_failure());
                }
                same.write(false);
            }
        }
        Ok(())
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(error) => error.into_owned_handle() }
}
