// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Message.java
// Copyright (C) 2006 The Android Open Source Project

//! Handler.Callback receives the owning Runtime's original Message.
use super::{CallbackFailure, Handler, Message};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{message_abi::{HandlerCallbackReference, HandlerDispatchReference}, MessageQueue};
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Arc,
};

/// Original Handler.Callback, with the Boolean dispatch result and the same Message.
pub trait HandlerCallback: Send + Sync + 'static {
    /// Handle a Message on the selected Handler's Looper.
    fn handle_message(&self, message: &Message) -> Result<bool, CallbackFailure>;
}

/// Original Handler subclass with its own handleMessage override and class name.
pub trait HandlerSubclass: Send + Sync + 'static {
    /// The original declared subclass name used by Android diagnostics.
    const CLASS_NAME: &'static str;

    /// Runs the override on the selected Handler's Looper.
    fn handle_message(&self, message: &Message) -> Result<(), CallbackFailure>;
}

/// Constructs the original Handler subclass and retains its declaring image through release.
pub fn handler_with_dispatch<T: HandlerSubclass>(
    queue: Option<&MessageQueue>, subclass: Arc<T>, source: &SharedReference,
) -> Result<Handler, CallbackFailure> {
    let name = T::CLASS_NAME;
    let dispatch = HandlerDispatchReference {
        context: Arc::as_ptr(&subclass).cast(), retain: retain::<T>, release: release::<T>,
        dispatch: dispatch_message::<T>, class_name: name.as_ptr(), class_name_length: name.len(),
    };
    unsafe { Handler::new_message_on_queue(queue, &dispatch, Some(source.as_reference())) }
}

extern "C" {
    fn native_handler_sdk_new_current_callback(
        callback: *const HandlerCallbackReference, source: *const Reference, output: *mut *const c_void,
    ) -> *mut c_void;
}

/// Constructs Handler(Looper, Callback) on the supplied Looper and retains the declaring image.
pub fn handler_with_callback<T: HandlerCallback>(
    queue: Option<&MessageQueue>, callback: Arc<T>, source: &SourceBinding,
) -> Result<Handler, CallbackFailure> {
    unsafe { Handler::new_callback_on_queue(queue, Some(&descriptor(&callback)), Some(source.reference())) }
}

/// Constructs Handler(Callback) on the current Looper with the original missing-Looper failure.
pub fn handler_with_current_callback<T: HandlerCallback>(
    callback: Arc<T>, source: &SourceBinding,
) -> Result<Handler, CallbackFailure> {
    let args = descriptor(&callback);
    let mut result = std::ptr::null();
    let failure = unsafe { native_handler_sdk_new_current_callback(&args, source.reference(), &mut result) };
    if failure.is_null() { Ok(unsafe { Handler::from_owned_native_handle(result) }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

fn descriptor<T: HandlerCallback>(callback: &Arc<T>) -> HandlerCallbackReference {
    HandlerCallbackReference {
        context: Arc::as_ptr(callback).cast(), retain: retain::<T>, release: release::<T>,
        handle_message: handle_message::<T>,
    }
}

// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback), C:android.os.Handler#<init>(android.os.Handler.Callback), C:android.os.Handler#<init>(android.os.Looper)
unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback), C:android.os.Handler#<init>(android.os.Handler.Callback), C:android.os.Handler#<init>(android.os.Looper)
unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: M:android.os.Handler#handleMessage(android.os.Message)
unsafe extern "C" fn dispatch_message<T: HandlerSubclass>(data: *const c_void, message: *const c_void) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(|| {
        let subclass = unsafe { &*data.cast::<T>() };
        let message = unsafe { Message::from_borrowed(message) };
        subclass.handle_message(&message)
    })).unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Handler subclass panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.os.Handler.Callback#handleMessage(android.os.Message)
unsafe extern "C" fn handle_message<T: HandlerCallback>(
    data: *const c_void, message: *const c_void, handled: *mut bool,
) -> *mut c_void {
    let invocation = catch_unwind(AssertUnwindSafe(|| {
        let callback = unsafe { &*data.cast::<T>() };
        let message = unsafe { Message::from_borrowed(message) };
        let result = callback.handle_message(&message)?;
        unsafe { handled.write(result) };
        Ok(())
    }));
    invocation.unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Handler callback panicked"))))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
