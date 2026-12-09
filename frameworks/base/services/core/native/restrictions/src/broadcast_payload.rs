// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Restrictions-owned Intent extras for request/response broadcasts.
//!
//! ActivityManager owns routing and delivery, but it deliberately treats extras as opaque bytes.
//! This module keeps the payload schema at the Restrictions owner and uses Binder Parcel's local
//! marshalling representation only for the immediate system_server-to-app hop.

#![allow(missing_docs)]

#[allow(dead_code)]
mod wire;

use binder::binder_impl::Parcel;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsBroadcastPayload::NativeRestrictionsBroadcastPayload as AidlBroadcastPayload;
use native_restrictions_state::{
    PersistableRestrictions, RestrictionsBroadcast, ACTION_APPLICATION_RESTRICTIONS_CHANGED,
    ACTION_PERMISSION_RESPONSE_RECEIVED, ACTION_REQUEST_PERMISSION,
};

const KIND_PERMISSION_REQUEST: i32 = 1;
const KIND_PERMISSION_RESPONSE: i32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum RestrictionsBroadcastExtras {
    PermissionRequest {
        package_name: String,
        request_type: String,
        request_id: String,
        request_data: PersistableRestrictions,
    },
    PermissionResponse {
        response: PersistableRestrictions,
    },
    /// `ACTION_APPLICATION_RESTRICTIONS_CHANGED` has no public extras.  It is sent only to
    /// registered receivers; this variant lets the native Framework receiver path distinguish
    /// that empty payload from a malformed request/response parcel.
    ApplicationRestrictionsChanged,
}

pub fn encode_restrictions_broadcast(broadcast: &RestrictionsBroadcast) -> Result<Vec<u8>, String> {
    if matches!(
        broadcast,
        RestrictionsBroadcast::ApplicationRestrictionsChanged { .. }
    ) {
        // Android puts no Bundle/extras on this notification.  Preserve an actually absent
        // owner payload rather than serializing an empty generic Bundle.
        return Ok(Vec::new());
    }
    let payload = match broadcast {
        RestrictionsBroadcast::PermissionRequest {
            target_package,
            request_type,
            request_id,
            request_data,
            ..
        } => AidlBroadcastPayload {
            kind: KIND_PERMISSION_REQUEST,
            r#packageName: Some(target_package.clone()),
            r#requestType: Some(request_type.clone()),
            r#requestId: Some(request_id.clone()),
            r#bundle: wire::persistable_restrictions_to_aidl(request_data)?,
        },
        RestrictionsBroadcast::PermissionResponse { response, .. } => AidlBroadcastPayload {
            kind: KIND_PERMISSION_RESPONSE,
            r#packageName: None,
            r#requestType: None,
            r#requestId: None,
            r#bundle: wire::persistable_restrictions_to_aidl(response)?,
        },
        RestrictionsBroadcast::ApplicationRestrictionsChanged { .. } => {
            unreachable!("empty application-restrictions-change payload returned above")
        }
    };
    let mut parcel = Parcel::new();
    parcel
        .write(&payload)
        .map_err(|status| format!("failed to parcel Restrictions broadcast extras: {status:?}"))?;
    parcel
        .marshal()
        .map_err(|status| format!("failed to marshal Restrictions broadcast extras: {status:?}"))
}

/// Decodes extras only after the receiver has matched the structural Intent action.
pub fn decode_restrictions_broadcast(
    action: &str,
    payload: &[u8],
) -> Result<RestrictionsBroadcastExtras, String> {
    if action == ACTION_APPLICATION_RESTRICTIONS_CHANGED {
        return if payload.is_empty() {
            Ok(RestrictionsBroadcastExtras::ApplicationRestrictionsChanged)
        } else {
            Err("application restrictions changed carries unexpected owner extras".to_owned())
        };
    }
    let parcel = Parcel::unmarshal(payload).map_err(|status| {
        format!("failed to unmarshal Restrictions broadcast extras: {status:?}")
    })?;
    let wire_payload: AidlBroadcastPayload = parcel
        .read()
        .map_err(|status| format!("failed to read Restrictions broadcast extras: {status:?}"))?;
    if parcel.get_data_position() != parcel.get_data_size() {
        return Err("Restrictions broadcast extras contain trailing parcel data".to_owned());
    }
    let bundle = wire::persistable_restrictions_from_aidl(&wire_payload.r#bundle)?;
    match (action, wire_payload.kind) {
        (ACTION_REQUEST_PERMISSION, KIND_PERMISSION_REQUEST) => {
            Ok(RestrictionsBroadcastExtras::PermissionRequest {
                package_name: required(wire_payload.r#packageName, "package name")?,
                request_type: required(wire_payload.r#requestType, "request type")?,
                request_id: required(wire_payload.r#requestId, "request ID")?,
                request_data: bundle,
            })
        }
        (ACTION_PERMISSION_RESPONSE_RECEIVED, KIND_PERMISSION_RESPONSE) => {
            if wire_payload.r#packageName.is_some()
                || wire_payload.r#requestType.is_some()
                || wire_payload.r#requestId.is_some()
            {
                return Err(
                    "Restrictions permission response carries request-only extras".to_owned(),
                );
            }
            Ok(RestrictionsBroadcastExtras::PermissionResponse { response: bundle })
        }
        (ACTION_REQUEST_PERMISSION, kind) | (ACTION_PERMISSION_RESPONSE_RECEIVED, kind) => Err(
            format!("Restrictions action {action:?} has mismatched payload kind {kind}"),
        ),
        _ => Err(format!(
            "action {action:?} does not own a Restrictions broadcast payload"
        )),
    }
}

fn required(value: Option<String>, name: &str) -> Result<String, String> {
    value.ok_or_else(|| format!("Restrictions permission request has no {name}"))
}
