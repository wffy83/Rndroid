// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher listener fields with a stable snapshot through callback dispatch.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub(super) struct ListenerList<T>(Mutex<Arc<Vec<T>>>);

impl<T: Clone> ListenerList<T> {
    pub(super) fn new() -> Self {
        Self(Mutex::new(Arc::new(Vec::new())))
    }

    pub(super) fn snapshot(&self) -> Arc<Vec<T>> { self.lock().clone() }

    pub(super) fn add(&self, listener: T) -> Result<(), CallbackFailure> {
        let mut current = self.lock();
        let len = current.len().checked_add(1).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut next = Vec::new();
        next.try_reserve_exact(len).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        next.extend(current.iter().cloned());
        next.push(listener);
        let retired = std::mem::replace(&mut *current, Arc::new(next));
        drop(current);
        drop(retired);
        Ok(())
    }

    pub(super) fn remove_first(&self, matches: impl Fn(&T) -> bool) -> Result<(), CallbackFailure> {
        let mut current = self.lock();
        let Some(index) = current.iter().position(matches) else { return Ok(()); };
        let mut next = Vec::new();
        next.try_reserve_exact(current.len() - 1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        next.extend(current[..index].iter().cloned());
        next.extend(current[index + 1..].iter().cloned());
        let retired = std::mem::replace(&mut *current, Arc::new(next));
        drop(current);
        drop(retired);
        Ok(())
    }

    fn lock(&self) -> MutexGuard<'_, Arc<Vec<T>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
