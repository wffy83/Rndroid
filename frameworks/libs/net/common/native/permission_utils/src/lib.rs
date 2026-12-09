// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.net.module.util.PermissionUtils, selected NetworkStack check.
//! The passed Context still performs every real permission query; no grant state is here.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_network_permission_utils;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,OnceLock};

// Original Manifest.NETWORK_STACK and NetworkStack.PERMISSION_MAINLINE_NETWORK_STACK
// constant uses. Each retains one immutable value; there is no String object,
// identity slot, per-enforcement character copy or global intern table.
static NETWORK_STACK:OnceLock<SharedUtf16>=OnceLock::new();
static PERMISSION_MAINLINE_NETWORK_STACK:OnceLock<SharedUtf16>=OnceLock::new();

/// Checks the two original permission constants in their declared order using
/// the real Context query. The former private Java list/array is unnecessary:
/// no element escapes and the query only reads these immutable UTF-16 values.
pub fn enforce_network_stack_permission(query:&mut dyn FnMut(&SharedUtf16)->Result<i32,CallbackFailure>)
    ->Result<(),CallbackFailure>{
    for (constant,name) in [
        (&NETWORK_STACK,"android.permission.NETWORK_STACK"),
        (&PERMISSION_MAINLINE_NETWORK_STACK,"android.permission.MAINLINE_NETWORK_STACK"),
    ]{
        let permission=constant.get_or_init(||Arc::new(name.to_utf16_vec()));
        if query(permission)?==0{return Ok(());}
    }
    Err(native_throwable_sdk::security_message(Some(
        &"Requires one of the following permissions: android.permission.NETWORK_STACK, android.permission.MAINLINE_NETWORK_STACK."
            .to_utf16_vec()
    )))
}
