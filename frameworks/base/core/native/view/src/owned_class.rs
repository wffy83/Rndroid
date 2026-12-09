// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! APP fields on their original View owner and transport before publication.
use super::class_dispatch::LocalClass;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, LooperError};
use std::{
    cell::Cell,
    sync::{Mutex, OnceLock},
    thread::{self, ThreadId},
};

thread_local! {
    static DETACHED_CONSTRUCTION: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn during_detached_construction<R>(call: impl FnOnce() -> R) -> R {
    struct Restore<'a>(&'a Cell<bool>, bool);
    impl Drop for Restore<'_> {
        fn drop(&mut self) { self.0.set(self.1); }
    }
    DETACHED_CONSTRUCTION.with(|active| {
        let _restore = Restore(active, active.replace(true));
        call()
    })
}

// Only declare_movable<T: Send> issues the transfer capability. The
// opaque instance can be dropped in transit. Field access requires the
// producer before publication or the receiving Looper after admission.
struct Unpublished {
    fields: LocalClass,
    source: Option<SourceLease>,
}
unsafe impl Send for Unpublished {}

enum Pending {
    Constructor { thread: ThreadId, value: Unpublished },
    Transfer { recipient: ThreadId, value: Unpublished },
}

struct Handoff {
    pending: Mutex<Option<Box<Pending>>>,
    admitted: OnceLock<OwnerLocalValue<LocalClass>>,
}

impl Handoff {
    fn new(fields: LocalClass, source: Option<SourceLease>) -> Self {
        assert!(fields.operations.can_move.is_some(), "movable View declaration");
        Self {
            pending: Mutex::new(Some(Box::new(Pending::Constructor {
                thread: thread::current().id(),
                value: Unpublished { fields, source },
            }))),
            admitted: OnceLock::new(),
        }
    }
}

pub(super) struct OwnedClass(Storage);

enum Storage {
    Local(OwnerLocalValue<LocalClass>),
    Handoff(Box<Handoff>),
}

impl OwnedClass {
    pub(super) fn new(fields: LocalClass, source: Option<SourceLease>) -> Result<Self, CallbackFailure> {
        let movable = fields.operations.can_move.is_some();
        if movable && DETACHED_CONSTRUCTION.with(Cell::get) {
            return Ok(Self(Storage::Handoff(Box::new(Handoff::new(fields, source)))));
        }
        match OwnerLocalValue::bind(fields, source) {
            Ok(value) => Ok(Self(Storage::Local(value))),
            Err((fields, source)) if movable => {
                Ok(Self(Storage::Handoff(Box::new(Handoff::new(fields, source)))))
            }
            Err(_) => Err(wrong_thread()),
        }
    }

    pub(super) fn with<R>(&self, call: impl FnOnce(&LocalClass) -> R) -> Result<R, CallbackFailure> {
        let handoff = match &self.0 {
            Storage::Local(value) => return value.with(call).map_err(CallbackFailure::new),
            Storage::Handoff(handoff) => handoff,
        };
        if let Some(value) = handoff.admitted.get() {
            return value.with(call).map_err(CallbackFailure::new);
        }
        let pending = handoff.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match pending.as_deref() {
            Some(Pending::Constructor { thread, value }) if *thread == thread::current().id() => {
                // The provisional loan retains the instance so re-entry
                // cannot move this declaration before the borrow ends.
                let fields = LocalClass { operations: value.fields.operations.clone() };
                drop(pending);
                Ok(call(&fields))
            }
            _ => Err(wrong_thread()),
        }
    }

    pub(super) fn can_handoff(&self) -> bool {
        let Storage::Handoff(handoff) = &self.0 else { return false; };
        let pending = handoff.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(Pending::Constructor { thread, value }) = pending.as_deref() else { return false; };
        *thread == thread::current().id() &&
            value.fields.operations.can_move
                .is_some_and(|check| unsafe { check(value.fields.operations.instance.as_ptr()) })
    }

    pub(super) fn prepare_handoff(&self, recipient: ThreadId) {
        let Storage::Handoff(handoff) = &self.0 else { unreachable!("preflight checked the tree"); };
        let mut pending = handoff.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(Pending::Constructor { value, .. }) = pending.take().map(|value| *value) else {
            unreachable!("preflight checked the tree");
        };
        *pending = Some(Box::new(Pending::Transfer { recipient, value }));
    }

    pub(super) fn receive_handoff(&self) -> Result<(), CallbackFailure> {
        let Storage::Handoff(handoff) = &self.0 else { return Ok(()); };
        let mut pending = handoff.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(Pending::Transfer { recipient, .. }) = pending.as_deref() else { return Ok(()); };
        if *recipient != thread::current().id() {
            return Err(wrong_thread());
        }
        let Some(Pending::Transfer { recipient, value }) = pending.take().map(|value| *value) else { unreachable!(); };
        match OwnerLocalValue::bind(value.fields, value.source) {
            Ok(value) => {
                assert!(handoff.admitted.set(value).is_ok(), "View already admitted");
                Ok(())
            }
            Err((fields, source)) => {
                *pending = Some(Box::new(Pending::Transfer { recipient, value: Unpublished { fields, source } }));
                Err(wrong_thread())
            }
        }
    }

    pub(super) fn abandon_handoff(&self) {
        let Storage::Handoff(handoff) = &self.0 else { return; };
        let mut pending = handoff.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if matches!(pending.as_deref(), Some(Pending::Transfer { .. })) {
            let retired = pending.take();
            drop(pending);
            // The packet owns this unpublished data. It can release it even
            // when the physical View/Context is queued for another owner.
            drop(retired);
        }
    }
}

fn wrong_thread() -> CallbackFailure {
    CallbackFailure::new(LooperError::WrongThread)
}
