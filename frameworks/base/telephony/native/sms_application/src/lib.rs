// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/telephony/common/com/android/internal/telephony/SmsApplication.java
// Copyright (C) 2013 The Android Open Source Project

//! API-34 SmsApplication's reached `updateIfNeeded=false` default-SMS selection. Context
//! supplies its original cached PackageManager/RoleManager/AppOpsManager leases; this owner
//! performs the seven queries and candidate decision, never setting a default role or AppOp.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_user_handle};
#[cfg(not(native_framework_libcore))]
extern crate self as native_sms_application;

#[cfg(native_framework_libcore)]
use crate::native_log_output;

use native_application_client::{Application, SmsComponent, SmsPackageManager};
use native_binder_process::{calling_uid, BinderCallingIdentity};
use native_handler_runtime::CallbackFailure;
use std::collections::HashMap;

const MATCH_DIRECT_BOOT_BOTH: i64 = 0x000c_0000;
const RECEIVER: i32 = 0;
const SERVICE: i32 = 1;
const ACTIVITY: i32 = 2;

struct SmsApplicationData {
    package_name: String,
    uid: i32,
    sms_receiver_class: String,
    mms_receiver_class: Option<String>,
    respond_via_message_class: Option<String>,
    send_to_class: Option<String>,
    _sms_app_changed_receiver_class: Option<String>,
    _provider_changed_receiver_class: Option<String>,
    _sim_full_receiver_class: Option<String>,
}
impl SmsApplicationData {
    fn is_complete(&self) -> bool {
        self.mms_receiver_class.is_some()
            && self.respond_via_message_class.is_some()
            && self.send_to_class.is_some()
    }
}

fn query(
    pm: &SmsPackageManager,
    action: &str,
    kind: i32,
    data_uri: Option<&str>,
    mime_type: Option<&str>,
    user: i32,
) -> Result<Vec<SmsComponent>, CallbackFailure> {
    pm.query_components(
        action,
        kind,
        data_uri,
        mime_type,
        MATCH_DIRECT_BOOT_BOTH,
        user,
    )
}

/// Original `getApplicationCollectionInternal`: each PackageManager query is separate and in
/// source order. The first valid SMS receiver per package seeds its UID/class; later queries
/// only enrich existing entries, and incomplete apps are removed after all seven queries.
fn get_application_collection_internal(
    pm: &SmsPackageManager,
    user: i32,
) -> Result<HashMap<String, SmsApplicationData>, CallbackFailure> {
    let sms_receivers = query(
        pm,
        "android.provider.Telephony.SMS_DELIVER",
        RECEIVER,
        None,
        None,
        user,
    )?;
    let mut applications = HashMap::new();
    for row in &sms_receivers {
        if row.permission.as_deref() != Some("android.permission.BROADCAST_SMS") {
            continue;
        }
        applications
            .entry(row.package_name.clone())
            .or_insert_with(|| SmsApplicationData {
                package_name: row.package_name.clone(),
                uid: row.uid,
                sms_receiver_class: row.class_name.clone(),
                mms_receiver_class: None,
                respond_via_message_class: None,
                send_to_class: None,
                _sms_app_changed_receiver_class: None,
                _provider_changed_receiver_class: None,
                _sim_full_receiver_class: None,
            });
    }
    for row in query(
        pm,
        "android.provider.Telephony.WAP_PUSH_DELIVER",
        RECEIVER,
        None,
        Some("application/vnd.wap.mms-message"),
        user,
    )? {
        if row.permission.as_deref() == Some("android.permission.BROADCAST_WAP_PUSH") {
            if let Some(application) = applications.get_mut(&row.package_name) {
                application.mms_receiver_class = Some(row.class_name);
            }
        }
    }
    for row in query(
        pm,
        "android.intent.action.RESPOND_VIA_MESSAGE",
        SERVICE,
        Some("smsto:"),
        None,
        user,
    )? {
        if row.permission.as_deref() == Some("android.permission.SEND_RESPOND_VIA_MESSAGE") {
            if let Some(application) = applications.get_mut(&row.package_name) {
                application.respond_via_message_class = Some(row.class_name);
            }
        }
    }
    for row in query(
        pm,
        "android.intent.action.SENDTO",
        ACTIVITY,
        Some("smsto:"),
        None,
        user,
    )? {
        if let Some(application) = applications.get_mut(&row.package_name) {
            application.send_to_class = Some(row.class_name);
        }
    }
    for row in query(
        pm,
        "android.provider.action.DEFAULT_SMS_PACKAGE_CHANGED",
        RECEIVER,
        None,
        None,
        user,
    )? {
        if let Some(application) = applications.get_mut(&row.package_name) {
            application._sms_app_changed_receiver_class = Some(row.class_name);
        }
    }
    for row in query(
        pm,
        "android.provider.action.EXTERNAL_PROVIDER_CHANGE",
        RECEIVER,
        None,
        None,
        user,
    )? {
        if let Some(application) = applications.get_mut(&row.package_name) {
            application._provider_changed_receiver_class = Some(row.class_name);
        }
    }
    for row in query(
        pm,
        "android.provider.Telephony.SIM_FULL",
        RECEIVER,
        None,
        None,
        user,
    )? {
        if let Some(application) = applications.get_mut(&row.package_name) {
            application._sim_full_receiver_class = Some(row.class_name);
        }
    }
    // Java iterates the first smsReceivers list and removes incomplete entries after all
    // queries. Repeated SMS rows can attempt the same removal, which remains idempotent.
    for row in &sms_receivers {
        if applications
            .get(&row.package_name)
            .map_or(false, |value| !value.is_complete())
        {
            applications.remove(&row.package_name);
        }
    }
    Ok(applications)
}

fn null_manager() -> CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        None::<&str>,
    ))
}

fn incoming_user_id() -> i32 {
    let caller = calling_uid() as i32;
    if native_user_handle::get_app_id(caller) < 10_000 {
        native_user_handle::get_user_id(native_process_uid::my_uid())
    } else {
        native_user_handle::get_user_id(caller)
    }
}

const EXCLUSIVE_SMS_APPOPS: [(&str, i32); 6] = [
    ("android:read_sms", 14),
    ("android:write_sms", 15),
    ("android:receive_sms", 16),
    ("android:receive_wap_push", 19),
    ("android:send_sms", 20),
    ("android:read_cell_broadcasts", 57),
];

fn default_sms_application(
    application: &Application,
) -> Result<Option<(String, String)>, CallbackFailure> {
    // SmsApplication.getDefaultSmsApplication obtains the incoming user before clearing identity.
    let user = incoming_user_id();
    let _identity = BinderCallingIdentity::clear();
    // getApplication evaluates the two cached Context getters before calling either method.
    let telephony = application.sms_telephony_manager()?;
    let role = application.sms_role_manager()?;
    let telephony = telephony.ok_or_else(null_manager)?;
    if !telephony.is_sms_capable()?
        && !role.as_ref().map_or(Ok(false), |manager| {
            manager.is_role_available("android.app.role.SMS")
        })?
    {
        return Ok(None);
    }
    let pm = application
        .sms_package_manager()?
        .ok_or_else(null_manager)?;
    let candidates = get_application_collection_internal(&pm, user)?;
    // SmsApplication.getDefaultSmsPackage dereferences RoleManager even when a capable
    // TelephonyManager let the earlier availability gate short-circuit.
    let role = role.ok_or_else(null_manager)?;
    let Some(holder) = role.sms_role_holder(user)? else { return Ok(None); };
    let Some(candidate) = candidates.get(&holder) else { return Ok(None); };
    if candidate.uid == native_process_uid::my_uid() {
        let appops = application.sms_appops_manager()?.ok_or_else(null_manager)?;
        for (name, code) in EXCLUSIVE_SMS_APPOPS {
            if appops.unsafe_check_op(code, candidate.uid, &candidate.package_name)? != 0 {
                native_log_output::error(
                    native_log_output::MAIN,
                    "SmsApplication",
                    &format!(
                        "{} lost {}:  (no permission to fix)",
                        candidate.package_name, name
                    ),
                );
                return Ok(None);
            }
        }
    }
    Ok(Some((
        candidate.package_name.clone(),
        candidate.sms_receiver_class.clone(),
    )))
}

/// Telephony.Sms.getDefaultSmsPackage reaches this no-update query. It never chooses a Role
/// holder without first validating the Package candidates and current-UID AppOps, and never
/// calls setUidMode, addRoleHolder or broadcasts from this path.
pub fn get_default_sms_package(
    application: &Application,
) -> Result<Option<String>, CallbackFailure> {
    Ok(default_sms_application(application)?.map(|(package, _class)| package))
}
