// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ActivityInfo.java
// Copyright (C) 2007 The Android Open Source Project

//! Framework ActivityInfo's default value, retained by Task.Builder and Task.

use native_application_info_client::ApplicationInfo;
use std::sync::Arc;

/// `new ActivityInfo()` before Task.Builder.buildInner. This is distinct from the
/// constructor-created `ApplicationInfo` assigned immediately afterward.
pub struct ActivityInfo<Text = String> {
    application_info: Arc<ApplicationInfo>,
    package_name: Option<Text>,
    name: Option<Text>,
    target_activity: Option<Text>,
    task_affinity: Option<Text>,
    window_layout_affinity: Option<Text>,
    flags: i32,
    resize_mode: i32,
    document_launch_mode: i32,
    label_resource_id: i32,
    non_localized_label: Option<Text>,
    icon_resource_id: i32,
    enabled: bool,
    exported: bool,
    direct_boot_aware: bool,
}

impl ActivityInfo {
    /// Reproduces `new ActivityInfo(); info.applicationInfo = new ApplicationInfo()`.
    pub fn new_for_task_builder() -> Self {
        Self {
            application_info: Arc::new(ApplicationInfo::new()),
            package_name: None,
            name: None,
            target_activity: None,
            task_affinity: None,
            window_layout_affinity: None,
            flags: 0,
            resize_mode: 2, // ActivityInfo.RESIZE_MODE_RESIZEABLE
            document_launch_mode: 0, // DOCUMENT_LAUNCH_NONE
            label_resource_id: 0,
            non_localized_label: None,
            icon_resource_id: 0,
            enabled: true,
            exported: false,
            direct_boot_aware: false,
        }
    }

    /// The exact child ApplicationInfo object assigned by Task.Builder.
    pub fn application_info(&self) -> &Arc<ApplicationInfo> { &self.application_info }

    /// UID of this same retained ApplicationInfo, used by Task.Builder.
    pub fn application_uid(&self) -> i32 { self.application_info.uid() }

    /// Task.setIntent observes the retained ApplicationInfo's FLAG_SYSTEM bit.
    pub fn application_is_system_app(&self) -> bool {
        self.application_info.is_system_app()
    }

    /// PackageItemInfo.packageName is null in this default object.
    pub fn package_name(&self) -> Option<&str> { self.package_name.as_deref() }

    /// PackageItemInfo.name is null in this default object.
    pub fn name(&self) -> Option<&str> { self.name.as_deref() }

    /// ActivityInfo.targetActivity is null in this default object.
    pub fn target_activity(&self) -> Option<&str> { self.target_activity.as_deref() }

    /// ActivityInfo.taskAffinity is null in this default object.
    pub fn task_affinity(&self) -> Option<&str> { self.task_affinity.as_deref() }

    /// ActivityInfo.windowLayout is null, so its affinity is also null.
    pub fn window_layout_affinity(&self) -> Option<&str> {
        self.window_layout_affinity.as_deref()
    }

    /// ActivityInfo.flags read by Task.setIntent and the parent-child attach branch.
    pub fn flags(&self) -> i32 { self.flags }

    /// ActivityInfo.resizeMode has a nonzero Java field initializer.
    pub fn resize_mode(&self) -> i32 { self.resize_mode }

    /// Default document launch mode, read by Task.setIntent only after its flag branch.
    pub fn document_launch_mode(&self) -> i32 { self.document_launch_mode }

    /// Original bit-test for FLAG_SUPPORTS_PICTURE_IN_PICTURE.
    pub fn supports_picture_in_picture(&self) -> bool { self.flags & 0x0040_0000 != 0 }
}

impl<Text> ActivityInfo<Text> {
    /// Original generated activity flags, not ApplicationInfo.flags.
    pub fn original_flags(&self) -> i32 { self.flags }
    /// Same original nested ApplicationInfo allocation.
    pub fn original_application_info(&self) -> &Arc<ApplicationInfo> { &self.application_info }
    /// Original nullable inherited package field.
    pub fn original_package_name(&self) -> Option<&Text> { self.package_name.as_ref() }
    /// Original nullable inherited class-name field.
    pub fn original_name(&self) -> Option<&Text> { self.name.as_ref() }
    /// Original inherited label resource ID.
    pub fn label_resource_id(&self) -> i32 { self.label_resource_id }
    /// Original nullable inherited nonlocalized label.
    pub fn non_localized_label(&self) -> Option<&Text> { self.non_localized_label.as_ref() }
    /// Original inherited icon resource ID, before ComponentInfo's fallback.
    pub fn declared_icon_resource_id(&self) -> i32 { self.icon_resource_id }
    /// Original selected enabled field.
    pub fn enabled(&self) -> bool { self.enabled }
    /// Original selected exported field.
    pub fn exported(&self) -> bool { self.exported }
    /// Original selected directBootAware field.
    pub fn direct_boot_aware(&self) -> bool { self.direct_boot_aware }
}

/// Same original ActivityInfo with its Java String units from the Package
/// result. The default scalar Task.Builder specialization remains unchanged.
pub type Utf16ActivityInfo = ActivityInfo<Vec<u16>>;
/// Selected fields from the original generated ActivityInfo. This is only the
/// constructor's owned field transfer, not a second query or manifest cache.
pub struct GeneratedActivityFields {
    /// Original package name.
    pub package: Vec<u16>,
    /// Original activity class name.
    pub name: Vec<u16>,
    /// Original ActivityInfo flags.
    pub flags: i32,
    /// Original inherited label resource.
    pub label_resource_id: i32,
    /// Original nullable inherited label.
    pub non_localized_label: Option<Vec<u16>>,
    /// Original inherited icon resource.
    pub icon_resource_id: i32,
    /// Original ComponentInfo enabled field.
    pub enabled: bool,
    /// Original ComponentInfo exported field.
    pub exported: bool,
    /// Original ComponentInfo directBootAware field.
    pub direct_boot_aware: bool,
}
impl Utf16ActivityInfo {
    /// Reconstructs the fields of the actual received Package result. Resource
    /// lookup/label rendering stays in PackageItemInfo and ApplicationPackageManager.
    pub fn from_generated(application_info: Arc<ApplicationInfo>, fields: GeneratedActivityFields) -> Self {
        Self { application_info, package_name: Some(fields.package), name: Some(fields.name),
            target_activity: None, task_affinity: None, window_layout_affinity: None,
            flags: fields.flags, resize_mode: 2, document_launch_mode: 0,
            label_resource_id: fields.label_resource_id,
            non_localized_label: fields.non_localized_label, icon_resource_id: fields.icon_resource_id,
            enabled: fields.enabled, exported: fields.exported, direct_boot_aware: fields.direct_boot_aware }
    }
}
