// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Frame-side API objects that a TaskOrganizer subclass receives with the original
//! addStartingWindow/removeStartingWindow callbacks: the same received
//! StartingWindowInfo, its TaskInfo/ActivityInfo members and ApplicationInfo.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager_framework::starting_window_info::StartingWindowInfo;
use crate::native_activity_task_manager_framework::task_organizer::RunningTaskInfo;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_package_manager_internal_client::ResolvedActivity;
use crate::native_task_organizer_sdk::{ActivityInfoFields, StartingWindowInfoFields, TaskInfoLoan};
use std::{ffi::c_void, sync::{Arc, Mutex}};

type Activity = Mutex<ResolvedActivity>;

/// Issues the received StartingWindowInfo as one owned API Reference.
pub(in crate::native_activity_task_manager_framework) fn info_reference(value: StartingWindowInfo) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(), retain_info, release_info, INFO_REFERENCE_CLASS.identity()) }
}
// API: M:android.window.TaskOrganizer#addStartingWindow(android.window.StartingWindowInfo)
unsafe extern "C" fn retain_info(data: *const c_void) { Arc::increment_strong_count(data.cast::<StartingWindowInfo>()); }
// API: M:android.window.TaskOrganizer#addStartingWindow(android.window.StartingWindowInfo)
unsafe extern "C" fn release_info(data: *const c_void) { drop(Arc::from_raw(data.cast::<StartingWindowInfo>())); }
unsafe fn info<'a>(value: *const Reference) -> Result<&'a StartingWindowInfo, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(INFO_REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast::<StartingWindowInfo>())
}

fn activity_reference(value: &Arc<Activity>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value.clone()).cast(), retain_activity, release_activity, ACTIVITY_REFERENCE_CLASS.identity()) }
}
// API: F:android.window.StartingWindowInfo#targetActivityInfo, F:android.app.TaskInfo#topActivityInfo
unsafe extern "C" fn retain_activity(data: *const c_void) { Arc::increment_strong_count(data.cast::<Activity>()); }
// API: F:android.window.StartingWindowInfo#targetActivityInfo, F:android.app.TaskInfo#topActivityInfo
unsafe extern "C" fn release_activity(data: *const c_void) { drop(Arc::from_raw(data.cast::<Activity>())); }
unsafe fn activity<'a>(value: *const Reference) -> Result<&'a Activity, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(ACTIVITY_REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast::<Activity>())
}

// API: F:android.content.pm.ComponentInfo#applicationInfo
unsafe extern "C" fn retain_application(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<native_application_info_client::ApplicationInfo>());
}
// API: F:android.content.pm.ComponentInfo#applicationInfo
unsafe extern "C" fn release_application(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<native_application_info_client::ApplicationInfo>()));
}

fn finished(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original public scalar fields of the received StartingWindowInfo.
/// # Safety
/// value is a live StartingWindowInfo Reference from this issuer; output is writable.
// API: F:android.window.StartingWindowInfo#startingWindowTypeParameter, F:android.window.StartingWindowInfo#splashScreenThemeResId, F:android.window.StartingWindowInfo#isKeyguardOccluded, F:android.window.StartingWindowInfo#requestedVisibleTypes, F:android.window.StartingWindowInfo#taskSnapshot
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_info_sdk_fields(value: *const Reference,
    output: *mut StartingWindowInfoFields) -> *mut c_void {
    finished((|| {
        let info = info(value)?;
        output.write(StartingWindowInfoFields {
            starting_window_type_parameter: info.starting_window_type_parameter,
            splash_screen_theme_res_id: info.splash_screen_theme_res_id,
            is_keyguard_occluded: info.is_keyguard_occluded,
            requested_visible_types: info.requested_visible_types,
            // The receiving codec rejects a nonnull TaskSnapshot.
            task_snapshot_present: false,
        });
        Ok(())
    })())
}

/// Original nullable taskInfo field as the same TaskInfo API loan.
/// # Safety
/// value is a live StartingWindowInfo Reference; output/present are writable.
// API: F:android.window.StartingWindowInfo#taskInfo
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_info_sdk_task_info(value: *const Reference,
    output: *mut TaskInfoLoan, present: *mut bool) -> *mut c_void {
    finished((|| {
        let info = info(value)?;
        present.write(info.task_info.is_some());
        if let Some(task) = &info.task_info { output.write(crate::native_activity_task_manager_framework::task_organizer_owner::task_info_loan(task)); }
        Ok(())
    })())
}

/// Original nullable targetActivityInfo field.
/// # Safety
/// value is a live StartingWindowInfo Reference; output/present are writable.
// API: F:android.window.StartingWindowInfo#targetActivityInfo
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_info_sdk_target_activity_info(value: *const Reference,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    finished((|| {
        let info = info(value)?;
        present.write(info.target_activity_info.is_some());
        if let Some(activity) = &info.target_activity_info { output.write(activity_reference(activity)); }
        Ok(())
    })())
}

/// Original appToken field: one owned strong AIBinder, or null.
/// # Safety
/// value is a live StartingWindowInfo Reference.
// API: F:android.window.StartingWindowInfo#appToken
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_info_sdk_app_token(value: *const Reference,
    output: *mut *mut c_void) -> *mut c_void {
    finished((|| {
        let token = info(value)?.app_token.clone();
        extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }
        output.write(token.map_or(std::ptr::null_mut(), |token| {
            use binder::unstable_api::AsNative;
            let raw = token.as_native() as *mut binder::unstable_api::AIBinder;
            AIBinder_incStrong(raw);
            raw.cast()
        }));
        Ok(())
    })())
}

/// Original nullable TaskInfo.topActivityInfo on this same TaskInfo snapshot.
/// # Safety
/// value is a canonical TaskInfo Reference from the same allocating owner.
// API: F:android.app.TaskInfo#topActivityInfo
#[no_mangle]
pub unsafe extern "C" fn native_task_info_sdk_top_activity_info(value: *const Reference,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    finished((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task: Arc<RunningTaskInfo> = crate::native_activity_task_manager_framework::task_organizer_owner::task_info_from_reference(value)?;
        present.write(task.top_activity_info.is_some());
        if let Some(activity) = &task.top_activity_info { output.write(activity_reference(activity)); }
        Ok(())
    })())
}

/// Original ActivityInfo field reads used by Shell's splash screen: packageName,
/// getThemeResource() and getIconResource().
/// # Safety
/// value is a live ActivityInfo Reference from this issuer; output is writable.
// API: F:android.content.pm.PackageItemInfo#packageName, M:android.content.pm.ActivityInfo#getThemeResource(), M:android.content.pm.ComponentInfo#getIconResource()
#[no_mangle]
pub unsafe extern "C" fn native_task_activity_info_sdk_fields(value: *const Reference,
    package: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void,
    output: *mut ActivityInfoFields) -> *mut c_void {
    finished((|| {
        let activity = activity(value)?.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let name = activity.package_name.to_utf16_vec();
        package(context, name.as_ptr(), name.len());
        let theme = if activity.activity_theme_resource_id != 0 { activity.activity_theme_resource_id }
            else { activity.application_theme_resource_id };
        let icon = if activity.activity_icon_resource_id != 0 { activity.activity_icon_resource_id }
            else { activity.application_icon_resource_id };
        output.write(ActivityInfoFields { theme_resource: theme as i32, icon_resource: icon as i32 });
        Ok(())
    })())
}

/// Original ComponentInfo.applicationInfo member: the same received ApplicationInfo.
/// # Safety
/// value is a live ActivityInfo Reference from this issuer; output is writable.
// API: F:android.content.pm.ComponentInfo#applicationInfo
#[no_mangle]
pub unsafe extern "C" fn native_task_activity_info_sdk_application_info(value: *const Reference,
    output: *mut Reference) -> *mut c_void {
    finished((|| {
        let member = activity(value)?.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .application_info.clone();
        let application = member.downcast::<native_application_info_client::ApplicationInfo>()
            .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
        output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(application).cast(),
            retain_application, release_application ) });
        Ok(())
    })())
}

static ACTIVITY_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static INFO_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
