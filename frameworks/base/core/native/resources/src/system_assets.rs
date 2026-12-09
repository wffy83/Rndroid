// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! AssetManager.sSystem and its system ApkAssets, in one process-shared owner image.
//!
//! Native Zygote constructs this owner before fork. Children load the same SONAME without exec
//! and inherit the graph. Resources.mSystem and its default configuration have a distinct shared
//! owner. Resource preload caches remain unclosed; successful asset creation is not readiness.

#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_assets;
#[cfg(not(native_framework_libcore))]
extern crate native_apk_assets;

use native_framework_resources::{FrameworkAssets, NativeCallback};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use crate::native_overlay_config::create_android_immutable_framework_idmaps;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use parking_lot::ReentrantMutex;

extern "C" {
    fn native_framework_assets_retain(assets: *const c_void) -> *mut c_void;
    #[cfg(all(target_os = "android", native_framework_libcore))]
    fn native_framework_assets_alias_base(assets: *const c_void) -> *mut c_void;
    fn native_framework_assets_create_system_manager(
        assets: *const c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn native_framework_assets_destroy_system_manager(manager: *mut c_void);
    fn native_framework_assets_configure_system_manager(
        manager: *mut c_void,
        configuration: *const c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    fn native_framework_assets_with_system_manager(
        manager: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
        context: *mut c_void,
    ) -> bool;
    fn native_framework_assets_read_system_config(
        manager: *mut c_void,
        callback: NativeCallback,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
}

struct SystemManager(NonNull<c_void>);

// SAFETY: The manager is accessed only under its own Java-equivalent monitor, followed by
// the mature C++ lock. No unprotected manager pointer is exposed to a client.
unsafe impl Send for SystemManager {}
unsafe impl Sync for SystemManager {}

impl Drop for SystemManager {
    fn drop(&mut self) {
        // SAFETY: This wrapper exclusively owns the C allocation.
        unsafe { native_framework_assets_destroy_system_manager(self.0.as_ptr()) };
    }
}

struct SystemAssets {
    // Original static sSystemApkAssets is a DISTINCT array from the array
    // assigned to sSystem.mApkAssets by setApkAssets, with the SAME elements.
    #[cfg(target_os = "android")]
    _system_apk_assets: Arc<crate::native_apk_assets::ApkAssetsArray>,
    text_value: native_framework_resources::AssetManagerValue,
    // AssetManager.this is distinct from the static AssetManager.sSync construction lock.
    // Every projection of this same singleton retains this very monitor allocation.
    java_monitor: Arc<ReentrantMutex<()>>,
    manager: SystemManager,
    assets: FrameworkAssets,
}

// AssetManager.sSync protects construction; this is not a Resources/Package state registry.
// The primary and secondary Zygote each finish construction and release this lock before fork.
static SYSTEM: Mutex<Option<Arc<SystemAssets>>> = Mutex::new(None);
const FRAMEWORK_APK_PATH: &str = "/system/framework/framework-res.apk";

fn create_system_assets() -> Result<SystemAssets, String> {
    let assets = FrameworkAssets::load_framework(FRAMEWORK_APK_PATH)
        .map_err(|error| error.to_string())?;
    #[cfg(target_os = "android")]
    let mut apks = {
        let graph = assets.native_graph_lease();
        assets.native_apk_assets().into_iter().map(|peer| unsafe {
            crate::native_apk_assets::ApkAssets::from_system(peer, graph.clone())
        }).collect::<Vec<_>>()
    };
    let overlays =
        create_android_immutable_framework_idmaps().map_err(|error| error.to_string())?;
    let mut assets = assets;
    for overlay in overlays.idmap_paths() {
        assets = assets.with_overlays(std::slice::from_ref(overlay))
            .map_err(|error| error.to_string())?;
        #[cfg(target_os = "android")]
        {
            let graph = assets.native_graph_lease();
            // Original per-Apk StringBlock is constructed immediately after
            // this load, before attempting the next immutable overlay load.
            let peer = *assets.native_apk_assets().last().expect("new overlay in native graph");
            apks.push(unsafe { crate::native_apk_assets::ApkAssets::from_system(peer, graph) });
        }
    }
    #[cfg(target_os = "android")]
    let system_apk_assets = crate::native_apk_assets::ApkAssetsArray::new(apks);
    #[cfg(target_os = "android")]
    let assets = {
        let apks = crate::native_apk_assets::ApkAssetsArray::new(system_apk_assets.assets().to_vec());
        assets.with_apk_assets(
            native_framework_resources::ApkAssetsArrayReference::new(apks.reference()))
    };
    let text_value = native_framework_resources::AssetManagerValue::default();
    let mut error = [0 as c_char; 512];
    // SAFETY: Assets and error storage live throughout the call. C retains the same graph.
    let manager = unsafe {
        native_framework_assets_create_system_manager(
            assets.as_native_handle(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    let manager = NonNull::new(manager).ok_or_else(|| {
        // SAFETY: The initialized buffer is NUL-terminated by the C bridge on failure.
        unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    })?;
    Ok(SystemAssets {
        #[cfg(target_os = "android")]
        _system_apk_assets: system_apk_assets,
        text_value,
        java_monitor: Arc::new(ReentrantMutex::new(())),
        manager: SystemManager(manager),
        assets,
    })
}

fn system_instance() -> Result<Arc<SystemAssets>, String> {
    let mut system = SYSTEM
        .lock()
        .map_err(|_| "system AssetManager lock poisoned".to_owned())?;
    if system.is_none() {
        // A failed construction leaves the owner uninitialized, as in the original lazy path.
        *system = Some(Arc::new(create_system_assets()?));
    }
    Ok(system.as_ref().expect("initialized system AssetManager").clone())
}

/// Same-platform projection of the original system AssetManager.this monitor. This is the
/// monitor of the once-constructed live manager, not a function-address key or another lock.
pub fn java_monitor() -> Result<Arc<ReentrantMutex<()>>, String> {
    Ok(system_instance()?.java_monitor.clone())
}

/// Same original system AssetManager.mValue, not ResourcesImpl's own temporary
/// TypedValue. Called only after that same manager has been constructed.
pub fn text_value() -> Result<native_framework_resources::AssetManagerValue, String> {
    Ok(system_instance()?.text_value.clone())
}

/// Same-platform read of the original system manager and its same mApkAssets
/// array. Other stateless SDK raw graph projections do not manufacture caches.
pub fn framework_assets() -> Result<FrameworkAssets, String> {
    Ok(system_instance()?.assets.clone())
}

/// Shares the preloaded native backing with one ordinary, explicit framework APK load.
/// The returned ApkAssets has its own slot and StringBlock, with the original load flags.
#[cfg(all(target_os = "android", native_framework_libcore))]
pub(crate) fn alias_loaded_framework_apk(path: &CStr) -> Option<Arc<crate::native_apk_assets::ApkAssets>> {
    if path.to_bytes() != FRAMEWORK_APK_PATH.as_bytes() {
        return None;
    }
    let assets = SYSTEM.lock().ok()?.as_ref()?.assets.clone();
    // The local graph lease covers creation. The new handle owns its own native backing lease.
    let handle = unsafe { native_framework_assets_alias_base(assets.as_native_handle()) };
    NonNull::new(handle).map(|handle| unsafe {
        crate::native_apk_assets::ApkAssets::from_loaded(handle.as_ptr())
    })
}

fn with_system<T>(read: impl FnOnce(&SystemAssets) -> Result<T, String>) -> Result<T, String> {
    let system = system_instance()?;
    // sSync protects only lazy construction, as in Java. It is not retained through a
    // foreign callback, or used to impersonate the per-instance AssetManager monitor.
    let _monitor = system.java_monitor.lock();
    read(&system)
}

unsafe fn report_error(buffer: *mut c_char, capacity: usize, error: &str) {
    if buffer.is_null() || capacity == 0 {
        return;
    }
    let count = error.len().min(capacity - 1);
    std::ptr::copy_nonoverlapping(error.as_ptr(), buffer.cast::<u8>(), count);
    *buffer.add(count) = 0;
}

/// Configures the original system AssetManager, without replacing its graph or manager.
///
/// # Safety
/// Configuration must borrow a live NativeConfiguration; error is writable for capacity bytes.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_system_assets_configure(
    configuration: *const c_void,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    match with_system(|system| {
        Ok(native_framework_assets_configure_system_manager(
            system.manager.0.as_ptr(),
            configuration,
            error,
            capacity,
        ))
    }) {
        Ok(result) => result,
        Err(cause) => {
            report_error(error, capacity, &cause);
            false
        }
    }
}

/// Reads framework facts through the same configured system manager.
///
/// # Safety
/// Callback copies borrowed values synchronously and must not reenter this owner. Output uses
/// native_framework_resources_destroy. Context and error storage must be valid for the call.
pub(crate) unsafe fn native_system_assets_read_config(
    callback: NativeCallback,
    context: *mut c_void,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    match with_system(|system| {
        Ok(native_framework_assets_read_system_config(
            system.manager.0.as_ptr(),
            callback,
            context,
            error,
            capacity,
        ))
    }) {
        Ok(result) => result,
        Err(cause) => {
            report_error(error, capacity, &cause);
            std::ptr::null_mut()
        }
    }
}

/// Borrows the mature C++ manager for a synchronous original-owner resource reader.
///
/// # Safety
/// Callback must only read AssetManager2, must neither retain its pointer nor reenter this owner,
/// and must keep its context valid. Error storage is writable for capacity bytes.
pub(crate) unsafe fn with_configured_manager(
    callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    context: *mut c_void,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    match with_system(|system| {
        Ok(native_framework_assets_with_system_manager(
            system.manager.0.as_ptr(),
            callback,
            context,
        ))
    }) {
        Ok(result) => result,
        Err(cause) => {
            report_error(error, capacity, &cause);
            false
        }
    }
}

/// Standalone Resources borrows the same C++ manager from its existing owner image.
///
/// # Safety
/// Callback, context and diagnostic buffer must satisfy with_configured_manager.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_assets_with_manager(
    callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    context: *mut c_void,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    with_configured_manager(callback, context, error, capacity)
}

/// Performs the AssetManager construction portion of the original Zygote preload path.
///
/// # Safety
/// A non-null error buffer must be writable for capacity bytes for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn native_system_assets_preload(error: *mut c_char, capacity: usize) -> bool {
    match with_system(|_| Ok(())) {
        Ok(()) => true,
        Err(cause) => {
            report_error(error, capacity, &cause);
            false
        }
    }
}

/// Returns an owned handle retaining the exact system ApkAssets, with original lazy retry.
///
/// # Safety
/// A non-null error buffer must be writable for capacity bytes. A successful result must be
/// transferred once to the Resources wrapper or released by native_framework_resources_destroy.
#[no_mangle]
pub unsafe extern "C" fn native_system_assets_acquire(
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    match with_system(|system| {
        let retained = native_framework_assets_retain(system.assets.as_native_handle());
        if retained.is_null() {
            Err("failed to retain system ApkAssets".to_owned())
        } else {
            Ok(retained)
        }
    }) {
        Ok(assets) => assets,
        Err(cause) => {
            report_error(error, capacity, &cause);
            std::ptr::null_mut()
        }
    }
}
