// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/WindowContext.java
// Copyright (C) 2020 The Android Open Source Project

//! Original Context WindowContext APIs, keeping their allocating owner in Framework.
use super::{InwardRoot, WindowContext};
use native_application_abi::{Context, Reference};
use native_context_sdk_abi::WindowContextInwardReference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Original explicit-Display createWindowContext and its same-object member metadata.
///
/// # Safety
/// Every input is synchronously borrowed from the paired original Context/Display/Bundle
/// SDK. Both outputs are exclusive uninitialized storage and are readable only on success.
// API: M:android.content.Context#createWindowContext(android.view.Display,int,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_window_context_on_display(
    context: *const Reference, display: *const native_display_client::Display, window_type: i32,
    options: *const Reference, output: *mut Context,
    inward: *mut WindowContextInwardReference) -> *mut c_void {
    let result: Result<_, CallbackFailure> = (|| {
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = crate::native_context_impl::NativeApplicationContext::retain_api_reference(context)?;
        let display = display.as_ref().cloned();
        let options = options.as_ref().map(|reference|
            crate::native_bundle_object::BundleReference::from_owner_reference(reference.as_ptr()));
        let window = WindowContext::create_on_display(&context, display, window_type, options)?;
        Ok((window.context_view(), window.inward_view()))
    })();
    match result {
        Ok((context, member)) => {
            output.write(context);
            inward.write(member);
            std::ptr::null_mut()
        },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original WindowContext.registerComponentCallbacks on its same callback controller.
///
/// # Safety
/// Member is the live createWindowContext-issued opaque lease. Callback transfers its
/// same object/independent code roots and all slots remain callable through final release.
// API: M:android.content.Context#registerComponentCallbacks(android.content.ComponentCallbacks)
#[no_mangle]
pub unsafe extern "C" fn native_window_context_sdk_register_component_callbacks(
    member: *const c_void, callback: native_application_client::MemoryCallbacks<'_>)->*mut c_void {
    (*member.cast::<InwardRoot>()).object.register_component_callbacks(callback).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original WindowContext.unregisterComponentCallbacks removes only the first identity match.
///
/// # Safety
/// Member and callback identity are live original API arguments. An already collected
/// dispatch snapshot independently retains its original callback and supplying image.
// API: M:android.content.Context#unregisterComponentCallbacks(android.content.ComponentCallbacks)
#[no_mangle]
pub unsafe extern "C" fn native_window_context_sdk_unregister_component_callbacks(
    member: *const c_void, identity: u64)->*mut c_void {
    let object = &(*member.cast::<InwardRoot>()).object;
    object.unregister_component_callbacks(identity).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
