// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original InputWindowHandle fields and its exact WindowInfo transaction projection.
//! The same class supports ActivityRecordInputSink and real WindowState handles.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(not(native_framework_libcore))]
extern crate self as native_input_window_handle;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_region_iterator;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

use binder::{SpIBinder, unstable_api::AsNative};
use crate::native_graphics_region_client::Region;
use crate::native_graphics_region_iterator::RegionIterator;
use crate::native_input_application_handle::{InputApplicationHandle, NativeInputApplicationInfo};
use crate::native_rect::Rect;
use std::{cell::{Cell, RefCell}, ffi::{c_char, c_void}, sync::{Arc, Weak}};

/// Owner-specific borrowed SurfaceControl facet. Its implementation belongs to that same
/// SurfaceControl allocation; the weak reference must not root a replacement control.
pub trait InputWindowCropSurface: Send + Sync {
    /// Calls the synchronous visitor once, retaining this object's current native lease
    /// through its return. Released/invalid native controls supply null.
    fn with_native_surface(&self, visitor: &mut dyn FnMut(*mut c_void));
}

/// Exact synchronous values for the existing authorized setInputWindowInfo operation.
/// Native code copies these values; no pointer or Rust object escapes this invocation.
#[repr(C)]
pub struct NativeInputWindowInfo {
    /// Modified UTF-8 name bytes.
    pub name: *const u8,
    /// Name byte length excluding NUL.
    pub name_length: usize,
    /// Null differs from empty.
    pub name_present: bool,
    /// Actual modified UTF-8 package bytes.
    pub package_name: *const u8,
    /// Package byte length excluding NUL.
    pub package_name_length: usize,
    /// Actual nullable package presence.
    pub package_name_present: bool,
    /// Same Java long millisecond timeout.
    pub dispatching_timeout_millis: i64,
    /// Actual left/top/right/bottom.
    pub frame: [i32; 4],
    /// Actual surface inset.
    pub surface_inset: i32,
    /// Original Java scale (initially zero).
    pub scale_factor: f32,
    /// Original LayoutParams flags.
    pub layout_params_flags: i32,
    /// Original LayoutParams type.
    pub layout_params_type: i32,
    /// Original input flags.
    pub input_config: i32,
    /// Original touch occlusion mode.
    pub touch_occlusion_mode: i32,
    /// Original owner PID.
    pub owner_pid: i32,
    /// Original owner UID.
    pub owner_uid: i32,
    /// Original display.
    pub display_id: i32,
    /// Original crop replacement flag.
    pub replace_touchable_region_with_crop: bool,
    /// Same channel connection Binder, borrowed through this call.
    pub token: *mut c_void,
    /// Same actual IWindow Binder, distinct from the input connection token.
    pub window_token: *mut c_void,
    /// Original nullable focus-transfer input Binder.
    pub focus_transfer_target: *mut c_void,
    /// Original RegionIterator rectangle order, copied from the same touchable Region.
    pub touchable_rectangles: *const [i32; 4],
    /// Original rectangle count.
    pub touchable_rectangle_count: usize,
    /// Last actual InputApplicationHandle projected by this same handle.
    pub application_present: bool,
    /// Same application token Binder.
    pub application_token: *mut c_void,
    /// Application modified UTF-8 name.
    pub application_name: *const u8,
    /// Application name length excluding NUL.
    pub application_name_length: usize,
    /// Original nullable application name.
    pub application_name_present: bool,
    /// Original immutable application timeout.
    pub application_dispatching_timeout_millis: i64,
    /// Current native SurfaceControl borrowed through its weak-class promotion.
    pub crop_surface: *mut c_void,
}

#[derive(Clone)]
struct NativeInputRoots {
    token: Option<SpIBinder>,
    window: Option<SpIBinder>,
    focus: Option<SpIBinder>,
    application: Option<NativeInputApplicationInfo>,
}

/// The same original mutable handle. Its final Region owns one mature SkRegion allocation.
/// The retained native projection roots reproduce mInfo Binder lifetime across Java-field writes.
pub struct InputWindowHandle {
    /// Original nullable application handle.
    pub input_application_handle: Option<Arc<InputApplicationHandle>>,
    /// Actual input channel connection token.
    pub token: Option<SpIBinder>,
    /// Original nullable IWindow Binder.
    pub window_token: Option<SpIBinder>,
    /// Original nullable UTF-16 name.
    pub name: Option<Vec<u16>>,
    /// Original flags.
    pub layout_params_flags: i32,
    /// Original type.
    pub layout_params_type: i32,
    /// Original dispatch timeout.
    pub dispatching_timeout_millis: i64,
    /// Original frame.
    pub frame: [i32; 4],
    /// Original surface inset.
    pub surface_inset: i32,
    /// Original scale.
    pub scale_factor: f32,
    /// Original final Region object.
    pub touchable_region: Region,
    /// Original input bitmask.
    pub input_config: i32,
    /// Original BLOCK_UNTRUSTED initial mode.
    pub touch_occlusion_mode: i32,
    /// Original PID.
    pub owner_pid: i32,
    /// Original UID.
    pub owner_uid: i32,
    /// Original nullable UTF-16 package name.
    pub package_name: Option<Vec<u16>>,
    /// Original constructor display.
    pub display_id: i32,
    /// Original weak SurfaceControl class object, not a native-handle-only weak root.
    pub touchable_region_surface_control: Option<Weak<dyn InputWindowCropSurface>>,
    /// Original crop replacement choice.
    pub replace_touchable_region_with_crop: bool,
    /// Original nullable focus-transfer input token.
    pub focus_transfer_target: Option<SpIBinder>,
    native_accessed: Cell<bool>,
    native_roots: RefCell<Option<NativeInputRoots>>,
}
impl InputWindowHandle {
    /// Original constructor: Region is allocated before body arguments are assigned.
    pub fn new(application: Option<Arc<InputApplicationHandle>>, display_id: i32) -> Self {
        Self { input_application_handle: application, token: None, window_token: None,
            name: None, layout_params_flags: 0, layout_params_type: 0,
            dispatching_timeout_millis: 0, frame: [0; 4], surface_inset: 0,
            scale_factor: 0.0, touchable_region: Region::new(), input_config: 0,
            touch_occlusion_mode: 0, owner_pid: 0, owner_uid: 0, package_name: None,
            display_id, touchable_region_surface_control: None,
            replace_touchable_region_with_crop: false, focus_transfer_target: None,
            native_accessed: Cell::new(false), native_roots: RefCell::new(None) }
    }
    /// Original null-application constructor used by ActivityRecordInputSink.
    pub fn new_without_application(display_id: i32) -> Self { Self::new(None, display_id) }

    /// Borrows exact WindowInfo values. The original native applicationInfo is updated
    /// only when inputApplicationHandle is nonnull; a later null field does not clear it.
    /// RegionIterator owns its original private SkRegion copy and is released on all returns.
    pub fn with_native_info<R>(&self, use_info: impl FnOnce(&NativeInputWindowInfo) -> R) -> R {
        let name = self.name.as_deref().map(modified_utf8);
        let package = self.package_name.as_deref().map(modified_utf8);
        let mut iterator = RegionIterator::new(&self.touchable_region);
        let mut rectangles = Vec::new();
        let mut rectangle = Rect::default();
        while iterator.next(Some(&mut rectangle)).expect("nonnull original RegionIterator Rect") {
            rectangles.push([rectangle.left, rectangle.top, rectangle.right, rectangle.bottom]);
        }
        // NativeInputWindowHandle obtains the same lazy native application
        // handle, ignores updateInfo's bool, then copies its current mInfo.
        // Only a null class field retains the window's prior native Info. That
        // value copy roots its Binder, not the old InputApplicationHandle class.
        let application = self.input_application_handle.as_ref().map(|application|
            application.native_info()).or_else(|| self.native_roots
                .borrow().as_ref().and_then(|roots| roots.application.clone()));
        let roots = NativeInputRoots { token: self.token.clone(), window: self.window_token.clone(),
            focus: self.focus_transfer_target.clone(), application };
        let previous = self.native_roots.replace(Some(roots.clone()));
        drop(previous);
        let mut facts = NativeInputWindowInfo {
            name: name.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            name_length: name.as_ref().map_or(0, Vec::len), name_present: name.is_some(),
            package_name: package.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            package_name_length: package.as_ref().map_or(0, Vec::len),
            package_name_present: package.is_some(),
            dispatching_timeout_millis: self.dispatching_timeout_millis, frame: self.frame,
            surface_inset: self.surface_inset, scale_factor: self.scale_factor,
            layout_params_flags: self.layout_params_flags, layout_params_type: self.layout_params_type,
            input_config: self.input_config, touch_occlusion_mode: self.touch_occlusion_mode,
            owner_pid: self.owner_pid, owner_uid: self.owner_uid, display_id: self.display_id,
            replace_touchable_region_with_crop: self.replace_touchable_region_with_crop,
            token: binder_handle(roots.token.as_ref()), window_token: binder_handle(roots.window.as_ref()),
            focus_transfer_target: binder_handle(roots.focus.as_ref()),
            touchable_rectangles: rectangles.as_ptr(), touchable_rectangle_count: rectangles.len(),
            application_present: roots.application.is_some(),
            application_token: binder_handle(roots.application.as_ref().and_then(|application|
                application.token.as_ref())),
            application_name: roots.application.as_ref().map_or(std::ptr::null(),
                |application| application.name.as_ptr()),
            application_name_length: roots.application.as_ref().map_or(0,
                |application| application.name.len()),
            application_name_present: roots.application.is_some(),
            application_dispatching_timeout_millis: roots.application.as_ref().map_or(0,
                |application| application.dispatching_timeout_millis),
            crop_surface: std::ptr::null_mut(),
        };
        self.native_accessed.set(true);
        let crop = self.touchable_region_surface_control.as_ref().and_then(Weak::upgrade);
        if let Some(crop) = crop {
            let mut use_info = Some(use_info);
            let mut output = None;
            crop.with_native_surface(&mut |native| {
                facts.crop_surface = native;
                output = Some(use_info.take().expect("same SurfaceControl visits once")(&facts));
            });
            output.expect("same SurfaceControl completes its synchronous borrow")
        } else {
            use_info(&facts)
        }
    }
}
impl Drop for InputWindowHandle {
    fn drop(&mut self) {
        if self.native_accessed.get() {
            // NativeInputWindowHandle clears the crop weak ref before flushing, and
            // mInfo's strong Binder fields are destroyed after that destructor body.
            self.touchable_region_surface_control = None;
            native_binder_process::flush_pending_commands();
        }
    }
}
fn binder_handle(value: Option<&SpIBinder>) -> *mut c_void {
    value.map_or(std::ptr::null_mut(), |binder| binder.as_native().cast_mut().cast())
}
fn modified_utf8(value: &[u16]) -> Vec<u8> {
    extern "C" {
        fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
        fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    }
    let mut bytes = vec![0u8; unsafe {
        native_platform_string_encoded_length(value.as_ptr(), value.len()) } + 1];
    let used = unsafe {
        native_platform_string_encode(value.as_ptr(), value.len(), bytes.as_mut_ptr().cast()) };
    bytes.truncate(used);
    bytes
}
