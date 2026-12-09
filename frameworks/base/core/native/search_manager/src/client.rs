// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/SearchManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless SearchManager SDK. No service lookup or user/search cache in APPs.
#![deny(missing_docs)]
use native_application_abi::Reference;
use native_component_name_sdk::ComponentName;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_search_manager_sdk_global_activity(manager: *const Reference,
        output: *mut Reference, present: *mut bool) -> *mut c_void;
}
/// Same Context-cached original Android SearchManager.
#[repr(transparent)]
#[derive(Clone)]
pub struct SearchManager(Reference);
impl SearchManager {
    /// Admits a lease issued by the original SearchManager provider.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        reference.has_class(native_application_abi::ReferenceClass::CONTEXT_SEARCH_MANAGER)
            .then_some(Self(reference))
    }
    /// Original nullable getGlobalSearchActivity and its original exception.
    pub fn global_search_activity(&self) -> Result<Option<ComponentName>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_search_manager_sdk_global_activity(&self.0,
            output.as_mut_ptr(), &mut present) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { ComponentName::from_owned_reference(output.assume_init()) }))
    }
}
