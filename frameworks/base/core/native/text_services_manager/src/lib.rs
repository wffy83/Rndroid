// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/textservice/TextServicesManager.java
// Copyright (C) 2011 The Android Open Source Project

//! Original TextServicesManager constructor members reached by UserDictionaryProvider.
//! This is a Framework instance; it neither starts nor substitutes the TSMS authority.
#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::SpIBinder;
use native_application_abi::Reference;
use native_framework_service_manager::{get_service_or_throw, GetServiceError};
use crate::native_input_method_manager_reference::InputMethodManagerReference;
use std::{ffi::c_void, sync::Arc};

/// The original final fields, populated only after getServiceOrThrow succeeds.
/// No cached service or spell-checker state is copied into this class.
pub struct TextServicesManager {
    _service: SpIBinder,
    _user_id: i32,
    _input_method_manager: Option<InputMethodManagerReference>,
}
impl TextServicesManager {
    /// Original private constructor after createInstance has evaluated user and IMM.
    /// Only the enclosing Registry catches the actual ServiceNotFoundException;
    /// a lookup failure is not a successful manager with a null service.
    pub fn new(user_id: i32, input_method_manager: Option<InputMethodManagerReference>)
        -> Result<Arc<Self>, GetServiceError> {
        let service = get_service_or_throw("textservices")?;
        Ok(Arc::new(Self { _service: service, _user_id: user_id,
            _input_method_manager: input_method_manager }))
    }

    /// Lease of the same Context-cached class allocation for its original API result.
    pub fn sdk_reference(self: &Arc<Self>) -> Reference {
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::<TextServicesManager>::increment_strong_count(data.cast());
        }
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn release(data: *const c_void) {
            Arc::<TextServicesManager>::decrement_strong_count(data.cast());
        }
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(), retain, release) }
    }
}
