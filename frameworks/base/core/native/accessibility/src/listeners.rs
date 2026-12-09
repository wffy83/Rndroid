// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityManager's own services-state map and default HandlerExecutor overload.
//! A compact vector retains original ArrayMap hash order and collision-chain append semantics;
//! it is this owner's private map, not a new container framework or callback authority.
use super::{abi, Manager};
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::ffi::c_void;
use std::sync::Arc;

pub(super) struct Entry {
    pub listener: Arc<abi::Listener>,
    pub executor: HandlerExecutor,
}
impl Entry {
    pub fn dispatch(listener: Arc<abi::Listener>) -> Result<(), CallbackFailure> {
        let error = unsafe { (listener.invoke)(listener.object.as_ptr()) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
}

/// # Safety
/// instance is a live manager; listener transfers one owned callback reference with live code.
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_add_services_listener(instance: *const c_void,
    listener: abi::Listener) {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let executor = HandlerExecutor::new(&manager._handler);
    let entry = Arc::new(Entry { listener: Arc::new(listener), executor });
    let replaced = {
        let mut state = manager._fields.state.lock().unwrap();
        let entries = &mut state.services_listeners;
        if let Some(index) = entries.iter().position(|old| old.listener.object.as_ptr() == entry.listener.object.as_ptr()) {
            Some(std::mem::replace(&mut entries[index], entry))
        } else {
            let index = entries.iter().position(|old| old.listener.identity_hash > entry.listener.identity_hash)
                .unwrap_or(entries.len());
            entries.insert(index, entry);
            None
        }
    };
    // Do not call the allocating APP's destructor under mLock. No initial event is posted.
    drop(replaced);
}

/// # Safety
/// instance and the listener identity remain live synchronously. No callback is consumed here.
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_remove_services_listener(instance: *const c_void,
    identity: *const c_void) -> bool {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let removed = {
        let mut state = manager._fields.state.lock().unwrap();
        let entries = &mut state.services_listeners;
        entries.iter().position(|entry| entry.listener.object.as_ptr() == identity).map(|index| entries.remove(index))
    };
    // Already queued tasks retain their listener; remove never cancels those messages.
    removed.is_some()
}
