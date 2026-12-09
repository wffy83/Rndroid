// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/HandlerCaller.java
//   Copyright (C) 2008 The Android Open Source Project

//! Original HandlerCaller and MyHandler, on the caller-selected existing Looper.
//! This class does not own another queue, message pool or dispatch/failure engine.
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, Handler, MessageQueue, ObjectToken};
use native_message_client::Message;
use std::{ffi::c_void, sync::{Arc, Weak}};

/// Same original HandlerCaller.Callback; its inward enclosing-object edge is weak.
/// Escaping H/Message leases retain that actual enclosing object before acceptance.
pub trait Callback: Send + Sync {
    /// Original executeMessage on this same Message allocation and owner Looper.
    fn execute_message(&self, message: &Message) -> Result<(), CallbackFailure>;
}

struct MyHandler(Weak<dyn Callback>);
impl crate::native_handler_runtime_owner::RustMessageDispatcher for MyHandler {
    fn class_name(&self) -> &'static str { "com.android.internal.os.HandlerCaller$MyHandler" }
    unsafe fn handle_message(&self, raw: *const c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let callback = self.0.upgrade().ok_or_else(|| crate::native_handler_runtime_owner::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                "HandlerCaller callback retired before its accepted Message")))?;
        let message = Message::from_borrowed(raw);
        callback.execute_message(&message).map_err(|failure|
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()))
    }
}

/// Original HandlerCaller fields. The selected queue is mMainLooper, not the
/// global main Looper unconditionally; WallpaperService may supply its worker.
pub struct HandlerCaller {
    queue: MessageQueue,
    handler: Handler,
    callback: Weak<dyn Callback>,
}
impl HandlerCaller {
    /// Original looper != null ? looper : context.getMainLooper() selection.
    /// Only a null supplied Looper evaluates the original Context getter.
    pub fn new(queue: Option<MessageQueue>,
        get_main_queue: impl FnOnce() -> Result<MessageQueue, CallbackFailure>,
        callback: Weak<dyn Callback>, asynchronous: bool) -> Result<Self, CallbackFailure> {
        let queue = match queue { Some(queue) => queue, None => get_main_queue()? };
        let dispatch = Arc::new(MyHandler(callback.clone()));
        let raw = unsafe {
            crate::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                queue.clone().into_owned_native_handle(), asynchronous, dispatch)
        };
        let handler = unsafe { Handler::from_owned_native_handle(raw) };
        Ok(Self { queue, handler, callback })
    }

    /// Original getHandler, same H/Looper/dispatcher. Caller supplies only the
    /// real enclosing object/code lease when that reference leaves its owner.
    pub fn rooted_handler(&self, source: SourceLease) -> Handler {
        let raw = unsafe { crate::native_handler_runtime_owner::handler_with_source_lease(
            self.handler.clone().into_owned_native_handle(), source) };
        unsafe { Handler::from_owned_native_handle(raw) }
    }

    /// Original mH.obtainMessage(what,arg1,arg2), in the sole Message pool.
    pub fn obtain_message(&self, what: i32, arg1: i32, arg2: i32) -> Message {
        let message = Message::obtain();
        message.set_target(Some(&self.handler));
        message.set_what(what);
        message.set_arg1(arg1);
        message.set_arg2(arg2);
        message
    }

    /// Original sendMessage ignores Handler.sendMessage's false return. Failure
    /// carries its original Throwable; rejection still recycles at the queue owner.
    pub fn send_message(&self, message: &Message, source: SourceLease)
        -> Result<(), CallbackFailure> {
        self.send_message_delayed(message, 0, source)
    }

    /// Original signed delay clamping and accepted Message/target retention.
    pub fn send_message_delayed(&self, message: &Message, delay: i64, source: SourceLease)
        -> Result<(), CallbackFailure> {
        let target = self.rooted_handler(source);
        let sent = unsafe { crate::native_message::send_to_handler_delayed(message.as_raw(),
            target.into_owned_native_handle(), delay) };
        sent.map(|_| ()).map_err(|failure| unsafe {
            CallbackFailure::from_owned_handle(failure) })
    }

    /// Original inline executeMessage then recycle, only on mMainLooper. A thrown
    /// callback skips recycle; there is no finally-recycle or swallowed original.
    pub fn execute_or_send_message(&self, message: &Message, source: SourceLease)
        -> Result<(), CallbackFailure> {
        if self.queue.is_current_thread() {
            let callback = self.callback.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::BrokenPipe,
                    "HandlerCaller callback retired before executeMessage")))?;
            let result = callback.execute_message(message).and_then(|_| message.recycle());
            match result {
                Ok(()) => Ok(()),
                Err(failure) => Err(failure),
            }
        } else { self.send_message(message, source) }
    }

    fn owner_handler(&self) -> crate::native_handler_runtime_owner::Handler {
        unsafe { crate::native_handler_runtime_owner::handler_from_owned_native_handle(
            self.handler.clone().into_owned_native_handle()) }
    }

    /// Original hasMessages on H's existing shared queue.
    pub fn has_messages(&self, what: i32) -> bool {
        self.owner_handler().has_messages(what, None)
    }
    /// Original removeMessages(int), including queue-owned outside-lock retirement.
    pub fn remove_messages(&self, what: i32) { self.owner_handler().remove_messages(what); }
    /// Original removeMessages(int,Object) reference identity, not equality.
    pub fn remove_messages_with_object(&self, what: i32, object: Option<ObjectToken>)
        -> Result<(), CallbackFailure> {
        // SDK and owner views carry the same queue identity; never allocate a
        // replacement token or use an object's address/equality as that identity.
        let object = object.map(|token| unsafe {
            crate::native_handler_runtime_owner::ObjectToken::from_raw(token.as_raw())
        });
        self.owner_handler().remove_messages_with_token(what, object).map(|_| ())
            .map_err(owner_error)
    }
    /// Same H.removeCallbacksAndMessages(null) used before wallpaper destruction.
    pub fn remove_callbacks_and_messages(&self) -> Result<(), CallbackFailure> {
        self.owner_handler().remove_callbacks_and_messages(None).map(|_| ())
            .map_err(owner_error)
    }
}

fn owner_error(error: crate::native_handler_runtime_owner::HandlerError) -> CallbackFailure {
    match error {
        crate::native_handler_runtime_owner::HandlerError::CallbackFailed(original) => unsafe {
            CallbackFailure::from_owned_handle(original.into_owned_runtime_handle())
        },
        error => CallbackFailure::new(error),
    }
}
