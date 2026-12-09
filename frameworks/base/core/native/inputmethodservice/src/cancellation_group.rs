// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-binding CancellationGroup. No global cancellation registry,
//! thread, timer or substitute successful future is constructed here.
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::sync::Arc;

/// The original CompletableFuture.cancel facet, supplied only by its actual
/// Future owner. Normal registration is not a constructor for any Future.
/// Register/unregister retain this same canonical Future allocation, whose
/// original CompletableFuture inherits Object.equals, not result-value equality.
pub(crate) trait CancellationFuture: Send + Sync {
    fn cancel(&self, may_interrupt_if_running: bool) -> Result<bool, CallbackFailure>;
}
struct Fields {
    futures: Option<Vec<Arc<dyn CancellationFuture>>>,
    canceled: bool,
    // Original ArrayList.modCount, not a cancellation generation/authority.
    mod_count: i32,
}

/// One original mLock/mFutureList/mCanceled allocation shared by RemoteInputConnection
/// objects created between this wrapper's bindInput and unbindInput.
pub(crate) struct CancellationGroup { monitor: ReentrantMutex<RefCell<Fields>> }
impl CancellationGroup {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self { monitor: ReentrantMutex::new(RefCell::new(Fields {
            futures: None, canceled: false, mod_count: 0,
        })) })
    }
    pub(crate) fn is_canceled(&self) -> bool { self.monitor.lock().borrow().canceled }
    // Register before waiting so unbindInput can wake the remote query.
    pub(crate) fn try_register_future_or_cancel_immediately(&self, future: Arc<dyn CancellationFuture>)
        -> Result<bool, CallbackFailure> {
        let monitor = self.monitor.lock();
        if monitor.borrow().canceled {
            // Original synchronized monitor stays held across cancel; no RefCell
            // storage borrow survives a reentrant original completion callback.
            future.cancel(false)?;
            return Ok(false);
        }
        let mut fields = monitor.borrow_mut();
        fields.futures.get_or_insert_with(|| Vec::with_capacity(1)).push(future);
        fields.mod_count = fields.mod_count.wrapping_add(1);
        Ok(true)
    }
    pub(crate) fn unregister_future(&self, future: &Arc<dyn CancellationFuture>) {
        let monitor = self.monitor.lock();
        let retired = {
            let mut fields = monitor.borrow_mut();
            let retired = fields.futures.as_mut().and_then(|futures| futures.iter()
                // Original ArrayList.remove finds the same CompletableFuture
                // object. Rust vtable metadata is not that object's identity.
                .position(|row| std::ptr::eq(Arc::as_ptr(row) as *const (),
                    Arc::as_ptr(future) as *const ())).map(|index| futures.remove(index)));
            if retired.is_some() { fields.mod_count = fields.mod_count.wrapping_add(1); }
            retired
        };
        drop(retired);
    }
    pub(crate) fn cancel_all(&self) -> Result<(), CallbackFailure> {
        let monitor = self.monitor.lock();
        if monitor.borrow().canceled { return Ok(()); }
        monitor.borrow_mut().canceled = true;
        let (count, expected_mod_count) = {
            let fields = monitor.borrow();
            (fields.futures.as_ref().map(Vec::len), fields.mod_count)
        };
        if let Some(count) = count {
            for index in 0..count {
                // ArrayList.forEach captures size/modCount and stops before the
                // next element when a reentrant cancellation changes the list.
                // No storage borrow survives the original Future.cancel call.
                if monitor.borrow().mod_count != expected_mod_count { break; }
                let future = monitor.borrow().futures.as_ref()
                    .and_then(|futures| futures.get(index)).cloned().ok_or_else(||
                        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                            "CancellationGroup original ArrayList element is absent without mutation")))?;
                future.cancel(false)?;
            }
            if monitor.borrow().mod_count != expected_mod_count {
                return Err(native_throwable_sdk::concurrent_modification_failure());
            }
            let retired = {
                let mut fields = monitor.borrow_mut();
                // Original ArrayList.clear increments modCount even when empty.
                fields.mod_count = fields.mod_count.wrapping_add(1);
                fields.futures.take()
            };
            drop(retired);
        }
        Ok(())
    }
}
