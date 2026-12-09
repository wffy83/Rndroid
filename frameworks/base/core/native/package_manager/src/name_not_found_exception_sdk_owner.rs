// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackageManager.java
// Copyright (C) 2006 The Android Open Source Project

//! android.content.pm.PackageManager.NameNotFoundException's reached public constructor in its original Framework product.
//! Shared Throwable fields/capture use the existing core-oj Runtime operations, not an APP copy.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_package_manager_name_not_found_exception_sdk_owner;

use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::ConstructorResult;
use native_throwable_text_abi::CatchMembership;
use native_core_oj::native_throwable_text::platform_constructors::{
    exception_fields, ExceptionClass, ExceptionMessage,
};

/// Original checked message constructor; shared fields, allocation failures and capture
/// remain in Core, while PackageManager owns its declaration and catch fact.
pub fn with_message(message: Option<&[u16]>) -> Result<CallbackFailure, CallbackFailure> {
    unsafe { native_throwable_sdk::from_constructor(construct(message)) }
        .map(|value| value.into_callback_failure())
}
unsafe fn construct(message: Option<&[u16]>) -> ConstructorResult {
    exception_fields(ExceptionClass {
        name: "android.content.pm.PackageManager$NameNotFoundException", runtime: false,
        membership: CatchMembership::NameNotFound, parcel_code: 0, dead_system: false,
    }, ExceptionMessage::Direct(message), None, true, true)
}

/// Creates the original nullable-message checked exception at the caller's original failure point.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
/// The caller adopts one original object reference and keeps its producer loaded until release.
// API: C:android.content.pm.PackageManager.NameNotFoundException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_package_manager_name_not_found_exception_sdk_new_message(
    message: *const u16, length: usize,
) -> ConstructorResult {
    let message = if message.is_null() { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(message, length)) };
    construct(message)
}
