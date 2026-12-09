// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/WallpaperManager.java
// Copyright (C) 2009 The Android Open Source Project

//! WallpaperManager's original window-session operation. This method does not
//! route through IWallpaperManager or create another manager/cache.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::{AIBinder,new_spibinder};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C"{fn AIBinder_incStrong(value:*mut AIBinder);fn AIBinder_decStrong(value:*mut AIBinder);}
fn set_zoom(window:Option<&binder::SpIBinder>,zoom:f32)->Result<(),CallbackFailure>{
    // Preserve the original ordered comparisons: NaN passes this zoom check.
    if matches!(zoom.partial_cmp(&0.0),Some(std::cmp::Ordering::Less))
        || matches!(zoom.partial_cmp(&1.0),Some(std::cmp::Ordering::Greater)){
        return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
            "zoom must be between 0 and 1: {}",native_float_client::to_string(zoom)).to_utf16_vec())));
    }
    let window=window.ok_or_else(||native_throwable_sdk::illegal_argument_message(Some(
        &"windowToken must not be null".to_utf16_vec())))?;
    let session=crate::native_window_manager_global_session::get_window_session()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    session.set_wallpaper_zoom_out_status(Some(window),zoom)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
        .map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
}
/// # Safety
/// Token is borrowed to synchronous RETURN. The same Session decides identity,
/// window ownership and the remotely one-way execution/error policy.
// API: M:android.app.WallpaperManager#setWallpaperZoomOut(android.os.IBinder,float)
#[no_mangle]
pub unsafe extern "C" fn native_wallpaper_manager_sdk_zoom(token:*mut AIBinder,zoom:f32)->*mut c_void{
    let result=(||{
        let window=if token.is_null(){None}else{
            AIBinder_incStrong(token);
            match new_spibinder(token){Some(value)=>Some(value),None=>{
                AIBinder_decStrong(token);return Err(native_throwable_sdk::null_pointer_failure());
            }}
        };
        set_zoom(window.as_ref(),zoom)
    })();
    match result{Ok(())=>std::ptr::null_mut(),Err(error)=>error.into_owned_handle()}
}
