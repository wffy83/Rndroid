// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/AppOpsManagerInternal.java
// Copyright (C) 2018 The Android Open Source Project

//! AppOpsManagerInternal's reached LocalServices boundary. No AppOps state lives here.
#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(not(native_framework_libcore))]
use native_local_services_client as native_local_services;
use native_local_services::{DuplicateService, LocalService};
pub use native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "android.app.AppOpsManagerInternal";
/// Synchronous result. Native implementation errors remain distinct from Android exceptions.
/// All arguments are borrowed for the callback; a nonnull message indicates a Native failure.
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, *const u8, usize);
/// Original local-service operations required by the current startup consumer.
#[repr(C)]
pub struct AppOpsManagerInternalTable {
    /// setGlobalRestriction with the original borrowed Binder token and incoming identity.
    pub set_global_restriction: unsafe extern "C" fn(*mut c_void, i32, bool,
        *mut c_void, Complete, *mut c_void),
    /// Same-platform synchronous updateAppWidgetVisibility; no C or Binder bridge.
    pub update_app_widget_visibility: unsafe fn(*mut c_void,
        &std::collections::BTreeMap<u32, String>, bool) -> Result<(), CallError>,
}
/// Publish the original object; the registry consumes context even on duplicate rejection.
/// # Safety
/// Context and table must be paired, thread-safe, resident through every registry lease, and
/// released in the allocating image. Operations must not unwind across the C boundary.
pub unsafe fn publish(context: *mut c_void, table: &'static AppOpsManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    native_local_services::add_service(NAME, context,
        (table as *const AppOpsManagerInternalTable).cast(), release)
}
/// Original Android exception or an explicitly incomplete Native implementation failure.
#[derive(Debug)]
pub enum CallError {
    /// Preserves the provider's Binder Status including a same-process local exception.
    Android(binder::Status),
    /// Existing owner diagnostic, not a fabricated Android exception.
    Native(String),
}
impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Android(error) => error.fmt(f), Self::Native(error) => f.write_str(error) }
    }
}
impl std::error::Error for CallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Android(error) => Some(error), Self::Native(_) => None }
    }
}
/// Retains the selected original LocalService object, not a private AppOps projection.
#[derive(Clone)]
pub struct AppOpsManagerInternal(Arc<LocalService>);
impl AppOpsManagerInternal {
    /// Original nullable getService at the consumer's construction point.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(|value| Self(Arc::new(value))) }
    /// Pass the original SparseArray's UID/package values to this retained local owner.
    /// Even an empty map is an actual call; the client does not infer visibility state.
    pub fn update_app_widget_visibility(&self,
        uid_package_names: &std::collections::BTreeMap<u32, String>, visible: bool)
        -> Result<(), CallError> {
        unsafe { (self.0.table::<AppOpsManagerInternalTable>().update_app_widget_visibility)(
            self.0.context(), uid_package_names, visible) }
    }
    /// Calls the same owner with no Binder transaction or identity clearing.
    pub fn set_global_restriction(&self, code: i32, restricted: bool,
        token: &binder::SpIBinder) -> Result<(), CallError> {
        use binder::unstable_api::AsNative;
        unsafe extern "C" fn complete(output: *mut c_void, status: StatusRef,
            message: *const u8, len: usize) {
            let result = status.copy_result().map_err(CallError::Android).and_then(|()| {
                if message.is_null() { Ok(()) } else {
                    let text = std::str::from_utf8(std::slice::from_raw_parts(message, len))
                        .expect("paired AppOps diagnostic UTF-8");
                    Err(CallError::Native(text.to_owned()))
                }
            });
            *output.cast::<Option<Result<(), CallError>>>() = Some(result);
        }
        let mut result = None;
        let mut token = token.clone();
        unsafe { (self.0.table::<AppOpsManagerInternalTable>().set_global_restriction)(
            self.0.context(), code, restricted, token.as_native_mut().cast(), complete,
            (&mut result as *mut Option<Result<(), CallError>>).cast()); }
        result.expect("paired AppOps local-service callback")
    }
}
