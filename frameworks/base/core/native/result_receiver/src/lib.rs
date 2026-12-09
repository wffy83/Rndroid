// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ResultReceiver.java
//   Copyright (C) 2009 The Android Open Source Project

//! ResultReceiver's original local constructor and MyRunnable dispatch.
//! Its Handler is the supplied original Handler, not a new queue or a receiver
//! registry. The parcel/remote half is added only with its actual parcel writer.

#[cfg(not(native_framework_libcore))]
extern crate self as native_result_receiver;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher};
use std::sync::{Arc, Mutex};
mod binder_receiver;
pub use binder_receiver::{from_binder as result_interface_from_binder, IResultReceiver};

/// The same virtual receiver rooted by one original MyRunnable/incoming call.
/// The concrete value additionally holds its whole enclosing Android owner.
pub trait RootedReceiver: Send + Sync + 'static {
    /// Original onReceiveResult, with the actual nullable Bundle.
    fn on_receive_result(&self, code: i32, data: Option<crate::native_bundle::Bundle>)
        -> Result<(), CallbackFailure>;
}

/// An inward member binding, not a permanent strong edge to its enclosing
/// allocation. Promotion returns that same allocation's outward callback root.
pub trait ReceiverBinding: Send + Sync + 'static {
    /// The caller already roots the receiving object. This clone must retain
    /// that whole object until dispatch, rejection or the callback's failure.
    fn rooted(&self) -> Arc<dyn RootedReceiver>;
}

/// Original ResultReceiver(Handler)'s local object. No Binder is created by this
/// constructor, just as MyResultReceiver is first created by writeToParcel.
pub struct LocalResultReceiver {
    handler: Option<Handler>,
    callback: Arc<dyn ReceiverBinding>,
    parcel_monitor: native_monitor_client::Monitor,
    receiver: Mutex<Option<binder::WpIBinder>>,
}

struct MyRunnable {
    receiver: Arc<dyn RootedReceiver>,
}
impl TypedEventDispatcher<(i32, Option<crate::native_bundle::Bundle>)> for MyRunnable {
    fn dispatch(&self, event: (i32, Option<crate::native_bundle::Bundle>)) {
        if let Err(failure) = self.try_dispatch(event) {
            let completion = failure.into_future_completion();
            unsafe { native_thread_client::pend_uncaught(completion.clone_failure()) };
        }
    }
    fn try_dispatch(&self, (code, data): (i32, Option<crate::native_bundle::Bundle>))
        -> Result<(), CallbackFailure> {
        self.receiver.on_receive_result(code, data)
    }
}

impl LocalResultReceiver {
    /// Sets mLocal=true and retains this same optional mHandler and member.
    pub fn new(handler: Option<Handler>, callback: Arc<dyn ReceiverBinding>) -> Self {
        Self { handler, callback, parcel_monitor: native_monitor_client::Monitor::new(),
            receiver: Mutex::new(None) }
    }
    /// Original lazy MyResultReceiver construction. The actual class/member
    /// root must retain this returned same Binder, while its escaping node owns
    /// the whole callback source. The inward slot alone is not that class root.
    pub fn with_parcel_binder<T>(&self, body: impl FnOnce(binder::SpIBinder) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let _original_monitor = self.parcel_monitor.enter();
        let current = self.receiver.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().and_then(binder::WpIBinder::promote);
        let receiver = match current {
            Some(receiver) => receiver,
            None => {
                let mut receiver = binder_receiver::new(self.handler.clone(), self.callback.rooted());
                *self.receiver.lock().unwrap_or_else(|e| e.into_inner()) = Some(receiver.downgrade());
                receiver
            }
        };
        body(receiver)
    }

    /// Original local send/MyResultReceiver delivery. Handler.post(false) is
    /// ignored, while a direct callback failure escapes on the calling thread.
    pub fn send(&self, code: i32, data: Option<crate::native_bundle::Bundle>)
        -> Result<(), CallbackFailure> {
        let receiver = self.callback.rooted();
        if let Some(handler) = &self.handler {
            let task = handler.typed(Arc::new(MyRunnable { receiver }));
            match task.send((code, data), MessageOptions {
                callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
            }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        } else {
            receiver.on_receive_result(code, data)
        }
    }
}
