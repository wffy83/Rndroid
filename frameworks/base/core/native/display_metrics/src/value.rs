// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/DisplayMetrics.java
// Copyright (C) 2006 The Android Open Source Project

//! android.util.DisplayMetrics (core/java/android/util/DisplayMetrics.java).
//! Values and class-initialized density belong to the one Framework artifact.
#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;
use native_application_abi::{Reference, SharedReference};
use std::sync::{Mutex, OnceLock};

/// Same-process synchronous representation for SDK calls.
pub mod wire;

/// Standard low density.
pub const DENSITY_LOW: i32 = 120;
/// Intermediate density.
pub const DENSITY_140: i32 = 140;
/// Standard medium density.
pub const DENSITY_MEDIUM: i32 = 160;
/// Intermediate density.
pub const DENSITY_180: i32 = 180;
/// Intermediate density.
pub const DENSITY_200: i32 = 200;
/// Television density.
pub const DENSITY_TV: i32 = 213;
/// Intermediate density.
pub const DENSITY_220: i32 = 220;
/// Standard high density.
pub const DENSITY_HIGH: i32 = 240;
/// Intermediate density.
pub const DENSITY_260: i32 = 260;
/// Intermediate density.
pub const DENSITY_280: i32 = 280;
/// Intermediate density.
pub const DENSITY_300: i32 = 300;
/// Standard extra-high density.
pub const DENSITY_XHIGH: i32 = 320;
/// Intermediate density.
pub const DENSITY_340: i32 = 340;
/// Intermediate density.
pub const DENSITY_360: i32 = 360;
/// Intermediate density.
pub const DENSITY_400: i32 = 400;
/// Intermediate density.
pub const DENSITY_420: i32 = 420;
/// Intermediate density.
pub const DENSITY_440: i32 = 440;
/// Intermediate density.
pub const DENSITY_450: i32 = 450;
/// Standard twice-extra-high density.
pub const DENSITY_XXHIGH: i32 = 480;
/// Intermediate density.
pub const DENSITY_520: i32 = 520;
/// Intermediate density.
pub const DENSITY_560: i32 = 560;
/// Intermediate density.
pub const DENSITY_600: i32 = 600;
/// Standard three-times-extra-high density.
pub const DENSITY_XXXHIGH: i32 = 640;
/// Reference density used throughout Android.
pub const DENSITY_DEFAULT: i32 = DENSITY_MEDIUM;
/// Converts DPI units to logical density.
pub const DENSITY_DEFAULT_SCALE: f32 = 1.0 / DENSITY_DEFAULT as f32;

// The two original static initializers read properties independently, in declaration order.
// Only DENSITY_DEVICE is subsequently mutable; this is not display-service state.
static DENSITIES: OnceLock<(Mutex<i32>, i32)> = OnceLock::new();
fn densities() -> &'static (Mutex<i32>, i32) {
    DENSITIES.get_or_init(|| {
        extern "C" { fn native_display_metrics_read_density() -> i32; }
        // SAFETY: the existing C++ bridge uses the original SystemProperties parser.
        let device = unsafe { native_display_metrics_read_density() };
        let stable = unsafe { native_display_metrics_read_density() };
        (Mutex::new(device), stable)
    })
}
/// Current process DENSITY_DEVICE, including ConfigurationController updates.
pub fn device_density() -> i32 { *densities().0.lock().unwrap() }
/// Class-initialized DENSITY_DEVICE_STABLE, unaffected by later updates.
pub fn stable_density() -> i32 { densities().1 }
/// Original mutable DENSITY_DEVICE assignment; does not change the stable density.
pub fn set_device_density(density: i32) { *densities().0.lock().unwrap() = density; }

/// Opaque ownership of the original immutable Framework FontScaleConverter.
/// SDK copies retain that object; conversion code and factory tables remain in Frame.
///
/// Holding table: reference / independent owning lease / same converter in copies /
/// replacement or final source drop releases this lease, without retaining Resources.
#[derive(Clone)]
pub struct FontScaleConverterSource(SharedReference);
impl FontScaleConverterSource {
    /// Adopts one original converter reference, without retaining it again.
    /// # Safety
    /// The reference was issued by the same-platform DisplayMetrics owner for its
    /// immutable FontScaleConverter. Its resident operations cover release RETURN.
    pub unsafe fn from_reference(reference: Reference) -> Self { Self(SharedReference::from_owned(reference)) }
    /// Borrows the owner-issued identity and lifetime operations for synchronous transport.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
impl std::fmt::Debug for FontScaleConverterSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FontScaleConverterSource").field(&self.0.as_ptr()).finish()
    }
}

/// All original physical/scaled fields. `new` is the zero-valued Java constructor;
/// `Default` is the existing Native shorthand for construction plus setToDefaults.
///
/// Holding table: font_scale_converter / independent owning lease / immutable original
/// converter shared by setTo and snapshots / replacement, setToDefaults or value drop.
#[derive(Clone, Debug)]
pub struct DisplayMetrics {
    /// Width in pixels.
    pub width_pixels: i32,
    /// Height in pixels.
    pub height_pixels: i32,
    /// Density in DPI.
    pub density_dpi: i32,
    /// Logical density.
    pub density: f32,
    /// Font-scaled logical density.
    pub scaled_density: f32,
    /// Original nullable converter field; clones preserve the same immutable object.
    pub font_scale_converter: Option<FontScaleConverterSource>,
    /// Physical horizontal DPI.
    pub xdpi: f32,
    /// Physical vertical DPI.
    pub ydpi: f32,
    /// Original fields before compatibility adjustment, in the same field order.
    pub noncompat: (i32, i32, i32, f32, f32, f32, f32),
}
impl Default for DisplayMetrics {
    fn default() -> Self {
        let mut value = Self::new();
        value.set_to_defaults();
        value
    }
}
impl DisplayMetrics {
    /// Original empty constructor; class initialization precedes its zero fields.
    pub fn new() -> Self {
        densities();
        Self { width_pixels: 0, height_pixels: 0, density_dpi: 0, density: 0.0,
            scaled_density: 0.0, font_scale_converter: None, xdpi: 0.0, ydpi: 0.0,
            noncompat: (0, 0, 0, 0.0, 0.0, 0.0, 0.0) }
    }
    /// Original setTo: copies every field and shares the same immutable converter.
    /// Rust's distinct mutable/shared borrows make self-copy an unnecessary operation.
    pub fn set_to(&mut self, other: &Self) { *self = other.clone(); }
    /// Original setToDefaults, including separate reads of mutable DENSITY_DEVICE.
    pub fn set_to_defaults(&mut self) {
        self.width_pixels = 0;
        self.height_pixels = 0;
        self.density = device_density() as f32 / DENSITY_DEFAULT as f32;
        self.density_dpi = device_density();
        self.scaled_density = self.density;
        self.xdpi = device_density() as f32;
        self.ydpi = device_density() as f32;
        self.noncompat = (self.width_pixels, self.height_pixels, self.density_dpi,
            self.density, self.scaled_density, self.xdpi, self.ydpi);
        self.font_scale_converter = None;
    }
    /// Original nullable typed equals; converter identity/content is deliberately ignored.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        self.equals_physical(other) && other.is_some_and(|other|
            self.scaled_density == other.scaled_density && self.noncompat.4 == other.noncompat.4)
    }
    /// Original equalsPhysical ignores scaled densities and fontScaleConverter.
    pub fn equals_physical(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self.width_pixels == other.width_pixels
            && self.height_pixels == other.height_pixels && self.density == other.density
            && self.density_dpi == other.density_dpi && self.xdpi == other.xdpi
            && self.ydpi == other.ydpi && self.noncompat.0 == other.noncompat.0
            && self.noncompat.1 == other.noncompat.1 && self.noncompat.2 == other.noncompat.2
            && self.noncompat.3 == other.noncompat.3 && self.noncompat.5 == other.noncompat.5
            && self.noncompat.6 == other.noncompat.6)
    }
    /// Original signed 32-bit hashCode, including overflow.
    pub fn hash_code(&self) -> i32 {
        self.width_pixels.wrapping_mul(self.height_pixels).wrapping_mul(self.density_dpi)
    }
}
impl PartialEq for DisplayMetrics {
    fn eq(&self, other: &Self) -> bool { self.equals(Some(other)) }
}
impl std::hash::Hash for DisplayMetrics {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.hash_code(), state);
    }
}
impl std::fmt::Display for DisplayMetrics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DisplayMetrics{{density={}, width={}, height={}, scaledDensity={}, xdpi={}, ydpi={}}}",
            native_float_client::to_string(self.density), self.width_pixels, self.height_pixels,
            native_float_client::to_string(self.scaled_density),
            native_float_client::to_string(self.xdpi), native_float_client::to_string(self.ydpi))
    }
}

/// Reconstitutes an owned converter reference for the same-version value wire.
/// # Safety
/// Exactly one owned reference is transferred, from this owner's paired converter
/// lifetime operations; data must be non-null and retain/release must match it.
pub unsafe fn converter_reference(data: *const std::ffi::c_void,
    retain: unsafe extern "C" fn(*const std::ffi::c_void),
    release: unsafe extern "C" fn(*const std::ffi::c_void)) -> Reference {
    unsafe { Reference::from_raw_parts(data, retain, release) }
}
