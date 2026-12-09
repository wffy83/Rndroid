// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Intent(Intent) copying constructor on its existing canonical owner.
//! Uri/Component objects are retained, categories/bounds/selector are copied,
//! and the Bundle owner supplies its original independent shallow copy.
#[cfg(native_framework_libcore)]
use crate::native_intent;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
fn units(source:&Option<Vec<u16>>)->Result<Option<Vec<u16>>,CallbackFailure>{
    source.as_ref().map(|source|{let mut value=Vec::new();value.try_reserve_exact(source.len())
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;value.extend_from_slice(source);Ok(value)}).transpose()
}
// Defer the unpaired-field diagnostic until the source's field loan has ended.
// Actual owner failures keep their original object and are not translated.
enum CopyFailure { Original(CallbackFailure), Unsupported(&'static str) }
impl From<CallbackFailure> for CopyFailure {
    fn from(original:CallbackFailure)->Self{Self::Original(original)}
}
fn copy_fields(original:&super::Utf16Intent)->Result<super::Utf16Intent,CopyFailure>{
    if original.original_intent.is_some(){
        return Err(CopyFailure::Unsupported(
            "Intent copy mOriginalIntent requires its original shared object reference"));
    }
    let source=&original.value;
    // Legacy scalar projections also denote actual extras. Never lose
    // one by treating an unpaired non-Home producer as an empty Bundle.
    if source.client_label.is_some()||source.client_intent.is_some()||source.alarm_count.is_some()
        ||source.reboot_nowait.is_some()||source.time_zone.is_some()||source.extra_uid.is_some()
        ||source.extra_user_handle.is_some()||source.extra_user.is_some()||source.extra_replacing.is_some()
        ||source.extra_removed_for_all_users.is_some()||source.extra_dock_state.is_some()
        ||source.extra_hdmi_plugged_state.is_some()||source.extra_phone_state.is_some()
        ||source.extra_distraction_restrictions.is_some()||source.extra_setting_name.is_some()
        ||source.extra_setting_new_value.is_some()||source.extra_setting_restored_from_sdk_int.is_some()
        ||source.extra_resource_type.is_some()||source.extra_subscription_index.is_some()||source.extra_slot_index.is_some()
        ||source.extra_device_type.is_some()||source.extra_is_active.is_some()||source.extra_realtime_ns.is_some()
        ||source.extra_start_reason.is_some()||source.extra_from_home_key.is_some()
        ||source.extra_text.is_some()||source.extra_time.is_some()
        ||source.extra_condition_id.is_some()||source.extra_condition_id_uri_type!=0||source.extra_key.is_some()
        ||source.extra_user_id.is_some()||source.extra_automatic_zen_rule_id.is_some()
        ||source.extra_automatic_zen_rule_status.is_some()||source.extra_input_method_id.is_some()
        ||source.extra_account_name.is_some()||source.extra_account_type.is_some()||source.extra_packages.is_some()
        ||source.extra_changed_package_list.is_some()||source.extra_changed_component_name_list.is_some()
        ||source.extra_changed_component_name.is_some()||source.extra_dont_kill_app.is_some()
        ||source.extra_from_foreground_app.is_some()||source.extra_reason.is_some()
        ||source.extra_changed_uid_list.is_some()||source.extra_app_widget_ids.is_some()||source.extra_app_widget_id.is_some(){
        return Err(CopyFailure::Unsupported(
            "Intent copy's legacy nonnull extras producer is not paired"));
    }
    let action=units(&source.action)?;
    let data_uri=source.data_uri.clone();let mime_type=units(&source.mime_type)?;
    let identifier=units(&source.identifier)?;let package_name=units(&source.package_name)?;
    let component=source.component.clone();
    let categories=source.categories.try_copy()?;
    let local_flags=original.local_flags|1;
    // Rect is this owner's separately stored value, not a shared mutable object.
    let source_bounds=original.source_bounds;
    // Copy the original selector fields recursively. Its Bundle copies finish
    // before this node's, after the enclosing Intent field loan has ended.
    let selector=original.selector.as_deref().map(copy_fields).transpose()?.map(Box::new);
    // Constructor-local retained input only. No Reference to this unfinished
    // value is issued; copy_bundles replaces it with the actual new Bundle.
    let extras=original.extras.clone();
    Ok(super::Utf16Intent{value:native_intent::Intent{action,data_uri,mime_type,identifier,package_name,component,categories,
        flags:source.flags,data:source.data.clone(),..Default::default()},
        data_uri_type:original.data_uri_type,source_bounds,selector,content_user_hint:original.content_user_hint,
        #[cfg(native_framework_libcore)]
        clip_data:original.clip_data.clone(),
        extras,originated_from_parcel:original.originated_from_parcel,local_flags,
        ..Default::default()})
}
// The selector chain's field prefix was copied outer-to-inner above. Finish
// its Bundle constructors inner-to-outer, in the same original constructor order.
// Never take a Bundle/source monitor while holding the source Intent mutex.
fn copy_bundles(intent:&mut super::Utf16Intent)->Result<(),CallbackFailure>{
    if let Some(selector)=intent.selector.as_deref_mut(){copy_bundles(selector)?;}
    let original=intent.extras.take();
    intent.extras=original.as_ref().map(crate::native_bundle_object::BundleReference::shallow_copy).transpose()?;
    Ok(())
}
/// Original Intent(Intent) constructor shared with the existing Android SDK entry.
/// Allocates a new Intent, copies categories/selector/bounds and shallow-copies its
/// Bundle; immutable Uri/Component references retain their original identities.
/// The unsupported originalIntent field is not replaced by an unrelated object.
pub fn copy_original(source:&Reference)->Result<Reference,CallbackFailure>{
    let original=unsafe{super::original(source)}?;
    let result={let original=original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        copy_fields(&original)};
    // Source metadata and its strong original allocation remain live through
    // both copying and failure transfer; no Intent field guard spans this error.
    let mut value=result.map_err(|failure|match failure{
        CopyFailure::Original(original)=>original,
        CopyFailure::Unsupported(message)=>CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,message)),
    })?;
    copy_bundles(&mut value)?;
    Ok(super::reference(value))
}
/// # Safety
/// Same original retained Intent and writable owned output. CF transfers once.
// API: C:android.content.Intent#<init>(android.content.Intent)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_copy(source:*const Reference,out:*mut Reference)->*mut c_void{
    let result=(||{
        let source=source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        out.write(copy_original(source)?);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
