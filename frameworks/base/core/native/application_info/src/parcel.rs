// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ApplicationInfo Parcelable member operations, folded only into Framework.
//! Mixed transport/APP facades carry metadata and the original object; they do not
//! compile this owner or create a replacement ApplicationInfo.
#![deny(warnings)]
#![deny(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_info_client::{ApplicationInfo,GeneratedApplicationFields};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeLaunchActivityInfo::NativeLaunchActivityInfo;
use native_handler_runtime::CallbackFailure;
use std::{any::Any,sync::Arc};

/// Original Parcelable creator at the Frame receiver's actual ActivityInfo read.
/// The timestamp belongs to that Parcel, never the receiving Thread/bind time.
pub fn read_activity_member(value:&NativeLaunchActivityInfo)->Arc<dyn Any+Send+Sync>{
    Arc::new(ApplicationInfo::from_generated(value.uid,value.applicationFlags,value.applicationInfoCreateTimestamp,
        GeneratedApplicationFields{name:value.applicationName.clone(),package_name:value.applicationPackageName.clone(),
            private_flags:value.applicationPrivateFlags,target_sdk_version:value.targetSdkVersion,
            enabled:value.applicationEnabled,category:-1,label_resource_id:value.applicationLabelResourceId,
            non_localized_label:value.applicationNonLocalizedLabel.as_ref().map(|label|label.to_utf16_vec()),
            icon_resource_id:value.applicationIconResourceId,resources:Some(value.applicationResources.clone())}))
}
/// Original Parcelable field reader on the same generated ApplicationInfo.
/// Type checking consumes no new identity; this is the actual Frame class allocation.
pub fn write_activity_member(value:&Arc<dyn Any+Send+Sync>,wire:&mut NativeLaunchActivityInfo)->Result<(),CallbackFailure>{
    let original=value.clone().downcast::<ApplicationInfo>().map_err(|_|native_throwable_sdk::class_cast_message(None))?;
    let fields=original.generated_fields().ok_or_else(||
        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ActivityInfo Parcelable default ApplicationInfo fields are not paired")))?;
    wire.uid=original.uid();wire.applicationFlags=original.flags();
    wire.applicationInfoCreateTimestamp=original.create_timestamp();wire.applicationPackageName=fields.package_name.clone();
    wire.applicationName=fields.name.clone();wire.applicationEnabled=fields.enabled;
    wire.applicationPrivateFlags=fields.private_flags;wire.targetSdkVersion=fields.target_sdk_version;
    wire.applicationLabelResourceId=fields.label_resource_id;wire.applicationIconResourceId=fields.icon_resource_id;
    // The current original parsed-label producer is scalar XML text. Do not repair
    // a later unsupported non-scalar producer by making this an owner-local decoder.
    if let Some(resources)=fields.resources.as_ref(){wire.applicationResources=resources.clone();}
    Ok(())
}

/// Copies the actual member as ApplicationInfo(ApplicationInfo) does, then
/// clears the fields that Task.trimIneffectiveInfo removes from task replies.
pub fn redact_task_activity_member(value: &Arc<dyn Any + Send + Sync>)
    -> Result<Arc<dyn Any + Send + Sync>, CallbackFailure> {
    let original = value.downcast_ref::<ApplicationInfo>()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let fields = original.generated_fields().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut resources = fields.resources.clone();
    if let Some(resources) = resources.as_mut() {
        resources.packageName.clear();
        resources.dataDir = Some(String::new());
        resources.credentialProtectedDataDir = Some(String::new());
        resources.deviceProtectedDataDir = Some(String::new());
        resources.baseResourcePath.clear();
    }
    Ok(Arc::new(ApplicationInfo::from_generated(
        original.uid(), original.flags(), native_handler_runtime::uptime_millis() as i64,
        GeneratedApplicationFields {
            name: Some(Vec::new()),
            package_name: Vec::new(),
            private_flags: fields.private_flags,
            target_sdk_version: fields.target_sdk_version,
            enabled: fields.enabled,
            category: fields.category,
            label_resource_id: fields.label_resource_id,
            non_localized_label: fields.non_localized_label.clone(),
            icon_resource_id: fields.icon_resource_id,
            resources,
        },
    )))
}
