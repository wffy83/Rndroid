// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Client calls for the original IWindowManager watchers.
use binder::{SpIBinder, unstable_api::{AIBinder, AsNative}};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

extern "C" {
    fn native_wm_watch_rotation(listener: *mut AIBinder, display: i32, output: *mut i32) -> *mut c_void;
    fn native_wm_remove_rotation_watcher(listener: *mut AIBinder) -> *mut c_void;
    fn native_wm_register_wallpaper_visibility_listener(
        listener: *mut AIBinder, display: i32, output: *mut i32,
    ) -> *mut c_void;
    fn native_wm_unregister_wallpaper_visibility_listener(listener: *mut AIBinder, display: i32) -> *mut c_void;
}

fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

/// The supplied IRotationWatcher remains the identity for explicit removal.
pub fn watch_rotation(listener: &mut SpIBinder, display: i32) -> Result<i32, CallbackFailure> {
    let mut rotation = 0;
    complete(unsafe { native_wm_watch_rotation(listener.as_native_mut(), display, &mut rotation) })?;
    Ok(rotation)
}

/// Original removal from the WMS watcher list.
pub fn remove_rotation_watcher(listener: &mut SpIBinder) -> Result<(), CallbackFailure> {
    complete(unsafe { native_wm_remove_rotation_watcher(listener.as_native_mut()) })
}

/// Registers with the WMS-owned wallpaper observer list and returns current visibility.
pub fn register_wallpaper_visibility_listener(listener: &mut SpIBinder, display: i32)
    -> Result<bool, CallbackFailure> {
    let mut visible = 0;
    complete(unsafe {
        native_wm_register_wallpaper_visibility_listener(listener.as_native_mut(), display, &mut visible)
    })?;
    Ok(visible != 0)
}

/// Removes the supplied IWallpaperVisibilityListener from the same display.
pub fn unregister_wallpaper_visibility_listener(listener: &mut SpIBinder, display: i32)
    -> Result<(), CallbackFailure> {
    complete(unsafe { native_wm_unregister_wallpaper_visibility_listener(listener.as_native_mut(), display) })
}
