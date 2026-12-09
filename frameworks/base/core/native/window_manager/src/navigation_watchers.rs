// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IWindowManager's rotation and wallpaper watchers on the cached WMG service.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use super::{get_service, LocalWindowManager, DESCRIPTOR};
use binder::{SpIBinder, unstable_api::{AIBinder, new_spibinder}};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
use std::ffi::c_void;

const WATCH_ROTATION: u32 = 50;
const REMOVE_ROTATION_WATCHER: u32 = 51;
const GET_PREFERRED_OPTIONS_PANEL_GRAVITY: u32 = 53;
const REGISTER_WALLPAPER_VISIBILITY: u32 = 64;
const UNREGISTER_WALLPAPER_VISIBILITY: u32 = 65;

#[derive(Clone, Copy)]
enum Request {
    WatchRotation(i32),
    RemoveRotationWatcher,
    PreferredOptionsPanelGravity(i32),
    RegisterWallpaperVisibility(i32),
    UnregisterWallpaperVisibility(i32),
}

impl Request {
    fn code(self) -> u32 {
        match self {
            Self::WatchRotation(_) => WATCH_ROTATION,
            Self::RemoveRotationWatcher => REMOVE_ROTATION_WATCHER,
            Self::PreferredOptionsPanelGravity(_) => GET_PREFERRED_OPTIONS_PANEL_GRAVITY,
            Self::RegisterWallpaperVisibility(_) => REGISTER_WALLPAPER_VISIBILITY,
            Self::UnregisterWallpaperVisibility(_) => UNREGISTER_WALLPAPER_VISIBILITY,
        }
    }

    fn display(self) -> Option<i32> {
        match self {
            Self::WatchRotation(display) | Self::PreferredOptionsPanelGravity(display)
            | Self::RegisterWallpaperVisibility(display)
            | Self::UnregisterWallpaperVisibility(display) => Some(display),
            Self::RemoveRotationWatcher => None,
        }
    }

    fn has_result(self) -> bool {
        matches!(self, Self::WatchRotation(_) | Self::PreferredOptionsPanelGravity(_)
            | Self::RegisterWallpaperVisibility(_))
    }

    fn run(self, listener: Option<SpIBinder>) -> Result<Option<i32>, CallbackFailure> {
        let service = get_service()
            .map_err(|failure| failure.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(local) = &service.local {
            let owner = unsafe { local.table::<LocalWindowManager>() };
            let context = local.context();
            // The original local AIDL interface calls the same WMS authority.
            return unsafe {
                match self {
                    Self::WatchRotation(display) =>
                        (owner.watch_rotation)(context, listener, display).map(Some),
                    Self::RemoveRotationWatcher =>
                        (owner.remove_rotation_watcher)(context, listener.as_ref()).map(|()| None),
                    Self::PreferredOptionsPanelGravity(display) =>
                        (owner.preferred_options_panel_gravity)(context, display).map(Some),
                    Self::RegisterWallpaperVisibility(display) =>
                        (owner.register_wallpaper_visibility_listener)(context, listener, display)
                            .map(|visible| Some(i32::from(visible))),
                    Self::UnregisterWallpaperVisibility(display) =>
                        (owner.unregister_wallpaper_visibility_listener)(context, listener.as_ref(), display)
                            .map(|()| None),
                }
            };
        }
        let response = native_binder_failure_sdk::transact_with_descriptor(
            &service.binder, &DESCRIPTOR.to_utf16_vec(), self.code(), 0, true, |mut parcel| {
                if !matches!(self, Self::PreferredOptionsPanelGravity(_)) {
                    native_binder_failure_sdk::write_strong_binder(&mut parcel, listener.as_ref())?;
                }
                if let Some(display) = self.display() {
                    native_binder_failure_sdk::write_int(&mut parcel, display)?;
                }
                Ok(())
            },
        ).map_err(|failure| failure.failure)?;
        let reply = response.parcel.ok_or_else(missing_reply)?;
        native_binder_failure_sdk::read_exception(reply.borrowed_ref())
            .map_err(|failure| failure.failure)?;
        Ok(self.has_result().then(|| native_binder_death::proxy::read_int(reply.borrowed_ref())))
    }
}

pub(crate) fn preferred_options_panel_gravity(display: i32) -> Result<i32, CallbackFailure> {
    Request::PreferredOptionsPanelGravity(display).run(None)
        .map(|value| value.expect("options panel gravity reply"))
}

pub(crate) fn watch_rotation(listener: &SpIBinder, display: i32) -> Result<(), CallbackFailure> {
    Request::WatchRotation(display).run(Some(listener.clone())).map(|_| ())
}

fn missing_reply() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
        "IWindowManager navigation watcher call did not return a reply"))
}

unsafe fn call(request: Request, listener: *mut AIBinder, output: *mut i32) -> *mut c_void {
    extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
    let listener = if listener.is_null() {
        None
    } else {
        AIBinder_incStrong(listener);
        new_spibinder(listener)
    };
    match request.run(listener) {
        Ok(result) => {
            if let Some(value) = result {
                output.write(value);
            }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// # Safety
/// Listener is a borrowed native Binder carrier or null. Output is writable on success.
// API: M:android.view.IWindowManager#watchRotation(android.view.IRotationWatcher,int)
#[no_mangle]
pub unsafe extern "C" fn native_wm_watch_rotation(
    listener: *mut AIBinder, display: i32, output: *mut i32,
) -> *mut c_void {
    call(Request::WatchRotation(display), listener, output)
}

/// # Safety
/// Listener is the same borrowed native Binder carrier or null.
// API: M:android.view.IWindowManager#removeRotationWatcher(android.view.IRotationWatcher)
#[no_mangle]
pub unsafe extern "C" fn native_wm_remove_rotation_watcher(listener: *mut AIBinder) -> *mut c_void {
    call(Request::RemoveRotationWatcher, listener, std::ptr::null_mut())
}

/// # Safety
/// Listener is a borrowed native Binder carrier or null. Output receives the initial visibility.
// API: M:android.view.IWindowManager#registerWallpaperVisibilityListener(android.view.IWallpaperVisibilityListener,int)
#[no_mangle]
pub unsafe extern "C" fn native_wm_register_wallpaper_visibility_listener(
    listener: *mut AIBinder, display: i32, output: *mut i32,
) -> *mut c_void {
    call(Request::RegisterWallpaperVisibility(display), listener, output)
}

/// # Safety
/// Listener is the same borrowed native Binder carrier or null.
// API: M:android.view.IWindowManager#unregisterWallpaperVisibilityListener(android.view.IWallpaperVisibilityListener,int)
#[no_mangle]
pub unsafe extern "C" fn native_wm_unregister_wallpaper_visibility_listener(
    listener: *mut AIBinder, display: i32,
) -> *mut c_void {
    call(Request::UnregisterWallpaperVisibility(display), listener, std::ptr::null_mut())
}
