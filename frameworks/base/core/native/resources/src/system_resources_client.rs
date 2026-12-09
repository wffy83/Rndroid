// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! System Resources client without duplicate Resources or AssetManager state.
#![deny(missing_docs)]
#[cfg(not(target_os = "android"))]
use native_framework_resources::{
    SystemResourceAssets, SystemResourceSource,
};
#[cfg(not(target_os = "android"))]
use std::ffi::c_void;
#[cfg(not(target_os = "android"))]
use native_handler_runtime::CallbackFailure;

#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_system_resources_with_source(
        callback: unsafe extern "C" fn(*mut c_void, *const SystemResourceSource) -> bool,
        context: *mut c_void,
        output: *mut bool,
    ) -> *mut c_void;
}

/// Resources.selectSystemTheme: pure selection, with no Resources.getSystem initialization.
pub fn select_system_theme(current: u32, target_sdk: i32,
    original: u32, holo: u32, dark: u32, device_default: u32) -> u32 {
    if current != 0 { current }
    else if target_sdk < 11 { original }
    else if target_sdk < 14 { holo }
    else if target_sdk < 24 { dark }
    else { device_default }
}

/// Retains the original system binding without constructing a second ResourcesImpl/AssetManager.
#[cfg(not(target_os = "android"))]
pub fn system_source() -> Result<SystemResourceAssets, CallbackFailure> {
    unsafe extern "C" fn receive(
        context: *mut c_void,
        source: *const SystemResourceSource,
    ) -> bool {
        let result = SystemResourceAssets::from_native_source(source).map_err(|error| match error {
            native_framework_resources::PackageResourcesError::Original { failure, .. } => failure,
            error => CallbackFailure::new(error),
        });
        let success = result.is_ok();
        *context.cast::<Option<Result<SystemResourceAssets, CallbackFailure>>>() = Some(result);
        success
    }
    let mut result: Option<Result<SystemResourceAssets, CallbackFailure>> = None;
    let mut success = false;
    // SAFETY: Receiver retains the same source during this synchronous borrow.
    let failure = unsafe {
        native_system_resources_with_source(
            receive,
            (&mut result as *mut Option<Result<SystemResourceAssets, CallbackFailure>>).cast(),
            &mut success,
        )
    };
    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
    match result {
        Some(Ok(source)) if success => Ok(source),
        Some(Err(cause)) => Err(cause),
        _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "Native Resources source callback omitted its result"))),
    }
}

mod package_resources_client;
mod typed_array_client;
pub use typed_array_client::TypedArray;
mod resource_reference_client;
pub use resource_reference_client::{
    AssetManager, ImageResourcesResult, ImageThemeResult, RawResourceStream, Resources, ResourcesSdkView,
};
mod resource_theme_client;
pub use resource_theme_client::{Theme, ThemedTypedArray, NullAttributeSetTypedArray,
    TypedArrayXmlPosition};

/// Original generated `com.android.internal.R.styleable` values from this framework-res.
// The aapt2 ID generator emits bare scalar constants for R.style Theme fallbacks; as with the
// storage-volume generated ID module below, the module boundary documents their common owner.
#[allow(missing_docs)]
pub mod styleables {
    include!(concat!(env!("OUT_DIR"), "/native_window_styleable.rs"));
}

/// Original framework-res string IDs used when building StorageVolume descriptions.
// These six aapt2-generated constants retain their exact R field names as the public API;
// gen_resource_ids.py emits scalar constants without per-field Rustdoc.
#[allow(missing_docs)]
pub mod storage_volume_strings {
    include!(concat!(env!("OUT_DIR"), "/native_storage_volume_strings.rs"));
}

mod resource_string_format_client;
/// Resources.getSystem().getString(id, argument), implemented by the original shared owner.
pub fn system_string_with_argument(id: u32, argument: &str) -> Result<String, String> {
    system_string_with_argument_classified(id, argument).map_err(|error| error.to_string())
}
/// Same system Resources.getString(id, argument), preserving its original typed
/// resource/formatter failure and independent source through final release.
pub fn system_string_with_argument_classified(id: u32, argument: &str)
    -> Result<String, ResourceReadError> {
    resource_string_format_client::string_argument(None, id, argument)
}
pub use package_resources_client::{AssetFileDescriptor, PackageResources, ResourceReadError};
/// TypedValue.complexToFloat on the original shared resource scalar implementation.
pub fn complex_to_float(data: u32) -> f32 {
    #[cfg(target_os = "android")]
    {
        extern "C" { fn native_typed_value_sdk_complex_to_float(data: u32) -> f32; }
        unsafe { native_typed_value_sdk_complex_to_float(data) }
    }
    #[cfg(not(target_os = "android"))]
    native_framework_resources::typed_value::complex_to_float(data)
}
/// System Resources.getDimensionPixelSize with its original catchable NotFound category.
pub fn system_dimension_pixel_size(id: u32) -> Result<i32, ResourceReadError> {
    package_resources_client::read_dimension_pixel_size(std::ptr::null(), id)
}
/// System Resources.getColor(id, null), including the existing system complex-color owner.
pub fn system_color(id: u32) -> Result<u32, ResourceReadError> {
    package_resources_client::read_color(std::ptr::null(), id)
}
/// Current system ResourcesImpl DisplayMetrics.density.
pub fn system_density() -> Result<f32, ResourceReadError> {
    package_resources_client::read_density(std::ptr::null())
}
/// System Resources.getString with its original catchable NotFound category.
pub fn system_string_classified(id: u32) -> Result<String, ResourceReadError> {
    package_resources_client::read_string(std::ptr::null(), id)
}
/// System Resources.getBoolean with the original catchable NotFound category.
pub fn system_boolean_classified(id: u32) -> Result<bool, ResourceReadError> {
    package_resources_client::read_boolean(std::ptr::null(), id)
}
/// Numeric/default TypedArray.getFloat projection on the same shared system ResourcesImpl.
pub fn system_numeric_float_array(id: u32, fallback: f32) -> Result<Vec<f32>, ResourceReadError> {
    package_resources_client::read_numeric_float_array(std::ptr::null(), id, fallback)
}
/// Resolves a symbolic name through the shared system ResourcesImpl.
pub fn system_named_identifier(name: &str, kind: &str, package: &str) -> Result<u32, String> {
    package_resources_client::named_identifier(std::ptr::null(), name, kind, package)
        .map_err(|error| error.to_string())
}
mod resource_xml_client;
pub use resource_xml_client::{ClassifiedXmlResourceError, XmlParserSdkView, XmlResourceAttribute, XmlResourceError,
    XmlResourceEvent, XmlResourceParser};
mod resource_unthemed_client;
pub use resource_unthemed_client::UnthemedTypedArray;
