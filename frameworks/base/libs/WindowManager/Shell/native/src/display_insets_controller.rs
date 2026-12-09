// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/DisplayInsetsController.java
// Copyright (C) 2021 The Android Open Source Project

//! Original DisplayInsetsController, its PerDisplay objects and five callbacks.
use crate::sorted_map::SortedMap;
use crate::{display_controller::{DisplayController, OnDisplaysChangedListener},
    handler_executor::{HandlerExecutor, Runnable}, shell_init::ShellInit};
use native_application_abi::{Reference, SourceBinding};
use native_display_window_insets_sdk::{Callbacks, Component, Controller, ControlArray, ControlArrayLoan, StatsToken};
use native_handler_runtime::CallbackFailure;
use native_insets_state_sdk::InsetsState;
use native_window_manager_service_sdk::WindowManagerService;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};
const TAG: &str = "DisplayInsetsController";
const CLASS: &str = "com.android.wm.shell.common.DisplayInsetsController$PerDisplay$DisplayWindowInsetsControllerImpl";
const REMOTE_CONTROLLER_PHASE: i32 = 25;
/// Original OnInsetsChangedListener defaults, overriden by actual consumers.
pub trait OnInsetsChangedListener: Send + Sync {
    /// Original nullable same ComponentName and requested-visible mask.
    fn top_focused_window_changed(&self, _component: Option<&Component>, _types: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original nullable same mutable InsetsState allocation.
    fn insets_changed(&self, _state: Option<&InsetsState>) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original nullable same state and active-control array.
    fn insets_control_changed(&self, _state: Option<&InsetsState>, _controls: Option<&ControlArray>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original nullable same request token.
    fn show_insets(&self, _types: i32, _from_ime: bool, _token: Option<&StatsToken>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original nullable same request token.
    fn hide_insets(&self, _types: i32, _from_ime: bool, _token: Option<&StatsToken>)
        -> Result<(), CallbackFailure> { Ok(()) }
}
type ListenerSnapshot = Arc<Vec<Arc<dyn OnInsetsChangedListener>>>;
/// Original Shell component; the original SparseArrays remain distinct fields.
pub struct DisplayInsetsController {
    service: Option<WindowManagerService>,
    display: Arc<DisplayController>,
    executor: Arc<HandlerExecutor>,
    per_display: Mutex<SortedMap<i32, Arc<PerDisplay>>>,
    listeners: Mutex<SortedMap<i32, ListenerSnapshot>>,
    source: SourceBinding,
    self_reference: Weak<Self>,
    display_listener: Arc<DisplayListener>,
}
// Inward component binding avoids DisplayController -> listener -> controller ->
// DisplayController becoming an unreclaimable Arc cycle. External Binder calls
// and accepted Runnables hold the same whole Application/component graph.
struct DisplayListener { enclosing: Weak<DisplayInsetsController> }
impl OnDisplaysChangedListener for DisplayListener {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.enclosing.upgrade().ok_or_else(retired)?.on_display_added(id)
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        self.enclosing.upgrade().ok_or_else(retired)?.on_display_removed(id)
    }
}
struct PerDisplay { id: i32, enclosing: Weak<DisplayInsetsController>, controller: Mutex<Option<Controller>> }
struct ControllerImpl { per_display: Weak<PerDisplay> }
// Drop the original PerDisplay before the enclosing graph; the separate Frame
// source lease keeps foreign release code resident through the return.
struct PerDisplayRoot { per_display: Arc<PerDisplay>, enclosing: Arc<DisplayInsetsController> }
impl DisplayInsetsController {
    /// Original assignments followed by this::onInit registration.
    pub fn new(service: Option<WindowManagerService>, shell_init: &ShellInit,
        display: Arc<DisplayController>, executor: Arc<HandlerExecutor>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same| Self { service, display, executor,
            per_display: Mutex::new(SortedMap::default()), listeners: Mutex::new(SortedMap::default()),
            source, self_reference: same.clone(), display_listener: Arc::new(DisplayListener { enclosing: same.clone() }) });
        let same = owner.clone();
        shell_init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?;
        Ok(owner)
    }
    fn on_init(&self) -> Result<(), CallbackFailure> {
        self.display.add_display_window_listener(self.display_listener.clone())
    }
    /// Original creates the COW list before contains; no initial-state replay.
    pub fn add_insets_changed_listener(&self, id: i32, listener: Arc<dyn OnInsetsChangedListener>) {
        let retired = {
            let mut map = lock(&self.listeners);
            let current = map.get_or_insert_with(id, || Arc::new(Vec::new()));
            if current.iter().any(|value| same_listener(value, &listener)) { return; }
            let mut next = (**current).clone(); next.push(listener);
            std::mem::replace(current, Arc::new(next))
        };
        drop(retired);
    }
    /// Original removes first equal listener and retains an existing empty list.
    pub fn remove_insets_changed_listener(&self, id: i32, listener: &Arc<dyn OnInsetsChangedListener>) {
        let retired = {
            let mut map = lock(&self.listeners);
            let Some(current) = map.get_mut(&id) else { return; };
            let Some(index) = current.iter().position(|value| same_listener(value, listener)) else { return; };
            let mut next = (**current).clone(); next.remove(index);
            std::mem::replace(current, Arc::new(next))
        };
        drop(retired);
    }
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        // Java PerDisplay initializes its Stub before assigning mDisplayId.
        let pd = Arc::new(PerDisplay { id, enclosing: self.self_reference.clone(), controller: Mutex::new(None) });
        let object = Arc::new(ControllerImpl { per_display: Arc::downgrade(&pd) });
        let controller = unsafe { Controller::new(Callbacks {
            object: Reference::from_raw_parts(Arc::into_raw(object).cast(), retain_impl, release_impl),
            class_name: CLASS.as_ptr(), class_name_length: CLASS.len(), root: root_impl,
            focused, changed, control_changed, show, hide }, &self.source) }?;
        *lock(&pd.controller) = Some(controller);
        pd.set_registered(true)?;
        let retired = lock(&self.per_display).insert(id, pd); drop(retired);
        Ok(())
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        let pd = lock(&self.per_display).get(&id).cloned();
        let Some(pd) = pd else { return Ok(()); };
        pd.set_registered(false)?;
        let retired = lock(&self.per_display).remove(&id); drop(retired);
        Ok(())
    }
}
impl PerDisplay {
    fn root(&self, same: Arc<Self>) -> Result<PerDisplayRoot, CallbackFailure> {
        Ok(PerDisplayRoot { per_display: same, enclosing: self.enclosing.upgrade().ok_or_else(retired)? })
    }
    fn set_registered(&self, registered: bool) -> Result<(), CallbackFailure> {
        let owner = self.enclosing.upgrade().ok_or_else(retired)?;
        let service = owner.service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = if registered { lock(&self.controller).clone() } else { None };
        match service.set_display_window_insets_controller(self.id, controller.as_ref()) {
            Ok(()) => Ok(()),
            Err(failure) if failure.remote_exception => {
                let action = if registered { "Unable to set insets controller on display " }
                    else { "Unable to remove insets controller on display " };
                native_log_output::warning_nullable(native_log_output::SYSTEM,
                    Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                    Some(&format!("{action}{}", self.id).encode_utf16().collect::<Vec<_>>())).map(|_| ())
            }
            Err(failure) => Err(failure.original),
        }
    }
    fn dispatch(&self, owner: &DisplayInsetsController, event: Event) -> Result<(), CallbackFailure> {
        // The COW iterator snapshot is taken after the original get/null branch,
        // updateDisplayInsets and ImeTracker call, not on Binder callback entry.
        let list_exists = lock(&owner.listeners).contains_key(&self.id);
        if !list_exists {
            return match &event { Event::Show(_, _, token) | Event::Hide(_, _, token) =>
                native_display_window_insets_sdk::on_failed(token.as_ref(), REMOTE_CONTROLLER_PHASE), _ => Ok(()) };
        }
        match &event {
            Event::Changed(state) => owner.display.update_display_insets(self.id, state.clone())?,
            Event::Show(_, _, token) | Event::Hide(_, _, token) =>
                native_display_window_insets_sdk::on_progress(token.as_ref(), REMOTE_CONTROLLER_PHASE)?,
            _ => (),
        }
        let listeners = lock(&owner.listeners).get(&self.id).cloned().expect("original existing COW list is retained");
        for listener in listeners.iter() { match &event {
            Event::Focused(component, types) => listener.top_focused_window_changed(component.as_ref(), *types)?,
            Event::Changed(state) => listener.insets_changed(state.as_ref())?,
            Event::ControlChanged(state, controls) => listener.insets_control_changed(state.as_ref(), controls.as_ref())?,
            Event::Show(types, from_ime, token) => listener.show_insets(*types, *from_ime, token.as_ref())?,
            Event::Hide(types, from_ime, token) => listener.hide_insets(*types, *from_ime, token.as_ref())?,
        }}
        Ok(())
    }
}
#[derive(Clone)]
enum Event { Focused(Option<Component>, i32), Changed(Option<InsetsState>),
    ControlChanged(Option<InsetsState>, Option<ControlArray>),
    Show(i32, bool, Option<StatsToken>), Hide(i32, bool, Option<StatsToken>) }
unsafe fn enqueue(object: *const c_void, event: Event) -> Result<(), CallbackFailure> {
    let pd = (*object.cast::<ControllerImpl>()).per_display.upgrade().ok_or_else(retired)?;
    let root = pd.root(pd.clone())?;
    let executor = root.enclosing.executor.clone();
    executor.execute(Runnable::new(move || root.per_display.dispatch(&root.enclosing, event.clone())))
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_impl(object: *const c_void) { Arc::increment_strong_count(object.cast::<ControllerImpl>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_impl(object: *const c_void) { drop(Arc::from_raw(object.cast::<ControllerImpl>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(object: *const c_void) { Arc::increment_strong_count(object.cast::<PerDisplayRoot>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(object: *const c_void) { drop(Arc::from_raw(object.cast::<PerDisplayRoot>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_impl(object: *const c_void, output: *mut Reference) -> *mut c_void {
    complete((|| { let pd = (*object.cast::<ControllerImpl>()).per_display.upgrade().ok_or_else(retired)?;
        let root = pd.root(pd.clone())?;
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(root)).cast(), retain_root, release_root) }); Ok(()) })())
}
// API: M:android.view.IDisplayWindowInsetsController#topFocusedWindowChanged(android.content.ComponentName,int)
unsafe extern "C" fn focused(object: *const c_void, component: *const Reference, types: i32) -> *mut c_void {
    complete(enqueue(object, Event::Focused(component.as_ref().map(|value| Component::from_borrowed_reference(value)), types)))
}
// API: M:android.view.IDisplayWindowInsetsController#insetsChanged(android.view.InsetsState)
unsafe extern "C" fn changed(object: *const c_void, state: *const Reference) -> *mut c_void {
    complete(enqueue(object, Event::Changed(state.as_ref().map(|state| InsetsState::from_borrowed_reference(state)))))
}
// API: M:android.view.IDisplayWindowInsetsController#insetsControlChanged(android.view.InsetsState,android.view.InsetsSourceControl[])
unsafe extern "C" fn control_changed(object: *const c_void, state: *const Reference, controls: *const ControlArrayLoan) -> *mut c_void {
    complete(enqueue(object, Event::ControlChanged(state.as_ref().map(|state| InsetsState::from_borrowed_reference(state)),
        controls.as_ref().map(|value| ControlArray::from_borrowed_loan(value)))))
}
// API: M:android.view.IDisplayWindowInsetsController#showInsets(int,boolean,android.view.inputmethod.ImeTracker.Token)
unsafe extern "C" fn show(object: *const c_void, types: i32, from_ime: bool, token: *const Reference) -> *mut c_void {
    complete(enqueue(object, Event::Show(types, from_ime, token.as_ref().map(|value| StatsToken::from_borrowed_reference(value)))))
}
// API: M:android.view.IDisplayWindowInsetsController#hideInsets(int,boolean,android.view.inputmethod.ImeTracker.Token)
unsafe extern "C" fn hide(object: *const c_void, types: i32, from_ime: bool, token: *const Reference) -> *mut c_void {
    complete(enqueue(object, Event::Hide(types, from_ime, token.as_ref().map(|value| StatsToken::from_borrowed_reference(value)))))
}
fn same_listener(left: &Arc<dyn OnInsetsChangedListener>, right: &Arc<dyn OnInsetsChangedListener>) -> bool {
    std::ptr::eq(Arc::as_ptr(left).cast::<()>(), Arc::as_ptr(right).cast::<()>())
}
fn complete(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
    "DisplayInsetsController original enclosing component retired")) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
