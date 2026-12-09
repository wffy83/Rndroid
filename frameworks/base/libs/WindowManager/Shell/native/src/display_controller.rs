// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/DisplayController.java
// Copyright (C) 2019 The Android Open Source Project

//! Original DisplayController register/records and six Shell-thread callbacks.
use crate::sorted_map::SortedMap;
use crate::{display_change_controller::{DisplayChangeController, OnDisplayChangingListener},
    display_layout::DisplayLayout, handler_executor::{HandlerExecutor, Runnable}, shell_init::ShellInit};
use native_application_abi::{Reference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_array_set_sdk::{ArraySet, RectCollection};
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_display_client::Display;
use native_display_change_sdk::WindowContainerTransaction;
use native_display_window_listener_sdk::{Listener, ListenerCallbacks};
use native_handler_runtime::CallbackFailure;
use native_insets_state_sdk::InsetsState;
use native_monitor_client::Monitor;
use native_window_manager_service_sdk::WindowManagerService;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};
const TAG: &str = "DisplayController";
const CLASS: &str = "com.android.wm.shell.common.DisplayController$DisplayWindowListenerImpl";
/// Original OnDisplaysChangedListener defaults; real consumers override reached methods.
pub trait OnDisplaysChangedListener: Send + Sync {
    /// Original added callback.
    fn on_display_added(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original nullable same Configuration callback.
    fn on_display_configuration_changed(&self, _id: i32, _configuration: Option<&Configuration>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original removed callback.
    fn on_display_removed(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original fixed-rotation start.
    fn on_fixed_rotation_started(&self, _id: i32, _rotation: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original fixed-rotation finish.
    fn on_fixed_rotation_finished(&self, _id: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Same original sets, created by the accepted Shell runnable.
    fn on_keep_clear_areas_changed(&self, _id: i32, _restricted: &ArraySet, _unrestricted: &ArraySet)
        -> Result<(), CallbackFailure> { Ok(()) }
}
struct RecordFields { context: Option<Context>, layout: Option<Arc<DisplayLayout>>, insets: Option<InsetsState> }
struct DisplayRecord { fields: Mutex<RecordFields> }
impl DisplayRecord {
    fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { fields: Mutex::new(RecordFields { context: None,
            layout: None, insets: Some(InsetsState::new()?) }) }))
    }
    fn set_layout(&self, context: Context, layout: Arc<DisplayLayout>) -> Result<(), CallbackFailure> {
        let (old_context, old_layout, insets) = {
            let mut fields = lock(&self.fields);
            (fields.context.replace(context.clone()), fields.layout.replace(layout.clone()), fields.insets.clone())
        };
        drop(old_context); drop(old_layout);
        // Commit precedes getResources and setInsets; no foreign call under a Rust field borrow.
        layout.set_insets(&crate::display_layout::context_resources(&context)?, insets)
    }
    fn set_insets(&self, insets: Option<InsetsState>) -> Result<(), CallbackFailure> {
        let (old, context, layout) = {
            let mut fields = lock(&self.fields);
            (std::mem::replace(&mut fields.insets, insets.clone()), fields.context.clone(), fields.layout.clone())
        };
        drop(old);
        let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        layout.set_insets(&crate::display_layout::context_resources(&context)?, insets)
    }
}
struct Fields { displays: SortedMap<i32, Arc<DisplayRecord>>, listeners: Vec<Arc<dyn OnDisplaysChangedListener>> }
/// Original SparseArray/list monitor; inward Context does not retain the enclosing APP.
pub struct DisplayController {
    context: InwardApplicationContext,
    service: Option<WindowManagerService>,
    change: Arc<DisplayChangeController>,
    listener: Mutex<Option<Listener>>,
    main_executor: Arc<HandlerExecutor>,
    monitor: Monitor,
    fields: Mutex<Fields>,
    source: SourceBinding,
}
struct ListenerImpl { enclosing: Weak<DisplayController> }
impl DisplayController {
    /// Original ChangeController registration precedes this Stub and this::onInit.
    pub fn new(context: InwardApplicationContext, service: Option<WindowManagerService>,
        shell_init: &ShellInit, main_executor: Arc<HandlerExecutor>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let change = DisplayChangeController::new(service.clone(), shell_init, main_executor.clone(), source.clone())?;
        let owner = Arc::new(Self { context, service, change, listener: Mutex::new(None), main_executor,
            monitor: Monitor::new(), fields: Mutex::new(Fields { displays: SortedMap::default(), listeners: Vec::new() }), source });
        let object = Arc::new(ListenerImpl { enclosing: Arc::downgrade(&owner) });
        let listener = unsafe { Listener::new(ListenerCallbacks {
            object: Reference::from_raw_parts(Arc::into_raw(object).cast(), retain, release),
            class_name: CLASS.as_ptr(), class_name_length: CLASS.len(), added, changed, removed,
            fixed_started, fixed_finished, keep_clear }, &owner.source) }?;
        *lock(&owner.listener) = Some(listener);
        let same = owner.clone();
        shell_init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?;
        Ok(owner)
    }
    fn on_init(&self) -> Result<(), CallbackFailure> {
        let service = self.service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let listener = lock(&self.listener).clone().expect("constructor committed display listener");
        let ids = match service.register_display_window_listener(Some(&listener)) {
            Ok(ids) => ids,
            Err(failure) if failure.remote_exception => return Err(native_throwable_sdk::runtime_exception_message(
                Some(&"Unable to register display controller".encode_utf16().collect::<Vec<_>>()))),
            Err(failure) => return Err(failure.original),
        };
        for id in ids.ok_or_else(native_throwable_sdk::null_pointer_failure)? { self.on_display_added(id)?; }
        Ok(())
    }
    /// Original same cached DisplayManager at each getDisplay call.
    pub fn get_display(&self, id: i32) -> Result<Option<Display>, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        context.display_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_display(id)
    }
    /// Same layout allocation, absent when no record exists.
    pub fn get_display_layout(&self, id: i32) -> Option<Arc<DisplayLayout>> {
        let record = lock(&self.fields).displays.get(&id).cloned()?;
        let fields = lock(&record.fields);
        fields.layout.clone()
    }
    /// Same Context allocation belonging to this display record.
    pub fn get_display_context(&self, id: i32) -> Option<Context> {
        let record = lock(&self.fields).displays.get(&id).cloned()?;
        let fields = lock(&record.fields);
        fields.context.clone()
    }
    /// Same mutable record InsetsState.
    pub fn get_insets_state(&self, id: i32) -> Option<InsetsState> {
        let record = lock(&self.fields).displays.get(&id).cloned()?;
        let fields = lock(&record.fields);
        fields.insets.clone()
    }
    /// Dispatches a WM-requested rotation with the same display record and accumulated WCT.
    pub(crate) fn on_display_rotate_requested(&self, transaction: &WindowContainerTransaction,
        id: i32, from: i32, to: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let record = lock(&self.fields).displays.get(&id).cloned();
        let Some(record) = record else {
            native_log_output::warning(native_log_output::SYSTEM, TAG, "Skipping Display rotate on non-added display.");
            return Ok(());
        };
        let (context, layout) = {
            let fields = lock(&record.fields);
            (fields.context.clone(), fields.layout.clone())
        };
        if let Some(layout) = layout {
            let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            layout.rotate_to(&crate::display_layout::context_resources(&context)?, to)?;
        }
        self.change.dispatch_on_display_change(transaction, id, from, to, None)
    }
    /// Original missing-record branch and state-before-recalc commit.
    pub fn update_display_insets(&self, id: i32, insets: Option<InsetsState>) -> Result<(), CallbackFailure> {
        let record = lock(&self.fields).displays.get(&id).cloned();
        if let Some(record) = record { record.set_insets(insets)?; }
        Ok(())
    }
    /// Append after identity check, then LIVE ascending SparseArray notifications.
    pub fn add_display_window_listener(&self, listener: Arc<dyn OnDisplaysChangedListener>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        {
            let mut fields = lock(&self.fields);
            if fields.listeners.iter().any(|current| same_listener(current, &listener)) { return Ok(()); }
            fields.listeners.push(listener.clone());
        }
        let mut index = 0;
        loop {
            let id = lock(&self.fields).displays.keys().nth(index).copied();
            let Some(id) = id else { break; };
            listener.on_display_added(id)?; index += 1;
        }
        Ok(())
    }
    /// Original first identity match, releasing outside the short field borrow.
    pub fn remove_display_window_listener(&self, listener: &Arc<dyn OnDisplaysChangedListener>) {
        let _monitor = self.monitor.enter();
        let retired = {
            let mut fields = lock(&self.fields);
            fields.listeners.iter().position(|current| same_listener(current, listener)).map(|i| fields.listeners.remove(i))
        };
        drop(retired);
    }
    /// Same original DisplayChange listener owner.
    pub fn add_display_changing_controller(&self, listener: Arc<dyn OnDisplayChangingListener>) {
        self.change.add_display_change_listener(listener);
    }
    /// Same original COW first-match removal.
    pub fn remove_display_changing_controller(&self, listener: &Arc<dyn OnDisplayChangingListener>) {
        self.change.remove_display_change_listener(listener);
    }
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if lock(&self.fields).displays.contains_key(&id) { return Ok(()); }
        let Some(display) = self.get_display(id)? else { return Ok(()); };
        let context = self.per_display_context(id, &display)?;
        let record = DisplayRecord::new()?;
        record.set_layout(context.clone(), Arc::new(DisplayLayout::new(&context, &display)?))?;
        let retired = lock(&self.fields).displays.insert(id, record); drop(retired);
        self.forward(|listener| listener.on_display_added(id))
    }
    fn per_display_context(&self, id: i32, display: &Display) -> Result<Context, CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        if id == 0 { Ok(context) } else {
            context.create_display_context(Some(display)).map_err(native_context_sdk::Error::into_callback_failure)
        }
    }
    fn on_display_changed(&self, id: i32, configuration: Option<&Configuration>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let record = lock(&self.fields).displays.get(&id).cloned();
        let Some(record) = record else { return warning("Skipping Display Configuration change on non-added display."); };
        let Some(display) = self.get_display(id)? else {
            return warning("Skipping Display Configuration change on invalid display. It may have been removed.");
        };
        let context = self.per_display_context(id, &display)?.create_configuration_context(configuration)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        record.set_layout(context.clone(), Arc::new(DisplayLayout::new(&context, &display)?))?;
        self.forward(|listener| listener.on_display_configuration_changed(id, configuration))
    }
    fn on_display_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if !lock(&self.fields).displays.contains_key(&id) { return Ok(()); }
        self.reverse(|listener| listener.on_display_removed(id))?;
        let retired = lock(&self.fields).displays.remove(&id); drop(retired); Ok(())
    }
    fn known(&self, id: i32) -> Result<bool, CallbackFailure> {
        if !lock(&self.fields).displays.contains_key(&id) { return Ok(false); }
        Ok(self.get_display(id)?.is_some())
    }
    fn on_fixed_started(&self, id: i32, rotation: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if !self.known(id)? { return warning(&format!("Skipping onFixedRotationStarted on unknown display, displayId={id}")); }
        self.reverse(|listener| listener.on_fixed_rotation_started(id, rotation))
    }
    fn on_fixed_finished(&self, id: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if !self.known(id)? { return warning(&format!("Skipping onFixedRotationFinished on unknown display, displayId={id}")); }
        self.reverse(|listener| listener.on_fixed_rotation_finished(id))
    }
    fn on_keep_clear(&self, id: i32, restricted: &ArraySet, unrestricted: &ArraySet) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if !self.known(id)? { return warning(&format!("Skipping onKeepClearAreasChanged on unknown display, displayId={id}")); }
        self.reverse(|listener| listener.on_keep_clear_areas_changed(id, restricted, unrestricted))
    }
    fn forward(&self, mut call: impl FnMut(&dyn OnDisplaysChangedListener) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let listener = lock(&self.fields).listeners.get(index).cloned();
            let Some(listener) = listener else { break; };
            call(listener.as_ref())?; index += 1;
        }
        Ok(())
    }
    fn reverse(&self, mut call: impl FnMut(&dyn OnDisplaysChangedListener) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let mut index = lock(&self.fields).listeners.len() as isize - 1;
        while index >= 0 {
            let (listener, size) = { let fields = lock(&self.fields);
                (fields.listeners.get(index as usize).cloned(), fields.listeners.len()) };
            let listener = listener.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(
                Some(&format!("Index: {index}, Size: {size}").encode_utf16().collect::<Vec<_>>())))?;
            call(listener.as_ref())?; index -= 1;
        }
        Ok(())
    }
}
// Inward Stub backedge is weak. Every accepted task keeps the same Controller and original APP source.
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ListenerImpl>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ListenerImpl>())); }
fn enqueue(data: *const c_void, call: impl Fn(&DisplayController) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> *mut c_void {
    let result = (|| {
        let owner = unsafe { (*data.cast::<ListenerImpl>()).enclosing.upgrade() }.ok_or_else(retired)?;
        let same = owner.clone();
        owner.main_executor.execute(Runnable::new(move || call(&same)))
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.view.IDisplayWindowListener#onDisplayAdded(int)
unsafe extern "C" fn added(data: *const c_void, id: i32) -> *mut c_void { enqueue(data, move |o| o.on_display_added(id)) }
// API: M:android.view.IDisplayWindowListener#onDisplayConfigurationChanged(int,android.content.res.Configuration)
unsafe extern "C" fn changed(data: *const c_void, id: i32, config: *const Configuration) -> *mut c_void {
    let config = config.as_ref().cloned();
    enqueue(data, move |o| o.on_display_changed(id, config.as_ref()))
}
// API: M:android.view.IDisplayWindowListener#onDisplayRemoved(int)
unsafe extern "C" fn removed(data: *const c_void, id: i32) -> *mut c_void { enqueue(data, move |o| o.on_display_removed(id)) }
// API: M:android.view.IDisplayWindowListener#onFixedRotationStarted(int,int)
unsafe extern "C" fn fixed_started(data: *const c_void, id: i32, rotation: i32) -> *mut c_void { enqueue(data, move |o| o.on_fixed_started(id, rotation)) }
// API: M:android.view.IDisplayWindowListener#onFixedRotationFinished(int)
unsafe extern "C" fn fixed_finished(data: *const c_void, id: i32) -> *mut c_void { enqueue(data, move |o| o.on_fixed_finished(id)) }
// API: M:android.view.IDisplayWindowListener#onKeepClearAreasChanged(int,java.util.List,java.util.List)
unsafe extern "C" fn keep_clear(data: *const c_void, id: i32, restricted: *const Reference, unrestricted: *const Reference) -> *mut c_void {
    let restricted = restricted.as_ref().map(|r| RectCollection::from_borrowed_reference(r));
    let unrestricted = unrestricted.as_ref().map(|r| RectCollection::from_borrowed_reference(r));
    enqueue(data, move |o| {
        let restricted = ArraySet::from_rect_collection(restricted.as_ref())?;
        let unrestricted = ArraySet::from_rect_collection(unrestricted.as_ref())?;
        o.on_keep_clear(id, &restricted, &unrestricted)
    })
}
fn warning(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::warning_nullable(native_log_output::SYSTEM,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()), Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "DisplayController source/component retired"))
}
fn same_listener(a: &Arc<dyn OnDisplaysChangedListener>, b: &Arc<dyn OnDisplaysChangedListener>) -> bool {
    std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>())
}
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> { fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
