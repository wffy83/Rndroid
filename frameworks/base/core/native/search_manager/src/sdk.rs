// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/SearchManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Original SearchManager API's same-owner reference and nullable result.
use crate::native_search_manager::ManagerLease;
use native_application_abi::{Reference, ReferenceClass};
use native_search_manager_client::SearchManager;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

impl ManagerLease {
    /// Issues the original Context-selected manager to the SDK.
    pub(crate) fn into_sdk(self) -> SearchManager {
        let reference = unsafe {
            Reference::from_class_parts(Arc::into_raw(Arc::new(self)).cast(), retain, release,
                ReferenceClass::CONTEXT_SEARCH_MANAGER)
        };
        SearchManager::from_owner_reference(reference).expect("original SearchManager lease")
    }
}
// API: M:android.content.Context#getSystemService(Class<T>)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ManagerLease>());
}
// API: M:android.content.Context#getSystemService(Class<T>)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ManagerLease>()));
}
/// Same captured service read. On a true null, only `present` is written; the
/// uninitialized Object is neither read nor dropped by the paired SDK.
/// # Safety
/// manager is a live reference from this issuer; output/present are writable.
// API: M:android.app.SearchManager#getGlobalSearchActivity()
#[no_mangle]
pub unsafe extern "C" fn native_search_manager_sdk_global_activity(manager: *const Reference,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| {
        let manager = manager.as_ref().expect("borrowed original SearchManager");
        if !manager.has_class(ReferenceClass::CONTEXT_SEARCH_MANAGER) {
            return Err(CallbackFailure::new(InvalidManager));
        }
        let manager = &*manager.as_ptr().cast::<ManagerLease>();
        let value = manager.manager.global_search_activity()?;
        present.write(value.is_some());
        if let Some(value) = value { output.write(crate::native_component_name_sdk_owner::reference(value)); }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
#[derive(Debug)]
struct InvalidManager;
impl std::fmt::Display for InvalidManager {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("SearchManager reference has another allocating issuer")
    }
}
impl std::error::Error for InvalidManager {}
