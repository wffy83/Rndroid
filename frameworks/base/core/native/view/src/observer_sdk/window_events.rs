// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Four original window-listener API transports. Core/VTO own list ordering,
//! COW snapshots and source admission; APP callback execution stays on the observer's View Looper.
use crate::native_view::observer_listener_abi::WindowListener;
use native_application_abi::Reference;
use native_application_abi::fields::CallbackSource;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_view_tree_observer::{OnWindowFocusChangeListener, OnWindowVisibilityChangeListener};
use std::{ffi::c_void, sync::Arc};

struct LocalListener {
    instance: Reference,
    invoke: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    
}
struct Listener {
    identity: usize,
    local: OwnerLocalValue<LocalListener>,
}
impl Listener {
    unsafe fn new(input: &WindowListener) -> Result<Arc<Self>, CallbackFailure> {
        if input.instance.as_ptr().is_null() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                "NativeBoundary: null instance in window listener descriptor")));
        }
        let local = OwnerLocalValue::bind(LocalListener {
            instance: input.instance.clone(), invoke: input.invoke,
        }, None).map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Arc::new(Self { identity: input.instance.as_ptr() as usize, local }))
    }
    unsafe fn call(&self, value: i32) -> Result<(), CallbackFailure> {
        let failure = self.local.with(|local| (local.invoke)(local.instance.as_ptr(), value))
            .map_err(CallbackFailure::new)?;
        if failure.is_null() { Ok(()) } else {
            Err(CallbackFailure::from_owned_handle(failure))
        }
    }
}
impl OnWindowFocusChangeListener for Listener {
    fn external_identity(&self) -> Option<usize> { Some(self.identity) }
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Ok(None) }
    unsafe fn on_window_focus_changed(&self, value: bool) -> Result<(), CallbackFailure> { self.call(i32::from(value)) }
}
impl OnWindowVisibilityChangeListener for Listener {
    fn external_identity(&self) -> Option<usize> { Some(self.identity) }
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> { Ok(None) }
    unsafe fn on_window_visibility_changed(&self, value: i32) -> Result<(), CallbackFailure> { self.call(value) }
}

/// # Safety
/// Same observer and nullable borrowed descriptor on the original MAIN owner.
// API: M:android.view.ViewTreeObserver#addOnWindowFocusChangeListener(android.view.ViewTreeObserver.OnWindowFocusChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_add_window_focus(input: *const Reference, listener: *const WindowListener) -> *mut c_void {
    let result = (|| {
        let observer = super::observer(input)?;
        observer.add_on_window_focus_change_listener_with(|| listener.as_ref().map(|input| Listener::new(input)).transpose()
            .map(|listener| listener.map(|listener| listener as Arc<dyn OnWindowFocusChangeListener>)))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same observer and original nullable callback allocation on MAIN.
// API: M:android.view.ViewTreeObserver#removeOnWindowFocusChangeListener(android.view.ViewTreeObserver.OnWindowFocusChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_remove_window_focus(input: *const Reference, listener: *const Reference) -> *mut c_void {
    let result = (|| {
        let observer = super::observer(input)?;
        observer.remove_on_window_focus_change_listener_identity(listener.as_ref().map(|listener| listener.as_ptr() as usize))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same observer and original nullable listener/Fields/code on MAIN.
// API: M:android.view.ViewTreeObserver#addOnWindowVisibilityChangeListener(android.view.ViewTreeObserver.OnWindowVisibilityChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_add_window_visibility(input: *const Reference, listener: *const WindowListener) -> *mut c_void {
    let result = (|| {
        let observer = super::observer(input)?;
        observer.add_on_window_visibility_change_listener_with(|| listener.as_ref().map(|input| Listener::new(input)).transpose()
            .map(|listener| listener.map(|listener| listener as Arc<dyn OnWindowVisibilityChangeListener>)))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same observer and nullable declaring callback object on MAIN.
// API: M:android.view.ViewTreeObserver#removeOnWindowVisibilityChangeListener(android.view.ViewTreeObserver.OnWindowVisibilityChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_view_tree_observer_sdk_remove_window_visibility(input: *const Reference, listener: *const Reference) -> *mut c_void {
    let result = (|| {
        let observer = super::observer(input)?;
        observer.remove_on_window_visibility_change_listener_identity(listener.as_ref().map(|listener| listener.as_ptr() as usize))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
