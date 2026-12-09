// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PolicyHandler subclass, on the same UiThread Looper and Message owner.
use super::PhoneWindowManager;
use super::home_key::HomeAction;
use native_framework::{native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher},
    native_handler_runtime_owner as owner, native_message_client::Message};
use std::sync::{Arc, Weak};

struct Dispatch(Weak<PhoneWindowManager>);
struct MessageSource {
    policy: Arc<PhoneWindowManager>,
    _funcs: Arc<dyn super::WindowManagerFuncs>,
}
struct ScreenLockTimeout;
struct HomeButtonDispatch;

impl TypedEventDispatcher<(MessageSource, HomeAction)> for HomeButtonDispatch {
    fn dispatch(&self, event: (MessageSource, HomeAction)) {
        self.try_dispatch(event).expect("Home button callback failed");
    }
    fn try_dispatch(&self, (source, action): (MessageSource, HomeAction)) -> Result<(), CallbackFailure> {
        source.policy.run_home_action(action)
    }
}
impl TypedEventDispatcher<MessageSource> for ScreenLockTimeout {
    fn dispatch(&self, source: MessageSource) {
        self.try_dispatch(source).expect("ScreenLockTimeout dispatch failed");
    }

    fn try_dispatch(&self, source: MessageSource) -> Result<(), CallbackFailure> {
        source.policy.run_screen_lock_timeout()
    }
}
impl owner::RustMessageDispatcher for Dispatch {
    fn class_name(&self) -> &'static str { "com.android.server.policy.PhoneWindowManager$PolicyHandler" }
    unsafe fn handle_message(&self, raw: *const std::ffi::c_void) -> Result<(), owner::CallbackFailure> {
        let message = Message::from_borrowed(raw);
        let policy = self.0.upgrade().ok_or_else(|| owner::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "Policy Handler source retired")))?;
        policy.handle_policy_message(message.scalars().what, message.scalars().arg1)
            .map_err(|failure| owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()))
    }
}

#[derive(Clone)]
pub(super) struct PolicyHandler {
    handler: Handler,
    owner: Weak<PhoneWindowManager>,
}
impl PolicyHandler {
    pub fn new(policy: &Arc<PhoneWindowManager>, ui: &Handler) -> Self {
        let raw = unsafe { owner::new_rust_message_handler_on_owned_queue(
            ui.queue().into_owned_native_handle(), false, Arc::new(Dispatch(Arc::downgrade(policy)))) };
        Self { handler: unsafe { Handler::from_owned_native_handle(raw) }, owner: Arc::downgrade(policy) }
    }
    pub fn handler(&self) -> &Handler { &self.handler }

    pub fn post_home_action(&self, action: HomeAction, delay: u64, token: Option<CallbackToken>)
        -> Result<(), CallbackFailure> {
        let policy = self.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = MessageSource { _funcs: policy.window_manager_funcs()?, policy };
        let queue = self.handler.typed(Arc::new(HomeButtonDispatch));
        let options = MessageOptions { callback_token: token, ..Default::default() };
        let result = if delay == 0 { queue.send((source, action), options) }
            else { queue.send_delayed((source, action), delay, options) };
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub fn post_screen_lock_timeout(&self, delay: i32, token: CallbackToken) -> Result<bool, CallbackFailure> {
        let policy = self.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = MessageSource { _funcs: policy.window_manager_funcs()?, policy };
        match self.handler.typed(Arc::new(ScreenLockTimeout)).send_delayed(source,
            delay.max(0) as u64, MessageOptions { callback_token: Some(token), ..Default::default() }) {
            Ok(()) => Ok(true),
            Err(HandlerError::QueueClosed) => Ok(false),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn rooted_handler(&self) -> Result<Handler, CallbackFailure> {
        let policy = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "Policy retired before message admission")))?;
        let source = Arc::new(MessageSource { _funcs: policy.window_manager_funcs()?, policy });
        let raw = unsafe { owner::handler_with_source_lease(self.handler.clone().into_owned_native_handle(),
            native_framework::native_application_abi::SourceLease::Rust(source)) };
        Ok(unsafe { Handler::from_owned_native_handle(raw) })
    }
    /// Original obtainMessage preserves the same target and outer root through final recycle.
    pub fn obtain_message(&self, what: i32, arg1: i32, arg2: i32) -> Result<Message, CallbackFailure> {
        let message = Message::obtain();
        message.set_target(Some(&self.rooted_handler()?));
        message.set_what(what); message.set_arg1(arg1); message.set_arg2(arg2);
        Ok(message)
    }
    pub fn send_delayed(&self, what: i32, delay: i64) -> Result<(), CallbackFailure> {
        let message = self.obtain_message(what, 0, 0)?;
        let target = message.target().expect("original Policy obtainMessage target");
        // Original sendEmptyMessageDelayed ignores false after queue shutdown.
        unsafe { native_framework::native_message::send_to_handler_delayed(message.as_raw(),
            target.into_owned_native_handle(), delay).map(|_| ()).map_err(|failure|
                CallbackFailure::from_owned_handle(failure)) }
    }
}
