// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original LauncherActivityInfo/ActivityInfo/ApplicationInfo allocations
//! produced by LauncherApps.convertToActivityList. This is client state only;
//! names, permission state and resources all come from the same service result.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
use super::super::super::{NativeApplicationContext, NativeContextPackageManager};
use native_activity_info_config::{GeneratedActivityFields, Utf16ActivityInfo};
use native_application_info_client::{ApplicationInfo, GeneratedApplicationFields};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::{
    NativeActivityInfo::NativeActivityInfo, NativeApplicationInfo::NativeApplicationInfo};
use std::{ffi::c_void, sync::Arc};

/// Original parcel-created Internal fields, read before outer API wrappers.
pub(crate) struct LauncherActivityInfoInternal {
    component: ComponentReference,
    activity: Arc<Utf16ActivityInfo>,
    user: i32,
    original_user: Arc<crate::native_user_handle_object::UserHandle>,
    progress: f32,
}

pub(crate) struct LauncherActivityInfo {
    pub(crate) package_manager: Option<NativeContextPackageManager>,
    pub(crate) component: ComponentReference,
    pub(crate) activity: Arc<Utf16ActivityInfo>,
    pub(crate) user: i32,
    pub(crate) original_user: Arc<crate::native_user_handle_object::UserHandle>,
    pub(crate) progress: f32,
}
pub(crate) fn application(value: NativeApplicationInfo) -> Arc<ApplicationInfo> {
    Arc::new(ApplicationInfo::from_generated(value.uid, value.flags, value.createTimestamp,
        GeneratedApplicationFields { name:value.name, package_name: value.packageName, private_flags: value.privateFlags,
            target_sdk_version: value.targetSdkVersion, enabled: value.enabled, category: -1,
            label_resource_id: value.labelResourceId, non_localized_label: value.nonLocalizedLabel,
            icon_resource_id: value.iconResourceId, resources: value.applicationResources }))
}
impl LauncherActivityInfo {
    pub(crate) fn label(&self) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
        super::super::package_text::generated_activity_label(self.package_manager.as_ref(), &self.activity)
    }
    pub(crate) unsafe fn icon(&self, density: i32) -> Result<Option<Reference>, CallbackFailure> {
        let application = self.activity.original_application_info();
        let resource_id = if self.activity.declared_icon_resource_id() != 0 {
            self.activity.declared_icon_resource_id()
        } else { application.generated_fields().expect("received ApplicationInfo").icon_resource_id };
        let mut icon = None;
        if density != 0 && resource_id != 0 {
            let manager = self.package_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match super::super::package_icons::resources_drawable(application, manager, resource_id, density) {
                Ok(value) => icon = value,
                Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                    native_throwable_sdk::CatchMembership::NameNotFound)
                    || native_throwable_sdk::has_catch_membership(&cause,
                        native_throwable_sdk::CatchMembership::ResourcesNotFound) => {},
                Err(cause) => return Err(cause),
            }
        }
        if icon.is_none() {
            icon = self.package_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .generated_activity_icon(&self.activity)?;
        }
        Ok(icon)
    }
    pub(crate) fn new(context: &NativeApplicationContext, value: LauncherActivityInfoInternal)
        -> Result<Arc<Self>, CallbackFailure> {
        // convertToActivityList invokes this SAME Context.getPackageManager
        // for each wrapper only after all received Internals have been read.
        let package_manager = context.package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let LauncherActivityInfoInternal { component, activity, user, original_user, progress } = value;
        Ok(Arc::new(Self { package_manager, component, activity, user, original_user, progress }))
    }
}
impl LauncherActivityInfoInternal {
    pub(crate) fn from_received(value: NativeActivityInfo) -> Result<Self, CallbackFailure> {
        let activity = Arc::new(Utf16ActivityInfo::from_generated(application(value.applicationInfo),
            GeneratedActivityFields { package: value.component.packageName.clone(),
                name: value.component.className.clone(), flags: value.flags,
                label_resource_id: value.labelResourceId, non_localized_label: value.nonLocalizedLabel,
                icon_resource_id: value.iconResourceId, enabled: value.enabled,
                exported: value.exported, direct_boot_aware: value.directBootAware }));
        let component = ComponentReference::from_utf16_component(Arc::new(
            crate::native_intent::Utf16ComponentName::from_utf16(value.component.packageName,
                value.component.className)));
        let progress = value.incrementalLoadingProgress;
        // Internal(Parcel) reads UserHandle.CREATOR last; its of() preserves
        // the original cached identity, including repeated getUser calls.
        let original_user = crate::native_user_handle_object::of(value.userId)?;
        let user = original_user.identifier();
        Ok(Self { component, activity, user, original_user, progress })
    }
}
pub(crate) fn reference(value: Arc<LauncherActivityInfo>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) }
}
// API: M:android.content.pm.LauncherApps#getActivityList(String,android.os.UserHandle)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LauncherActivityInfo>());
}
// API: M:android.content.pm.LauncherApps#getActivityList(String,android.os.UserHandle)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LauncherActivityInfo>()));
}
pub(crate) fn activity_reference(value: Arc<Utf16ActivityInfo>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain_activity, release_activity, ACTIVITY_REFERENCE_CLASS.identity()) }
}
pub(crate) unsafe fn activity_from_reference(value: &Reference) -> Result<&Utf16ActivityInfo, CallbackFailure> {
    if value.as_ptr().is_null() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    if !value.has_class(ACTIVITY_REFERENCE_CLASS.identity()) {
        return Err(super::super::super::context_failure::boundary("Invalid generated ActivityInfo reference"));
    }
    Ok(&*value.as_ptr().cast::<Utf16ActivityInfo>())
}

pub(crate) fn activity_label(manager: &NativeContextPackageManager, value: &Utf16ActivityInfo)
    -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
    super::super::package_text::generated_activity_label(Some(manager), value)
}
// API: M:android.content.pm.LauncherActivityInfo#getActivityInfo()
unsafe extern "C" fn retain_activity(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Utf16ActivityInfo>());
}
// API: M:android.content.pm.LauncherActivityInfo#getActivityInfo()
unsafe extern "C" fn release_activity(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Utf16ActivityInfo>()));
}
pub(crate) fn application_reference(value: Arc<ApplicationInfo>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain_application, release_application) }
}
// API: M:android.content.pm.LauncherActivityInfo#getApplicationInfo()
unsafe extern "C" fn retain_application(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ApplicationInfo>());
}
// API: M:android.content.pm.LauncherActivityInfo#getApplicationInfo()
unsafe extern "C" fn release_application(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ApplicationInfo>()));
}

static ACTIVITY_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
