// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/DisplayChangeController.java
// Copyright (C) 2019 The Android Open Source Project

//! Original DisplayChangeController construction, init registration and same-
//! executor dispatch. It is not the DisplayController layout/rotation owner.
use crate::{handler_executor::{HandlerExecutor, Runnable}, shell_init::ShellInit};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_display_change_sdk::{Callback, Controller, ControllerCallbacks,
    DisplayAreaInfo, WindowContainerTransaction};
use native_handler_runtime::CallbackFailure;
use native_window_manager_service_sdk::WindowManagerService;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};

const TAG: &str = "DisplayChangeController";
const CLASS: &str = "com.android.wm.shell.common.DisplayChangeController$DisplayChangeWindowControllerImpl";
/// Actual original listener object. Implementations mutate this SAME transaction.
pub trait OnDisplayChangingListener: Send + Sync {
    /// Called in original CopyOnWriteArrayList snapshot order on Shell main executor.
    fn on_display_change(&self, id: i32, from: i32, to: i32, info: Option<&DisplayAreaInfo>,
        transaction: &WindowContainerTransaction) -> Result<(), CallbackFailure>;
}
/// Same original controller fields; stored callbacks have weak inward backedges.
pub struct DisplayChangeController {
    main_executor: Arc<HandlerExecutor>,
    service: Option<WindowManagerService>,
    controller: Mutex<Option<Controller>>,
    listeners: Mutex<Arc<Vec<Arc<dyn OnDisplayChangingListener>>>>,
    source: SourceBinding,
}
struct ControllerImpl { enclosing: Weak<DisplayChangeController> }
impl DisplayChangeController {
    /// Original ctor creates the Binder subclass before adding this::onInit.
    pub fn new(service: Option<WindowManagerService>, shell_init: &ShellInit,
        main_executor: Arc<HandlerExecutor>, source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { main_executor, service, controller: Mutex::new(None),
            listeners: Mutex::new(Arc::new(Vec::new())), source });
        let callback = Arc::new(ControllerImpl { enclosing: Arc::downgrade(&owner) });
        let callbacks = ControllerCallbacks { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(callback).cast(), retain_impl, release_impl )) },
            class_name: CLASS.as_ptr(), class_name_length: CLASS.len(), on_display_change: on_change };
        let controller = Controller::new(callbacks, &owner.source)?;
        *lock(&owner.controller) = Some(controller);
        // Original this::onInit belongs to the already-appended callback even
        // if addInitCallback's later log fails. This owner does not hold ShellInit.
        let registered = owner.clone();
        shell_init.add_init_callback(Runnable::new(move || registered.on_init()), TAG)?;
        Ok(owner)
    }
    fn on_init(&self) -> Result<(), CallbackFailure> {
        let service = self.service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = lock(&self.controller).clone().expect("original constructor committed controller");
        match service.set_display_change_window_controller(Some(&controller)) {
            Ok(()) => Ok(()),
            Err(failure) if failure.remote_exception => Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Unable to register rotation controller".encode_utf16().collect::<Vec<_>>()))),
            Err(failure) => Err(failure.original),
        }
    }
    /// Original COW append accepts duplicates; listener is the same allocation.
    pub fn add_display_change_listener(&self, listener: Arc<dyn OnDisplayChangingListener>) {
        let retired = {
            let mut fields = lock(&self.listeners);
            let mut next = (**fields).clone();
            next.push(listener);
            std::mem::replace(&mut *fields, Arc::new(next))
        };
        drop(retired);
    }
    /// Original identity-equal concrete listeners: remove first match, not all duplicates.
    pub fn remove_display_change_listener(&self, listener: &Arc<dyn OnDisplayChangingListener>) {
        let retired = {
            let mut fields = lock(&self.listeners);
            let Some(index) = fields.iter().position(|current| std::ptr::eq(
                Arc::as_ptr(current).cast::<()>(), Arc::as_ptr(listener).cast::<()>())) else { return; };
            let mut next = (**fields).clone();
            next.remove(index);
            std::mem::replace(&mut *fields, Arc::new(next))
        };
        drop(retired);
    }
    /// COW snapshot is captured at iterator creation, preserving concurrent edits.
    pub fn dispatch_on_display_change(&self, transaction: &WindowContainerTransaction,
        id: i32, from: i32, to: i32, info: Option<&DisplayAreaInfo>) -> Result<(), CallbackFailure> {
        let listeners = lock(&self.listeners).clone();
        for listener in listeners.iter() { listener.on_display_change(id, from, to, info, transaction)?; }
        Ok(())
    }
    fn on_display_change(&self, id: i32, from: i32, to: i32, info: Option<DisplayAreaInfo>,
        callback: Option<Callback>) -> Result<(), CallbackFailure> {
        // Construction takes place on the original Shell execution thread,
        // before listeners and BEFORE the nullable callback dereference.
        let transaction = WindowContainerTransaction::new()?;
        self.dispatch_on_display_change(&transaction, id, from, to, info.as_ref())?;
        let callback = callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match callback.continue_display_change(Some(&transaction)) {
            Ok(()) => Ok(()),
            Err(failure) if failure.remote_exception => {
                let readout = native_throwable_sdk::borrowed_readout(&failure.original)
                    .ok_or_else(|| failure.original.clone())?;
                unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
                    &TAG.encode_utf16().collect::<Vec<_>>(),
                    &"Failed to continue handling display change".encode_utf16().collect::<Vec<_>>(),
                    readout) }.map(|_| ())
            }
            Err(failure) => Err(failure.original),
        }
    }
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_impl(object: *const c_void) { Arc::increment_strong_count(object.cast::<ControllerImpl>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_impl(object: *const c_void) { drop(Arc::from_raw(object.cast::<ControllerImpl>())); }
// API: M:android.view.IDisplayChangeWindowController#onDisplayChange(int,int,int,android.window.DisplayAreaInfo,android.view.IDisplayChangeWindowCallback)
unsafe extern "C" fn on_change(object: *const c_void, id: i32, from: i32, to: i32,
    info: *const Reference, callback: *const Reference) -> *mut c_void {
    let result: Result<(), CallbackFailure> = (|| {
        let owner = (*object.cast::<ControllerImpl>()).enclosing.upgrade().ok_or_else(retired)?;
        let info = info.as_ref().map(|info| DisplayAreaInfo::from_borrowed_reference(info));
        let callback = callback.as_ref().map(|callback| Callback::from_borrowed_reference(callback));
        let same = owner.clone();
        // HandlerExecutor acquires the exact whole Application before immediate
        // invocation/acceptance. Frame's Binder source encloses this callback.
        owner.main_executor.execute(Runnable::new(move ||
            same.on_display_change(id, from, to, info.clone(), callback.clone())))
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "DisplayChange original enclosing Application/controller retired"))
}
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
