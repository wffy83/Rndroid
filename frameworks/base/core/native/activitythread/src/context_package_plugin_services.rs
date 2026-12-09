// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public PM queryIntentServices for the actual action/package Plugin query.
//! Filtering, Context flags, Binder identity and resource metadata remain with
//! the existing APM/PMS path. Each result owns its complete received ResolveInfo.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NativeContextPackageManager;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_package_client::ServiceResolveInfo;
use std::{ffi::c_void, sync::Arc};
type ListReceiver = unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;
// API: M:android.content.pm.PackageManager#queryIntentServices(android.content.Intent,int)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ServiceResolveInfo>()); }
// API: M:android.content.pm.PackageManager#queryIntentServices(android.content.Intent,int)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ServiceResolveInfo>())); }
fn boundary() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
    "NativeBoundary: PM service query's non action/package original Intent wire is unpaired")) }

unsafe fn service_query_intent(intent: &Reference) -> Result<crate::native_intent::Intent, CallbackFailure> {
    let original = crate::native_intent_sdk_owner::original(intent)?;
    let original = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if original.value.data_uri.is_some() || original.value.mime_type.is_some()
        || original.value.identifier.is_some() || original.value.component.is_some()
        || !original.value.categories.is_empty() || original.selector.is_some()
        || original.extras.is_some() || original.original_intent.is_some()
        || original.source_bounds.is_some() {
        return Err(boundary());
    }
    let text = |value: &Option<Vec<u16>>| -> Result<Option<String>, CallbackFailure> {
        value.as_ref().map(|value| String::from_utf16(value).map_err(|_| boundary())).transpose()
    };
    Ok(crate::native_intent::Intent {
        action: text(&original.value.action)?,
        package_name: text(&original.value.package_name)?,
        flags: original.value.flags,
        ..Default::default()
    })
}
/// Same APM queryIntentServices, including its nullable service list semantics
/// supplied by the existing original client. No APP direct PMS/scan replacement.
/// # Safety
/// The manager/Intent and synchronous receiver are retained through return.
// API: M:android.content.pm.PackageManager#queryIntentServices(android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_query_intent_services(manager: *const Reference,
    intent: *const Reference, flags: i32, context: *mut c_void, receive: ListReceiver) -> *mut c_void {
    (|| -> Result<(), CallbackFailure> {
        let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let query = service_query_intent(intent)?;
        let manager = &*(*manager).as_ptr().cast::<NativeContextPackageManager>();
        let values = manager.query_intent_services(&query, i64::from(flags))?;
        let values = values.into_iter().map(|value| unsafe { Reference::from_raw_parts(
            Arc::into_raw(Arc::new(value)).cast(), retain, release ) }).collect::<Vec<_>>();
        let result = receive(context, values.as_ptr(), values.len());
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Nullability of the original ResolveIntentHelper first service result.
/// # Safety
/// Same live manager and action/package Intent, with the original explicit user.
// API: M:android.content.pm.PackageManager#resolveServiceAsUser(android.content.Intent,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_resolve_service_as_user(manager: *const Reference,
    intent: *const Reference, flags: i32, user: i32, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let query = service_query_intent(intent)?;
        let manager = &*(*manager).as_ptr().cast::<NativeContextPackageManager>();
        let candidates = manager.query_intent_services_as_user(&query, i64::from(flags), user)?;
        output.write(!candidates.is_empty());
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original received ServiceInfo.packageName inherited from PackageItemInfo.
/// # Safety
/// value is this issuer's retained ResolveInfo; receiver borrows through return.
// API: F:android.content.pm.PackageItemInfo#packageName
#[no_mangle]
pub unsafe extern "C" fn native_resolved_service_sdk_package(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let text = (*(*value).as_ptr().cast::<ServiceResolveInfo>()).service.packageName.to_utf16_vec();
    receive(context, text.as_ptr(), text.len())
}
/// Original same ServiceInfo.name inherited from PackageItemInfo.
/// # Safety
/// value/receiver follow the exact same received-object loan as packageName.
// API: F:android.content.pm.PackageItemInfo#name
#[no_mangle]
pub unsafe extern "C" fn native_resolved_service_sdk_name(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let text = (*(*value).as_ptr().cast::<ServiceResolveInfo>()).service.className.to_utf16_vec();
    receive(context, text.as_ptr(), text.len())
}
