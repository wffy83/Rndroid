// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow in-process AssetManager system-assets client; no owner state is statically copied.

#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_assets_client;

use native_framework_resources::{
    FrameworkAssets, NativeConfiguration, PackageResourcesConfiguration,
};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use std::ffi::{c_char, c_void, CStr};

#[cfg(native_framework_libcore)]
use crate::native_system_assets::native_system_assets_configure;
extern "C" {
    fn native_system_assets_acquire(error: *mut c_char, capacity: usize) -> *mut c_void;
    #[cfg(not(native_framework_libcore))] fn native_system_assets_configure(
        configuration: *const c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
}

/// Applies ResourcesImpl's qualifiers to the same system manager under the AssetManager lock.
pub fn configure(configuration: &PackageResourcesConfiguration) -> Result<(), String> {
    let configuration =
        NativeConfiguration::new(configuration).map_err(|error| error.to_string())?;
    let mut error = [0 as c_char; 512];
    // SAFETY: Configuration and its locale string outlive the synchronous C call.
    if unsafe {
        native_system_assets_configure(
            configuration.as_native_handle(),
            error.as_mut_ptr(),
            error.len(),
        )
    } {
        Ok(())
    } else {
        // SAFETY: The initialized buffer remains NUL terminated.
        Err(unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned())
    }
}

/// Retains the original owner image's system ApkAssets without constructing a private graph.
pub fn system_assets() -> Result<FrameworkAssets, String> {
    let mut error = [0 as c_char; 512];
    // SAFETY: Buffer is writable. The owner returns an independently owned C graph handle.
    let assets = unsafe { native_system_assets_acquire(error.as_mut_ptr(), error.len()) };
    if assets.is_null() {
        // SAFETY: Zero-initialized buffer is NUL-terminated on every failure path.
        return Err(unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned());
    }
    // SAFETY: Transfer the fresh handle exactly once; the wrapper calls the original C deleter.
    unsafe { FrameworkAssets::from_owned_native_handle(assets) }.map_err(|error| error.to_string())
}
