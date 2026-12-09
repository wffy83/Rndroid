// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceConfig.sLock / sListeners / sNamespaces. Framework owns the tables once per process;
//! clients supply the original ContentResolver operations and Executor, never a second table.
#![allow(missing_docs)]
use native_device_config_sdk_abi::listener_abi::*;
use parking_lot::ReentrantMutex;
use once_cell::sync::Lazy;
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex}};

struct Callback(Listener);
unsafe impl Send for Callback {}
unsafe impl Sync for Callback {}
impl Drop for Callback { fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) } } }
struct NamespaceObserver(Observer);
unsafe impl Send for NamespaceObserver {}
unsafe impl Sync for NamespaceObserver {}
impl Drop for NamespaceObserver { fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) } } }
struct Entry { id: u64, namespace: String, callback: Arc<Callback> }
#[derive(Default)]
struct State {
    listeners: Vec<Entry>,
    namespaces: BTreeMap<String, (Arc<NamespaceObserver>, i32)>,
}
static LOCK: ReentrantMutex<()> = ReentrantMutex::new(());
static STATE: Lazy<Mutex<State>> = Lazy::new(|| Mutex::new(State::default()));
fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|error| error.into_inner())
}

unsafe fn increment(namespace: &str, context: *mut c_void, register: Register, error: ErrorSink) -> bool {
    {
        let mut state = state();
        if let Some((_, count)) = state.namespaces.get_mut(namespace) {
            *count = count.wrapping_add(1);
            return true;
        }
    }
    let mut observer = std::mem::MaybeUninit::uninit();
    if !register(context, View::of(namespace), observer.as_mut_ptr(), error) { return false; }
    let previous = state().namespaces.insert(namespace.to_owned(),
        (Arc::new(NamespaceObserver(observer.assume_init())), 1));
    drop(previous);
    true
}
unsafe fn decrement(namespace: &str, error: ErrorSink) -> bool {
    let observer = {
        let mut state = state();
        match state.namespaces.get_mut(namespace) {
            None => return true,
            Some((_, count)) if *count > 1 => { *count -= 1; return true; }
            Some((observer, _)) => observer.clone(),
        }
    };
    if !(observer.0.unregister)(observer.0.context, error) { return false; }
    let removed = state().namespaces.remove(namespace);
    drop(removed);
    true
}

/// Borrowed callbacks are retained on insertion. Java's partial changes on error are retained:
/// add puts the listener before incrementNamespace; move decrements before replacement.
/// # Safety
/// Views and the error sink are valid for this call. Callback lifetime functions must retain
/// resident, thread-safe code/data. `register` initializes its owned output only on success.
#[no_mangle]
pub unsafe extern "C" fn native_device_config_add_listener(id: u64, namespace: View,
    callback: Listener, context: *mut c_void, register: Register, error: ErrorSink) -> bool {
    let namespace = namespace.text();
    let _lock = LOCK.lock();
    let old = state().listeners.iter().find(|entry| entry.id == id)
        .map(|entry| entry.namespace.clone());
    if let Some(old) = &old {
        if old != namespace && !decrement(old, error) { return false; }
    }
    (callback.retain)(callback.context);
    let replacement = Entry { id, namespace: namespace.to_owned(), callback: Arc::new(Callback(callback)) };
    let previous = {
        let mut state = state();
        if let Some(index) = state.listeners.iter().position(|entry| entry.id == id) {
            Some(std::mem::replace(&mut state.listeners[index], replacement))
        } else {
            state.listeners.push(replacement);
            None
        }
    };
    drop(previous);
    old.as_deref() == Some(namespace) || increment(namespace, context, register, error)
}

/// # Safety
/// The error sink is valid until return and does not unwind through this C boundary.
#[no_mangle]
pub unsafe extern "C" fn native_device_config_remove_listener(id: u64, error: ErrorSink) -> bool {
    let _lock = LOCK.lock();
    let namespace = state().listeners.iter().find(|entry| entry.id == id)
        .map(|entry| entry.namespace.clone());
    if let Some(namespace) = namespace {
        if !decrement(&namespace, error) { return false; }
        let removed = {
            let mut state = state();
            state.listeners.iter().position(|entry| entry.id == id).map(|index| state.listeners.remove(index))
        };
        drop(removed);
    }
    true
}

/// Properties have already been reread before taking sLock. Iterate the live table (not a
/// snapshot); an inline Executor may reenter add/remove while the recursive monitor is held.
/// # Safety
/// Properties, their views and the error sink remain valid until all synchronous calls return.
#[no_mangle]
pub unsafe extern "C" fn native_device_config_dispatch(properties: *const Properties, error: ErrorSink) -> bool {
    let namespace = (*properties).namespace.text();
    let _lock = LOCK.lock();
    let mut index = 0;
    loop {
        let callback = {
            let state = state();
            let Some(entry) = state.listeners.get(index) else { break; };
            (entry.namespace == namespace).then(|| entry.callback.clone())
        };
        if let Some(callback) = callback {
            if !(callback.0.execute)(callback.0.context, properties, error) { return false; }
        }
        index += 1;
    }
    true
}
