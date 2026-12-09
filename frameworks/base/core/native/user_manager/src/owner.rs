// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UserManager.java
//   Copyright (C) 2012 The Android Open Source Project

//! UserManager.isHeadlessSystemUserMode: original lazy UMS lookup and process-shared cache.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use binder::{ExceptionCode, Status, StatusCode};
use native_framework_binder_client::LocalInterface;
use crate::native_user_manager_mode_abi::{StatusRef,
    USER_DESCRIPTOR, UserModeTable};
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::INativeUser::INativeUser;
use std::{ffi::c_void, sync::atomic::{AtomicI8, Ordering}};

// Original nullable Boolean. Concurrent misses may query more than once; no lock spans IPC.
static HEADLESS: AtomicI8 = AtomicI8::new(-1);

mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/native_user_manager_resource_ids.rs"));
}

fn dependency_status(error: impl std::error::Error + Send + Sync + 'static) -> Status {
    // Keep the producing dependency's concrete failure. Do not manufacture a different
    // RuntimeException, recapture its stack, or turn a failed read into a property default.
    native_binder_death::failure::callback_failure_to_status(
        native_handler_runtime::CallbackFailure::new(error))
}

fn resource_status(mut error: native_system_resources_client::ResourceReadError) -> Status {
    if let Some(original) = error.original.take() {
        Status::new_service_specific_error_str(0, Some(&error.message)).with_local_exception(original)
    } else {
        dependency_status(error)
    }
}

/// Original UserManager.getMaxSupportedUsers, evaluated at each call.
pub fn max_supported_users() -> binder::Result<i32> {
    // This tree's API-34 implementation has no low-RAM or feature query here. Build.ID
    // remains the existing process-shared Build snapshot; the remaining values are live.
    if native_build_time::id().map_err(dependency_status)?.starts_with("JVP") {
        return Ok(1);
    }
    // Java evaluates the Resources default before entering SystemProperties.getInt, even
    // when fw.max_users is present. Preserve resource failures and the lower bound.
    let default = native_system_resources_client::Resources::system()
        .integer(resource_ids::CONFIG_MULTIUSERMAXIMUMUSERS).map_err(resource_status)?;
    native_system_properties::get_int("fw.max_users", default)
        .map(|value| value.max(1)).map_err(dependency_status)
}

/// Original UserManager.supportsMultipleUsers and its max-user short circuit.
pub fn supports_multiple_users() -> binder::Result<bool> {
    if max_supported_users()? <= 1 { return Ok(false); }
    let default = native_system_resources_client::Resources::system()
        .boolean(resource_ids::CONFIG_ENABLEMULTIUSERUI).map_err(resource_status)?;
    native_system_properties::get_boolean("fw.show_multiuserui", default).map_err(dependency_status)
}

fn visible_background_users(default_display: bool) -> binder::Result<bool> {
    // UserManager's static call evaluates its Resources default before reading the property,
    // even when that property is set. UserVisibilityMediator invokes these two methods in
    // constructor order; no UMS-owned duplicate flag or eager product-constant shortcut.
    let (resource_id, property) = if default_display {
        (resource_ids::CONFIG_MULTIUSERVISIBLEBACKGROUNDUSERSONDEFAULTDISPLAY,
            "fw.visible_bg_users_on_default_display")
    } else {
        (resource_ids::CONFIG_MULTIUSERVISIBLEBACKGROUNDUSERS, "fw.visible_bg_users")
    };
    let default = native_system_resources_client::Resources::system()
        .boolean(resource_id).map_err(resource_status)?;
    native_system_properties::get_boolean(property, default).map_err(dependency_status)
}

/// Original background-user visibility setting and resource default.
pub fn visible_background_users_enabled() -> binder::Result<bool> {
    visible_background_users(false)
}

/// Original background-user visibility on the default display.
pub fn visible_background_users_on_default_display_enabled() -> binder::Result<bool> {
    visible_background_users(true)
}

/// The device-demo flag from the selected Context's original Settings provider.
pub fn is_device_in_demo_mode(settings: &crate::native_content_settings_client::NativeSettingsIntClient)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    settings.global("device_demo_mode", 0).map(|value| value > 0)
}

unsafe extern "C" fn local_result(output: *mut c_void, status: StatusRef, mode: bool, _kind: u8) {
    *output.cast::<Option<binder::Result<bool>>>() = Some(status.copy_result().map(|()| mode));
}
fn query() -> binder::Result<bool> {
    let cached = HEADLESS.load(Ordering::Relaxed);
    if cached >= 0 { return Ok(cached != 0); }
    let binder = native_framework_service_manager::get_service("user")
        .map_err(|e| Status::from_ndk_fields(e.exception_code, e.transaction_error,
            e.service_specific_error, Some(&e.message), None))?
        .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("UserManager service is null")))?;
    let mode = if let Some(local) = LocalInterface::query(&binder, USER_DESCRIPTOR) {
        let mut output = None;
        unsafe { (local.table::<UserModeTable>().is_headless)(local.context(), local_result,
            (&mut output as *mut Option<binder::Result<bool>>).cast()); }
        output.expect("UMS synchronous mode result omitted")?
    } else {
        binder.into_interface::<dyn INativeUser>().map_err(Status::from)?.isHeadlessSystemUserMode()?
    };
    // Failures never publish a default. Actual UMS mode, not the default ro.* property, is cached.
    HEADLESS.store(i8::from(mode), Ordering::Relaxed);
    Ok(mode)
}
/// Original rethrowFromSystemServer distinction and retained producer status. Full Throwable
/// object/stack materialization is not certified by this diagnostic boundary.
#[derive(Debug)]
pub enum ModeError {
    /// Original unchecked producer exception, not replaced with a default mode.
    Framework(binder::Status),
    /// Native classification of DeadSystemRuntimeException; status is diagnostic transport data.
    DeadSystem(binder::Status),
    /// Native classification of RuntimeException wrapping the original RemoteException.
    RemoteFromSystemServer(binder::Status),
}
/// Queries the actual UMS mode. A failed read leaves the shared cache empty.
pub fn is_headless_system_user_mode() -> Result<bool, ModeError> {
    query().map_err(|status| {
        if !native_binder_death::is_remote_aidl_exception_status(&status) {
            ModeError::Framework(status)
        } else if status.transaction_error() == StatusCode::DEAD_OBJECT {
            ModeError::DeadSystem(status)
        } else {
            ModeError::RemoteFromSystemServer(status)
        }
    })
}
