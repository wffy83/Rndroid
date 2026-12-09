// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/DisplayMetrics.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.util.DisplayMetrics' original mutable allocations and Android SDK boundary.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_metrics;
#[cfg(not(native_framework_libcore))]
extern crate native_font_scale_converter;

use std::sync::Mutex;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use std::{ffi::c_void, sync::Arc};
use native_application_abi::{Reference, ReferenceClass, SharedReference};
use native_display_metrics_object_client::{DisplayMetrics as SdkDisplayMetrics, FieldReaders};
pub use native_display_metrics_value::{DisplayMetrics, device_density, stable_density, set_device_density};

/// One original mutable DisplayMetrics allocation, distinct from its value projections.
/// ResourcesImpl retains this final field; setTo/configuration updates mutate its fields.
///
/// Holding table: fields / shared owning Arc / same live mutable metrics allocation /
/// last ResourcesImpl, generation or independent SDK getter lease drop.
#[derive(Clone, Debug)]
pub struct DisplayMetricsObject(Arc<Mutex<DisplayMetrics>>);
impl DisplayMetricsObject {
    /// Original field construction, with no property/cache or ResourcesImpl owner duplication.
    pub fn new(value: DisplayMetrics) -> Self { Self(Arc::new(Mutex::new(value))) }
    /// Retains the real SDK object for a standalone platform crate.
    #[cfg(not(native_framework_libcore))]
    pub fn retain_sdk(metrics: &SdkDisplayMetrics) -> Self {
        let pointer = metrics.as_reference().as_ptr().cast::<Mutex<DisplayMetrics>>();
        unsafe {
            Arc::increment_strong_count(pointer);
            Self(Arc::from_raw(pointer))
        }
    }
    /// Reads only the original nullable converter field; conversion runs outside its lock.
    pub fn font_scale_converter(&self) -> Option<Arc<crate::native_font_scale_converter::FontScaleConverter>> {
        let source = self.fields().font_scale_converter.clone();
        source.as_ref().map(converter_from_source)
    }
    /// Same-platform original field access, with no foreign-layout reinterpretation.
    pub fn fields(&self) -> std::sync::MutexGuard<'_, DisplayMetrics> { self.0.lock().unwrap() }
    /// Same original instance's field allocation for Resources' retained asset
    /// generation. This clones only the Arc, not its fields or class state.
    /// Instance creation, SDK issuance and device/stable density remain here.
    pub fn shared_fields(&self) -> Arc<Mutex<DisplayMetrics>> { self.0.clone() }
    /// A transient copy for existing original metrics calculations, not an escaped SDK object.
    pub fn snapshot(&self) -> DisplayMetrics { self.fields().clone() }
    /// Original setTo copies fields into the same instance, without replacing its identity.
    pub fn set_to(&self, metrics: &DisplayMetrics) { self.fields().set_to(metrics); }
    /// Public getter lease of this same object. It does not retain ResourcesImpl/AssetManager.
    pub fn sdk_reference(&self) -> SdkDisplayMetrics {
        let reference = unsafe { Reference::from_class_parts(
            Arc::into_raw(self.0.clone()).cast(), retain_metrics, release_metrics,
            ReferenceClass::DISPLAY_METRICS,
        ) };
        let object = unsafe { SharedReference::from_owned(reference) };
        unsafe { SdkDisplayMetrics::from_owner(object, &FIELD_READERS) }
    }
}

static FIELD_READERS: FieldReaders = FieldReaders {
    width_pixels,
    height_pixels,
    density,
    scaled_density,
    xdpi,
};

fn sdk_fields(metrics: &SdkDisplayMetrics) -> &Mutex<DisplayMetrics> {
    // The sealed SDK value retains the original allocation issued by sdk_reference.
    unsafe { &*metrics.as_reference().as_ptr().cast() }
}

/// Copies the caller-supplied DisplayMetrics into the updateConfiguration calculation.
pub fn snapshot_sdk(metrics: &SdkDisplayMetrics) -> DisplayMetrics {
    sdk_fields(metrics).lock().unwrap().clone()
}

// API: M:android.content.res.Resources#getDisplayMetrics()
unsafe extern "C" fn retain_metrics(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<DisplayMetrics>>());
}
// API: M:android.content.res.Resources#getDisplayMetrics()
unsafe extern "C" fn release_metrics(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<DisplayMetrics>>()));
}
// API: F:android.util.DisplayMetrics#widthPixels
unsafe extern "C" fn width_pixels(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<DisplayMetrics>>()).lock().unwrap().width_pixels
}
// API: F:android.util.DisplayMetrics#heightPixels
unsafe extern "C" fn height_pixels(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<DisplayMetrics>>()).lock().unwrap().height_pixels
}
// API: F:android.util.DisplayMetrics#density
unsafe extern "C" fn density(data: *const c_void) -> f32 {
    (*data.cast::<Mutex<DisplayMetrics>>()).lock().unwrap().density
}
/// Same constructor-issued DisplayMetrics allocation, reading its live field.
// API: F:android.util.DisplayMetrics#densityDpi
#[no_mangle]
pub extern "C" fn native_display_metrics_sdk_density_dpi(metrics: &SdkDisplayMetrics) -> i32 {
    sdk_fields(metrics).lock().unwrap().density_dpi
}
/// Same constructor-issued DisplayMetrics allocation, writing its live densityDpi field.
// API: F:android.util.DisplayMetrics#densityDpi
#[no_mangle]
pub extern "C" fn native_display_metrics_sdk_set_density_dpi(metrics: &SdkDisplayMetrics, value: i32) {
    sdk_fields(metrics).lock().unwrap().density_dpi = value;
}
// API: F:android.util.DisplayMetrics#scaledDensity
unsafe extern "C" fn scaled_density(data: *const c_void) -> f32 {
    (*data.cast::<Mutex<DisplayMetrics>>()).lock().unwrap().scaled_density
}
// API: F:android.util.DisplayMetrics#xdpi
unsafe extern "C" fn xdpi(data: *const c_void) -> f32 {
    (*data.cast::<Mutex<DisplayMetrics>>()).lock().unwrap().xdpi
}

#[no_mangle]
/// Reads the original class-initialized device or stable density from its single owner.
// API: F:android.util.DisplayMetrics#DENSITY_DEVICE_STABLE
pub extern "C" fn native_display_metrics_density(stable: bool) -> i32 {
    if stable { stable_density() } else { device_density() }
}

/// Same original Factory result, retained as opaque ownership in metric value copies.
pub fn font_scale_converter_for_scale(scale: f32)
    -> Option<native_display_metrics_value::FontScaleConverterSource> {
    crate::native_font_scale_converter::for_scale(scale).map(|converter| unsafe {
        native_display_metrics_value::FontScaleConverterSource::from_reference(Reference::from_raw_parts(
            Arc::into_raw(converter).cast(), retain_converter, release_converter,
        ))
    })
}
/// Reborrows the converter originally issued by this owner, with an independent Arc.
/// The immutable value field has no APP conversion implementation or factory state.
pub fn converter_from_source(source: &native_display_metrics_value::FontScaleConverterSource)
    -> Arc<crate::native_font_scale_converter::FontScaleConverter> {
    let data = source.as_reference().as_ptr().cast::<crate::native_font_scale_converter::FontScaleConverter>();
    // The Source constructor's issuer contract is retained through every copy/wire.
    unsafe { Arc::increment_strong_count(data); Arc::from_raw(data) }
}
// API: M:android.util.TypedValue#applyDimension(int,float,android.util.DisplayMetrics)
unsafe extern "C" fn retain_converter(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<crate::native_font_scale_converter::FontScaleConverter>());
}
// API: M:android.util.TypedValue#applyDimension(int,float,android.util.DisplayMetrics)
unsafe extern "C" fn release_converter(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<crate::native_font_scale_converter::FontScaleConverter>()));
}
