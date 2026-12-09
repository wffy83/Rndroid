// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackageManager.java
// Copyright (C) 2006 The Android Open Source Project

//! PackageManager's actual cached/received PackageInfo. The cache owns this
//! object, including its one nested ApplicationInfo; API publications only
//! clone these same Arcs and never allocate a second cache-facing frontend.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_info_client::{ApplicationInfo, GeneratedApplicationFields};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativePackageInfo::NativePackageInfo,
    NativePackageApplicationInfo::NativePackageApplicationInfo,
    NativeServiceMetaData::NativeServiceMetaData,
};
use std::sync::Arc;

/// Same original PackageInfo, with its nested received ApplicationInfo object.
#[allow(non_snake_case)]
pub struct OriginalPackageInfo {
    wire: NativePackageInfo,
    /// Original public packageName field.
    pub packageName:String,
    /// Original version storage; versionCode API reads its low 32 bits.
    pub versionCode:i64,
    /// Original public lastUpdateTime field.
    pub lastUpdateTime:i64,
    /// Existing same-object system flag reader, retained without a new lookup.
    pub systemApp:bool,
    /// Same nullable public field, preserving repeated-getter object identity.
    pub application: Option<Arc<ApplicationInfo>>,
}
impl OriginalPackageInfo {
    /// Deserializes the original received value once, at the cache miss or
    /// uncached installed-list return. No later Package/resource query occurs.
    pub fn new(mut value: NativePackageInfo) -> Self {
        let application = value.applicationInfo.take().map(|info| Arc::new(
            ApplicationInfo::from_generated(info.uid, info.flags, info.createTimestamp,
                GeneratedApplicationFields {
                    name: info.name.map(|name| name.to_utf16_vec()),
                    package_name: info.packageName.map(|name| name.to_utf16_vec())
                        .expect("PMS generated ApplicationInfo packageName"),
                    private_flags: info.privateFlags, target_sdk_version: info.targetSdkVersion,
                    enabled: info.enabled, category: info.category, label_resource_id: info.labelResourceId,
                    non_localized_label: info.nonLocalizedLabel, icon_resource_id: info.iconResourceId,
                    resources: info.applicationResources,
                })));
        Self { packageName:std::mem::take(&mut value.packageName),
            versionCode:std::mem::take(&mut value.versionCode),
            lastUpdateTime:std::mem::take(&mut value.lastUpdateTime),
            systemApp:std::mem::take(&mut value.systemApp),wire: value, application }
    }
    /// Original Parcelable value for existing legacy value-only readers. The
    /// nested fields are read from the same ApplicationInfo, not another copy
    /// retained as a second authoritative application field.
    pub fn parcel_value(&self) -> NativePackageInfo {
        // This generated AIDL value has no Clone implementation. Project ALL
        // wire fields explicitly; do not clone/rebuild the cached API objects
        // or repeat a PackageManager query for their nested application.
        let application_info = self.application.as_ref().map(|application| {
            let fields = application.generated_fields().expect("received PackageInfo application");
            NativePackageApplicationInfo {
                name: fields.name.as_ref().map(|name| String::from_utf16(name)
                    .expect("Package-generated scalar class name")),
                packageName: Some(String::from_utf16(&fields.package_name)
                    .expect("Package-generated scalar package name")),
                targetSdkVersion: fields.target_sdk_version, uid: application.uid(),
                flags: application.flags(), privateFlags: fields.private_flags,
                enabled: fields.enabled, category: fields.category, createTimestamp: application.create_timestamp(),
                labelResourceId: fields.label_resource_id, nonLocalizedLabel: fields.non_localized_label.clone(),
                iconResourceId: fields.icon_resource_id, applicationResources: fields.resources.clone(),
            }
        });
        NativePackageInfo {
            versionCode: self.versionCode,
            versionName: self.wire.versionName.clone(),
            applicationMetadata: self.wire.applicationMetadata.as_ref().map(|entries|
                entries.iter().map(|entry|entry.as_ref().map(|entry|NativeServiceMetaData{
                    name:entry.name.clone(),kind:entry.kind,text:entry.text.clone(),bits:entry.bits,
                })).collect()),
            systemApp: self.systemApp,
            restrictedAccountType: self.wire.restrictedAccountType.clone(),
            applicationInfo: application_info,
            packageName: self.packageName.clone(),
            lastUpdateTime: self.lastUpdateTime,
        }
    }
}
