// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same CharSequence virtual subSequence through its canonical TextLease issuer.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Original CharSequence.subSequence on the same actual text implementation.
/// # Safety
/// Canonical argument and writable owned result, on the text's original owner;
/// argument source survives the callback, failure and foreign release RETURN.
// API: M:java.lang.CharSequence#subSequence(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_char_sequence_sdk_sub_sequence(
    input: *const Reference,
    start: i32,
    end: i32,
    output: *mut Reference,
) -> *mut c_void {
    let input = input.as_ref();
    let result = (|| {
        let text =
            crate::native_spannable::sdk::acquire(input.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let result = text
            .text()
            .sub_sequence(crate::native_spannable::TextRange { start, end })?;
        output.write(crate::native_spannable::sdk::reference(result));
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
