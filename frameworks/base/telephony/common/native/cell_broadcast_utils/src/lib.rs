// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/telephony/common/com/android/internal/telephony/CellBroadcastUtils.java
// Copyright (C) 2020 The Android Open Source Project

//! Android 14 CellBroadcastUtils queries. The original Context's cached PM remains
//! the receiver for resolution and permission checks; this helper owns no package cache.

use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::{ComponentName, Intent};

/// Original default CellBroadcastReceiver lookup; null is a logged resolver result,
/// not absence inferred from the Native service graph or the launching activity's package.
pub fn default_receiver_package(context: &NativeApplicationContext)
    -> Result<Option<String>, CallbackFailure> {
    let manager = context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let intent = Intent::with_action("android.provider.Telephony.SMS_CB_RECEIVED");
    let resolved = manager.resolve_activity(&intent, 0x0010_0000)?;
    let Some(resolved) = resolved else {
        crate::native_log_output::error_record(
            crate::native_log_output::MAIN, "CellBroadcastUtils",
            "getDefaultCellBroadcastReceiverPackageName: no package found");
        return Ok(None);
    };
    let package = resolved.package_name();
    if package.is_empty() || manager.check_permission(
        Some("android.permission.READ_CELL_BROADCASTS"), Some(package))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)? == -1 {
        crate::native_log_output::error_record(
            crate::native_log_output::MAIN, "CellBroadcastUtils",
            &format!("getDefaultCellBroadcastReceiverPackageName: returning null; permission check failed for : {package}"));
        return Ok(None);
    }
    Ok(Some(package.to_owned()))
}

/// Original ComponentName.createRelative on the successfully resolved package.
pub fn default_alert_dialog_component(context: &NativeApplicationContext)
    -> Result<Option<ComponentName>, CallbackFailure> {
    default_receiver_package(context)?.map(|package|
        ComponentName::create_relative(package, "com.android.cellbroadcastreceiver.CellBroadcastAlertDialog")
            .map_err(CallbackFailure::new)).transpose()
}
