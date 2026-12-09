// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Outward ownership of the original HandlerActionQueue and its live arrays.
//! Resident slots keep Runnables, never their enclosing View sources. One weak
//! association shares each complete outward lease; old array readers keep that
//! same mutable array, while selected entries keep their exact old captures.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Action, HandlerActionQueue, QueuedActionRoot};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

fn oom() -> CallbackFailure { native_throwable_sdk::out_of_memory_failure() }
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec()))
}

// Actual target first, its already accepted callback/resource/code source last.
#[derive(Clone)]
pub(super) struct SelectedAction {
    pub(super) action: Option<Arc<Action>>,
    pub(super) root: Option<QueuedActionRoot>,
}
impl SelectedAction {
    pub(super) fn null() -> Self { Self { action: None, root: None } }
    pub(super) fn accept(action: Arc<Action>) -> Result<Self, CallbackFailure> {
        let root = action.runnable.as_ref().map(|runnable| runnable.snapshot_root()).transpose()?.flatten();
        Ok(Self { action: Some(action), root })
    }
}
struct ArrayState {
    slots: Vec<Option<Arc<Action>>>, version: u64, source: Weak<ArrayHold>,
}
pub(super) struct ActionArray { state: Mutex<ArrayState> }
struct ArrayHold {
    array: Arc<ActionArray>,
    captures: Mutex<Vec<Option<QueuedActionRoot>>>,
}
#[derive(Clone)]
pub(super) struct ArrayLease(Arc<ArrayHold>);
impl ArrayLease {
    pub(super) fn from_entries(entries: Vec<SelectedAction>) -> Result<Self, CallbackFailure> {
        let mut slots = Vec::new(); let mut captures = Vec::new();
        if slots.try_reserve_exact(entries.len()).is_err() || captures.try_reserve_exact(entries.len()).is_err() {
            return Err(oom());
        }
        for entry in entries { slots.push(entry.action); captures.push(entry.root); }
        let array = Arc::new(ActionArray { state: Mutex::new(ArrayState { slots, version: 0, source: Weak::new() }) });
        let holder = Arc::new(ArrayHold { array: array.clone(), captures: Mutex::new(captures) });
        array.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source = Arc::downgrade(&holder);
        Ok(Self(holder))
    }
    pub(super) fn length(&self) -> usize {
        self.0.array.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).slots.len()
    }
    pub(super) fn retained(&self, index: i32) -> Result<SelectedAction, CallbackFailure> {
        let state = self.0.array.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = state.slots.get(index as usize).map(|action| SelectedAction {
            action: action.clone(),
            root: self.0.captures.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index as usize].clone(),
        });
        let length = state.slots.len(); drop(state);
        entry.ok_or_else(|| bounds(length, index))
    }
    // Called under the original queue monitor. Return all replaced values to
    // the caller; no source acquisition, final release or error construction
    // occurs under either storage lock.
    fn replace(&self, index: usize, entry: SelectedAction) -> Result<SelectedAction, (usize, SelectedAction)> {
        let mut state = self.0.array.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if index >= state.slots.len() { return Err((state.slots.len(), entry)); }
        let mut captures = self.0.captures.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let action = std::mem::replace(&mut state.slots[index], entry.action);
        let root = std::mem::replace(&mut captures[index], entry.root);
        state.version = state.version.wrapping_add(1);
        Ok(SelectedAction { action, root })
    }
    pub(super) fn set(&self, index: usize, entry: SelectedAction) -> Result<(), CallbackFailure> {
        match self.replace(index, entry) {
            Ok(retired) => { drop(retired); Ok(()) },
            Err((length, _entry)) => Err(bounds(length, index as i32)),
        }
    }
}
impl ActionArray {
    fn rooted(self: &Arc<Self>) -> Result<ArrayLease, CallbackFailure> {
        loop {
            let (version, targets) = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(holder) = state.source.upgrade() { return Ok(ArrayLease(holder)); }
                let mut targets = Vec::new();
                if targets.try_reserve_exact(state.slots.len()).is_err() {
                    drop(state); return Err(oom());
                }
                targets.extend(state.slots.iter().cloned()); (state.version, targets)
            };
            let mut captures = Vec::new();
            let result = (|| {
                captures.try_reserve_exact(targets.len()).map_err(|_| oom())?;
                for action in &targets {
                    captures.push(match action { Some(action) => SelectedAction::accept(action.clone())?.root, None => None });
                }
                Ok::<_, CallbackFailure>(())
            })();
            if let Err(error) = result {
                // Same order as the published holder: actions before their captures.
                drop(targets); drop(captures);
                return Err(error);
            }
            let holder = Arc::new(ArrayHold { array: self.clone(), captures: Mutex::new(captures) });
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.version != version { drop(state); drop(targets); drop(holder); continue; }
            if let Some(existing) = state.source.upgrade() {
                drop(state); drop(targets); drop(holder); return Ok(ArrayLease(existing));
            }
            state.source = Arc::downgrade(&holder); drop(state); drop(targets); return Ok(ArrayLease(holder));
        }
    }
}

pub(super) struct Fields {
    actions: Option<Arc<ActionArray>>, pub(super) count: usize,
    version: u64, source: Weak<QueueHold>,
}
impl Fields {
    pub(super) fn new() -> Self { Self { actions: None, count: 0, version: 0, source: Weak::new() } }
}
struct QueueHold {
    queue: Arc<HandlerActionQueue>,
    array: Mutex<Option<ArrayLease>>,
}
/// One independently accepted queue and the captures of its current actual array.
/// Clones share this complete lease; the resident queue stores only its Weak.
#[derive(Clone)]
pub struct HandlerActionQueueLease(Arc<QueueHold>);
impl HandlerActionQueueLease {
    pub(super) fn full(queue: Arc<HandlerActionQueue>) -> Result<Self, CallbackFailure> {
        loop {
            let (version, array) = {
                let fields = queue.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(holder) = fields.source.upgrade() { return Ok(Self(holder)); }
                (fields.version, fields.actions.clone())
            };
            let accepted = array.as_ref().map(|array| array.rooted()).transpose()?;
            let holder = Arc::new(QueueHold { queue: queue.clone(), array: Mutex::new(accepted) });
            let mut fields = queue.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.version != version { drop(fields); drop(array); drop(holder); continue; }
            if let Some(existing) = fields.source.upgrade() { drop(fields); drop(array); drop(holder); return Ok(Self(existing)); }
            fields.source = Arc::downgrade(&holder); drop(fields); drop(array); return Ok(Self(holder));
        }
    }
    /// Read on the original queue owner; no field snapshot or source is reissued.
    pub fn read(&self) -> HandlerActionQueueRead {
        HandlerActionQueueRead { lease: self.clone(), _owner: std::marker::PhantomData }
    }
    pub(in crate::native_view) fn as_source(&self) -> native_application_abi::SourceLease {
        native_application_abi::SourceLease::Rust(self.0.clone())
    }
}
impl std::ops::Deref for HandlerActionQueueLease {
    type Target = Arc<HandlerActionQueue>;
    fn deref(&self) -> &Self::Target { &self.0.queue }
}
/// Same accepted queue on its original owner. The owned lease allows an old
/// array read to survive clear or a reentrant replacement without a field scope.
pub struct HandlerActionQueueRead {
    lease: HandlerActionQueueLease, _owner: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl std::ops::Deref for HandlerActionQueueRead {
    type Target = Arc<HandlerActionQueue>;
    fn deref(&self) -> &Self::Target { &self.lease }
}
#[derive(Clone)]
pub(super) struct FunctionalCapture {
    pub(super) array: Option<ArrayLease>, pub(super) count: usize, pub(super) version: u64,
}
impl HandlerActionQueueRead {
    pub(super) fn capture(&self) -> FunctionalCapture {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let array = self.lease.0.array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        debug_assert!(match (&fields.actions, &array) {
            (Some(actual), Some(accepted)) => Arc::ptr_eq(actual, &accepted.0.array),
            (None, None) => true, _ => false,
        });
        FunctionalCapture { array, count: fields.count, version: fields.version }
    }
    pub(super) fn current_version(&self) -> u64 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).version
    }
    pub(super) fn replace_array(&self, expected: u64, next: Option<ArrayLease>, count: usize) -> bool {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.version != expected { return false; }
        let retired_array = std::mem::replace(&mut fields.actions, next.as_ref().map(|next| next.0.array.clone()));
        let retired_source = std::mem::replace(&mut *self.lease.0.array.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), next);
        fields.count = count; fields.version = fields.version.wrapping_add(1);
        drop(fields); drop(retired_array); drop(retired_source); true
    }
    pub(super) fn append(&self, capture: &FunctionalCapture, entry: SelectedAction) -> Result<bool, CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.version != capture.version { return Ok(false); }
        let result = capture.array.as_ref().expect("original allocated mActions").replace(capture.count, entry);
        if result.is_ok() { fields.count += 1; fields.version = fields.version.wrapping_add(1); }
        drop(fields);
        match result {
            Ok(retired) => { drop(retired); Ok(true) },
            Err((length, _entry)) => Err(bounds(length, capture.count as i32)),
        }
    }
    pub(super) fn set_count(&self, count: usize) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.count = count; fields.version = fields.version.wrapping_add(1);
    }
}
