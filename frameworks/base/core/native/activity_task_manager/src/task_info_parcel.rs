// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskInfo's owner-specific Binder value codec. Local interfaces bypass this codec and
//! retain the original snapshot/ActivityRecord.info; a remote call creates the original
//! receiving-process value objects. Native ActivityInfo uses the already-paired Framework
//! typed ActivityInfo codec, with both TaskOrganizer caller/receiver updated together.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager_framework::task_organizer::RunningTaskInfo;
use binder::{Parcelable, Status};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(status_to_callback_failure)
}
fn write_bool(parcel: &mut BorrowedParcel<'_>, value: bool) -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(value))
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn write_component(parcel: &mut BorrowedParcel<'_>, value: Option<&crate::native_intent::ComponentName>)
    -> Result<(), CallbackFailure> {
    proxy::write_string16(parcel, value.map(|value| value.package_name().to_utf16_vec()).as_deref())
        .map_err(status_to_callback_failure)?;
    if let Some(value) = value {
        proxy::write_string16(parcel, Some(&value.class_name().to_utf16_vec()))
            .map_err(status_to_callback_failure)?;
    }
    Ok(())
}
fn read_component(parcel: &BorrowedParcel<'_>) -> Result<Option<crate::native_intent::ComponentName>, CallbackFailure> {
    let Some(package) = proxy::read_string16(parcel) else { return Ok(None); };
    let class = proxy::read_string16(parcel).ok_or_else(|| native_throwable_sdk::null_pointer_message(
        Some(&"class name is null".to_utf16_vec())))?;
    // Existing ComponentName's represented Package/Activity producer uses valid UTF16.
    // Do not silently normalize an unsupported isolated surrogate from a new producer.
    Ok(Some(crate::native_intent::ComponentName::new(String::from_utf16(&package).map_err(CallbackFailure::new)?,
        String::from_utf16(&class).map_err(CallbackFailure::new)?)))
}

pub(in crate::native_activity_task_manager_framework) fn write(info: &RunningTaskInfo, parcel: &mut BorrowedParcel<'_>, flags: i32)
    -> Result<(), CallbackFailure> {
    write_int(parcel, info.running_task_id_legacy)?;
    write_base(info,parcel,flags)
}
pub(in crate::native_activity_task_manager_framework) fn write_base(info:&RunningTaskInfo,parcel:&mut BorrowedParcel<'_>,flags:i32)
    ->Result<(),CallbackFailure>{
    write_int(parcel, info.user_id)?; write_int(parcel, info.task_id)?; write_int(parcel, info.display_id)?;
    write_bool(parcel, info.is_running)?;
    write_int(parcel, 1)?;
    info.base_intent.write_to_parcel(parcel)
        .map_err(Status::from).map_err(status_to_callback_failure)?;
    write_component(parcel, info.base_activity.as_ref())?;
    write_component(parcel, info.top_activity.as_ref())?;
    write_component(parcel, info.orig_activity.as_ref())?;
    write_component(parcel, info.real_activity.as_ref())?;
    write_int(parcel, info.num_activities)?;
    proxy::write_long(parcel, info.last_active_time).map_err(status_to_callback_failure)?;
    write_int(parcel, 1)?; info.task_description.write_to_parcel(parcel)?;
    write_bool(parcel, info.supports_multi_window)?; write_int(parcel, info.resize_mode)?;
    info.configuration.write_to_parcel(parcel, flags)?;
    info.token.write_to_parcel(parcel)?;
    write_int(parcel, info.top_activity_type)?;
    write_int(parcel, i32::from(info.picture_in_picture_params.is_some()))?;
    if info.picture_in_picture_params.is_some() {
        return Err(unpaired("TaskInfo non-null PictureInPictureParams Parcelable producer is not paired"));
    }
    write_bool(parcel, info.should_dock_big_overlays)?;
    write_int(parcel, info.launch_into_pip_host_task_id)?; write_int(parcel, info.last_parent_task_id_before_pip)?;
    write_int(parcel, i32::from(info.display_cutout_insets.is_some()))?;
    if let Some(rect) = &info.display_cutout_insets {
        for value in [rect.left, rect.top, rect.right, rect.bottom] { write_int(parcel, value)?; }
    }
    write_activity_info_typed(parcel, info.top_activity_info.as_ref())?;
    write_bool(parcel, info.is_resizeable)?;
    for value in [info.min_width, info.min_height, info.default_min_size] { write_int(parcel, value)?; }
    write_int(parcel, info.launch_cookies.len() as i32)?;
    for cookie in &info.launch_cookies {
        native_binder_failure_sdk::write_strong_binder(parcel, Some(cookie))?;
    }
    write_int(parcel, 1)?;
    let x = info.position_in_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
    write_int(parcel, x)?;
    let y = info.position_in_parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
    write_int(parcel, y)?;
    write_int(parcel, info.parent_task_id)?;
    for value in [info.is_focused, info.is_visible, info.is_visible_requested, info.is_sleeping,
        info.top_activity_in_size_compat, info.top_activity_eligible_for_letterbox_education] { write_bool(parcel, value)?; }
    write_int(parcel, i32::from(info.top_activity_locus_id.is_some()))?;
    if let Some(locus) = &info.top_activity_locus_id {
        proxy::write_string16(parcel, Some(locus)).map_err(status_to_callback_failure)?;
    }
    write_int(parcel, info.display_area_feature_id)?; write_int(parcel, info.camera_compat_control_state)?;
    write_bool(parcel, info.is_letterbox_double_tap_enabled)?; write_bool(parcel, info.is_from_letterbox_double_tap)?;
    for value in [info.top_activity_letterbox_vertical_position, info.top_activity_letterbox_horizontal_position,
        info.top_activity_letterbox_width, info.top_activity_letterbox_height] { write_int(parcel, value)?; }
    Ok(())
}

/// writeTypedObject(ActivityInfo) through the already-paired Framework ActivityInfo codec.
pub(crate) fn write_activity_info_typed(parcel: &mut BorrowedParcel<'_>,
    info: Option<&Arc<Mutex<crate::native_package_manager_internal_client::ResolvedActivity>>>)
    -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(info.is_some()))?;
    if let Some(info) = info {
        let wire = crate::native_application_thread_client::launch_activity_transport::activity_info_to_aidl(
            &info.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            crate::native_application_info_parcel::write_activity_member).map_err(|failure|match failure{
                crate::native_application_thread_client::launch_bundle_transport::BundleTransportError::Original(failure)=>failure,
                crate::native_application_thread_client::launch_bundle_transport::BundleTransportError::Parcel(status)=>
                    status_to_callback_failure(Status::from(status)),
            })?;
        wire.write_to_parcel(parcel).map_err(Status::from).map_err(status_to_callback_failure)?;
    }
    Ok(())
}

/// readTypedObject(ActivityInfo.CREATOR). Binder's Option deserializer consumes the
/// nullable-Parcelable flag itself; a separate read_int would consume it twice.
pub(crate) fn read_activity_info_typed(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Arc<Mutex<crate::native_package_manager_internal_client::ResolvedActivity>>>, CallbackFailure> {
    let activity_wire = parcel.read::<Option<_>>()
        .map_err(Status::from).map_err(status_to_callback_failure)?;
    Ok(activity_wire.as_ref().map(|wire| Arc::new(Mutex::new(
        crate::native_application_thread_client::launch_activity_transport::activity_info_from_aidl(
            wire, crate::native_application_info_parcel::read_activity_member)))))
}

pub(in crate::native_activity_task_manager_framework) fn read_typed(parcel: &BorrowedParcel<'_>) -> Result<Option<Arc<RunningTaskInfo>>, CallbackFailure> {
    if proxy::read_int(parcel) == 0 { return Ok(None); }
    read(parcel).map(Some)
}
fn read(parcel: &BorrowedParcel<'_>) -> Result<Arc<RunningTaskInfo>, CallbackFailure> {
    let running_task_id_legacy = proxy::read_int(parcel);
    read_base(parcel,running_task_id_legacy)
}
pub(in crate::native_activity_task_manager_framework) fn read_base(parcel:&BorrowedParcel<'_>,running_task_id_legacy:i32)->Result<Arc<RunningTaskInfo>,CallbackFailure>{
    let user_id = proxy::read_int(parcel); let task_id = proxy::read_int(parcel); let display_id = proxy::read_int(parcel);
    let is_running = proxy::read_int(parcel) != 0;
    if proxy::read_int(parcel) == 0 {
        return Err(unpaired("TaskInfo null baseIntent is outside the represented Task.getTaskInfo producer"));
    }
    let mut intent = crate::native_intent::ParcelledIntent::default();
    intent.read_from_parcel(parcel).map_err(Status::from).map_err(status_to_callback_failure)?;
    let base_intent = Arc::new(intent);
    let base_activity = read_component(parcel)?; let top_activity = read_component(parcel)?;
    let orig_activity = read_component(parcel)?; let real_activity = read_component(parcel)?;
    let num_activities = proxy::read_int(parcel); let last_active_time = proxy::read_long(parcel);
    if proxy::read_int(parcel) == 0 {
        return Err(unpaired("TaskInfo null TaskDescription is outside the represented Task.getTaskInfo producer"));
    }
    let task_description = crate::native_activity_manager_task_values::TaskDescription::read_from_parcel(parcel)?;
    let supports_multi_window = proxy::read_int(parcel) != 0; let resize_mode = proxy::read_int(parcel);
    let mut configuration = crate::native_configuration::Configuration::default();
    configuration.read_from_parcel_original(parcel)?;
    let configuration = crate::native_configuration::ConfigurationReference::from_value(configuration);
    let token = crate::native_window_container_token_client::WindowContainerToken::read_from_parcel(parcel);
    let top_activity_type = proxy::read_int(parcel);
    let picture_in_picture_params = if proxy::read_int(parcel) != 0 {
        return Err(unpaired("TaskInfo non-null PictureInPictureParams CREATOR is not paired"));
    } else { None };
    let should_dock_big_overlays = proxy::read_int(parcel) != 0;
    let launch_into_pip_host_task_id = proxy::read_int(parcel); let last_parent_task_id_before_pip = proxy::read_int(parcel);
    let display_cutout_insets = if proxy::read_int(parcel) != 0 {
        Some(crate::native_rect::Rect { left: proxy::read_int(parcel), top: proxy::read_int(parcel),
            right: proxy::read_int(parcel), bottom: proxy::read_int(parcel) })
    } else { None };
    let top_activity_info = read_activity_info_typed(parcel)?;
    let is_resizeable = proxy::read_int(parcel) != 0;
    let min_width = proxy::read_int(parcel); let min_height = proxy::read_int(parcel); let default_min_size = proxy::read_int(parcel);
    let cookies_count = proxy::read_int(parcel);
    let mut launch_cookies = Vec::new();
    for _ in 0..cookies_count {
        launch_cookies.push(proxy::read_strong_binder(parcel).ok_or_else(||
            unpaired("TaskInfo null cookie is outside the represented addLaunchCookie producer"))?);
    }
    if proxy::read_int(parcel) == 0 {
        return Err(unpaired("TaskInfo null positionInParent is outside the represented Task.getTaskInfo producer"));
    }
    let position_in_parent = Arc::new(Mutex::new(crate::native_graphics_point_client::Point::new(
        proxy::read_int(parcel), proxy::read_int(parcel))));
    let parent_task_id = proxy::read_int(parcel);
    let is_focused = proxy::read_int(parcel) != 0; let is_visible = proxy::read_int(parcel) != 0;
    let is_visible_requested = proxy::read_int(parcel) != 0; let is_sleeping = proxy::read_int(parcel) != 0;
    let top_activity_in_size_compat = proxy::read_int(parcel) != 0;
    let top_activity_eligible_for_letterbox_education = proxy::read_int(parcel) != 0;
    let top_activity_locus_id = if proxy::read_int(parcel) != 0 {
        let value = proxy::read_string16(parcel);
        if value.as_ref().map_or(true, Vec::is_empty) { return Err(native_throwable_sdk::illegal_argument_message(
            Some(&"id cannot be empty".to_utf16_vec()))); }
        value
    } else { None };
    let display_area_feature_id = proxy::read_int(parcel); let camera_compat_control_state = proxy::read_int(parcel);
    let is_letterbox_double_tap_enabled = proxy::read_int(parcel) != 0; let is_from_letterbox_double_tap = proxy::read_int(parcel) != 0;
    let top_activity_letterbox_vertical_position = proxy::read_int(parcel);
    let top_activity_letterbox_horizontal_position = proxy::read_int(parcel);
    let top_activity_letterbox_width = proxy::read_int(parcel); let top_activity_letterbox_height = proxy::read_int(parcel);
    Ok(Arc::new(RunningTaskInfo { object_token:native_handler_runtime::ObjectToken::new(),
        running_task_id_legacy, user_id, task_id, is_running, base_intent, base_activity, top_activity,
        orig_activity, real_activity, num_activities, last_active_time, display_id, display_area_feature_id,
        task_description, top_activity_locus_id, supports_multi_window, resize_mode, configuration, token,
        picture_in_picture_params, should_dock_big_overlays, launch_into_pip_host_task_id, last_parent_task_id_before_pip,
        display_cutout_insets, top_activity_type, top_activity_info, top_activity_in_size_compat,
        top_activity_eligible_for_letterbox_education, is_letterbox_double_tap_enabled, is_from_letterbox_double_tap,
        top_activity_letterbox_vertical_position, top_activity_letterbox_horizontal_position,
        top_activity_letterbox_width, top_activity_letterbox_height, is_resizeable, min_width, min_height,
        default_min_size, position_in_parent, launch_cookies, parent_task_id, is_focused, is_visible,
        is_visible_requested, is_sleeping, camera_compat_control_state }))
}
