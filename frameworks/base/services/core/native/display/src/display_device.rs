// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayDevice identity retained by original DisplayAdapter listener events.
//! DeviceInfo remains device-owned; transactions and logical-display mapping are unfinished.
use binder::SpIBinder;
use std::sync::Mutex;
use crate::display_service::display_device_info::InfoReference;
use crate::native_input_configuration::DisplayViewport;
use native_framework::native_surface_control_client::BorrowedTransaction;

/// DisplayDevice's original cached SurfaceFlinger projection, not a DMS viewport cache.
pub struct ProjectionState {
    /// Last layer stack sent to SurfaceFlinger.
    pub layer_stack: i32,
    /// Last display flags sent to SurfaceFlinger.
    pub flags: i32,
    /// Last quarter-turn projection orientation.
    pub orientation: i32,
    /// Last logical projection rectangle, if assigned.
    pub layer_rect: Option<[i32; 4]>,
    /// Last physical projection rectangle, if assigned.
    pub display_rect: Option<[i32; 4]>,
}
impl Default for ProjectionState {
    fn default() -> Self { Self { layer_stack: -1, flags: 0, orientation: -1,
        layer_rect: None, display_rect: None } }
}

/// Original device Runnable, executed by DMS after the request's SyncRoot section.
pub type DisplayStateWork = Box<dyn FnOnce() -> crate::display_service::display_device_config::Result<()> + Send>;

/// Original device identity surface, shared by display-adapter events in this server image.
pub trait DisplayDevice: Send + Sync + 'static {
    /// Original base DisplayDevice mode/color/ALLM/game setters have no operations.
    fn set_desired_display_mode_specs(&self, _specs: &crate::display_service::mode::DesiredDisplayModeSpecs)
        -> crate::display_service::display_device_config::Result<()> { Ok(()) }
    /// Concrete local devices validate color support before queuing the original SF call.
    fn set_requested_color_mode(&self, _mode: i32) -> crate::display_service::display_device_config::Result<()> { Ok(()) }
    /// Concrete local devices preserve their original requested-value cache.
    fn set_auto_low_latency_mode(&self, _on: bool) -> crate::display_service::display_device_config::Result<()> { Ok(()) }
    /// Concrete local devices propagate the request even without reported game support.
    fn set_game_content_type(&self, _on: bool) -> crate::display_service::display_device_config::Result<()> { Ok(()) }
    /// DisplayDevice owns the last applied SF projection and its change comparison.
    fn projection_state(&self) -> &Mutex<ProjectionState>;
    /// Applies a changed layer stack to the same borrowed traversal transaction.
    fn set_layer_stack(&self, transaction: &mut BorrowedTransaction<'_>, stack: i32,
        display_id: i32) -> crate::display_service::display_device_config::Result<()> {
        let mut state = self.projection_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.layer_stack != stack {
            state.layer_stack = stack;
            transaction.set_display_layer_stack(self.display_token(), stack)?;
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "DisplayDevice",
                &format!("[{display_id}] Layerstack set to {stack} for {}", self.unique_id()));
        }
        Ok(())
    }
    /// Applies changed input-receiving flags to SurfaceFlinger.
    fn set_display_flags(&self, transaction: &mut BorrowedTransaction<'_>, flags: i32)
        -> crate::display_service::display_device_config::Result<()> {
        let mut state = self.projection_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.flags != flags {
            state.flags = flags;
            transaction.set_display_flags(self.display_token(), flags)?;
        }
        Ok(())
    }
    /// Applies a changed projection and updates the retained device state.
    fn set_projection(&self, transaction: &mut BorrowedTransaction<'_>, orientation: i32,
        layer_rect: [i32; 4], display_rect: [i32; 4]) -> crate::display_service::display_device_config::Result<()> {
        let mut state = self.projection_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.orientation != orientation || state.layer_rect != Some(layer_rect)
            || state.display_rect != Some(display_rect) {
            state.orientation = orientation;
            state.layer_rect = Some(layer_rect);
            state.display_rect = Some(display_rect);
            transaction.set_display_projection(self.display_token(), orientation,
                Some(&layer_rect), Some(&display_rect))?;
        }
        Ok(())
    }
    /// Copies this device's last projection into a DMS-owned input viewport.
    fn populate_viewport(&self, viewport: &mut DisplayViewport)
        -> crate::display_service::display_device_config::Result<()> {
        let state = self.projection_state().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        viewport.orientation = state.orientation;
        viewport.logical_frame = state.layer_rect.unwrap_or([0; 4]);
        viewport.physical_frame = state.display_rect.unwrap_or([0; 4]);
        let info = self.display_device_info()?;
        let info = info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let rotated = state.orientation == 1 || state.orientation == 3;
        viewport.device_width = if rotated { info.height } else { info.width };
        viewport.device_height = if rotated { info.width } else { info.height };
        viewport.unique_id = info.unique_id.clone().unwrap_or_default();
        viewport.physical_port = info.physical_address.map(|address| (address & 0xff) as u8);
        Ok(())
    }
    /// Base DisplayDevice.performTraversalLocked is empty; a concrete device may override.
    fn perform_traversal(&self, _transaction: &mut BorrowedTransaction<'_>)
        -> crate::display_service::display_device_config::Result<()> { Ok(()) }
    /// Base DisplayDevice returns null. LocalDisplayDevice overrides with its real deferred
    /// hardware work, retaining the same device rather than copying its authority.
    fn request_display_state(self: std::sync::Arc<Self>, _state: i32, _brightness: f32, _sdr: f32)
        -> crate::display_service::display_device_config::Result<Option<DisplayStateWork>> { Ok(None) }
    /// Original base class's immutable EMPTY_DISPLAY_MODE. LocalDisplayDevice overrides this.
    fn system_preferred_mode(&self) -> Option<std::sync::Arc<native_framework::native_display_mode::Mode>> {
        static EMPTY: once_cell::sync::Lazy<std::sync::Arc<native_framework::native_display_mode::Mode>> =
            once_cell::sync::Lazy::new(|| std::sync::Arc::new(native_framework::native_display_mode::Mode::preference(-1, -1, 0.0)));
        Some(EMPTY.clone())
    }
    /// Original base implementation does nothing; LocalDisplayDevice performs its actual mode
    /// mutation, async device notification and SF boot-mode operation on this same device.
    fn set_user_preferred_mode(self: std::sync::Arc<Self>, _mode: Option<std::sync::Arc<native_framework::native_display_mode::Mode>>)
        -> crate::display_service::display_device_config::Result<()> { Ok(()) }
    /// The immutable owner-assigned unique ID.
    fn unique_id(&self) -> &str;
    /// The same SF token retained by this device, or null for devices not managed by SF.
    fn display_token(&self) -> Option<&SpIBinder>;
    /// Original hasStableUniqueId result used for persistent device state.
    fn has_stable_unique_id(&self) -> bool;
    /// Returns the same cached reference until the device's original invalidation edge.
    fn display_device_info(&self) -> crate::display_service::display_device_config::Result<crate::display_service::display_device_info::InfoReference>;
    /// Same lazily cached original device configuration, not a Mapper-owned resource snapshot.
    fn display_device_config(&self) -> crate::display_service::display_device_config::Result<std::sync::Arc<crate::display_service::display_device_config::DisplayDeviceConfig>>;
    /// Original property-change commit, called by the repository before rebuilding DeviceInfo.
    fn apply_pending_info_changes(&self);
    /// Original base DisplayDevice.mDebugLastLoggedDeviceInfo. Repository writes this same
    /// device field only for logging/diff, never as a substitute for current DeviceInfo.
    fn debug_last_logged_info(&self) -> &Mutex<Option<InfoReference>>;
}
