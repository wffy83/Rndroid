// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original InputWindowHandleWrapper shared by WindowState and ActivityRecordInputSink.
//! The one handle is never replaced with a parallel WindowInfo or sink-only representation.
use binder::SpIBinder;
use native_framework::native_graphics_region_client::Region;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_input_application_handle::InputApplicationHandle;
use native_framework::native_input_window_handle::{InputWindowCropSurface, InputWindowHandle};
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::sync::Arc;

pub(in crate::window_manager) struct InputWindowHandleWrapper {
    handle: InputWindowHandle,
    changed: bool,
}

macro_rules! scalar_setters {
    ($( $method:ident : $field:ident : $value:ty ),* $(,)?) => {$ (
        pub(in crate::window_manager) fn $method(&mut self, value: $value) {
            if self.handle.$field == value { return; }
            self.handle.$field = value;
            self.changed = true;
        }
    )*};
}

impl InputWindowHandleWrapper {
    pub(in crate::window_manager) fn new(handle: InputWindowHandle) -> Self { Self { handle, changed: true } }
    pub(in crate::window_manager) fn is_changed(&self) -> bool { self.changed }
    pub(in crate::window_manager) fn force_change(&mut self) { self.changed = true; }
    pub(in crate::window_manager) fn apply_changes_to_surface(&mut self, transaction: &mut Transaction,
        surface: &SurfaceControl) -> Result<(), CallbackFailure> {
        transaction.set_input_window_info(surface, &self.handle)?;
        self.changed = false;
        Ok(())
    }
    pub(in crate::window_manager) fn display_id(&self) -> i32 { self.handle.display_id }
    pub(in crate::window_manager) fn is_focusable(&self) -> bool { self.handle.input_config & (1 << 2) == 0 }
    #[allow(dead_code)] // Original accessor; the paired setter reads the same input_config directly.
    pub(in crate::window_manager) fn is_paused(&self) -> bool { self.handle.input_config & (1 << 7) != 0 }
    pub(in crate::window_manager) fn is_trusted_overlay(&self) -> bool { self.handle.input_config & (1 << 8) != 0 }
    #[allow(dead_code)] // Original accessor; the paired setter reads the same input_config directly.
    pub(in crate::window_manager) fn has_wallpaper(&self) -> bool { self.handle.input_config & (1 << 5) != 0 }
    #[allow(dead_code)] // Original EmbeddedWindow consumer, separate from the Home window handle.
    pub(in crate::window_manager) fn input_application_handle(&self) -> Option<Arc<InputApplicationHandle>> {
        self.handle.input_application_handle.clone()
    }
    // Return retired strong roots to the caller so the extra Rust field guard can end
    // before releasing a Binder or allocator-owned object. No Android call is moved.
    pub(in crate::window_manager) fn set_input_application_handle(&mut self, value: Option<Arc<InputApplicationHandle>>)
        -> Option<Arc<InputApplicationHandle>> {
        let same = match (&self.handle.input_application_handle, &value) {
            (Some(current), Some(value)) => Arc::ptr_eq(current, value),
            (None, None) => true,
            _ => false,
        };
        if same { return None; }
        self.changed = true;
        std::mem::replace(&mut self.handle.input_application_handle, value)
    }
    pub(in crate::window_manager) fn set_token(&mut self, value: Option<SpIBinder>) -> Option<SpIBinder> {
        if self.handle.token == value { return None; }
        self.changed = true;
        std::mem::replace(&mut self.handle.token, value)
    }
    pub(in crate::window_manager) fn set_window_token(&mut self, value: Option<SpIBinder>) -> Option<SpIBinder> {
        if self.handle.window_token == value { return None; }
        self.changed = true;
        std::mem::replace(&mut self.handle.window_token, value)
    }
    #[allow(dead_code)] // Original embedded focus-transfer entry; retain its same-handle field.
    pub(in crate::window_manager) fn set_focus_transfer_target(&mut self, value: Option<SpIBinder>) -> Option<SpIBinder> {
        if self.handle.focus_transfer_target == value { return None; }
        self.changed = true;
        std::mem::replace(&mut self.handle.focus_transfer_target, value)
    }
    scalar_setters! {
        set_name: name: Option<Vec<u16>>,
        set_package_name: package_name: Option<Vec<u16>>,
        set_layout_params_flags: layout_params_flags: i32,
        set_layout_params_type: layout_params_type: i32,
        set_dispatching_timeout_millis: dispatching_timeout_millis: i64,
        set_touch_occlusion_mode: touch_occlusion_mode: i32,
        set_owner_pid: owner_pid: i32,
        set_owner_uid: owner_uid: i32,
        set_display_id: display_id: i32,
        set_surface_inset: surface_inset: i32,
        set_scale_factor: scale_factor: f32,
        set_replace_touchable_region_with_crop: replace_touchable_region_with_crop: bool,
    }
    #[allow(dead_code)] // Original wrapper utility; no additional frame producer is implied by Home.
    pub(in crate::window_manager) fn set_frame(&mut self, left: i32, top: i32, right: i32, bottom: i32) {
        let value = [left, top, right, bottom];
        if self.handle.frame == value { return; }
        self.handle.frame = value;
        self.changed = true;
    }
    pub(in crate::window_manager) fn set_touchable_region(&mut self, value: &Region) {
        if self.handle.touchable_region.equals_region(Some(value)) { return; }
        self.handle.touchable_region.set(value);
        self.changed = true;
    }
    pub(in crate::window_manager) fn clear_touchable_region(&mut self) {
        if self.handle.touchable_region.is_empty() { return; }
        self.handle.touchable_region.set_empty();
        self.changed = true;
    }
    fn set_input_config(&mut self, mask: i32, value: bool) {
        if (self.handle.input_config & mask != 0) == value { return; }
        if value { self.handle.input_config |= mask; }
        else { self.handle.input_config &= !mask; }
        self.changed = true;
    }
    pub(in crate::window_manager) fn set_focusable(&mut self, value: bool) { self.set_input_config(1 << 2, !value); }
    pub(in crate::window_manager) fn set_has_wallpaper(&mut self, value: bool) { self.set_input_config(1 << 5, value); }
    pub(in crate::window_manager) fn set_paused(&mut self, value: bool) { self.set_input_config(1 << 7, value); }
    pub(in crate::window_manager) fn set_trusted_overlay(&mut self, value: bool) { self.set_input_config(1 << 8, value); }
    pub(in crate::window_manager) fn set_input_config_masked(&mut self, input_config: i32, mask: i32) {
        let masked = input_config & mask;
        if masked == self.handle.input_config & mask { return; }
        self.handle.input_config = (self.handle.input_config & !mask) | masked;
        self.changed = true;
    }
    pub(in crate::window_manager) fn set_touchable_region_crop(&mut self, value: Option<&Arc<SurfaceControl>>) {
        let current = self.handle.touchable_region_surface_control.as_ref()
            .and_then(std::sync::Weak::upgrade);
        let next: Option<Arc<dyn InputWindowCropSurface>> = value.map(|value|
            Arc::clone(value) as Arc<dyn InputWindowCropSurface>);
        let same = match (&current, &next) {
            // Original WeakReference.get() == bounds compares the same SurfaceControl object.
            (Some(current), Some(next)) =>
                Arc::as_ptr(current).cast::<()>() == Arc::as_ptr(next).cast::<()>(),
            (None, None) => true,
            _ => false,
        };
        if same { return; }
        self.handle.touchable_region_surface_control = next.as_ref().map(Arc::downgrade);
        self.changed = true;
    }
}
