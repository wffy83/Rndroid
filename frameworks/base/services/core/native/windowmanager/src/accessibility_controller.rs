// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! AccessibilityController's reached constructor, static tracing holder and dedicated thread.

#[path = "accessibility_observer.rs"]
mod observer;
use observer::WindowsForAccessibilityObserver;
use crate::window_manager::accessibility_windows_populator::AccessibilityWindowsPopulator;
use crate::window_manager::window_manager_local_service::WindowsForAccessibilityCallback;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerThread, MessageQueue};
use native_monitor_client::Monitor;
use native_framework::native_trace_buffer_owner::TraceBuffer;
use once_cell::sync::{Lazy, OnceCell};
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

type AnyError = Box<dyn Error + Send + Sync>;

// The two getInstance methods synchronize on the same reentrant STATIC_LOCK. Tracing is
// constructed recursively while AccessibilityControllerInternalImpl is being initialized.
static STATIC_LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
static INTERNAL_INSTANCE: OnceCell<Arc<AccessibilityControllerInternalImpl>> = OnceCell::new();
static TRACING_INSTANCE: OnceCell<Arc<AccessibilityTracing>> = OnceCell::new();
static EMPTY_RECT: (i32, i32, i32, i32) = (0, 0, 0, 0);
static TEMP_FLOATS: Mutex<[f32; 9]> = Mutex::new([0.0; 9]);

#[allow(dead_code)]
struct AccessibilityTracing {
    lock: Monitor,
    service: Arc<WindowManagerService>,
    trace_file: PathBuf,
    buffer: TraceBuffer,
    work_thread: Mutex<HandlerThread>,
    handler: Handler,
    enabled: AtomicBool,
}

impl AccessibilityTracing {
    fn get_instance(service: &Arc<WindowManagerService>) -> Result<Arc<Self>, AnyError> {
        let _static_lock = STATIC_LOCK.enter();
        if let Some(existing) = TRACING_INSTANCE.get() {
            return Ok(Arc::clone(existing));
        }
        let lock = Monitor::new();
        let service = Arc::clone(service);
        let trace_file = PathBuf::from("/data/misc/a11ytrace/a11y_trace.winscope");
        let buffer = TraceBuffer::new(12 * 1024 * 1024);
        // Java constructs the HandlerThread before start, then waits for getLooper when
        // constructing the independent LogHandler. This is the original extra thread.
        let work_thread = HandlerThread::construct("AccessibilityTracing", 0)?;
        work_thread.start_constructed()?;
        let queue = work_thread.looper_queue().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Other,
                "AccessibilityTracing HandlerThread exited before getLooper",
            )
        })?;
        let handler = queue.create_handler(false, false);
        let owner = Arc::new(Self {
            lock,
            service,
            trace_file,
            buffer,
            work_thread: Mutex::new(work_thread),
            handler,
            enabled: AtomicBool::new(false),
        });
        if TRACING_INSTANCE.set(Arc::clone(&owner)).is_err() {
            panic!("AccessibilityTracing singleton changed under STATIC_LOCK");
        }
        Ok(owner)
    }
}

#[allow(dead_code)]
struct AccessibilityControllerInternalImpl {
    looper: MessageQueue,
    tracing: Arc<AccessibilityTracing>,
    enabled_tracing_flags: AtomicU64,
    callbacks_dispatcher: Mutex<Option<()>>,
}

impl AccessibilityControllerInternalImpl {
    fn get_instance(
        service: &Arc<WindowManagerService>,
        handler: &Handler,
    ) -> Result<Arc<Self>, AnyError> {
        let _static_lock = STATIC_LOCK.enter();
        if let Some(existing) = INTERNAL_INSTANCE.get() {
            return Ok(Arc::clone(existing));
        }
        let looper = handler.queue();
        let tracing = AccessibilityTracing::get_instance(service)?;
        let owner = Arc::new(Self {
            looper,
            tracing,
            enabled_tracing_flags: AtomicU64::new(0),
            callbacks_dispatcher: Mutex::new(None),
        });
        if INTERNAL_INSTANCE.set(Arc::clone(&owner)).is_err() {
            panic!("AccessibilityControllerInternalImpl singleton changed under STATIC_LOCK");
        }
        Ok(owner)
    }
}

/// The original per-WMS controller; its internal tracing instance is process-shared and its
/// Populator owns the distinct native WindowInfosListener and its Handler.
#[allow(dead_code)]
pub(in crate::window_manager) struct AccessibilityController {
    service: Weak<WindowManagerService>,
    handler: Handler,
    accessibility_tracing: Mutex<Option<Arc<AccessibilityControllerInternalImpl>>>,
    display_magnifiers: Mutex<BTreeMap<i32, ()>>,
    windows_for_accessibility_observer: Mutex<BTreeMap<i32, Arc<WindowsForAccessibilityObserver>>>,
    focused_window: Mutex<BTreeMap<i32, binder::SpIBinder>>,
    focused_display: Mutex<i32>,
    is_ime_visible_array: Mutex<BTreeMap<i32, bool>>,
    all_observers_initialized: AtomicBool,
    accessibility_windows_populator: Mutex<Option<Arc<AccessibilityWindowsPopulator>>>,
}

impl AccessibilityController {
    pub(in crate::window_manager) fn set_windows_for_accessibility_callback(self: &Arc<Self>, display: i32,
        callback: Option<Arc<dyn WindowsForAccessibilityCallback>>,
    ) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let global_lock = service.global_lock_for_animator()?;
        let observer = global_lock.with_lock(|| {
            let current = self.observer_for_display(display);
            match callback {
                Some(callback) => {
                    if current.is_some() { invalid_callback_change(display, "set")?; }
                    self.populator()?.set_windows_notification(true)?;
                    let observer = WindowsForAccessibilityObserver::new(self, &self.handler, display, callback);
                    let retired = self.windows_for_accessibility_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(display, observer.clone());
                    if let Some(retired) = retired { retired.retire(); }
                    self.all_observers_initialized.store(false, Ordering::Relaxed);
                    Ok(Some(observer))
                }
                None => {
                    if current.is_none() { return invalid_callback_change(display, "cleared").map(|_| None); }
                    self.retire_observer_locked(display, current.as_ref().expect("checked observer"))?;
                    Ok(None)
                }
            }
        })?;
        if let Some(observer) = observer {
            if let Err(error) = self.compute_observer(&observer, true) {
                let _ = global_lock.with_lock(|| self.retire_observer_locked(display, &observer));
                return Err(error);
            }
            self.update_observer_initialization();
        }
        Ok(())
    }

    fn retire_observer_locked(&self, display: i32, observer: &Arc<WindowsForAccessibilityObserver>)
        -> Result<(), CallbackFailure> {
        let empty = {
            let mut observers = self.windows_for_accessibility_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !observers.get(&display).is_some_and(|current| Arc::ptr_eq(current, observer)) { return Ok(()); }
            observers.remove(&display);
            observers.is_empty()
        };
        observer.retire();
        self.update_observer_initialization();
        if empty { self.populator()?.set_windows_notification(false)?; }
        Ok(())
    }

    fn populator(&self) -> Result<Arc<AccessibilityWindowsPopulator>, CallbackFailure> {
        self.accessibility_windows_populator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn observer_for_display(&self, display: i32) -> Option<Arc<WindowsForAccessibilityObserver>> {
        self.windows_for_accessibility_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&display).cloned()
    }

    fn update_observer_initialization(&self) {
        let observers = self.windows_for_accessibility_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.all_observers_initialized.store(observers.values().all(|observer| observer.initialized()), Ordering::Relaxed);
    }

    pub(in crate::window_manager) fn perform_compute_changed_windows(&self, display: i32, force_send: bool)
        -> Result<(), CallbackFailure> {
        self.observer_for_display(display).map_or(Ok(()), |observer| self.compute_observer(&observer, force_send))
    }

    fn compute_observer(&self, observer: &WindowsForAccessibilityObserver, force_send: bool)
        -> Result<(), CallbackFailure> {
        let Some(service) = self.service.upgrade() else { return Ok(()); };
        let populator = self.populator()?;
        observer.perform_compute_changed_windows(&service, &populator, force_send)
    }

    pub(in crate::window_manager) fn set_magnification_spec(&self, display: i32, values: [f32; 3])
        -> Result<(), CallbackFailure> {
        self.populator()?.set_magnification_spec(display, values);
        self.observer_for_display(display).map_or(Ok(()), |observer| observer.schedule_compute_changed_windows())
    }

    pub(in crate::window_manager) fn observed_displays(&self) -> Vec<(i32, bool)> {
        self.windows_for_accessibility_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().map(|(id, observer)| (*id, observer.initialized())).collect()
    }

    /// Original onFocusChanged's two independent live target operations under
    /// the caller's WMS global monitor. This stores client IWindow Binder, NOT
    /// the input-channel token or the complete WindowState in this SparseArray.
    pub(in crate::window_manager) fn on_input_focus_changed(&self,
        last: Option<&crate::window_manager::window_state::WindowStateReference>,
        new: Option<&crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        if let Some(last) = last {
            let display_id = last.display()?.map_or(-1, |display| display.display_id_for_root());
            let retired = self.focused_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&display_id);
            drop(retired);
        }
        if let Some(new) = new {
            let display_id = new.display()?.map_or(-1, |display| display.display_id_for_root());
            let client = new.client.clone();
            let retired = self.focused_window.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(display_id, client);
            drop(retired);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_window_transition(&self, window: &crate::window_manager::window_state::WindowState,
        _transition: i32) -> Result<(), CallbackFailure> {
        let tracing = self.accessibility_tracing.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if tracing.enabled_tracing_flags.load(Ordering::SeqCst) & (0x400 | 0x800) != 0 {
            return Err(crate::window_manager::display_area::ordering_failure(
                "AccessibilityController enabled window-transition tracing is not paired"));
        }
        let display_id = window.display()?.map_or(-1, |display| display.display_id_for_root());
        if self.display_magnifiers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&display_id) {
            return Err(crate::window_manager::display_area::ordering_failure(
                "DisplayMagnifier.onWindowTransition receiver is not paired"));
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_window_focus_changed_not(&self, display_id: i32) -> Result<(), CallbackFailure> {
        let tracing = self.accessibility_tracing.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if tracing.enabled_tracing_flags.load(Ordering::SeqCst) & 0x400 != 0 {
            return Err(crate::window_manager::display_area::ordering_failure("AccessibilityController enabled focus tracing is not paired"));
        }
        self.perform_compute_changed_windows(display_id, false)?;
        if !self.all_observers_initialized.load(Ordering::Relaxed) {
            let observers: Vec<_> = self.windows_for_accessibility_observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .values().filter(|observer| !observer.initialized()).cloned().collect();
            for observer in observers { self.compute_observer(&observer, true)?; }
            self.update_observer_initialization();
        }
        Ok(())
    }
    pub(in crate::window_manager) fn update_ime_visibility_if_needed(&self, display_id: i32, shown: bool)
        -> Result<(), CallbackFailure> {
        let tracing = self.accessibility_tracing.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original FLAGS_MAGNIFICATION_CALLBACK; tracing's positive producer/body
        // remains explicit, not a fixed-disabled substitute.
        if tracing.enabled_tracing_flags.load(Ordering::SeqCst) & 0x0800 != 0 {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "AccessibilityController enabled IME visibility tracing is not paired")));
        }
        {
            let mut visible = self.is_ime_visible_array.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if visible.get(&display_id).copied().unwrap_or(false) == shown { return Ok(()); }
            visible.insert(display_id, shown);
        }
        if self.display_magnifiers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(&display_id) {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "DisplayMagnifier notifyImeWindowVisibilityChanged is not paired")));
        }
        Ok(())
    }
    /// Original setFocusedDisplay assignment on this same per-WMS controller.
    /// The caller retains WMS.mGlobalLock; no accessibility callback is emitted here.
    pub(in crate::window_manager) fn set_focused_display(&self, display_id: i32) {
        *self.focused_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = display_id;
    }
    pub(in crate::window_manager) fn has_callbacks_for_animator(&self) -> bool {
        self.has_display_magnifiers() || !self.windows_for_accessibility_observer.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    pub(in crate::window_manager) fn has_display_magnifiers(&self) -> bool {
        !self.display_magnifiers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }
    /// Original setInsetsWindow suffix with the pre-clear Binder uid. Display
    /// magnifiers do not participate; only this display's observer is notified.
    /// Its positive observer/tracing bodies remain explicit existing limits.
    pub(in crate::window_manager) fn on_some_window_resized_or_moved_with_calling_uid(&self,
        _calling_uid: i32, display_id: i32) -> Result<(), CallbackFailure> {
        let tracing = self.accessibility_tracing.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if tracing.enabled_tracing_flags.load(Ordering::SeqCst) & 0x400 != 0 {
            return Err(crate::window_manager::display_area::ordering_failure(
                "AccessibilityController enabled window-resize tracing is not paired"));
        }
        self.observer_for_display(display_id).map_or(Ok(()), |observer| observer.schedule_compute_changed_windows())
    }
    /// Empty field containers are allocated before the body assigns mService; then the static
    /// internal/tracing singleton and Populator are constructed in the original body order.
    pub(in crate::window_manager) fn new(
        service: &Arc<WindowManagerService>,
        handler: &Handler,
    ) -> Result<Arc<Self>, AnyError> {
        let _class_rect = EMPTY_RECT;
        let _class_floats = &TEMP_FLOATS;
        let display_magnifiers = Mutex::new(BTreeMap::new());
        let windows_for_accessibility_observer = Mutex::new(BTreeMap::new());
        let focused_window = Mutex::new(BTreeMap::new());
        let is_ime_visible_array = Mutex::new(BTreeMap::new());
        let owner = Arc::new(Self {
            service: Arc::downgrade(service),
            handler: handler.clone(),
            accessibility_tracing: Mutex::new(None),
            display_magnifiers,
            windows_for_accessibility_observer,
            focused_window,
            focused_display: Mutex::new(-1),
            is_ime_visible_array,
            all_observers_initialized: AtomicBool::new(true),
            accessibility_windows_populator: Mutex::new(None),
        });
        let tracing = AccessibilityControllerInternalImpl::get_instance(service, handler)?;
        *owner
            .accessibility_tracing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tracing);
        let populator = AccessibilityWindowsPopulator::new(service, &owner, handler)?;
        *owner
            .accessibility_windows_populator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(populator);
        Ok(owner)
    }
}

fn invalid_callback_change(display: i32, verb: &str) -> Result<(), CallbackFailure> {
    let message = format!("Windows for accessibility callback of display {display} already {verb}!");
    native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
        "AccessibilityController", &message);
    let debuggable = native_framework::native_system_properties::get_boolean("ro.debuggable", false)
        .map_err(CallbackFailure::new)?;
    if !debuggable { return Ok(()); }
    let utf16: Vec<_> = message.encode_utf16().collect();
    Err(native_throwable_sdk::illegal_state_message(Some(&utf16)))
}
