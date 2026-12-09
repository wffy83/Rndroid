// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! SurfaceControl.OnJankDataListener uses the original libgui transaction listener.
use super::SurfaceControl;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};

#[derive(Clone, Copy)]
#[repr(C)]
/// The original SurfaceFlinger classification of a presented frame.
pub struct JankData {
    /// Frame timeline's vsync ID.
    pub vsync_id: i64,
    /// The original SurfaceFlinger jank class bits.
    pub jank_type: i32,
}

type Callback = Box<dyn Fn(&[JankData]) + Send + Sync>;

#[repr(C)]
struct CallbackReference {
    context: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    deliver: unsafe extern "C" fn(*const c_void, *const JankData, usize),
}

/// Owns one registered native listener. libgui can still hold a delivery snapshot
/// after removal. Its retained callback context remains valid through that delivery.
pub struct JankListener(NonNull<c_void>);
// The wrapped JankDataListener and its callback use libgui's shared ownership.
unsafe impl Send for JankListener {}
unsafe impl Sync for JankListener {}

impl JankListener {
    /// Subscribes to the live layer. The callback runs on libgui's delivery thread.
    pub fn register(surface: &SurfaceControl,
        receive: impl Fn(&[JankData]) + Send + Sync + 'static) -> Option<Self> {
        let surface = surface.native_lease()?;
        let callback: Arc<Callback> = Arc::new(Box::new(receive));
        let reference = CallbackReference {
            context: Arc::as_ptr(&callback).cast(), retain, release, deliver,
        };
        let listener = unsafe {
            native_surface_control_add_jank_listener(surface.borrowed_native_handle(), &reference)
        };
        NonNull::new(listener).map(Self)
    }
}

impl Drop for JankListener {
    fn drop(&mut self) {
        unsafe { native_surface_control_remove_jank_listener(self.0.as_ptr()); }
    }
}

impl SurfaceControl {
    /// Asks SurfaceFlinger to flush pending jank data for this live layer.
    pub fn flush_jank_data(&self) {
        if let Some(surface) = self.native_lease() {
            unsafe { native_surface_control_flush_jank_data(surface.borrowed_native_handle()); }
        }
    }

    /// Reads the original layer ID from the current native SurfaceControl.
    pub fn jank_layer_id(&self) -> i32 {
        self.native_lease().map_or(-1, |surface| unsafe {
            native_surface_control_jank_layer_id(surface.borrowed_native_handle())
        })
    }
}

// ABI-INTEROP: nativeCreateJankDataListenerWrapper
unsafe extern "C" fn retain(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<Callback>());
}

// ABI-INTEROP: nativeRemoveJankDataListener
unsafe extern "C" fn release(context: *const c_void) {
    Arc::decrement_strong_count(context.cast::<Callback>());
}

// ABI-INTEROP: onJankDataAvailable
unsafe extern "C" fn deliver(context: *const c_void, data: *const JankData, count: usize) {
    if count != 0 {
        let callback = &*context.cast::<Callback>();
        callback(std::slice::from_raw_parts(data, count));
    }
}

extern "C" {
    fn native_surface_control_add_jank_listener(surface: *mut c_void,
        callback: *const CallbackReference) -> *mut c_void;
    fn native_surface_control_remove_jank_listener(listener: *mut c_void);
    fn native_surface_control_flush_jank_data(surface: *mut c_void);
    fn native_surface_control_jank_layer_id(surface: *mut c_void) -> i32;
}
