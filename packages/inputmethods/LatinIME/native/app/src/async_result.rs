// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original APP AsyncResultHolder: same CountDownLatch and result monitor.
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub(crate) struct AsyncResultHolder<T> {
    result: Mutex<Option<Arc<T>>>,
    #[allow(dead_code)] // Original interrupt diagnostic tag remains alongside the real result/latch.
    tag: String,
    latch: CountDownLatch,
}
impl<T> AsyncResultHolder<T> {
    pub(crate) fn new(tag: &str) -> Result<Arc<Self>, CallbackFailure> {
        let latch = CountDownLatch::new(1)
            .map_err(|error| unsafe { CallbackFailure::from_uncaught(error) })?;
        Ok(Arc::new(Self { result: Mutex::new(None), tag: tag.into(), latch }))
    }
    pub(crate) fn set(&self, value: Option<Arc<T>>) {
        let mut result = self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.latch.count() > 0 {
            // Original assignment precedes countDown while holding this same mLock.
            let old = std::mem::replace(&mut *result, value);
            self.latch.count_down();
            drop(result);
            drop(old);
        }
    }
    #[allow(dead_code)] // Original timed result consumer remains; preserve its interrupt/logging semantics.
    pub(crate) fn get(&self, default: Option<Arc<T>>, timeout_millis: i64) -> Option<Arc<T>> {
        // TimeUnit.MILLISECONDS.toNanos saturates, including negative timeouts.
        match self.latch.await_nanos_interruptibly(timeout_millis.saturating_mul(1_000_000)) {
            Ok(true) => self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            Ok(false) => default,
            Err(_interrupted) => {
                // This original catch neither restores the Thread interrupt nor prints its cause.
                native_log_output::warning(native_log_output::MAIN, &self.tag,
                    &format!("get() : Interrupted after {timeout_millis} ms"));
                default
            }
        }
    }
}
