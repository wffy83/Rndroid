// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! User-owned Intent extras for API-34 user and profile broadcasts.
//!
//! ActivityManager routes these bytes without interpreting them.  Native Framework and app
//! receivers decode the owner-specific Parcel only after matching the structural Intent action;
//! this is not a generic Bundle or a stable public Native ABI.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_broadcast_payload;

use binder::binder_impl::Parcel;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeAirplaneModeBroadcastPayload::NativeAirplaneModeBroadcastPayload as AidlAirplaneModeBroadcastPayload;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserBroadcastPayload::NativeUserBroadcastPayload as AidlUserBroadcastPayload;

pub const ACTION_USER_ADDED: &str = "android.intent.action.USER_ADDED";
pub const ACTION_USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
pub const ACTION_USER_INFO_CHANGED: &str = "android.intent.action.USER_INFO_CHANGED";
pub const ACTION_MANAGED_PROFILE_REMOVED: &str = "android.intent.action.MANAGED_PROFILE_REMOVED";
pub const ACTION_PROFILE_REMOVED: &str = "android.intent.action.PROFILE_REMOVED";
pub const ACTION_PROFILE_ADDED: &str = "android.intent.action.PROFILE_ADDED";
pub const ACTION_USER_RESTRICTIONS_CHANGED: &str = "android.os.action.USER_RESTRICTIONS_CHANGED";
pub const ACTION_AIRPLANE_MODE_CHANGED: &str = "android.intent.action.AIRPLANE_MODE";

pub fn encode_airplane_mode_changed_extras(enabled: bool) -> Result<Vec<u8>, String> {
    let mut parcel = Parcel::new();
    parcel
        .write(&AidlAirplaneModeBroadcastPayload { r#state: enabled })
        .map_err(|status| format!("failed to parcel airplane-mode broadcast extras: {status:?}"))?;
    parcel
        .marshal()
        .map_err(|status| format!("failed to marshal airplane-mode broadcast extras: {status:?}"))
}

pub fn decode_airplane_mode_changed_extras(payload: &[u8]) -> Result<bool, String> {
    let parcel = Parcel::unmarshal(payload).map_err(|status| {
        format!("failed to unmarshal airplane-mode broadcast extras: {status:?}")
    })?;
    let wire: AidlAirplaneModeBroadcastPayload = parcel
        .read()
        .map_err(|status| format!("failed to read airplane-mode broadcast extras: {status:?}"))?;
    if parcel.get_data_position() != parcel.get_data_size() {
        return Err("airplane-mode broadcast extras contain trailing parcel data".to_owned());
    }
    Ok(wire.r#state)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserBroadcastExtras {
    pub user_id: i32,
    pub has_legacy_user_handle_extra: bool,
    pub has_user_extra: bool,
}

pub fn encode_user_broadcast_extras(action: &str, user_id: i32) -> Result<Vec<u8>, String> {
    let extras = expected_extras(action, user_id)?;
    let Some(extras) = extras else {
        return Ok(Vec::new());
    };
    let payload = AidlUserBroadcastPayload {
        r#userId: extras.user_id,
        r#hasLegacyUserHandleExtra: extras.has_legacy_user_handle_extra,
        r#hasUserExtra: extras.has_user_extra,
    };
    let mut parcel = Parcel::new();
    parcel
        .write(&payload)
        .map_err(|status| format!("failed to parcel User broadcast extras: {status:?}"))?;
    parcel
        .marshal()
        .map_err(|status| format!("failed to marshal User broadcast extras: {status:?}"))
}

pub fn decode_user_broadcast_extras(
    action: &str,
    payload: &[u8],
) -> Result<Option<UserBroadcastExtras>, String> {
    let expected = expected_extras(action, 0)?;
    if expected.is_none() {
        return if payload.is_empty() {
            Ok(None)
        } else {
            Err(format!(
                "User broadcast {action:?} carries unexpected extras"
            ))
        };
    }
    let parcel = Parcel::unmarshal(payload)
        .map_err(|status| format!("failed to unmarshal User broadcast extras: {status:?}"))?;
    let wire: AidlUserBroadcastPayload = parcel
        .read()
        .map_err(|status| format!("failed to read User broadcast extras: {status:?}"))?;
    if parcel.get_data_position() != parcel.get_data_size() {
        return Err("User broadcast extras contain trailing parcel data".to_owned());
    }
    let decoded = UserBroadcastExtras {
        user_id: wire.r#userId,
        has_legacy_user_handle_extra: wire.r#hasLegacyUserHandleExtra,
        has_user_extra: wire.r#hasUserExtra,
    };
    let expected = expected_extras(action, decoded.user_id)?
        .expect("action requiring extras unexpectedly lost its schema");
    if decoded != expected {
        return Err(format!(
            "User broadcast {action:?} has an invalid extras shape"
        ));
    }
    Ok(Some(decoded))
}

fn expected_extras(action: &str, user_id: i32) -> Result<Option<UserBroadcastExtras>, String> {
    let shape = match action {
        ACTION_USER_ADDED | ACTION_USER_REMOVED | ACTION_MANAGED_PROFILE_REMOVED => {
            Some((true, true))
        }
        ACTION_USER_INFO_CHANGED => Some((true, false)),
        ACTION_PROFILE_ADDED | ACTION_PROFILE_REMOVED => Some((false, true)),
        ACTION_USER_RESTRICTIONS_CHANGED => None,
        _ => {
            return Err(format!(
                "action {action:?} does not own a User broadcast payload"
            ))
        }
    };
    Ok(shape.map(
        |(has_legacy_user_handle_extra, has_user_extra)| UserBroadcastExtras {
            user_id,
            has_legacy_user_handle_extra,
            has_user_extra,
        },
    ))
}
