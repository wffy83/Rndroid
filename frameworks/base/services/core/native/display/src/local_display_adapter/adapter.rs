// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LocalDisplayAdapter registration/connection and its original SF event listener.
use super::{device::{lock, OverlayContext}, LocalDisplayDevice, warn};
use crate::display_service::{display_adapter::{DisplayAdapter, Listener, ADDED, CHANGED, REMOVED},
    display_device_config::Result, SyncRoot};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_display_event_receiver::{DisplayEventReceiver, DisplayEventListener, FrameRateOverride};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_surface_control_client::{self as surface, StaticDisplayInfo, DynamicDisplayInfo};
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};

pub struct LocalDisplayAdapter {
    base: Arc<DisplayAdapter>,
    overlay: Arc<OverlayContext>,
    boot_modes: bool,
    devices: Mutex<BTreeMap<i64, Arc<LocalDisplayDevice>>>,
    receiver: Mutex<Option<DisplayEventReceiver>>,
}
impl LocalDisplayAdapter {
    /// DMS supplies its actual Handler/SyncRoot and the process's existing system ActivityThread.
    /// Construction queries boot-mode support; it does not register or enumerate devices yet.
    pub fn new(sync_root: Arc<SyncRoot>, context: NativeApplicationContext, handler: &Handler,
        listener: Arc<dyn Listener>, activity_thread: Arc<NativeSystemActivityThread>) -> Arc<Self> {
        let base = Arc::new(DisplayAdapter::new(sync_root, context, handler, listener));
        let boot_modes = surface::boot_display_mode_support();
        Arc::new(Self { base, overlay: Arc::new(OverlayContext::new(activity_thread)), boot_modes,
            devices: Mutex::new(BTreeMap::new()), receiver: Mutex::new(None) })
    }
    pub fn register(self: &Arc<Self>) -> Result<()> {
        let _guard = self.base.sync_root.enter();
        // Original Injector installs the receiver BEFORE enumerate; hotplug and initial
        // enumeration are serialized by the SAME root, not a separate event mutex/thread.
        let receiver = DisplayEventReceiver::new(&self.base.queue(),
            Arc::new(Events(Arc::downgrade(self))), 3).map_err(std::io::Error::from_raw_os_error)?;
        *lock(&self.receiver) = Some(receiver);
        for physical_id in crate::native_display_control::physical_display_ids() { self.connect(physical_id)?; }
        Ok(())
    }
    fn connect(&self, id: i64) -> Result<()> {
        let Some(token) = crate::native_display_control::physical_display_token(id) else { return Ok(()); };
        let Some(info) = StaticDisplayInfo::query(id)? else {
            warn(&format!("No valid static info found for display device {id}")); return Ok(());
        };
        let Some(dynamic) = DynamicDisplayInfo::query(id) else {
            warn(&format!("No valid dynamic info found for display device {id}")); return Ok(());
        };
        // Native SurfaceControl always materializes supportedDisplayModes, including an empty
        // array. Do not turn empty into Java null or silently skip its original mode-update path.
        if dynamic.fields().active_mode < 0 {
            warn(&format!("No valid active mode found for display device {id}")); return Ok(());
        }
        if dynamic.fields().active_color_mode < 0 {
            // Java sets COLOR_MODE_INVALID (-1); updateColorModesLocked ignores that argument.
            warn(&format!("No valid active color mode for display device {id}"));
        }
        let specs = surface::desired_display_mode_specs(&token);
        let old = lock(&self.devices).get(&id).cloned();
        if let Some(device) = old {
            let changed = lock(&device.properties).update(Arc::new(info), &dynamic,
                specs.as_ref(), self.boot_modes, || self.base.send_traversal_request())?;
            if changed { self.base.send_device_event(device, CHANGED); }
        } else {
            let first = lock(&self.devices).is_empty();
            let device = LocalDisplayDevice::new(self.base.clone(), self.overlay.clone(), token,
                id, Arc::new(info), &dynamic, specs.as_ref(), first, self.boot_modes)?;
            lock(&self.devices).insert(id, device.clone());
            self.base.send_device_event(device, ADDED);
        }
        Ok(())
    }
    fn disconnect(&self, id: i64) {
        let device = lock(&self.devices).remove(&id);
        if let Some(device) = device { self.base.send_device_event(device, REMOVED); }
    }
}
struct Events(Weak<LocalDisplayAdapter>);
impl crate::display_service::display_adapter::RegisteredAdapter for LocalDisplayAdapter {
    fn register(self: Arc<Self>) -> Result<()> { LocalDisplayAdapter::register(&self) }
}
impl DisplayEventListener for Events {
    fn on_hotplug(&self, _: i64, id: i64, connected: bool) -> std::result::Result<(), CallbackFailure> {
        let Some(adapter) = self.0.upgrade() else { return Ok(()); };
        let _guard = adapter.base.sync_root.enter();
        if connected { adapter.connect(id).map_err(CallbackFailure::from_boxed) }
        else { adapter.disconnect(id); Ok(()) }
    }
    fn on_mode_changed(&self, _: i64, id: i64, mode: i32, period: i64)
        -> std::result::Result<(), CallbackFailure> {
        let Some(adapter) = self.0.upgrade() else { return Ok(()); };
        let _guard = adapter.base.sync_root.enter();
        let device = lock(&adapter.devices).get(&id).cloned();
        let Some(device) = device else { return Ok(()); };
        let changed = lock(&device.properties).modes.update_active(mode, 1e9_f32 / period as f32)
            .map_err(CallbackFailure::new)?;
        // Mode/override callbacks invalidate immediately; hotplug properties above wait for
        // the repository's applyPending... edge before replacing the cached DeviceInfo.
        if changed { device.invalidate_info(); adapter.base.send_device_event(device, CHANGED); }
        Ok(())
    }
    fn on_frame_rate_overrides(&self, _: i64, id: i64, values: &[Arc<FrameRateOverride>])
        -> std::result::Result<(), CallbackFailure> {
        let Some(adapter) = self.0.upgrade() else { return Ok(()); };
        let _guard = adapter.base.sync_root.enter();
        let device = lock(&adapter.devices).get(&id).cloned();
        let Some(device) = device else { return Ok(()); };
        let changed = lock(&device.properties).update_frame_rate_overrides(values);
        if changed { device.invalidate_info(); adapter.base.send_device_event(device, CHANGED); }
        Ok(())
    }
}
