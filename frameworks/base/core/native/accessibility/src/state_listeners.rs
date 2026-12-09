// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two original listener maps reached by ViewRootImpl.registerListeners.
//! Entries retain escaped whole listener/Root references; the Root's inward
//! field must retain only its original listener binding, not this outward lease.
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use std::sync::Arc;

/// Original AccessibilityStateChangeListener object, including its code/Root lease.
pub trait AccessibilityStateChangeListener: Send + Sync {
    /// Identity of the same original listener binding, not of an outward wrapper.
    fn identity(&self) -> usize;
    /// Stable hash of that binding, preserving ArrayMap's hash/collision order.
    fn identity_hash(&self) -> i32;
    /// Runs on the registered Handler, with the complete listener owner retained.
    fn on_accessibility_state_changed(&self, enabled: bool) -> Result<(), CallbackFailure>;
}

/// Original HighTextContrastChangeListener object, not a Renderer state copy.
pub trait HighTextContrastChangeListener: Send + Sync {
    fn identity(&self) -> usize;
    fn identity_hash(&self) -> i32;
    fn on_high_text_contrast_state_changed(&self, enabled: bool) -> Result<(), CallbackFailure>;
}

#[derive(Clone)]
pub(super) enum Listener {
    Accessibility(Arc<dyn AccessibilityStateChangeListener>),
    HighContrast(Arc<dyn HighTextContrastChangeListener>),
}
impl Listener {
    fn identity(&self) -> usize {
        match self { Self::Accessibility(value) => value.identity(),
            Self::HighContrast(value) => value.identity() }
    }
    fn identity_hash(&self) -> i32 {
        match self { Self::Accessibility(value) => value.identity_hash(),
            Self::HighContrast(value) => value.identity_hash() }
    }
}
impl TypedEventDispatcher<bool> for Listener {
    fn dispatch(&self, enabled: bool) {
        self.try_dispatch(enabled).expect("original Accessibility listener failure boundary");
    }
    fn try_dispatch(&self, enabled: bool) -> Result<(), CallbackFailure> {
        match self {
            Self::Accessibility(value) => value.on_accessibility_state_changed(enabled),
            Self::HighContrast(value) => value.on_high_text_contrast_state_changed(enabled),
        }
    }
}

pub(super) struct Entry {
    identity: usize,
    identity_hash: i32,
    handler: TypedHandler<bool>,
}
impl Entry {
    pub fn new(listener: Listener, handler: &Handler) -> Arc<Self> {
        Arc::new(Self { identity: listener.identity(), identity_hash: listener.identity_hash(),
            handler: handler.typed(Arc::new(listener)) })
    }
    pub fn post(&self, enabled: bool) -> binder::Result<()> {
        // Each notification is the original newly posted Runnable, not a what message.
        let options = MessageOptions { callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default() };
        match self.handler.send(enabled, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Handler.post's false is ignored.
            Err(HandlerError::CallbackFailed(failure)) => Err(callback_status(failure)),
            Err(error) => Err(callback_status(CallbackFailure::new(error))),
        }
    }
}
pub(super) fn callback_status(failure: CallbackFailure) -> binder::Status {
    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(
        native_binder_failure_sdk::callback_failure_local_exception(failure))
}

/// ArrayMap.put, without running a replaced listener destructor under the field guard.
/// Its caller continues holding the original reentrant mLock until the call returns.
pub(super) fn put(entries: &mut Vec<Arc<Entry>>, entry: Arc<Entry>) -> Option<Arc<Entry>> {
    if let Some(index) = entries.iter().position(|old| old.identity == entry.identity) {
        Some(std::mem::replace(&mut entries[index], entry))
    } else {
        let index = entries.iter().position(|old| old.identity_hash > entry.identity_hash)
            .unwrap_or(entries.len());
        entries.insert(index, entry);
        None
    }
}
pub(super) fn remove(entries: &mut Vec<Arc<Entry>>, identity: usize) -> Option<Arc<Entry>> {
    entries.iter().position(|entry| entry.identity == identity).map(|index| entries.remove(index))
}
