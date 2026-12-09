// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Notification.Builder's resource-only ContextImpl from its embedded ApplicationInfo.
use super::{lock_unpoisoned, EmbeddedResourceApplicationInfo, NativeApplicationContext};
use native_application_abi::{ApplicationResourceInfoView, BuilderContextResult,
    NotificationBuilderContext, NotificationBuilderContextParts, ResourceStringView};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, io};

fn project(context: &NativeApplicationContext) -> NotificationBuilderContext {
    let parts = NotificationBuilderContextParts {
        object: unsafe { native_application_abi::SharedReference::from_owned(context.native_reference()) },
        tint_notification_action_buttons,
        enable_night_mode, configuration_ui_mode, with_application_info,
    };
    // The leases and methods in this table are issued by the same ContextImpl.
    unsafe { NotificationBuilderContext::from_owner_parts(parts) }
}

/// Owned SDK lease of this exact selected Context; there is no separate resource authority.
pub fn base_notification_builder_context(context: &NativeApplicationContext)
    -> Result<NotificationBuilderContext, CallbackFailure> {
    Ok(project(context))
}

/// Original createApplicationContext(ApplicationInfo, CONTEXT_RESTRICTED).
///
/// # Safety
/// Every pointer/length in info is borrowed from the actual owner's live ApplicationInfo view.
pub unsafe fn create_notification_builder_context(parent: &NativeApplicationContext,
    info: &ApplicationResourceInfoView, flags: i32)
    -> Result<Option<NotificationBuilderContext>, CallbackFailure> {
    if flags != 4 { return Err(super::context_failure::boundary(
        "Notification Builder Context requires CONTEXT_RESTRICTED")); }
    let info = decode(info).map_err(super::context_failure::boundary)?;
    let authority = lock_unpoisoned(&parent.inner.resource_context_authority)
        .as_ref().and_then(std::sync::Weak::upgrade).ok_or_else(||
            super::context_failure::boundary(
                "ContextImpl ActivityThread resource package owner is unavailable"))?;
    // Do not retain the routing mutex during owner creation, Binder/resource work or release.
    authority.create_from_embedded(parent, info).map(|context| context.as_ref().map(project))
}

/// Builder recovery from SBN's already-selected mContext, not the NMS base Context.
/// Identity and layout are interpreted only by the same Context producer that made the lease.
///
/// # Safety
/// info's borrowed ApplicationInfo fields remain live during this synchronous call.
pub unsafe fn create_notification_builder_context_from_builder(
    parent: &NotificationBuilderContext, info: &ApplicationResourceInfoView, flags: i32)
    -> Result<Option<NotificationBuilderContext>, CallbackFailure> {
    if parent.tint_notification_action_buttons as usize != tint_notification_action_buttons as usize
        || parent.enable_night_mode as usize != enable_night_mode as usize
        || parent.configuration_ui_mode as usize != configuration_ui_mode as usize
        || parent.with_application_info as usize != with_application_info as usize
        || parent.object.as_ptr().is_null() {
        return Err(super::context_failure::boundary(
            "Notification Builder Context lease is not from this original Context owner"));
    }
    create_notification_builder_context(&*parent.object.as_ptr().cast::<NativeApplicationContext>(),
        info, flags)
}

fn failure(message: impl Into<String>) -> *mut c_void {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
        .into_owned_handle()
}

unsafe fn read(view: ResourceStringView) -> Result<Option<String>, String> {
    if !view.present { return Ok(None); }
    if view.len != 0 && view.bytes.is_null() {
        return Err("ApplicationInfo String has a null data pointer".to_owned());
    }
    let bytes = if view.len == 0 { &[] } else { std::slice::from_raw_parts(view.bytes, view.len) };
    std::str::from_utf8(bytes).map(str::to_owned)
        .map(Some).map_err(|_| "ApplicationInfo String is not UTF-8".to_owned())
}

unsafe fn read_list(pointer: *const ResourceStringView, len: usize)
    -> Result<Vec<Option<String>>, String> {
    if len != 0 && pointer.is_null() {
        return Err("ApplicationInfo String[] has a null data pointer".to_owned());
    }
    let values = if len == 0 { &[] } else { std::slice::from_raw_parts(pointer, len) };
    values.iter().map(|value| read(*value)).collect()
}

unsafe fn decode(view: &ApplicationResourceInfoView)
    -> Result<EmbeddedResourceApplicationInfo, String> {
    let required = |value| unsafe { read(value) }?.ok_or_else(||
        "ApplicationInfo required String is null".to_owned());
    let strings = |pointer, len| unsafe { read_list(pointer, len) }?
        .into_iter().map(|value| value.ok_or_else(||
            "ApplicationInfo required String[] element is null".to_owned()))
        .collect::<Result<Vec<_>, _>>();
    let indices = if view.base_configuration_splits_present {
        if view.base_configuration_splits_len != 0 && view.base_configuration_splits.is_null() {
            return Err("ApplicationInfo split index array has a null data pointer".to_owned());
        }
        Some(if view.base_configuration_splits_len == 0 { Vec::new() } else {
            std::slice::from_raw_parts(view.base_configuration_splits,
                view.base_configuration_splits_len).to_vec()
        })
    } else { None };
    Ok(EmbeddedResourceApplicationInfo {
        package_name: required(view.package_name)?, uid: view.uid,
        target_sdk: view.target_sdk, debuggable: view.debuggable,
        create_timestamp: view.create_timestamp, package_generation: view.package_generation,
        data_dir: read(view.data_dir)?,
        credential_protected_data_dir: read(view.credential_protected_data_dir)?,
        device_protected_data_dir: read(view.device_protected_data_dir)?,
        default_to_device_protected_storage: view.default_to_device_protected_storage,
        base_resource_path: required(view.base_resource_path)?,
        // Notification's resource-only ABI has not projected sourceDir.
        source_directory: None,
        split_resource_paths: strings(view.split_resource_paths, view.split_resource_paths_len)?,
        shared_library_files: strings(view.shared_library_files, view.shared_library_files_len)?,
        overlay_paths: view.overlay_paths_present.then(|| unsafe {
            read_list(view.overlay_paths, view.overlay_paths_len)
        }).transpose()?,
        base_configuration_splits: indices,
    })
}

unsafe extern "C" fn tint_notification_action_buttons(data: *const c_void, output: *mut bool)
    -> *mut c_void {
    super::context_sms_application::boolean_classified(data,
        super::resource_ids::CONFIG_TINTNOTIFICATIONACTIONBUTTONS, output)
}

unsafe extern "C" fn enable_night_mode(data: *const c_void, output: *mut bool)
    -> *mut c_void {
    super::context_sms_application::boolean_classified(data,
        super::resource_ids::CONFIG_ENABLENIGHTMODE, output)
}

unsafe extern "C" fn configuration_ui_mode(data: *const c_void, output: *mut i32)
    -> *mut c_void {
    match (*data.cast::<NativeApplicationContext>()).context_ui_mode() {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(message) => failure(message),
    }
}

unsafe extern "C" fn with_application_info(data: *const c_void,
    emit: native_application_abi::ApplicationResourceInfoResult, output: *mut c_void)
    -> *mut c_void {
    let context = &*data.cast::<NativeApplicationContext>();
    let info = lock_unpoisoned(&context.inner.resource_package).as_ref()
        .and_then(|package| package.embedded_application_info.clone());
    let info = match info {
        Some(info) => info,
        None => {
            let retained = lock_unpoisoned(&context.inner.resource_application_info).clone();
            match retained {
            Some(super::LoadedApkResourceApplicationInfo::Bound(info)) => *info,
            // The previous system LoadedApk had no complete EmbeddedInfo projection.
            // Its now-paired null resource paths are not a fake complete ApplicationInfo:
            // sourceDir/data fields and creation timestamp still require their actual writer.
            Some(super::LoadedApkResourceApplicationInfo::System { .. }) => return failure(
                "system LoadedApk complete ApplicationInfo view is not paired"),
            Some(super::LoadedApkResourceApplicationInfo::Component { .. }) => return failure(
                "component LoadedApk complete ApplicationInfo view is not paired"),
            None => return failure("selected LoadedApk omitted its original ApplicationInfo"),
            }
        },
    };
    let splits: Vec<_> = info.split_resource_paths.iter()
        .map(|value| ResourceStringView::required(value)).collect();
    let libraries: Vec<_> = info.shared_library_files.iter()
        .map(|value| ResourceStringView::required(value)).collect();
    let overlays: Vec<_> = info.overlay_paths.as_ref().map(|values| values.iter()
        .map(|value| ResourceStringView::optional(value.as_deref())).collect())
        .unwrap_or_default();
    let view = ApplicationResourceInfoView {
        package_name: ResourceStringView::required(&info.package_name), uid: info.uid,
        target_sdk: info.target_sdk, debuggable: info.debuggable,
        create_timestamp: info.create_timestamp, package_generation: info.package_generation,
        data_dir: ResourceStringView::optional(info.data_dir.as_deref()),
        credential_protected_data_dir: ResourceStringView::optional(
            info.credential_protected_data_dir.as_deref()),
        device_protected_data_dir: ResourceStringView::optional(
            info.device_protected_data_dir.as_deref()),
        default_to_device_protected_storage: info.default_to_device_protected_storage,
        base_resource_path: ResourceStringView::required(&info.base_resource_path),
        split_resource_paths: splits.as_ptr(), split_resource_paths_len: splits.len(),
        shared_library_files: libraries.as_ptr(), shared_library_files_len: libraries.len(),
        overlay_paths: overlays.as_ptr(), overlay_paths_len: overlays.len(),
        overlay_paths_present: info.overlay_paths.is_some(),
        base_configuration_splits: info.base_configuration_splits.as_ref()
            .map_or(std::ptr::null(), Vec::as_ptr),
        base_configuration_splits_len: info.base_configuration_splits.as_ref()
            .map_or(0, Vec::len),
        base_configuration_splits_present: info.base_configuration_splits.is_some(),
    };
    emit(output, &view);
    std::ptr::null_mut()
}

pub(super) unsafe extern "C" fn create_resource_application_context(data: *const c_void,
    info: *const ApplicationResourceInfoView, flags: i32, emit: BuilderContextResult,
    output: *mut c_void) -> *mut c_void {
    let Some(info) = info.as_ref() else { return failure("Notification ApplicationInfo is null"); };
    let parent = &*data.cast::<NativeApplicationContext>();
    match create_notification_builder_context(parent, info, flags) {
        Ok(view) => {
            emit(output, view.as_ref().map_or(std::ptr::null(), |value| value));
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}

pub(super) unsafe extern "C" fn notification_builder_base_context(data: *const c_void,
    emit: BuilderContextResult, output: *mut c_void) -> *mut c_void {
    let context = &*data.cast::<NativeApplicationContext>();
    match base_notification_builder_context(context) {
        Ok(view) => { emit(output, &view); std::ptr::null_mut() }
        Err(original) => original.into_owned_handle(),
    }
}
