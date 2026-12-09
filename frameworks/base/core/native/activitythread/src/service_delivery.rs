// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ActivityThread Service delivery data and process-entry preparation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Intent, ServiceInfo};
use crate::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue};
use native_handler_runtime::CallbackFailure;
use crate::native_intent::ParcelledIntent;

/// Original AT.isProtectedComponent, shared by Activity and Service delivery.
pub(super) fn is_protected_component(exported: bool, permission: Option<&str>)
    -> Result<bool, CallbackFailure> {
    if !crate::native_strictmode_runtime::NativeStrictMode::vm_detection_enabled(
        crate::native_strictmode_runtime::DETECT_VM_UNSAFE_INTENT_LAUNCH)
            .map_err(CallbackFailure::new)? { return Ok(false); }
    if !exported { return Ok(true); }
    let Some(permission) = permission else { return Ok(false); };
    let query = (|| {
        let service = crate::native_permission_framework_client::PermissionManagerClient::
            activity_thread_service()?;
        let package = native_context_abi::current_op_package_name()?;
        Ok::<_, binder::Status>((service, package))
    })();
    let (service, package) = match query {
        Ok(value) => value,
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => return Ok(false),
        Err(error) => return Err(native_binder_death::failure::status_to_callback_failure(error)),
    };
    let service = service.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let package = package.ok_or_else(|| unpaired(
        "nullable currentOpPackageName permission-info argument"))?;
    match service.getPermissionDefinition(permission, &package) {
        Ok(info) => Ok(info.map_or(false, |info| info.r#protectionLevel & 0xf == 2)),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(false),
        Err(error) => Err(native_binder_death::failure::status_to_callback_failure(error)),
    }
}

pub(super) fn prepare(intent: &mut ParcelledIntent, info: &ServiceInfo,
    base: &super::NativeApplicationContext) -> Result<(), CallbackFailure> {
    // Receiver/argument evaluation order is original isProtectedComponent(info),
    // then the Service's inherited same-base attribution, then Intent preparation.
    let protected = is_protected_component(info.exported, info.permission.as_deref())?;
    let source = base.attribution_source()?;
    match intent.prepare_to_enter_process(protected, &source) {
        Ok(()) => Ok(()),
        Err(crate::native_intent::ProcessEntryError::Original(failure)) => Err(failure),
        Err(crate::native_intent::ProcessEntryError::Parcel(status)) =>
            Err(native_binder_death::failure::status_to_callback_failure(status.into())),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

/// Materialize the received Service Intent's currently admitted client extras in
/// the existing Bundle owner, including the original PendingIntent Binder. This
/// is the destination object allocation, not a second PendingIntent/Bundle owner.
/// Other projected extra kinds are explicit missing ingress, never empty extras.
pub(super) fn received(value: Intent) -> Result<ParcelledIntent, CallbackFailure> {
    if value.alarm_count.is_some() || value.reboot_nowait.is_some()
        || value.time_zone.is_some() || value.extra_uid.is_some()
        || value.extra_user_handle.is_some() || value.extra_user.is_some()
        || value.extra_replacing.is_some() || value.extra_removed_for_all_users.is_some()
        || value.extra_dock_state.is_some() || value.extra_hdmi_plugged_state.is_some()
        || value.extra_phone_state.is_some() || value.extra_distraction_restrictions.is_some()
        || value.extra_setting_name.is_some() || value.extra_setting_new_value.is_some()
        || value.extra_setting_restored_from_sdk_int.is_some()
        || value.extra_subscription_index.is_some() || value.extra_slot_index.is_some()
        || value.extra_device_type.is_some() || value.extra_is_active.is_some()
        || value.extra_realtime_ns.is_some() || value.extra_start_reason.is_some()
        || value.extra_from_home_key.is_some()
        || value.extra_text.is_some() || value.extra_time.is_some()
        || value.extra_condition_id.is_some() || value.extra_key.is_some()
        || value.extra_user_id.is_some() || value.extra_automatic_zen_rule_id.is_some()
        || value.extra_automatic_zen_rule_status.is_some() || value.extra_input_method_id.is_some()
        || value.extra_packages.is_some() || value.extra_changed_package_list.is_some()
        || value.extra_changed_component_name_list.is_some()
        || value.extra_changed_component_name.is_some() || value.extra_dont_kill_app.is_some()
        || value.extra_reason.is_some() || value.extra_changed_uid_list.is_some() {
        return Err(unpaired("Service delivery's non-client extra Parcelable ingress"));
    }
    let mut entries = Vec::new();
    if let Some(label) = value.client_label {
        entries.push(BundleWriteEntry { key: "android.intent.extra.client_label",
            value: BundleWriteValue::Integer(label) });
    }
    if let Some(intent) = value.client_intent.as_ref() {
        entries.push(BundleWriteEntry { key: "android.intent.extra.client_intent",
            value: BundleWriteValue::BinderParcelable {
                class_name: "android.app.PendingIntent", binder: intent } });
    }
    let extras = if entries.is_empty() { None } else {
        Some(Bundle::from_typed_entries(&entries).map_err(CallbackFailure::new)?)
    };
    drop(entries);
    Ok(ParcelledIntent { value, extras, originated_from_parcel: true,
        local_flags: 1 << 1, ..Default::default() })
}

pub(super) fn intent_text(intent: &ParcelledIntent) -> Vec<u16> {
    // Current Service Binder DTO has no bounds/selector/ClipData/user-hint
    // producer. Do not turn another schema's unknown value into absent here.
    let fields = intent.value.to_short_string();
    let mut text = format!("Intent {{ {fields}");
    if intent.extras.is_some() {
        if !fields.is_empty() { text.push(' '); }
        text.push_str("(has extras)");
    }
    text.push_str(" }");
    text.to_utf16_vec()
}

fn unpaired(detail: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("Native {detail} is not paired")))
}
