// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AllAppsStore snapshots the original listener order before invoking any callback.
use super::{AllAppsStore, OnUpdateListener};
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;

impl AllAppsStore {
    pub(super) fn notify_listeners(&self) -> Result<(), CallbackFailure> {
        let snapshot = self.update_listeners.borrow().clone();
        for listener in snapshot.iter() {
            listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_apps_updated()?;
        }
        Ok(())
    }

    pub fn add_update_listener(&self, listener: Option<Rc<dyn OnUpdateListener>>)
        -> Result<(), CallbackFailure> {
        let current = self.update_listeners.borrow().clone();
        let mut next = Vec::new();
        next.try_reserve_exact(current.len() + 1)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        next.extend(current.iter().cloned());
        next.push(listener);
        let retired = self.update_listeners.replace(Rc::new(next));
        drop(retired);
        Ok(())
    }

    pub fn remove_update_listener(&self, listener: &Option<Rc<dyn OnUpdateListener>>)
        -> Result<(), CallbackFailure> {
        let current = self.update_listeners.borrow().clone();
        let Some(index) = current.iter().position(|candidate| match (candidate, listener) {
            (Some(candidate), Some(listener)) => Rc::ptr_eq(candidate, listener),
            (None, None) => true,
            _ => false,
        }) else { return Ok(()); };

        let mut next = Vec::new();
        next.try_reserve_exact(current.len() - 1)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        next.extend(current[..index].iter().chain(&current[index + 1..]).cloned());
        let retired = self.update_listeners.replace(Rc::new(next));
        drop(retired);
        Ok(())
    }
}
