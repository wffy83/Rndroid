// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/WallpaperManager.java
// Copyright (C) 2009 The Android Open Source Project

//! Pure same-instance WallpaperManager API. Its original Activity root remains
//! independent of the inward cached manager binding during failure readout.
use super::ContextWallpaperManager;
use binder::{SpIBinder,unstable_api::AsNative};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
impl ContextWallpaperManager{
    /// Original zoom setter on the same manager/token, retaining the Activity.
    pub fn set_wallpaper_zoom_out(&self,token:Option<&SpIBinder>,zoom:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_wallpaper_manager_sdk_zoom(token:*mut binder::unstable_api::AIBinder,zoom:f32)->*mut c_void;}
        let mut token=token.cloned();let raw=token.as_mut().map_or(std::ptr::null_mut(),AsNative::as_native_mut);
        let error=unsafe{native_wallpaper_manager_sdk_zoom(raw,zoom)};
        if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
    }
}
