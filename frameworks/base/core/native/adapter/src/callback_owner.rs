// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/database/DataSetObserver.java
//   Copyright (C) 2007 The Android Open Source Project

//! APP adapter and data-observer callbacks belong to their declaring thread.

use crate::native_handler_runtime_owner::{CallbackFailure, LooperError, OwnerLocalValue};
use std::{
    any::Any,
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Weak},
    thread::{self, ThreadId},
};

// Adapters and observers also support synchronous use before a Looper exists.
// That thread owns the values until their last handle retires or the thread exits.
thread_local! {
    static THREAD_CALLBACKS: RefCell<Vec<ThreadEntry>> = const { RefCell::new(Vec::new()) };
}

struct ThreadEntry {
    /// Lease identity / weak / lookup and retirement / when this entry retires.
    owner: Weak<ThreadId>,
    /// APP callback / owned on its thread / synchronous delivery / final lease or thread exit.
    value: Rc<dyn Any>,
}

pub(super) struct DeclaredCallback<T: 'static>(Storage<T>);

enum Storage<T: 'static> {
    Looper(OwnerLocalValue<T>),
    Thread(Arc<ThreadId>),
}

impl<T: 'static> DeclaredCallback<T> {
    pub(super) fn bind(value: T) -> Result<Self, LooperError> {
        let value = match OwnerLocalValue::bind(value, None) {
            Ok(value) => return Ok(Self(Storage::Looper(value))),
            Err((value, _)) => value,
        };
        let owner = Arc::new(thread::current().id());
        THREAD_CALLBACKS.try_with(|callbacks| {
            // Native transport owners only retire the token. Drop any such
            // retired values here on the original thread, outside the borrow.
            let mut retired = Vec::new();
            {
                let mut callbacks = callbacks.borrow_mut();
                let mut index = callbacks.len();
                while index > 0 {
                    index -= 1;
                    if callbacks[index].owner.strong_count() == 0 {
                        retired.push(callbacks.swap_remove(index));
                    }
                }
                callbacks.push(ThreadEntry { owner: Arc::downgrade(&owner), value: Rc::new(value) });
            }
            drop(retired);
        }).map_err(thread_unavailable)?;
        Ok(Self(Storage::Thread(owner)))
    }

    pub(super) fn with<R>(&self, operation: impl for<'a> FnOnce(&'a T) -> R)
        -> Result<R, LooperError> {
        match &self.0 {
            Storage::Looper(value) => value.with(operation),
            Storage::Thread(owner) => {
                if thread::current().id() != **owner {
                    return Err(LooperError::WrongThread);
                }
                let value = THREAD_CALLBACKS.try_with(|callbacks| {
                    callbacks.borrow().iter()
                        .find(|entry| entry.owner.as_ptr() == Arc::as_ptr(owner))
                        .map(|entry| entry.value.clone())
                }).map_err(thread_unavailable)?.expect("live declaring thread callback");
                let value = value.downcast::<T>().expect("declaring thread callback type");
                Ok(operation(&value))
            }
        }
    }
}

impl<T: 'static> Drop for DeclaredCallback<T> {
    fn drop(&mut self) {
        if let Storage::Thread(owner) = &self.0 {
            if thread::current().id() == **owner {
                // Returning the entry drops APP data after releasing the TLS borrow.
                let _ = THREAD_CALLBACKS.try_with(|callbacks| {
                    let mut callbacks = callbacks.borrow_mut();
                    callbacks.iter().position(|entry| entry.owner.as_ptr() == Arc::as_ptr(owner))
                        .map(|index| callbacks.swap_remove(index))
                });
            }
        }
    }
}

fn thread_unavailable(error: std::thread::AccessError) -> LooperError {
    LooperError::CallbackFailed(CallbackFailure::new(error))
}
