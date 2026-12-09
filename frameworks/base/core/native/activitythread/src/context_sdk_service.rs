// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Context's original service APIs; ActivityThread/LoadedApk remain the owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// Context and canonical Intent remain live until return. Both outputs are
/// writable. When present, output receives one owning ComponentName reference.
// API: M:android.content.Context#startServiceAsUser(android.content.Intent,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_start_service_as_user(context: *const c_void,
    intent: *const Reference, user_id: i32, output: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| {
        let context = context.cast::<super::NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = context.receiver_registrar()?.start_service_as_user(context, intent, user_id)?;
        present.write(component.is_some());
        if let Some(component) = component {
            let component = crate::native_intent::component_reference::ComponentReference::from_component(
                std::sync::Arc::new(component));
            output.write(component.into_reference());
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same live ContextImpl, canonical Intent and declared connection. Success
/// writes the original boolean; failure transfers its original CF unchanged.
// API: M:android.content.Context#bindService(android.content.Intent,android.content.ServiceConnection,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_bind_service(context: *const c_void, intent: *const Reference,
    connection: *const native_context_sdk::ServiceConnection, flags: i32, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let context = context.cast::<super::NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(context.bind_service_sdk(intent.as_ref(), connection.as_ref(), flags)?);
        Ok::<_, CallbackFailure>(())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same live Context and original connection through dispatcher registration and AMS return.
// API: M:android.content.Context#bindServiceAsUser(android.content.Intent,android.content.ServiceConnection,int,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_bind_service_as_user(context: *const c_void,
    intent: *const Reference, connection: *const native_context_sdk::ServiceConnection,
    flags: i32, user: i32, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let context = context.cast::<super::NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(context.bind_service_as_user_sdk(intent.as_ref(), connection.as_ref(), flags, user)?);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same ContextImpl and same declared original connection until return.
// API: M:android.content.Context#unbindService(android.content.ServiceConnection)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_unbind_service(context: *const c_void,
    connection: *const native_context_sdk::ServiceConnection) -> *mut c_void {
    let result = (|| {
        let context = context.cast::<super::NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        context.unbind_service_sdk(connection.as_ref())
    })(); result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
