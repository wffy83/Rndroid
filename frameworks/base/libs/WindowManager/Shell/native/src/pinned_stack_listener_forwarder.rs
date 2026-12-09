// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PinnedStackListenerForwarder.java
// Copyright (C) 2019 The Android Open Source Project

//! Original PinnedStackListenerForwarder, shared by PiP/Bubbles on one actual executor.
use crate::handler_executor::{HandlerExecutor, Runnable};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_pinned_task_listener_sdk::{Listener, ListenerCallbacks};
use native_window_manager_service_sdk::{get_window_manager_service, CallFailure};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};

/// Original callback class's empty default methods, not a substitute for an
/// override/registered listener. All original callbacks use the same executor.
pub trait PinnedTaskListener: Send + Sync {
    /// Original no-op base method.
    fn on_movement_bounds_changed(&self, _from_ime: bool) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original no-op base method; Bubble/PiP supply their real overrides.
    fn on_ime_visibility_changed(&self, _visible: bool, _height: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original no-op base method, with nullable original ComponentName reference.
    fn on_activity_hidden(&self, _component: Option<&Reference>) -> Result<(), CallbackFailure> { Ok(()) }
}
struct Fields { listeners: Vec<Arc<dyn PinnedTaskListener>>, modifications: i32 }
struct Callback { enclosing: Weak<PinnedStackListenerForwarder> }
#[derive(Clone)]
enum Event { Movement(bool), Ime(bool, i32), Hidden(Option<SharedReference>) }

/// Same forwarder class fields; its own listener's backedge is inward, while
/// the issued Binder/accepted Runnable roots this same component at publication.
pub struct PinnedStackListenerForwarder {
    // Original mListenerImpl initializer precedes mMainExecutor body assignment.
    listener: OnceCell<Listener>,
    executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
    // LAST: original allocating image survives all fields/release calls above.
    source: SourceBinding,
}
impl PinnedStackListenerForwarder {
    /// Original subclass -> executor assignment -> empty listener list.
    pub fn new(executor: Arc<HandlerExecutor>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { listener: OnceCell::new(), executor,
            fields: Mutex::new(Fields { listeners: Vec::new(), modifications: 0 }), source });
        let callback = Callback { enclosing: Arc::downgrade(&owner) };
        let callbacks = ListenerCallbacks { object: callback_reference(Arc::new(callback)),
            class_name: CLASS_NAME.as_ptr(), class_name_length: CLASS_NAME.len(),
            movement, ime, hidden };
        let listener = unsafe { Listener::new(callbacks, &owner.source) }?;
        assert!(owner.listener.set(listener).is_ok(), "original final Pinned listener initialized once");
        Ok(owner)
    }
    /// Original ArrayList.add, including modification count, before registration.
    pub fn add_listener(&self, listener: Arc<dyn PinnedTaskListener>) {
        let mut fields = lock(&self.fields);
        fields.listeners.push(listener);
        fields.modifications = fields.modifications.wrapping_add(1);
    }
    /// Original remove first identical listener; no unregister is invented.
    pub fn remove_listener(&self, listener: &Arc<dyn PinnedTaskListener>) {
        let retired = {
            let mut fields = lock(&self.fields);
            fields.listeners.iter().position(|existing|
                std::ptr::eq(Arc::as_ptr(existing).cast::<()>(), Arc::as_ptr(listener).cast::<()>())).map(|index| {
                fields.modifications = fields.modifications.wrapping_add(1);
                fields.listeners.remove(index)
            })
        };
        drop(retired);
    }
    /// Original same WMG getWindowManagerService and real register Binder call.
    /// Absent service is the original null receiver failure, not optional success.
    pub fn register(&self, display: i32) -> Result<(), CallFailure> {
        let service = get_window_manager_service().map_err(call_failure)?
            .ok_or_else(|| call_failure(native_throwable_sdk::null_pointer_failure()))?;
        service.register_pinned_task_listener(display, self.listener.get())
    }
    fn accept(self: &Arc<Self>, event: Event) -> Result<(), CallbackFailure> {
        // The lambda escapes only at this actual invocation. Its strong original
        // forwarder edge is not stored back in a resident self field.
        let same = self.clone();
        let source = self.source.clone();
        self.executor.execute(Runnable::new_inward(move || same.dispatch(event.clone()),
            move || source.rooted_shared().ok_or_else(retired)))
    }
    fn dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let expected = lock(&self.fields).modifications;
        let mut cursor = 0;
        loop {
            // ArrayList.Itr.hasNext reads live size. next checks modCount only
            // when a next element is requested; callbacks execute outside lock.
            let listener = {
                let fields = lock(&self.fields);
                if cursor == fields.listeners.len() { return Ok(()); }
                if fields.modifications != expected { return Err(native_throwable_sdk::concurrent_modification_failure()); }
                fields.listeners.get(cursor).cloned()
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
            };
            cursor += 1;
            match &event {
                Event::Movement(from_ime) => listener.on_movement_bounds_changed(*from_ime)?,
                Event::Ime(visible, height) => listener.on_ime_visibility_changed(*visible, *height)?,
                Event::Hidden(component) => listener.on_activity_hidden(component.as_ref().map(SharedReference::as_reference))?,
            }
        }
    }
}
const CLASS_NAME: &str = "com.android.wm.shell.pip.PinnedStackListenerForwarder$PinnedTaskListenerImpl";
fn callback_reference(value: Arc<Callback>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) }
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Callback>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Callback>())); }
unsafe fn invoke(data: *const c_void, event: Event) -> *mut c_void {
    let result = (*data.cast::<Callback>()).enclosing.upgrade().ok_or_else(retired)
        .and_then(|same| same.accept(event));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.view.IPinnedTaskListener#onMovementBoundsChanged(boolean)
unsafe extern "C" fn movement(data: *const c_void, from_ime: bool) -> *mut c_void {
    invoke(data, Event::Movement(from_ime))
}
// API: M:android.view.IPinnedTaskListener#onImeVisibilityChanged(boolean,int)
unsafe extern "C" fn ime(data: *const c_void, visible: bool, height: i32) -> *mut c_void {
    invoke(data, Event::Ime(visible, height))
}
// API: M:android.view.IPinnedTaskListener#onActivityHidden(android.content.ComponentName)
unsafe extern "C" fn hidden(data: *const c_void, component: *const Reference) -> *mut c_void {
    invoke(data, Event::Hidden(component.as_ref().map(|value| SharedReference::from_owned(value.clone()))))
}
fn call_failure(original: CallbackFailure) -> CallFailure {
    CallFailure { remote_exception: native_binder_failure_sdk::is_remote_callback_failure(&original), original }
}
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::BrokenPipe, "original Pinned forwarder source/owner was retired")) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
