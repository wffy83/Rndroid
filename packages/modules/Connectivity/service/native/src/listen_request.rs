// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The synchronous permission and capability mutation half of
//! `ConnectivityService.listenForNetwork`. The caller constructs its NRI and posts
//! `EVENT_REGISTER_NETWORK_LISTENER` only after this returns.

use crate::permission_monitor::PermissionMonitor;
use binder::{ExceptionCode, Status};
use native_context_sdk::Error as AppOpsQueryError;
use native_context_sdk::{Context as NativeApplicationContext, AppOpsManager as NativeContextAppOpsManager};
use native_network_request_client::{Error as CapabilitiesError, NetworkCapabilities};
use std::error::Error;
use std::fmt;

const ACCESS_NETWORK_STATE: &str = "android.permission.ACCESS_NETWORK_STATE";
const ACCESS_WIFI_STATE: &str = "android.permission.ACCESS_WIFI_STATE";
const NETWORK_SETTINGS: &str = "android.permission.NETWORK_SETTINGS";
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";
const NETWORK_SIGNAL_STRENGTH_WAKEUP: &str = "android.permission.NETWORK_SIGNAL_STRENGTH_WAKEUP";
const NETWORK_FACTORY: &str = "android.permission.NETWORK_FACTORY";
const BLUETOOTH_UID: i32 = 1002;
const WIFI_TRANSPORT: u64 = 1 << 1;

/// Original exceptions from the synchronous LISTEN operation. AppOps retains its concrete
/// construction/query error as a source, rather than becoming a granted permission or a string.
#[derive(Debug)]
pub enum ListenRequestError {
    /// Context permission checking/enforcement failed, including SecurityException.
    Permission(native_context_sdk::Error),
    /// Context.getSystemService(APP_OPS) or AppOpsManager.checkPackage failed.
    AppOps(AppOpsQueryError),
    /// NetworkCapabilities mutation failed in the shared framework value owner.
    Capabilities(CapabilitiesError),
    /// `ensureSufficientPermissionsForRequest` or `ensureListenableCapabilities` rejected input.
    Rejected(Status),
}

impl fmt::Display for ListenRequestError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Permission(error) => fmt::Display::fmt(error, output),
            Self::Rejected(error) => fmt::Display::fmt(error, output),
            Self::AppOps(error) => fmt::Display::fmt(error, output),
            Self::Capabilities(error) => fmt::Display::fmt(error, output),
        }
    }
}

impl Error for ListenRequestError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Permission(error) => Some(error),
            Self::Rejected(error) => Some(error),
            Self::AppOps(error) => Some(error),
            Self::Capabilities(error) => Some(error),
        }
    }
}

fn denied(message: &'static str) -> ListenRequestError {
    ListenRequestError::Rejected(Status::new_exception_str(
        ExceptionCode::SECURITY,
        Some(message),
    ))
}

fn invalid(message: &'static str) -> ListenRequestError {
    ListenRequestError::Rejected(Status::new_exception_str(
        ExceptionCode::ILLEGAL_ARGUMENT,
        Some(message),
    ))
}

pub(super) fn has_settings_permission(
    context: &NativeApplicationContext,
    pid: i32,
    uid: i32,
) -> Result<bool, ListenRequestError> {
    Ok(context
        .check_permission(Some(NETWORK_SETTINGS), pid, uid)
        .map_err(ListenRequestError::Permission)?
        == 0
        || context
            .check_permission(Some(MAINLINE_NETWORK_STACK), pid, uid)
            .map_err(ListenRequestError::Permission)?
            == 0)
}

fn check_network_factory_permission(
    context: &NativeApplicationContext,
    uid: i32,
) -> Result<(), ListenRequestError> {
    if uid.rem_euclid(100_000) == BLUETOOTH_UID
        || context
            .check_calling_or_self_permission(NETWORK_FACTORY)
            .map_err(ListenRequestError::Permission)?
            == 0
        || context
            .check_calling_or_self_permission(MAINLINE_NETWORK_STACK)
            .map_err(ListenRequestError::Permission)?
            == 0
    {
        return Ok(());
    }
    Err(denied("Requires one of the following permissions: android.permission.NETWORK_FACTORY, android.permission.MAINLINE_NETWORK_STACK."))
}

/// Original ensureSufficientPermissionsForRequest, before requester sanitization.
pub(super) fn ensure_sufficient_permissions(context: &NativeApplicationContext,
    app_ops: Option<&NativeContextAppOpsManager>, incoming: &NetworkCapabilities,
    caller_pid: i32, caller_uid: i32, package_name: &str) -> Result<(), ListenRequestError> {
    if incoming.has_ssid() && !has_settings_permission(context, caller_pid, caller_uid)? {
        return Err(denied(
            "Insufficient permissions to request a specific SSID",
        ));
    }
    if incoming.has_signal_strength()
        && context
            .check_permission(Some(NETWORK_SIGNAL_STRENGTH_WAKEUP), caller_pid, caller_uid)
            .map_err(ListenRequestError::Permission)?
            != 0
        && context
            .check_permission(Some(MAINLINE_NETWORK_STACK), caller_pid, caller_uid)
            .map_err(ListenRequestError::Permission)?
            != 0
        && context
            .check_permission(Some(NETWORK_SETTINGS), caller_pid, caller_uid)
            .map_err(ListenRequestError::Permission)?
            != 0
    {
        return Err(denied(
            "Insufficient permissions to request a specific signal strength",
        ));
    }
    app_ops
        .ok_or_else(|| {
            ListenRequestError::Rejected(Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("mAppOpsManager was null"),
            ))
        })?
        .check_package(caller_uid, package_name)
        .map_err(ListenRequestError::AppOps)?;
    if incoming.has_subscription_ids() {
        check_network_factory_permission(context, caller_uid)?;
    }

    Ok(())
}

/// copyDefaultNetworkCapabilitiesForUid reads the actual default request's same owner value.
pub(super) fn copy_default_capabilities(context: &NativeApplicationContext,
    incoming: &NetworkCapabilities, as_uid: i32, caller_pid: i32, caller_uid: i32,
    package: &str) -> Result<NetworkCapabilities, ListenRequestError> {
    let mut capabilities = incoming.copy();
    capabilities.remove_capability(15).map_err(ListenRequestError::Capabilities)?;
    capabilities.set_single_uid(as_uid).map_err(ListenRequestError::Capabilities)?;
    sanitize_requestor(context, &mut capabilities, caller_pid, caller_uid, package)?;
    Ok(capabilities)
}

pub(super) fn sanitize_requestor(context: &NativeApplicationContext,
    capabilities: &mut NetworkCapabilities, caller_pid: i32, caller_uid: i32,
    package_name: &str) -> Result<(), ListenRequestError> {
    if !has_settings_permission(context, caller_pid, caller_uid)? && capabilities.has_uid_ranges() {
        capabilities.set_single_uid(caller_uid).map_err(ListenRequestError::Capabilities)?;
    }
    capabilities.set_requestor_uid_and_package_name(caller_uid, Some(package_name));
    capabilities.clear_admin_and_owner_uids();
    Ok(())
}

/// Runs the original checks in their exact order, including unconditional AppOps.checkPackage.
/// The returned copy is the value shared with the newly created `NetworkRequest`; the incoming
/// capabilities are never mutated. The original no-specifier Job builder is the supported input
/// here; non-null NetworkSpecifier parcel decoding remains a distinct framework-owner gate.
#[allow(clippy::too_many_arguments)]
pub fn prepare_listen_request(
    context: &NativeApplicationContext,
    app_ops: Option<&NativeContextAppOpsManager>,
    permission_monitor: &PermissionMonitor,
    incoming: &NetworkCapabilities,
    caller_pid: i32,
    caller_uid: i32,
    package_name: &str,
) -> Result<NetworkCapabilities, ListenRequestError> {
    // hasWifiNetworkListenPermission catches only SecurityException from the Wi-Fi check.
    let wifi_granted = if incoming.transport_bits() == WIFI_TRANSPORT {
        match context
            .enforce_calling_or_self_permission(ACCESS_WIFI_STATE, Some("ConnectivityService"))
        {
            Ok(()) => true,
            Err(error) if error.exception_code() == Some(ExceptionCode::SECURITY) => false,
            Err(error) => return Err(ListenRequestError::Permission(error)),
        }
    } else {
        false
    };
    if !wifi_granted {
        context
            .enforce_calling_or_self_permission(ACCESS_NETWORK_STATE, Some("ConnectivityService"))
            .map_err(ListenRequestError::Permission)?;
    }

    let mut capabilities = incoming.copy();
    ensure_sufficient_permissions(context, app_ops, incoming, caller_pid, caller_uid, package_name)?;
    // PermissionUtils.checkAnyPermissionOf checks current Binder calling-or-self identity.
    // Use the same captured PID/UID here, never the Context's package UID.
    if !has_settings_permission(context, caller_pid, caller_uid)? && capabilities.has_uid_ranges() {
        capabilities
            .set_single_uid(caller_uid)
            .map_err(ListenRequestError::Capabilities)?;
    }
    capabilities.set_requestor_uid_and_package_name(caller_uid, Some(package_name));
    capabilities.clear_admin_and_owner_uids();
    if !permission_monitor.has_use_background_networks_permission(caller_uid) {
        capabilities.add_foreground_capability();
    }
    if capabilities.is_private_dns_broken() {
        return Err(invalid("Can't request broken private DNS"));
    }
    if capabilities.has_allowed_uids() {
        return Err(invalid("Can't request access UIDs"));
    }
    Ok(capabilities)
}
