// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/DisplayMetrics.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless APP SDK reference to the same mutable Framework DisplayMetrics instance.
#![deny(missing_docs)]
use native_application_abi::{Reference, ReferenceClass, SharedReference};
use std::ffi::c_void;
extern "C" {
    fn native_display_metrics_sdk_density_dpi(metrics: &DisplayMetrics) -> i32;
    fn native_display_metrics_sdk_set_density_dpi(metrics: &DisplayMetrics, value: i32);
    fn native_display_metrics_density(stable: bool) -> i32;
}
/// Original DENSITY_DEVICE_STABLE, from the same shared DisplayMetrics owner.
pub fn stable_density() -> i32 { unsafe { native_display_metrics_density(true) } }
/// Field access operations issued alongside a retained DisplayMetrics.
#[repr(C)]
pub struct FieldReaders {
    /// Reads the current widthPixels.
    pub width_pixels: unsafe extern "C" fn(*const c_void) -> i32,
    /// Reads the current heightPixels.
    pub height_pixels: unsafe extern "C" fn(*const c_void) -> i32,
    /// Reads the current logical density.
    pub density: unsafe extern "C" fn(*const c_void) -> f32,
    /// Reads the current scaledDensity.
    pub scaled_density: unsafe extern "C" fn(*const c_void) -> f32,
    /// Reads the current horizontal DPI.
    pub xdpi: unsafe extern "C" fn(*const c_void) -> f32,
}

/// The original object, independently retained after the Resources getter returns.
#[repr(C)]
#[derive(Clone)]
pub struct DisplayMetrics {
    object: SharedReference,
    readers: &'static FieldReaders,
}

impl DisplayMetrics {
    /// Adopts one owner-issued lease and the readers for that same allocation.
    ///
    /// # Safety
    /// The original DisplayMetrics owner supplies the object and its exact reader table.
    pub unsafe fn from_owner(object: SharedReference, readers: &'static FieldReaders) -> Self {
        assert!(object.as_reference().has_class(ReferenceClass::DISPLAY_METRICS));
        Self { object, readers }
    }

    /// Lends the original owner descriptor for a synchronous platform operation.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }

    /// Original public DisplayMetrics.widthPixels at this field read, not constructor snapshot.
    pub fn width_pixels(&self) -> i32 {
        unsafe { (self.readers.width_pixels)(self.object.as_ptr()) }
    }
    /// Original public DisplayMetrics.heightPixels at this field read.
    pub fn height_pixels(&self) -> i32 {
        unsafe { (self.readers.height_pixels)(self.object.as_ptr()) }
    }
    /// Original density at this field read; configuration updates mutate this
    /// same instance even after the Resources getter's temporary lease ends.
    pub fn density(&self) -> f32 { unsafe { (self.readers.density)(self.object.as_ptr()) } }
    /// Original densityDpi at this read of the same mutable instance.
    pub fn density_dpi(&self) -> i32 {
        unsafe { native_display_metrics_sdk_density_dpi(self) }
    }
    /// Original direct write to DisplayMetrics.densityDpi on this same mutable instance.
    pub fn set_density_dpi(&self, value: i32) {
        unsafe { native_display_metrics_sdk_set_density_dpi(self, value); }
    }
    /// Original scaledDensity at this field read, not a ResourcesImpl refresh.
    pub fn scaled_density(&self) -> f32 { unsafe { (self.readers.scaled_density)(self.object.as_ptr()) } }
    /// Original xdpi at this field read.
    pub fn xdpi(&self) -> f32 { unsafe { (self.readers.xdpi)(self.object.as_ptr()) } }
}
