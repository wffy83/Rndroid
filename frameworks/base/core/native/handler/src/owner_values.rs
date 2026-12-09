// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Values whose destructor belongs to a particular prepared Looper.
use super::{
    current_thread_tid, lock_unpoisoned, LocalCapabilityRelease, Looper, LooperError,
    QueueInner, QueueState, RetiredLocalCapability,
};
use native_application_abi::SourceLease;
use std::{
    ffi::c_void,
    marker::PhantomData,
    sync::{atomic::{AtomicPtr, Ordering}, Arc, Weak},
    thread::ThreadId,
};

/// Access and destruction belong to this exact Looper. The shared lease
/// carries no capability to borrow the value on a transporting thread.
pub(crate) struct OwnerLocalValue<T: 'static> {
    lease: Arc<LocalLease>,
    value: PhantomData<fn() -> T>,
}

impl<T: 'static> Clone for OwnerLocalValue<T> {
    fn clone(&self) -> Self {
        Self { lease: self.lease.clone(), value: PhantomData }
    }
}

pub(super) struct OwnerValueEntry {
    lease: Weak<LocalLease>,
    value: RetiredLocalCapability,
}

struct LocalLease {
    queue: Weak<QueueInner>,
    key: u64,
    owner: ThreadId,
    context: AtomicPtr<c_void>,
}

impl<T: 'static> OwnerLocalValue<T> {
    pub(crate) fn bind(value: T, source: Option<SourceLease>)
        -> Result<Self, (T, Option<SourceLease>)> {
        let Some(queue) = Looper::current_queue() else {
            return Err((value, source));
        };
        let mut state = lock_unpoisoned(&queue.inner.state);
        Ok(Self::register(value, source, &queue.inner, &mut state))
    }

    fn register(value: T, source: Option<SourceLease>, queue: &Arc<QueueInner>,
        state: &mut QueueState) -> Self {
        unsafe fn release<T>(context: *mut c_void) {
            drop(unsafe { Box::from_raw(context.cast::<T>()) });
        }
        let context = Box::into_raw(Box::new(value)).cast();
        let key = state.next_owner_value;
        state.next_owner_value = key.checked_add(1).expect("Looper owner value identity");
        let lease = Arc::new(LocalLease {
            queue: Arc::downgrade(queue),
            key,
            owner: queue.owner_thread,
            context: AtomicPtr::new(context),
        });
        state.owner_values.insert(key, OwnerValueEntry {
            lease: Arc::downgrade(&lease),
            value: RetiredLocalCapability {
                context,
                release: LocalCapabilityRelease::Rust(release::<T>),
                source,
            },
        });
        Self { lease, value: PhantomData }
    }

    pub(crate) fn with<R>(&self, operation: impl for<'scope> FnOnce(&'scope T) -> R)
        -> Result<R, LooperError> {
        if self.lease.owner != std::thread::current().id() {
            return Err(LooperError::WrongThread);
        }
        let context = self.lease.context.load(Ordering::Acquire);
        if context.is_null() {
            return Err(owner_closed());
        }
        // This loan keeps the lease live. Teardown marks all of this Looper's
        // entries closed before running any destructor, on this same thread.
        Ok(operation(unsafe { &*context.cast::<T>() }))
    }

    /// Holds the supplied outward source through the original local value's final release.
    pub(crate) fn release_fence(&self, source: SourceLease) -> Result<OwnerLocalValue<Self>, LooperError> {
        self.with(|_| ())?;
        self.retain_for_release(source)
    }

    /// Registers the outward source on the original queue without accessing the local value.
    pub(crate) fn retain_for_release(&self, source: SourceLease)
        -> Result<OwnerLocalValue<Self>, LooperError> {
        let queue = self.lease.queue.upgrade().ok_or_else(owner_closed)?;
        let mut state = lock_unpoisoned(&queue.state);
        // Teardown takes the records before clearing their context pointers. Registration
        // must check the record under that same lock, so it cannot follow an exited owner.
        if !state.owner_values.contains_key(&self.lease.key) {
            return Err(owner_closed());
        }
        Ok(OwnerLocalValue::register(self.clone(), Some(source), &queue, &mut state))
    }
}

impl Drop for LocalLease {
    fn drop(&mut self) {
        let Some(queue) = self.queue.upgrade() else { return; };
        let mut state = lock_unpoisoned(&queue.state);
        let Some(entry) = state.owner_values.remove(&self.key) else { return; };
        // A reused TID can only occur after thread exit has removed the record.
        if queue.owner_tid == current_thread_tid() {
            drop(state);
            release(entry.value);
        } else {
            let wake = state.retired_local.is_empty();
            state.retired_local.push(entry.value);
            if wake && !state.disposed {
                queue.native_wake();
            }
        }
    }
}

impl QueueInner {
    pub(super) fn release_owner_values_on_exit(&self) {
        // Last-lease retirement and thread exit remove records under the same
        // lock. Both paths dispose each payload exactly once on this Looper.
        let values = std::mem::take(&mut lock_unpoisoned(&self.state).owner_values);
        for entry in values.values() {
            if let Some(lease) = entry.lease.upgrade() {
                lease.context.store(std::ptr::null_mut(), Ordering::Release);
            }
        }
        // Retain the sources of outward leases across every destructor on this
        // Looper, including the value protected by a release fence.
        let mut sources = Vec::new();
        for mut entry in values.into_values() {
            sources.extend(entry.value.source.take());
            release(entry.value);
        }
        self.release_retired_local();
        drop(sources);
    }
}

fn release(entry: RetiredLocalCapability) {
    unsafe { entry.release.release(entry.context) };
    drop(entry.source);
}

fn owner_closed() -> LooperError {
    LooperError::CallbackFailed(super::CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "The original Looper has exited",
    )))
}
