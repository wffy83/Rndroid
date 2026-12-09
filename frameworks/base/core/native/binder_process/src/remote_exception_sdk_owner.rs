// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.os.RemoteException's reached public constructor in its original Framework product.
//! Shared Throwable fields/capture use the existing core-oj Runtime operations, not an APP copy.
use native_throwable_sdk::ConstructorResult;

/// Creates the original nullable-message checked exception at the caller's original failure point.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
/// The caller adopts one original object reference and keeps its producer loaded until release.
// API: C:android.os.RemoteException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_remote_exception_sdk_new_message(
    message: *const u16, length: usize,
) -> ConstructorResult {
    let message = if message.is_null() { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(message, length)) };
    crate::native_os_exceptions::remote_exception::message_result(message)
}
