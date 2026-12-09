// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/HandlerActionQueue.java
// Copyright (C) 2015 The Android Open Source Project

//! Original android.view.HandlerActionQueue and its real detached/posted roots.
//! The original monitor spans compaction/posting, never a Rust storage guard.
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler};
use native_application_abi::{SourceLease, fields::{CallbackBorrow, CallbackSource}};
use std::sync::{Arc, Mutex};
#[path = "handler_action_queue_roots.rs"]
mod roots;
pub use roots::{HandlerActionQueueLease, HandlerActionQueueRead};

/// Actual inner Runnable receiver first, supplying component/code last. This
/// is only a language lifetime guard, not a different Runnable or identity.
#[derive(Clone)]
pub struct QueuedActionRoot {
    _target: Arc<dyn std::any::Any + Send + Sync>, _source: Option<SourceLease>,
    callback: Option<CallbackSource>,
}
impl QueuedActionRoot {
    /// Retains the same actual allocation and optional enclosing source.
    pub fn new(target: Arc<dyn std::any::Any + Send + Sync>, source: Option<SourceLease>) -> Self {
        Self { _target: target, _source: source, callback: None }
    }
    /// Keep the already accepted independent source and its explicit receiver receipts.
    pub fn with_callback_source(target: Arc<dyn std::any::Any + Send + Sync>, source: CallbackSource) -> Self {
        Self { _target: target, _source: None, callback: Some(source) }
    }
    /// Borrow only this same already accepted source; never issue a new root.
    pub fn callback_source(&self) -> CallbackSource {
        self.callback.clone().unwrap_or_else(|| unsafe {
            CallbackSource::new(SourceLease::Rust(Arc::new(self.clone())), Vec::new())
        })
    }
}
/// One original Runnable allocation and its real enclosing code/component.
pub trait QueuedViewAction: Send + Sync {
    /// Same original Runnable identity; wrappers of one inner share this token.
    fn callback_token(&self) -> CallbackToken;
    /// Original declaring-class metadata, when this native producer supplies
    /// it. Unknown is not a Rust/interface name or a fake Message.what field.
    fn callback_class_name(&self) -> Option<Vec<u16>> { None }
    /// Complete independent SAME Runnable/capture at queue, Handler or API acceptance.
    /// Every real producer supplies its complete issuer or rootless declaration.
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure>;
    /// Original Runnable.equals. All currently issued native actions inherit
    /// identity equals; a native override can supply the actual body here.
    /// CallbackToken is the original Runnable identity, not a trait vtable.
    fn object_equals(&self, other: Option<&dyn QueuedViewAction>) -> Result<bool, CallbackFailure> {
        Ok(other.map_or(false, |other| self.callback_token() == other.callback_token()))
    }
    /// Same action's existing Choreographer facet, if actually issued there.
    fn choreographer_callback(&self) -> Option<&crate::native_choreographer::RunnableCallback> { None }
    /// # Safety
    /// Same original owner/Handler queue with full receiver/code/source roots
    /// through invocation, failure readout and cancellation/recycle.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
    /// Invoke this exact old member entry with its actual receiver receipts.
    /// # Safety
    /// Same original callback/owner; the entry borrow covers callback and CF RETURN.
    unsafe fn run_in_borrow(&self, _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.run() }
}
struct Action { runnable: Option<Arc<dyn QueuedViewAction>>, delay: i64 }
// Message.callback survives until recycle/discard, not just typed dispatch.
struct PostedAction { action: Arc<Action>, _root: Option<QueuedActionRoot>, _handler: Handler }
struct PostedCallback(Arc<PostedAction>);
impl crate::native_message::RustMessageCallback for PostedCallback {
    fn identity(&self) -> CallbackToken {
        self.0.action.runnable.as_ref().expect("nonnull Message.callback").callback_token()
    }
    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        self.0.action.runnable.as_ref().expect("nonnull Message.callback").callback_class_name()
    }
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let runnable = self.0.action.runnable.as_ref().expect("nonnull Message.callback");
        let source = match &self.0._root {
            Some(root) => root.callback_source(),
            // None is this producer's explicit declaration that its actual
            // action/roots already own every capture. It supplies no View receipt.
            None => CallbackSource::new(SourceLease::Rust(self.0.clone()), Vec::new()),
        };
        let borrow = CallbackBorrow::from_source(Arc::as_ptr(runnable).cast::<()>() as usize, &source);
        runnable.run_in_borrow(&borrow)
    }
}
/// Original detached-View queue. View.mRunQueue stores this bare allocation;
/// independent/field holders share one outward lease, including late additions,
/// removals and the sources of selected entries in captured old arrays.
pub struct HandlerActionQueue {
    monitor: native_monitor_client::Monitor, fields: Mutex<roots::Fields>,
}
impl HandlerActionQueue {
    /// Creates the original empty queue and its independent monitor.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { monitor: native_monitor_client::Monitor::new(), fields: Mutex::new(roots::Fields::new()) })
    }
    /// Accept the same queue's actual captures; no declaring field scope is needed.
    pub fn rooted(self: &Arc<Self>) -> Result<HandlerActionQueueLease, CallbackFailure> {
        HandlerActionQueueLease::full(self.clone())
    }
    fn action(runnable: Option<Arc<dyn QueuedViewAction>>, delay: i64) -> Arc<Action> {
        Arc::new(Action { runnable, delay })
    }
    unsafe fn post_action(handler: &Handler, selected: roots::SelectedAction) -> Result<bool, CallbackFailure> {
        let action = selected.action.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let posted = PostedAction { action, _root: selected.root, _handler: handler.clone() };
        let delay = posted.action.delay;
        let posted = Arc::new(posted);
        let target = crate::native_handler_runtime_owner::handler_with_source_lease(
            handler.clone().into_owned_native_handle(), SourceLease::Rust(posted.clone()));
        let callback = posted.action.runnable.as_ref().map(|_|Arc::new(PostedCallback(posted.clone()))
            as Arc<dyn crate::native_message::RustMessageCallback>);
        // Null and non-null BOTH pass through the same original getPostMessage
        // and public Message pool/lifecycle, not a private typed payload target.
        crate::native_handler_post_sdk_owner::post_message_delayed(target,callback,delay)
    }
    /// Original attached View.postDelayed; no detached admission/new Handler.
    /// # Safety
    /// Same actual View/Runnable and Root H through post/error/recycle.
    pub(super) unsafe fn post_on_handler(handler: &Handler, runnable: Option<Arc<dyn QueuedViewAction>>, delay: i64)
        -> Result<bool, CallbackFailure> {
        Self::post_action(handler, roots::SelectedAction::accept(Self::action(runnable, delay))?)
    }

    /// Original current mCount, not array capacity or a copied queue.
    pub fn size(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count as i32 }

}
/// Complete outward original Runnable; target/old-array precede source roots.
#[derive(Clone)]
pub struct QueuedViewActionLease { action: Arc<Action>, _root: Option<QueuedActionRoot> }
impl QueuedViewActionLease {
    /// Actual same Runnable receiver, with its whole sources held by this lease.
    pub fn action(&self) -> &dyn QueuedViewAction { self.action.runnable.as_ref().expect("nonnull result").as_ref() }
}
impl HandlerActionQueueRead {
    /// Original post accepts null and delegates to postDelayed(,0).
    pub fn post(&self, runnable: Option<Arc<dyn QueuedViewAction>>) -> Result<(), CallbackFailure> {
        self.post_delayed(runnable, 0)
    }
    /// Original HandlerAction first, monitor, lazy array[4], append/grow, count.
    /// Accept the new Runnable once; unchanged entries retain their existing
    /// independent captures instead of rebuilding every subscriber's array.
    pub fn post_delayed(&self, runnable: Option<Arc<dyn QueuedViewAction>>, delay: i64)
        -> Result<(), CallbackFailure> {
        let action = HandlerActionQueue::action(runnable, delay);
        let mut accepted = None;
        let _monitor = self.monitor.enter();
        loop {
            let capture = self.capture();
            let Some(array) = &capture.array else {
                // Preserve the original allocated-array prefix if accepting
                // the later Runnable source fails or reenters this queue.
                let next = roots::ArrayLease::from_entries(vec![roots::SelectedAction::null(); 4])?;
                self.replace_array(capture.version, Some(next), capture.count); continue;
            };
            if accepted.is_none() { accepted = Some(roots::SelectedAction::accept(action.clone())?); }
            if self.current_version() != capture.version { continue; }
            let selected = accepted.as_ref().expect("same accepted HandlerAction");
            if capture.count + 1 > array.length() {
                let capacity = if capture.count <= 4 { 8 } else { capture.count * 2 };
                let mut grown = Vec::new();
                grown.try_reserve_exact(capacity).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                for index in 0..capture.count { grown.push(array.retained(index as i32)?); }
                grown.push(selected.clone()); grown.resize_with(capacity, roots::SelectedAction::null);
                let next = roots::ArrayLease::from_entries(grown)?;
                if self.replace_array(capture.version, Some(next), capture.count + 1) { return Ok(()); }
            } else if self.append(&capture, selected.clone())? { return Ok(()); }
        }
    }
    /// Original fixed-count, captured/live-array Runnable.equals compaction.
    /// An equals callback may replace current mActions; the old array and the
    /// RHS reread after matches() remain the actual original objects.
    pub fn remove_callbacks(&self, runnable: Option<&dyn QueuedViewAction>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let capture = self.capture();
        let mut next = 0;
        for index in 0..capture.count {
            let array = capture.array.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let selected = array.retained(index as i32)?;
            let action = selected.action.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let matches = match &action.runnable {
                None => runnable.is_none(),
                Some(action) => action.object_equals(runnable)?,
            };
            if matches { continue; }
            if next != index {
                let right = array.retained(index as i32)?;
                array.set(next, right)?;
            }
            next += 1;
        }
        // This is the LIVE queue's mCount even if equals replaced mActions.
        self.set_count(next);
        for index in next..capture.count {
            capture.array.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set(index, roots::SelectedAction::null())?;
        }
        Ok(())
    }
    /// Original monitor, captured array/fixed count and normal-only clear.
    /// A null Handler is dereferenced at the first actual post. Accepted posts
    /// survive later failure; false/quit results remain ignored.
    /// # Safety
    /// Same actual View owner/Handler through callback, error and release RETURN.
    pub unsafe fn execute_actions(&self, handler: Option<&Handler>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let capture = self.capture();
        for index in 0..capture.count {
            let selected = capture.array.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .retained(index as i32)?;
            let post: Result<(), CallbackFailure> = (|| {
                if selected.action.is_none() { return Err(native_throwable_sdk::null_pointer_failure()); }
                HandlerActionQueue::post_action(handler.ok_or_else(native_throwable_sdk::null_pointer_failure)?, selected.clone())?;
                Ok(())
            })();
            post?;
        }
        // No callback/source acquisition is needed to clear the live array.
        // Capture after the final post to preserve any reentrant replacement.
        loop {
            let current = self.capture();
            if self.replace_array(current.version, None, 0) { break; }
        }
        Ok(())
    }
    fn indexed(&self, index: i32) -> Result<roots::SelectedAction, CallbackFailure> {
        let capture = self.capture();
        if i64::from(index) >= capture.count as i64 { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
        let array = capture.array.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Negative indices reach the original array access and its exception.
        let selected = array.retained(index)?;
        if selected.action.is_none() { return Err(native_throwable_sdk::null_pointer_failure()); }
        Ok(selected)
    }
    /// Same nullable Runnable with its already accepted independent source.
    /// Selection does not reissue a capture or change callback identity.
    pub fn get_runnable(&self, index: i32) -> Result<Option<QueuedViewActionLease>, CallbackFailure> {
        let selected = self.indexed(index)?;
        let action = selected.action.expect("checked original HandlerAction");
        if action.runnable.is_none() { return Ok(None); }
        Ok(Some(QueuedViewActionLease { action, _root: selected.root }))
    }
    /// Original final HandlerAction.delay after the same index/array guards.
    pub fn get_delay(&self, index: i32) -> Result<i64, CallbackFailure> {
        self.indexed(index).map(|selected| selected.action.expect("checked original HandlerAction").delay)
    }
}
