// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentResolver.sContentService. One Framework cache, not ContentService authority.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{SpIBinder, unstable_api::{AIBinder, AsNative}};
use once_cell::sync::Lazy;
use std::sync::Mutex;
static CONTENT: Lazy<Mutex<Option<SpIBinder>>> = Lazy::new(|| Mutex::new(None));
extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
}
/// Transfers a strong reference; null is retried on the next access, with no wait or death reset.
/// # Safety
/// failure is writable for one nullable owned CallbackFailure reference.
#[no_mangle]
pub unsafe extern "C" fn native_content_resolver_get_service(
    failure: *mut *mut std::ffi::c_void) -> *mut AIBinder {
    failure.write(std::ptr::null_mut());
    let mut service = CONTENT.lock().unwrap_or_else(|error| error.into_inner());
    if service.is_none() {
        *service = native_framework_service_manager::get_service("content").ok().flatten();
    }
    let result = match service.as_mut() {
        None => std::ptr::null_mut(),
        Some(service) => {
            let raw = service.as_native_mut();
            unsafe { AIBinder_incStrong(raw); }
            raw
        }
    };
    // Lookup/cache lock is released before the original null dereference failure, exactly as
    // when the old client performed this failure after receiving the nullable Binder result.
    drop(service);
    if result.is_null() {
        failure.write(native_context_sdk::null_pointer_failure().into_owned_handle());
    }
    result
}
