// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl's device fields and original display-change notification prefix.
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::Arc};

// A stored delegate submits the original listener call to its already-selected Executor.
// Registration is outside this narrow path; it has no default-success delegate or producer.
pub(super) trait DeviceIdChangeListenerDelegate: Send + Sync {
    fn execute(&self, device_id: i32) -> Result<(), CallbackFailure>;
}

pub(super) struct ListenerList {
    entries: Vec<Arc<dyn DeviceIdChangeListenerDelegate>>,
    modification_count: i32,
}

#[derive(Default)]
pub(super) struct DeviceContextState {
    pub(super) id: i32,
    pub(super) explicit: bool,
    // Original mDeviceIdListenerLock and nullable mDeviceIdChangeListeners. All reached
    // constructors start null; no registration API or nonempty-list producer is claimed.
    listeners: Arc<ReentrantMutex<RefCell<Option<ListenerList>>>>,
}

impl DeviceContextState {
    pub(super) fn inherited(&self) -> Self {
        // ContextImpl(container, ...) copies only mDeviceId/mIsExplicitDeviceId here;
        // each new Context has its own original nullable listener field and monitor.
        Self { id: self.id, explicit: self.explicit, ..Self::default() }
    }

    pub(super) fn notifications(&self) -> impl FnOnce(i32) -> Result<(), CallbackFailure> {
        let listeners = self.listeners.clone();
        move |device_id| {
            // Keep the original reentrant monitor across Executor.execute, but never
            // a Rust RefCell borrow across a callee. ArrayList iterator checks occur
            // before each next(), rather than unconditionally after the last execute.
            let monitor = listeners.lock();
            let expected = match monitor.borrow().as_ref() {
                None => return Ok(()),
                Some(list) => list.modification_count,
            };
            let mut index = 0;
            loop {
                let delegate = {
                    let values = monitor.borrow();
                    let list = values.as_ref().expect("listener list remains allocated");
                    if index == list.entries.len() { break; }
                    if expected != list.modification_count {
                        return Err(native_throwable_sdk::concurrent_modification_failure());
                    }
                    list.entries[index].clone()
                };
                delegate.execute(device_id)?;
                index += 1;
            }
            Ok(())
        }
    }
}
