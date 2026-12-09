// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless queryIntentServices and SAME received ServiceInfo field facade.
use super::PackageManager;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Same complete original ResolveInfo/ServiceInfo returned by this PM query.
#[derive(Clone)]
pub struct ResolvedServiceInfo(Reference);
impl ResolvedServiceInfo {
    /// Original same ServiceInfo.packageName field, not another PM lookup.
    pub fn service_package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(native_resolved_service_sdk_package)
    }
    /// Original same ServiceInfo.name field.
    pub fn service_name(&self) -> Result<Vec<u16>, CallbackFailure> { self.text(native_resolved_service_sdk_name) }
    fn text(&self, read: unsafe extern "C" fn(*const Reference, *mut c_void, TextReceiver) -> *mut c_void)
        -> Result<Vec<u16>, CallbackFailure> {
        // API: F:android.content.pm.PackageItemInfo#name
        unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) -> *mut c_void {
            let output = &mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
            if length != 0 { output.extend_from_slice(std::slice::from_raw_parts(units, length)); }
            std::ptr::null_mut()
        }
        let mut output = Vec::new();
        complete(unsafe { read(&self.0, (&mut output as *mut Vec<u16>).cast(), receive) })?;
        Ok(output)
    }
}
impl PackageManager {
    /// Original resolveServiceAsUser's nullable result at the selected caller's null check.
    pub fn resolves_service_as_user(&self, intent: &native_intent_sdk::Intent, flags: i32, user: i32)
        -> Result<bool, CallbackFailure> {
        extern "C" { fn native_context_sdk_pm_resolve_service_as_user(manager: *const Reference,
            intent: *const Reference, flags: i32, user: i32, output: *mut bool) -> *mut c_void; }
        let mut output = false;
        complete(unsafe { native_context_sdk_pm_resolve_service_as_user(
            self.as_reference(), intent.as_reference(), flags, user, &mut output) })?;
        Ok(output)
    }
    /// Original queryIntentServices through this SAME Context-cached APM.
    pub fn query_intent_services(&self, intent: Option<&native_intent_sdk::Intent>, flags: i32)
        -> Result<Vec<ResolvedServiceInfo>, CallbackFailure> {
        // API: M:android.content.pm.PackageManager#queryIntentServices(android.content.Intent,int)
        unsafe extern "C" fn receive(context: *mut c_void, values: *const Reference, length: usize) -> *mut c_void {
            let output = &mut *context.cast::<Vec<ResolvedServiceInfo>>();
            if output.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
            if length != 0 { for value in std::slice::from_raw_parts(values, length) {
                output.push(ResolvedServiceInfo(value.clone())); } }
            std::ptr::null_mut()
        }
        let mut output = Vec::new();
        complete(unsafe { native_context_sdk_pm_query_intent_services(self.as_reference(),
            intent.map_or(std::ptr::null(), |intent|intent.as_reference() as *const Reference), flags,
            (&mut output as *mut Vec<ResolvedServiceInfo>).cast(), receive) })?;
        Ok(output)
    }
}
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;
fn complete(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(value) }) }
}
extern "C" {
    fn native_context_sdk_pm_query_intent_services(manager: *const Reference, intent: *const Reference,
        flags: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void) -> *mut c_void;
    fn native_resolved_service_sdk_package(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
    fn native_resolved_service_sdk_name(value: *const Reference, context: *mut c_void, receive: TextReceiver) -> *mut c_void;
}
