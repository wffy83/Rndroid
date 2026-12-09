// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Handler subclass binding; state and callbacks stay in the class owner's image.
use super::message_abi::HandlerDispatchReference;
use super::CallbackFailure;
use std::ffi::c_void;
use std::sync::Arc;

/// Same-platform Rust binding of the original Handler subclass, not a second queue target.
/// The resident subclass keeps its inward enclosing-object edge weak. Queued Message roots
/// still belong to the original Message/Handler ownership path.
pub trait RustMessageDispatcher: Send + Sync {
    /// Immutable original Java class name, used by Message.toString diagnostics.
    fn class_name(&self) -> &'static str;

    /// Original subclass handleMessage, after the existing Runnable/Callback precedence.
    /// # Safety
    /// `message` borrows the actual shared Message for this call only. Implementations may
    /// acquire its existing owner handle, but cannot consume the borrowed handle or retain a
    /// field borrow across callbacks. Android exceptions return the same owner failure;
    /// they must not unwind through the existing SDK dispatch boundary.
    unsafe fn handle_message(&self, message: *const c_void) -> Result<(), CallbackFailure>;
}

/// Original Message owner's direct Rust queue lifecycle. The queue never reads its fields.
pub trait RustMessageLifecycle: Send + Sync {
    /// Immutable identity of the SAME Message allocation, not an enqueue/callback token.
    /// This finite metadata read must not acquire field locks, invoke callbacks or reenter.
    /// Queue lookup uses it under a short state borrow, never guesses an erased payload.
    fn queue_message_identity(&self) -> usize;
    /// Acquire an outward reference to this SAME Message before foreign output/reentry.
    /// It roots the actual current fields dynamically until final release RETURN. Called
    /// outside the queue's short state borrow, while its original monitor remains held.
    fn dump_reference(&self) -> Arc<dyn RustMessageDump>;
    /// Adopts one same-identity public SDK Handler handle before queue admission.
    /// # Safety
    /// The target transfers one canonical owner handle; all accesses obey Message's original
    /// enqueue/recycle contract. No Android callback may run while retaining a field borrow.
    unsafe fn prepare(&self, owned_target: *const c_void, work_source_uid: i32, asynchronous: bool);
    /// Original Message.isInUse check; may reenter the same queue while formatting toString.
    fn check_in_use(&self) -> Result<(), CallbackFailure>;
    /// Original accepted Message fields, under the queue monitor.
    fn mark_enqueued(&self, when: u64);
    /// Clears original fields/returns the same Message to its pool. The retirement must
    /// release those fields only after leaving the extra queue field guard.
    fn recycle(&self) -> Box<dyn Send>;
    /// Dispatches this same Message to its bound Handler subclass.
    fn dispatch(&self) -> Result<(), CallbackFailure>;
}

/// Finite same-Message readout, not a copied field set or a new Message allocation.
pub trait RustMessageDump: Send + Sync {
    /// Original allocation identity; may not invoke callbacks or mutate fields.
    fn queue_message_identity(&self) -> usize;
    /// Original Message.toString(now), preserving getter points and same-object reentry.
    fn dump_message_text(&self, now: i64) -> Result<Vec<u16>, CallbackFailure>;
}

pub(crate) enum OwnedDispatch {
    // Original mCallback on a base Handler. The source is independent of the
    // callback allocation and retires only after its final release RETURN.
    Callback {
        callback: super::message_abi::HandlerCallbackReference,
        source: Option<native_application_abi::Reference>,
    },
    Foreign(HandlerDispatchReference),
    // The APP's constructor-issued callback keeps its whole image/code root OUTSIDE that
    // APP allocation. Drop invokes dispatch.release while this resident field is still live.
    ForeignWithSource {
        dispatch: HandlerDispatchReference,
        _source: native_application_abi::Reference,
    },
    #[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
    Rust { dispatcher: Arc<dyn RustMessageDispatcher>, class_name: &'static str },
}
// The existing foreign constructor requires thread-safe retain/release and immutable class
// metadata. Rust dispatchers have the same Send+Sync requirement. Actual dispatch follows
// the original Handler rules, including explicit synchronous dispatch when requested.
unsafe impl Send for OwnedDispatch {}
unsafe impl Sync for OwnedDispatch {}

#[cfg_attr(not(any(feature = "shared_owner", native_framework_libcore)), allow(dead_code))]
impl OwnedDispatch {
    pub(crate) fn rust(dispatcher: Arc<dyn RustMessageDispatcher>) -> Self {
        let class_name = dispatcher.class_name();
        Self::Rust { dispatcher, class_name }
    }

    pub(crate) fn class_name(&self) -> (*const u8, usize) {
        match self {
            Self::Callback { .. } => (b"android.os.Handler".as_ptr(), b"android.os.Handler".len()),
            Self::Foreign(dispatch) | Self::ForeignWithSource { dispatch, .. } =>
                (dispatch.class_name, dispatch.class_name_length),
            Self::Rust { class_name, .. } => (class_name.as_ptr(), class_name.len()),
        }
    }
}

impl Drop for OwnedDispatch {
    fn drop(&mut self) {
        if let Self::Callback { callback, source } = self {
            unsafe { (callback.release)(callback.context); }
            // Explicitly retire this independent root after callback release RETURN on
            // Host too, where the dispatch reader is cfg-disabled. No fake business read.
            drop(source.take());
        }
        if let Self::Foreign(dispatch) | Self::ForeignWithSource { dispatch, .. } = self {
            unsafe { (dispatch.release)(dispatch.context); }
        }
        // ForeignWithSource's resident Reference drops only AFTER the APP release returns.
        // Placing it inside the APP callback payload could unload its own destructor code.
    }
}

