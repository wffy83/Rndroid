// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Framework exception constructors' selected pure SDK clients.
//! Their object, capture, cause and completion leases stay in the original producers.
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::{constructor_failure, ConstructorResult};

extern "C" {
    fn native_package_manager_name_not_found_exception_sdk_new_message(
        message: *const u16, length: usize) -> ConstructorResult;
    fn native_remote_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_bad_parcelable_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
}
fn units(message: Option<&[u16]>) -> (*const u16, usize) {
    message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()))
}
/// Original BadParcelableException(String), at the actual decoder failure point.
pub fn bad_parcelable_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_bad_parcelable_exception_sdk_new_message(message, length)) }
}
/// Original NameNotFoundException(String), not a PackageManagerService authority.
pub fn package_manager_name_not_found_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_package_manager_name_not_found_exception_sdk_new_message(message, length)) }
}
/// Original RemoteException(String), not a wire-status or libbinder replacement.
pub fn remote_exception_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_remote_exception_sdk_new_message(message, length)) }
}
