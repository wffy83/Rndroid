// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ContextThemeWrapper.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless public ContextThemeWrapper capability; all wrapper fields remain
//! in the original Framework owner, including its lazy Resources and Theme.

#[cfg(not(native_framework_libcore))]
extern crate self as native_context_theme_wrapper_sdk;

use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, ResourcesSdkView, Theme};
use std::ffi::c_void;

/// The same constructor-issued ContextThemeWrapper and public Resources getter.
#[repr(C)]
#[derive(Clone)]
pub struct ContextThemeWrapper {
    /// Retains the actual wrapper and its original strong base Context relation.
    pub object: SharedReference,
    /// Original ContextThemeWrapper.getResources, evaluated only when requested.
    pub get_resources: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const ResourcesSdkView)) -> *mut c_void,
    /// Original getTheme; success writes the owning Theme SDK view.
    pub get_theme: unsafe extern "C" fn(*const c_void, *mut Theme) -> *mut c_void,
}
impl ContextThemeWrapper {
    /// The wrapper's original Resources, not the base's copied fields or a new object.
    pub fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        // API: M:android.content.ContextWrapper#getResources()
        unsafe extern "C" fn receive(output: *mut c_void, view: *const ResourcesSdkView) {
            *output.cast::<Option<Option<Resources>>>() =
                Some(view.as_ref().map(|view| Resources::from_sdk_view(view.clone())));
        }
        let mut output: Option<Option<Resources>> = None;
        let error = unsafe { (self.get_resources)(self.object.as_ptr(),
            (&mut output as *mut Option<Option<Resources>>).cast(), receive) };
        if !error.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(error) }); }
        output.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "ContextThemeWrapper omitted its synchronous Resources result")))
    }

    /// The original wrapper's lazily initialized Theme, on the same Context owner.
    // API: M:android.content.Context#getTheme()
    pub fn theme(&self) -> Result<Theme, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let error = unsafe { (self.get_theme)(self.object.as_ptr(), output.as_mut_ptr()) };
        if !error.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(error) });
        }
        Ok(unsafe { output.assume_init() })
    }
}
