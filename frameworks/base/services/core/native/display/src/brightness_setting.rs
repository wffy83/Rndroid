// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/BrightnessSetting.java
// Copyright (C) 2021 The Android Open Source Project

//! Original per-logical-display BrightnessSetting. The existing DMS store remains the sole
//! persistence authority; listeners run on a distinct synchronous main-Looper Handler.
#![allow(missing_docs)]
use crate::display_service::{SyncRoot, logical_display::LogicalDisplay, persistent_data_store::PersistentDataStore,
    display_device_config::Result};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use std::sync::{Arc, Mutex, MutexGuard};
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
pub trait BrightnessSettingListener: Send + Sync {
    fn on_brightness_changed(&self, value: f32) -> std::result::Result<(), CallbackFailure>;
}
fn same_listener(a: &Arc<dyn BrightnessSettingListener>, b: &Arc<dyn BrightnessSettingListener>) -> bool {
    std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>())
}
struct Changed { owner: Arc<BrightnessSetting>, bits: u32 }
struct Dispatch;
impl TypedEventDispatcher<Changed> for Dispatch {
    fn dispatch(&self, message: Changed) { self.try_dispatch(message).expect("BrightnessSetting callback failed"); }
    fn try_dispatch(&self, message: Changed) -> std::result::Result<(), CallbackFailure> {
        // Original CopyOnWriteArraySet iteration snapshots at DELIVERY, not when posting.
        // No SyncRoot/data/listener lock crosses callbacks, including removal or reentry.
        let listeners = lock(&message.owner.listeners).clone();
        let brightness = f32::from_bits(message.bits);
        for listener in listeners { listener.on_brightness_changed(brightness)?; }
        Ok(())
    }
}
pub struct BrightnessSetting {
    store: Arc<PersistentDataStore>,
    display: Arc<LogicalDisplay>,
    sync_root: Arc<SyncRoot>,
    brightness: Mutex<f32>,
    listeners: Mutex<Vec<Arc<dyn BrightnessSettingListener>>>,
    handler: TypedHandler<Changed>,
}
impl BrightnessSetting {
    pub fn new(store: Arc<PersistentDataStore>, display: Arc<LogicalDisplay>, sync_root: Arc<SyncRoot>)
        -> Result<Arc<Self>> {
        // Field initializer precedes the store read. Missing main Looper is the original
        // constructor error, not permission to use the DMS or Power Looper instead.
        let main = Looper::main_handler().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("BrightnessSetting main Looper is null")))?;
        let handler = main.create_handler(false, false).typed(Arc::new(Dispatch));
        let brightness = store.brightness(display.primary_device().as_deref())?;
        Ok(Arc::new(Self { store, display, sync_root, brightness: Mutex::new(brightness),
            listeners: Mutex::new(Vec::new()), handler }))
    }
    pub fn brightness(&self) -> f32 {
        let _root = self.sync_root.enter();
        *lock(&self.brightness)
    }
    pub fn register_listener(&self, listener: Arc<dyn BrightnessSettingListener>) {
        // Original contains/log/add are separate operations. A duplicate warns but still
        // invokes set.add; reentrant mutation during WTF is respected by the second check.
        let duplicate = lock(&self.listeners).iter().any(|item| same_listener(item, &listener));
        if duplicate {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "BrightnessSetting", "Duplicate Listener added", None);
        }
        let mut listeners = lock(&self.listeners);
        if !listeners.iter().any(|item| same_listener(item, &listener)) { listeners.push(listener); }
    }
    pub fn unregister_listener(&self, listener: &Arc<dyn BrightnessSettingListener>) {
        let removed = {
            let mut listeners = lock(&self.listeners);
            let index = listeners.iter().position(|item| same_listener(item, listener));
            index.map(|index| listeners.remove(index))
        };
        drop(removed);
    }
    pub fn set_brightness(self: &Arc<Self>, brightness: f32) -> Result<()> {
        if brightness.is_nan() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BrightnessSetting", "Attempting to set invalid brightness");
            return Ok(());
        }
        let _root = self.sync_root.enter();
        let previous = *lock(&self.brightness);
        if brightness != previous {
            self.store.set_brightness(self.display.primary_device().as_deref(), brightness)?;
        }
        *lock(&self.brightness) = brightness;
        // Even an equal setting posts; only persistence is skipped. NaN is excluded above,
        // so to_bits preserves exactly Float.floatToIntBits, including negative zero.
        match self.handler.send(Changed { owner: self.clone(), bits: brightness.to_bits() },
            MessageOptions { what: 1, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    pub fn brightness_nits_for_default_display(&self) -> f32 { self.store.brightness_nits_for_default_display() }
    pub fn set_brightness_nits_for_default_display(&self, nits: f32) {
        self.store.set_brightness_nits_for_default_display(nits);
    }
}
