// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/DisplayDeviceRepository.java
// Copyright (C) 2020 The Android Open Source Project

//! Original DisplayDeviceRepository, consuming actual adapter-owned device references. The
//! supplied DMS SyncRoot spans callbacks and persistence; short data borrows never do.
#![allow(missing_docs)]
use crate::display_service::{display_adapter, display_device::DisplayDevice, display_device_config::Result,
    display_device_info::{DisplayDeviceInfo, InfoReference, DIFF_COLOR_MODE, DIFF_HDR_SDR_RATIO, DIFF_STATE},
    persistent_data_store::PersistentDataStore, SyncRoot};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
const TAG: &str = "DisplayDeviceRepository";
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn info(reference: &InfoReference) -> DisplayDeviceInfo { lock(reference).clone() }
fn log(warning: bool, message: &str) {
    if warning { native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG, message); }
    else { native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG, message); }
}
pub trait Listener: Send + Sync + 'static {
    fn on_display_device_event_locked(&self, device: Arc<dyn DisplayDevice>, event: i32) -> Result<()>;
    fn on_display_device_changed_locked(&self, device: Arc<dyn DisplayDevice>, diff: i32) -> Result<()>;
    fn on_traversal_requested(&self) -> Result<()>;
}
pub struct DisplayDeviceRepository {
    sync_root: Arc<SyncRoot>,
    persistent_data_store: Arc<PersistentDataStore>,
    devices: Mutex<Vec<Arc<dyn DisplayDevice>>>,
    listeners: Mutex<Vec<Arc<dyn Listener>>>,
}
impl DisplayDeviceRepository {
    pub fn new(sync_root: Arc<SyncRoot>, persistent_data_store: Arc<PersistentDataStore>) -> Self {
        Self { sync_root, persistent_data_store, devices: Mutex::new(Vec::new()), listeners: Mutex::new(Vec::new()) }
    }
    pub fn add_listener(&self, listener: Arc<dyn Listener>) { lock(&self.listeners).push(listener); }
    /// Non-owning view of this same listener. DMS retains the repository; devices retain their
    /// adapter, so a strong adapter -> repository backreference would otherwise leak the graph.
    pub fn adapter_listener(self: &Arc<Self>) -> Arc<dyn display_adapter::Listener> {
        Arc::new(AdapterListener(Arc::downgrade(self)))
    }
    pub fn contains_locked(&self, device: &Arc<dyn DisplayDevice>) -> bool {
        lock(&self.devices).iter().any(|d| std::ptr::eq(Arc::as_ptr(d).cast::<()>(), Arc::as_ptr(device).cast::<()>()))
    }
    pub fn size_locked(&self) -> usize { lock(&self.devices).len() }
    pub fn for_each_locked(&self, mut consumer: impl FnMut(Arc<dyn DisplayDevice>) -> Result<()>) -> Result<()> {
        let count = self.size_locked();
        for index in 0..count {
            let device = lock(&self.devices)[index].clone();
            consumer(device)?;
        }
        Ok(())
    }
    pub fn by_physical_address_locked(&self, address: i64) -> Result<Option<Arc<dyn DisplayDevice>>> {
        for index in (0..self.size_locked()).rev() {
            let device = lock(&self.devices)[index].clone();
            let reference = device.display_device_info()?;
            if lock(&reference).physical_address == Some(address) { return Ok(Some(device)); }
        }
        Ok(None)
    }
    pub fn by_unique_id_locked(&self, id: &str) -> Option<Arc<dyn DisplayDevice>> {
        for index in (0..self.size_locked()).rev() {
            let device = lock(&self.devices)[index].clone();
            if device.unique_id() == id { return Some(device); }
        }
        None
    }
    fn send_event_locked(&self, device: Arc<dyn DisplayDevice>, event: i32) -> Result<()> {
        let count = lock(&self.listeners).len();
        for index in 0..count {
            let listener = lock(&self.listeners)[index].clone();
            listener.on_display_device_event_locked(device.clone(), event)?;
        }
        Ok(())
    }
    fn added(&self, device: Arc<dyn DisplayDevice>) -> Result<()> {
        let _guard = self.sync_root.enter();
        let reference = device.display_device_info()?;
        if self.contains_locked(&device) {
            log(true, &format!("Attempted to add already added display device: {}", info(&reference))); return Ok(());
        }
        log(false, &format!("Display device added: {}", info(&reference)));
        *lock(device.debug_last_logged_info()) = Some(reference);
        lock(&self.devices).push(device.clone());
        self.send_event_locked(device, display_adapter::ADDED)
    }
    fn changed(&self, device: Arc<dyn DisplayDevice>) -> Result<()> {
        let _guard = self.sync_root.enter();
        let reference = device.display_device_info()?;
        if !self.contains_locked(&device) {
            log(true, &format!("Attempted to change non-existent display device: {}", info(&reference))); return Ok(());
        }
        let old = lock(device.debug_last_logged_info()).clone().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("DisplayDevice.mDebugLastLoggedDeviceInfo")))?;
        // Snapshot references/values only for comparison. The stored debug field below is
        // the ORIGINAL InfoReference, not this temporary copy or a replacement current state.
        let old_value = info(&old);
        let value = info(&reference);
        let diff = old_value.diff(&value);
        if diff == DIFF_STATE {
            log(false, &format!("Display device changed state: \"{}\", {}", value.name.as_deref().unwrap_or("null"),
                native_framework::native_display_client::state_to_string(value.state)));
        } else if diff != DIFF_HDR_SDR_RATIO {
            log(false, &format!("Display device changed: {value}"));
        }
        if diff & DIFF_COLOR_MODE != 0 {
            let result = self.persistent_data_store.set_color_mode(device.as_ref(), value.color_mode);
            self.persistent_data_store.save_if_needed()?; // Original finally; may supersede result.
            result?;
        }
        *lock(device.debug_last_logged_info()) = Some(reference);
        device.apply_pending_info_changes();
        let count = lock(&self.listeners).len();
        for index in 0..count {
            let listener = lock(&self.listeners)[index].clone();
            listener.on_display_device_changed_locked(device.clone(), diff)?;
        }
        Ok(())
    }
    fn removed(&self, device: Arc<dyn DisplayDevice>) -> Result<()> {
        let _guard = self.sync_root.enter();
        let reference = device.display_device_info()?;
        let position = lock(&self.devices).iter().position(|d| std::ptr::eq(Arc::as_ptr(d).cast::<()>(), Arc::as_ptr(&device).cast::<()>()));
        if let Some(index) = position { lock(&self.devices).remove(index); }
        else {
            log(true, &format!("Attempted to remove non-existent display device: {}", info(&reference))); return Ok(());
        }
        log(false, &format!("Display device removed: {}", info(&reference)));
        *lock(device.debug_last_logged_info()) = Some(reference);
        self.send_event_locked(device, display_adapter::REMOVED)
    }
}
struct AdapterListener(Weak<DisplayDeviceRepository>);
impl AdapterListener {
    fn repository(&self) -> std::result::Result<Arc<DisplayDeviceRepository>, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| CallbackFailure::from_boxed(crate::display_service::display_device_config::failure(
            "DMS lifetime contract", "adapter event outlived repository")))
    }
}
impl display_adapter::Listener for AdapterListener {
    fn on_display_device_event(&self, device: Arc<dyn DisplayDevice>, event: i32) -> std::result::Result<(), CallbackFailure> {
        display_adapter::Listener::on_display_device_event(self.repository()?.as_ref(), device, event)
    }
    fn on_traversal_requested(&self) -> std::result::Result<(), CallbackFailure> {
        display_adapter::Listener::on_traversal_requested(self.repository()?.as_ref())
    }
}
impl display_adapter::Listener for DisplayDeviceRepository {
    fn on_display_device_event(&self, device: Arc<dyn DisplayDevice>, event: i32) -> std::result::Result<(), CallbackFailure> {
        match event { display_adapter::ADDED => self.added(device), display_adapter::CHANGED => self.changed(device),
            display_adapter::REMOVED => self.removed(device), _ => Ok(()) }.map_err(CallbackFailure::from_boxed)
    }
    fn on_traversal_requested(&self) -> std::result::Result<(), CallbackFailure> {
        // Unlike device events, the original traversal path does not enter SyncRoot here.
        let count = lock(&self.listeners).len();
        for index in 0..count {
            let listener = lock(&self.listeners)[index].clone();
            listener.on_traversal_requested().map_err(CallbackFailure::from_boxed)?;
        }
        Ok(())
    }
}
