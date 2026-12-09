// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserController-owned Intent extras for API-34 user lifecycle broadcasts.
//!
//! BroadcastQueue treats these bytes as opaque. Native receivers decode this owner-specific
//! Parcel only after matching the structural Intent action; this is neither a generic Bundle nor
//! a stable public Native ABI.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_activity_manager_user_broadcast_payload;

use binder::binder_impl::Parcel;
use native_activity_manager_user_broadcast_aidl::aidl::android::app::nativeactivitymanager::NativeUserLifecycleBroadcastPayload::NativeUserLifecycleBroadcastPayload as AidlPayload;

pub const ACTION_USER_STARTED: &str = "android.intent.action.USER_STARTED";
pub const ACTION_USER_STARTING: &str = "android.intent.action.USER_STARTING";
pub const ACTION_USER_STOPPING: &str = "android.intent.action.USER_STOPPING";
pub const ACTION_SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";
pub const ACTION_USER_STOPPED: &str = "android.intent.action.USER_STOPPED";
pub const ACTION_LOCKED_BOOT_COMPLETED: &str = "android.intent.action.LOCKED_BOOT_COMPLETED";
pub const ACTION_USER_UNLOCKED: &str = "android.intent.action.USER_UNLOCKED";
pub const ACTION_USER_BACKGROUND: &str = "android.intent.action.USER_BACKGROUND";
pub const ACTION_USER_FOREGROUND: &str = "android.intent.action.USER_FOREGROUND";
pub const ACTION_USER_SWITCHED: &str = "android.intent.action.USER_SWITCHED";
pub const ACTION_PROFILE_INACCESSIBLE: &str = "android.intent.action.PROFILE_INACCESSIBLE";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserLifecycleBroadcastExtras {
    pub user_id: i32,
    pub has_legacy_user_handle_extra: bool,
    pub has_user_extra: bool,
    pub has_shutdown_userspace_only_extra: bool,
    pub shutdown_userspace_only: bool,
}

pub fn encode_user_lifecycle_broadcast_extras(
    action: &str,
    user_id: i32,
) -> Result<Vec<u8>, String> {
    let Some(extras) = expected_extras(action, user_id)? else {
        return Ok(Vec::new());
    };
    let payload = AidlPayload {
        r#userId: extras.user_id,
        r#hasLegacyUserHandleExtra: extras.has_legacy_user_handle_extra,
        r#hasUserExtra: extras.has_user_extra,
        r#hasShutdownUserspaceOnlyExtra: extras.has_shutdown_userspace_only_extra,
        r#shutdownUserspaceOnly: extras.shutdown_userspace_only,
    };
    let mut parcel = Parcel::new();
    parcel.write(&payload).map_err(|status| {
        format!("failed to parcel UserController broadcast extras: {status:?}")
    })?;
    parcel
        .marshal()
        .map_err(|status| format!("failed to marshal UserController broadcast extras: {status:?}"))
}

pub fn decode_user_lifecycle_broadcast_extras(
    action: &str,
    payload: &[u8],
) -> Result<Option<UserLifecycleBroadcastExtras>, String> {
    if expected_extras(action, 0)?.is_none() {
        return if payload.is_empty() {
            Ok(None)
        } else {
            Err(format!(
                "UserController broadcast {action:?} carries unexpected extras"
            ))
        };
    }
    let wire = read_payload(payload)?;
    let decoded = UserLifecycleBroadcastExtras {
        user_id: wire.r#userId,
        has_legacy_user_handle_extra: wire.r#hasLegacyUserHandleExtra,
        has_user_extra: wire.r#hasUserExtra,
        has_shutdown_userspace_only_extra: wire.r#hasShutdownUserspaceOnlyExtra,
        shutdown_userspace_only: wire.r#shutdownUserspaceOnly,
    };
    let expected = expected_extras(action, decoded.user_id)?
        .expect("action requiring extras unexpectedly lost its schema");
    if decoded != expected {
        return Err(format!(
            "UserController broadcast {action:?} has an invalid extras shape"
        ));
    }
    Ok(Some(decoded))
}

/// Intent.getIntExtra(EXTRA_USER_HANDLE, defaultValue) for a receiver of the two start
/// actions. Unlike producer-shape validation above, Android receivers accept an absent
/// extra and ignore other extras; neither absence nor an unrelated extra is a parcel error.
pub fn decode_user_start_broadcast_user_handle(
    action: &str,
    payload: &[u8],
    default_value: i32,
) -> Result<i32, String> {
    if action != ACTION_USER_STARTED && action != ACTION_USER_STARTING {
        return Err(format!("action {action:?} is not a UserController start broadcast"));
    }
    if payload.is_empty() { return Ok(default_value); }
    let wire = read_payload(payload)?;
    Ok(if wire.r#hasLegacyUserHandleExtra { wire.r#userId } else { default_value })
}

fn read_payload(payload: &[u8]) -> Result<AidlPayload, String> {
    let parcel = Parcel::unmarshal(payload).map_err(|status| {
        format!("failed to unmarshal UserController broadcast extras: {status:?}")
    })?;
    let wire = parcel.read()
        .map_err(|status| format!("failed to read UserController broadcast extras: {status:?}"))?;
    if parcel.get_data_position() != parcel.get_data_size() {
        return Err("UserController broadcast extras contain trailing parcel data".to_owned());
    }
    Ok(wire)
}

fn expected_extras(
    action: &str,
    user_id: i32,
) -> Result<Option<UserLifecycleBroadcastExtras>, String> {
    let shape = match action {
        ACTION_USER_STOPPING => Some((true, false, true, true)),
        ACTION_USER_STARTED | ACTION_USER_STARTING | ACTION_USER_STOPPED
        | ACTION_LOCKED_BOOT_COMPLETED | ACTION_USER_UNLOCKED =>
            Some((true, false, false, false)),
        ACTION_USER_BACKGROUND | ACTION_USER_FOREGROUND | ACTION_USER_SWITCHED =>
            Some((true, true, false, false)),
        ACTION_PROFILE_INACCESSIBLE => Some((false, true, false, false)),
        ACTION_SHUTDOWN => None,
        _ => {
            return Err(format!(
                "action {action:?} does not own a UserController broadcast payload"
            ))
        }
    };
    Ok(shape.map(
        |(
            has_legacy_user_handle_extra,
            has_user_extra,
            has_shutdown_userspace_only_extra,
            shutdown_userspace_only,
        )| UserLifecycleBroadcastExtras {
            user_id,
            has_legacy_user_handle_extra,
            has_user_extra,
            has_shutdown_userspace_only_extra,
            shutdown_userspace_only,
        },
    ))
}
