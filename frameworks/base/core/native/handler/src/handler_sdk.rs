// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Handler's nullable Looper constructor at its original Runtime owner.
use super::{CallbackFailure, MessageQueue};
use std::{ffi::c_void, sync::Arc};
pub(super) fn null_looper_failure() -> CallbackFailure {
    let message: Vec<u16> = "Attempt to read from field 'android.os.MessageQueue android.os.Looper.mQueue' on a null object reference in method 'void android.os.Handler.<init>(android.os.Looper, android.os.Handler$Callback, boolean, boolean)'"
        .encode_utf16().collect();
    CallbackFailure::from_throwable_result(
        native_throwable_reference_sdk::null_pointer_message(Some(&message)))
}
/// Original new Handler(looper), including a null getLooper failure at this constructor.
///
/// # Safety
/// Queue is null or a live original queue handle; output is writable and adopts one Handler.
// API: C:android.os.Handler#<init>(android.os.Looper)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_new_on_queue(queue: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    match super::Handler::new_on_queue(queue.cast::<MessageQueue>().as_ref()) {
        Ok(handler) => { *output = Arc::into_raw(Arc::new(handler)).cast(); std::ptr::null_mut() },
        Err(original) => original.into_owned_runtime_handle(),
    }
}

/// Original Handler(Looper, Callback), with a nullable callback and no subclass.
/// # Safety
/// Queue is null or a live canonical queue. Callback and source are live borrows
/// through this call, with Send-safe callback fields/retain/release. The source
/// independently covers the callback's final release RETURN; queued callers
/// additionally supply their original complete enclosing-object roots.
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_new_callback_on_queue(queue:*const c_void,
    callback:*const super::message_abi::HandlerCallbackReference,
    source:*const native_application_abi::Reference,output:*mut *const c_void)->*mut c_void {
    let Some(queue)=queue.cast::<MessageQueue>().as_ref() else {
        return Box::into_raw(Box::new(null_looper_failure())).cast();
    };
    let mut handler=queue.create_handler(false,false);
    if let Some(callback)=callback.as_ref() {
        let source=source.as_ref().cloned();
        (callback.retain)(callback.context);
        handler.message_dispatch=Some(Arc::new(super::message_dispatch::OwnedDispatch::Callback {
            callback:*callback,source,
        }));
    }
    *output=Arc::into_raw(Arc::new(handler)).cast();
    std::ptr::null_mut()
}

/// Original Handler(Callback) reads the current Looper before retaining its callback.
/// # Safety
/// Callback and source obey the same resident callback/release-RETURN contract
/// as Handler(Looper,Callback); output adopts exactly one Handler on success.
// API: C:android.os.Handler#<init>(android.os.Handler.Callback)
#[cfg(any(feature = "shared_owner", native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_new_current_callback(
    callback:*const super::message_abi::HandlerCallbackReference,
    source:*const native_application_abi::Reference,output:*mut *const c_void)->*mut c_void{
    let Some(queue)=super::Looper::current_queue() else{
        return Box::into_raw(Box::new(super::shared_abi::no_current_looper_failure())).cast();
    };
    native_handler_sdk_new_callback_on_queue((&queue as *const MessageQueue).cast(),callback,source,output)
}

/// Original subclass Handler(Looper), binding its one identity to the supplied Looper.
///
/// # Safety
/// Queue is null or a live original queue. Dispatch is a live constructor-issued subclass
/// reference obeying HandlerDispatchReference's retention, callback and code-lifetime contract.
/// Output is writable and adopts exactly one Handler on success. Null Looper is evaluated
/// before dispatch is borrowed or retained, and transfers the original constructor failure.
/// Source is null or borrows this subclass's original resident Application/image root.
// API: C:android.os.Handler#<init>(android.os.Looper)
#[no_mangle]
pub unsafe extern "C" fn native_handler_sdk_new_message_on_queue(queue: *const c_void,
    dispatch: *const super::message_abi::HandlerDispatchReference,
    source: *const native_application_abi::Reference,
    output: *mut *const c_void) -> *mut c_void {
    let Some(queue) = queue.cast::<MessageQueue>().as_ref() else {
        return Box::into_raw(Box::new(null_looper_failure())).cast();
    };
    let mut handler = queue.create_handler(false, false);
    let source = source.as_ref().cloned();
    #[cfg(any(feature = "shared_owner", native_framework_libcore))]
    {
        // Original queued-message/failure roots also survive retirement of the subclass.
        // This is the same resident root, not an APP payload-owned image guard.
        handler.source = source.as_ref().map(|source|
            Arc::new(native_application_abi::SourceLease::from_reference(source.clone())));
    }
    let dispatch = *dispatch;
    (dispatch.retain)(dispatch.context);
    handler.message_dispatch = Some(Arc::new(match source {
        Some(source) => super::message_dispatch::OwnedDispatch::ForeignWithSource {
            dispatch, _source: source,
        },
        None => super::message_dispatch::OwnedDispatch::Foreign(dispatch),
    }));
    *output = Arc::into_raw(Arc::new(handler)).cast();
    std::ptr::null_mut()
}

