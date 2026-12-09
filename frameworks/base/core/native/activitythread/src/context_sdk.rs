// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context and manager Android API projections, retaining their original cached objects.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[path="context_sdk_user_model.rs"] mod user_model;
#[path = "context_sdk_search.rs"]
mod search;
#[path="context_sdk_package_home.rs"] pub(super) mod package_home;
#[path="context_sdk_intent_projection.rs"] pub(super) mod intent_projection;
use super::context_failure;
#[cfg(native_framework_libcore)]
use crate::native_intent;
#[cfg(not(native_framework_libcore))]
use native_intent;
#[cfg(native_framework_libcore)]
use crate::native_intent_sdk_owner;
#[cfg(not(native_framework_libcore))]
use native_intent_sdk_owner;
#[path="context_sdk_user_unlock.rs"] mod user_unlock;
#[path="context_sdk_user_demo.rs"] mod user_demo;
#[path="context_sdk_user_profile_objects.rs"] mod user_profile_objects;
#[path = "context_sdk_launcher_apps_dump.rs"] mod launcher_apps_dump;
#[path="context_sdk_keyguard.rs"] mod keyguard;
#[path="context_sdk_icon.rs"] mod icon;
#[path = "context_sdk_content.rs"]
mod content;
#[path = "context_sdk_slice.rs"]
mod slice;
#[path = "context_sdk_managers.rs"]
mod managers;
#[path = "context_sdk_display.rs"]
mod display;
#[path = "context_cutout_sdk.rs"]
mod cutout;
#[path = "context_system_bar_utils.rs"]
mod system_bar_utils;
#[path = "context_sdk_launcher_apps.rs"]
mod launcher_apps;
#[path = "context_sdk_appwidget.rs"]
mod appwidget;
#[path = "context_sdk_vibrator.rs"]
mod vibrator;
#[path = "context_sdk_service.rs"]
mod service;
#[path = "context_sdk_device_policy_strings.rs"]
mod device_policy_strings;
#[path = "context_sdk_user_profiles.rs"]
mod user_profiles;
#[path = "context_sdk_job_scheduler.rs"]
mod job_scheduler;
#[path = "context_accounts.rs"]
mod accounts;
use super::{NativeApplicationContext, NativeAppOpsConstructionError};
use native_application_abi::ReferenceClass;
use native_context_sdk_abi::{Complete, ContextResult, ContextObjectResult, Reference, ReferenceResult, StatusRef, Text};
use native_handler_runtime::CallbackFailure;
use binder::binder_impl::{BorrowedParcel, Serialize};
use std::{ffi::c_void, sync::Arc};

/// Returns the same ActivityThread Binder held by this attached ContextImpl.
/// # Safety
/// The ContextImpl is live and the output points to a writable Binder slot.
// API: M:android.content.Context#getIApplicationThread()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_application_thread(context: *const c_void,
    output: *mut *mut binder::unstable_api::AIBinder) -> *mut c_void {
    use binder::unstable_api::AsNative;
    use crate::native_context_theme_wrapper::BaseContext;
    let result = (|| {
        let context = context.cast::<NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut thread = context.application_thread()?;
        let raw = thread.as_native_mut();
        extern "C" { fn AIBinder_incStrong(raw: *mut binder::unstable_api::AIBinder); }
        AIBinder_incStrong(raw);
        output.write(raw);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Context.getMainExecutor's HandlerExecutor over this same Context's AT H.
/// The SDK transports the existing Handler capability, not another Handler or
/// a current-thread lookup. The APP never reads ActivityThread's Rust fields.
/// # Safety
/// context is this Frame owner's live ContextImpl API payload; output receives
/// one owned same-H capability only on success.
// API: M:android.content.Context#getMainExecutor()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_get_main_executor_handler(context: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    let result = context.cast::<NativeApplicationContext>().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|context| context.main_thread_handler()
            .map_err(native_binder_failure_sdk::status_to_callback_failure));
    match result {
        Ok(handler) => { output.write(handler.into_owned_native_handle()); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}

/// The original ContextImpl.getTheme on its same mSync, including lazy selection,
/// cache publication before applyStyle, and the original failure prefix.
/// # Safety
/// Context is this owner's live API payload; output is exclusive uninitialized
/// storage. Success transfers one lease of that exact cached Theme.
// API: M:android.content.Context#getTheme()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_get_theme(context: *const c_void,
    output: *mut native_system_resources_client::Theme) -> *mut c_void {
    let result = context.cast::<NativeApplicationContext>().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(NativeApplicationContext::get_theme_classified);
    match result {
        Ok(theme) => { output.write(theme); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original ContextImpl.getThemeResId, including the uninitialized zero value.
/// # Safety
/// context is this owner's live ContextImpl payload and output is writable.
// API: M:android.content.Context#getThemeResId()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_get_theme_res_id(context: *const c_void,
    output: *mut u32) -> *mut c_void {
    match context.cast::<NativeApplicationContext>().as_ref() {
        Some(context) => { output.write(context.theme_resource_id()); std::ptr::null_mut() },
        None => native_throwable_sdk::null_pointer_failure().into_owned_handle(),
    }
}

impl crate::native_preference_manager::PreferenceContext for NativeApplicationContext {
    fn package_name(&self) -> Result<String, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::package_name(self)
    }
    fn shared_preferences(&self, name: &str, mode: u32)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure> {
        self.get_shared_preferences_named_mode(name, mode)
    }
}

/// Original PreferenceManager API on the actual ContextImpl, not a PackageManager query.
/// # Safety
/// Context and output are live for this synchronous call. Success transfers one original
/// SharedPreferences reference; failure transfers the original CallbackFailure once.
// API: M:android.preference.PreferenceManager#getDefaultSharedPreferences(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_preference_manager_get_default_shared_preferences(
    context: *const c_void, output: *mut *mut c_void) -> *mut c_void {
    let result = context.cast::<NativeApplicationContext>().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(crate::native_preference_manager::get_default_shared_preferences);
    match result {
        Ok(preferences) => { output.write(preferences.into_raw()); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Context.getApplicationInfo().flags, borrowed from this same LoadedApk.
/// # Safety
/// Context is a live Frame-issued ContextImpl; output points to one writable flags word.
// API: F:android.content.pm.ApplicationInfo#flags
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_application_flags(context: *const c_void,
    output: *mut u32) -> *mut c_void {
    match context.cast::<NativeApplicationContext>().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(NativeApplicationContext::application_flags) {
        Ok(flags) => { output.write(flags); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// LayoutInflater.from(context) over the original CachedServiceFetcher and
/// actual Application mOuterContext. Its resident lease retains the same Frame
/// allocation but has no outward APP root inside that APP's own graph.
/// # Safety
/// context is this Frame owner's live Context SDK reference; output is exclusive
/// uninitialized storage. This call runs on the original constructor owner.
// API: M:android.view.LayoutInflater#from(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_layout_inflater(context: *const Reference,
    output: *mut native_layout_inflater_client::LayoutInflaterResident) -> *mut c_void {
    let result: Result<Reference, CallbackFailure> = (|| {
        let reference = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = NativeApplicationContext::retain_api_reference(reference)?;
        let inflater = context.application_layout_inflater()?;
        Ok(inflater.resident_reference(crate::native_context_theme_wrapper::BaseContext::context_reference(context).into_reference()))
    })();
    match result {
        Ok(inflater) => {
            output.write(native_layout_inflater_client::LayoutInflaterResident::issue(inflater));
            std::ptr::null_mut()
        },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original AccessibilityManager.getInstance(context), not the Registry's
/// CachedServiceFetcher. Constructor capabilities belong to this same Context.
/// # Safety
/// context is the actual live Frame-issued ContextImpl payload and output is
/// exclusively writable uninitialized storage for its one owned result.
// API: M:android.view.accessibility.AccessibilityManager#getInstance(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_sdk_get_instance_from_context(
    context: *const c_void, output: *mut Reference) -> *mut c_void {
    match native_accessibility_manager_client::AccessibilityManager::get_instance(
        &*context.cast::<NativeApplicationContext>()) {
        Ok(manager) => { output.write(manager.into_reference()); std::ptr::null_mut() },
        Err(original) => native_binder_failure_sdk::status_to_callback_failure(original).into_owned_handle(),
    }
}

#[cfg(target_os = "android")]
impl crate::native_activity_task_manager_framework::multi_window::MultiWindowContext for NativeApplicationContext {
    fn real_display_metrics(&self) -> Result<(i32, i32, f32), CallbackFailure> {
        // Original newly constructed local output, not the Resources metrics instance.
        let mut metrics = native_display_metrics_value::DisplayMetrics::default();
        let display = self.get_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_display_manager_global::display_real_metrics(&display, &mut metrics)?;
        Ok((metrics.width_pixels, metrics.height_pixels, metrics.density))
    }
    fn is_watch(&self) -> Result<bool, CallbackFailure> {
        let manager = self.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.has_system_feature(Some("android.hardware.type.watch"), 0)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
/// Original ActivityTaskManager static support decision with this exact visual Context.
/// # Safety
/// The Framework-issued Context and writable output stay live throughout the call.
// API: M:android.app.ActivityTaskManager#supportsSplitScreenMultiWindow(android.content.Context)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_activity_task_manager_sdk_supports_split_screen_multi_window(
    context: *const c_void, value: *mut bool) -> *mut c_void {
    match crate::native_activity_task_manager_framework::multi_window::supports_split_screen_multi_window(
        &*context.cast::<NativeApplicationContext>()) {
        Ok(result) => { value.write(result); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Context.getApplicationContext projected to the same inherited Application base.
/// # Safety
/// Constructor-issued Context and the synchronous receiver remain live until return. A
/// non-null output borrows the complete Application lease through the receiver call.
// API: M:android.content.Context#getApplicationContext()
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_application_base(context: *const c_void,
    receive: ContextObjectResult<native_application_context_sdk::ApplicationReference>, output: *mut c_void) {
    match unsafe { (*context.cast::<NativeApplicationContext>()).framework_application_base() } {
        Ok(application) => unsafe {
            receive(output, application.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                StatusRef::OK, std::ptr::null_mut());
        },
        Err(original) => unsafe {
            receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle());
        },
    }
}

/// Original ApplicationPackageManager.getProviderInfo, distinct from authority resolution.
/// # Safety
/// Manager, required class/package strings and synchronous sink remain live through return.
/// The ProviderInfo reference is borrowed by the sink; failure transfers one original lease.
// API: M:android.content.pm.PackageManager#getProviderInfo(android.content.ComponentName,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_get_provider_info(owner: *const c_void,
    package: Text, class: Text, flags: i64,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference, bool, StatusRef, *mut c_void),
    output: *mut c_void) {
    let package = text(package).expect("required ComponentName package");
    let class = text(class).expect("required ComponentName class");
    match (*owner.cast::<super::NativeContextPackageManager>()).provider_info(package, class, flags) {
        Ok(Some(info)) => {
            let reference = reference(ProviderInfoObject(info));
            receive(output, &reference, false, StatusRef::OK, std::ptr::null_mut());
        },
        Ok(None) => {
            let message: Vec<u16> = format!("ComponentInfo{{{package}/{class}}}").to_utf16_vec();
            let constructor = crate::native_package_manager_name_not_found_exception_sdk_owner::
                native_package_manager_name_not_found_exception_sdk_new_message(
                    message.as_ptr(), message.len());
            let missing = constructor.failure.is_null();
            let original = native_throwable_sdk::constructor_failure(constructor);
            receive(output, std::ptr::null(), missing, StatusRef::OK, original.into_owned_handle());
        },
        Err(status) => receive(output, std::ptr::null(), false,
            StatusRef::borrow(&status), std::ptr::null_mut()),
    }
}

/// Original ProviderInfo.metaData scalar entries used by AppInitializer discovery.
/// # Safety
/// ProviderInfo belongs to this same allocating owner and the sink borrows every string
/// only until the call returns. No Package/Binder lookup or metadata cache is performed here.
// API: F:android.content.pm.PackageItemInfo#metaData
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_provider_info_metadata(owner: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_application_abi::ProviderMetaData, usize),
    output: *mut c_void) {
    let info = &(*owner.cast::<ProviderInfoObject>()).0;
    let entries: Vec<_> = info.metadata.iter().map(|entry| native_application_abi::ProviderMetaData {
        name: entry.name.as_ptr(), name_len: entry.name.len(), kind: entry.kind,
        text: entry.text.as_ptr(), text_len: entry.text.len(), bits: entry.bits,
    }).collect();
    receive(output, entries.as_ptr(), entries.len());
}

/// Original Context.getFilesDir effects and its original File's path, selected
/// by ProtoTracer and LogBufferEulogizer's File/Path constructors.
/// # Safety
/// Constructor-issued Context, writable borrowed Parcel and synchronous sink
/// stay live throughout the call; no caller output reference is retained.
// API: M:android.content.Context#getFilesDir()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_files_directory_path(context: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).files_directory_path()
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original SurfaceControlRegistry.createProcessInstance on this same Context.
/// Permission identity and the process registry remain with their original owners.
/// # Safety
/// context is this paired ContextSDK producer's retained NativeApplicationContext.
// API: M:android.view.SurfaceControlRegistry#createProcessInstance(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_registry_sdk_create_process_instance(
    context: *const c_void) -> *mut c_void {
    let context = &*context.cast::<NativeApplicationContext>();
    crate::native_surface_control_client::registry::create_process_instance(||
        context.check_self_permission("android.permission.READ_FRAME_BUFFER")
            .map_err(native_binder_failure_sdk::status_to_callback_failure))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// The same package ApplicationInfo's nullable default processName field.
/// # Safety
/// Original Context owner, borrowed Parcel and synchronous result live until return.
// API: M:android.content.Context#getApplicationInfo(), F:android.content.pm.ApplicationInfo#processName
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_application_info_process_name(context: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).application_info_process_name()
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original ordered Channel registration on this same Context-cached Manager.
/// # Safety
/// Manager is this producer's issued reference. Each ChannelReference is borrowed
/// from the same Frame owner and the array remains readable through this call.
// API: M:android.app.NotificationManager#createNotificationChannels(java.util.List<android.app.NotificationChannel>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_notification_create_channels(owner: *const c_void,
    channels: *const native_notification_channel_sdk::ChannelReference, length: usize) -> *mut c_void {
    let channels = if length == 0 { &[] } else { std::slice::from_raw_parts(channels, length) };
    match (*owner.cast::<super::NativeContextNotificationManager>()).create_notification_channel_references(channels) {
        Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle(),
    }
}
/// Original one-channel delete on this same Context-cached Manager.
/// # Safety
/// Producer-issued manager and the selected non-null UTF-8 id are synchronously borrowed.
// API: M:android.app.NotificationManager#deleteNotificationChannel(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_notification_delete_channel(owner: *const c_void,
    id: *const u8, length: usize) -> *mut c_void {
    let id = if length == 0 { "" } else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(id, length)) };
    match (*owner.cast::<super::NativeContextNotificationManager>()).delete_notification_channel(id) {
        Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle(),
    }
}

/// Original getZenModeConfig on the same cached NotificationManager.
/// # Safety
/// The manager is live and output points to writable slots for the returned reference.
// API: M:android.app.NotificationManager#getZenModeConfig()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_notification_zen_mode_config(owner: *const c_void,
    present: *mut bool, output: *mut Reference) -> *mut c_void {
    match (*owner.cast::<super::NativeContextNotificationManager>()).zen_mode_config() {
        Ok(config) => {
            *present = config.is_some();
            if let Some(config) = config {
                output.write(reference(config));
            }
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

/// Original ZenModeConfig.equals, evaluated over two retained Framework snapshots.
/// # Safety
/// Both pointers are live snapshot objects returned by getZenModeConfig.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_zen_mode_config_equals(
    first: *const c_void, second: *const c_void,
) -> bool {
    use crate::native_notification_manager_client::ZenModeConfig;
    *first.cast::<ZenModeConfig>() == *second.cast::<ZenModeConfig>()
}

/// Original ContextImpl setTheme: ID and Theme partial commits stay in the same owner.
/// # Safety
/// owner is the live constructor-issued Context object used by this paired SDK.
// API: M:android.content.Context#setTheme(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_set_theme(owner: *const c_void,
    resource: u32) -> *mut c_void {
    (*owner.cast::<NativeApplicationContext>()).set_theme(resource).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original PackageManager.getProperty(String,String), retaining its same immutable Property.
/// # Safety
/// Manager, optional UTF-16 arguments, and synchronous sink are borrowed until return. The
/// successful PropertyReference is borrowed during the callback; a client retains its own lease.
// API: M:android.content.pm.PackageManager#getProperty(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_get_application_property(
    owner: *const c_void, property: native_context_sdk_abi::Utf16, property_present: bool,
    package: native_context_sdk_abi::Utf16, package_present: bool,
    receive: unsafe extern "C" fn(*mut c_void,
        *const native_package_manager_property_sdk::PropertyReference, StatusRef, *mut c_void),
    output: *mut c_void) {
    let optional = |value: native_context_sdk_abi::Utf16, present: bool| {
        if !present { None } else if value.len == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(value.data, value.len)) }
    };
    match (*owner.cast::<super::NativeContextPackageManager>()).get_application_property(
        optional(property, property_present), optional(package, package_present)) {
        Ok(property) => {
            let reference = property.sdk_reference();
            receive(output, &reference, StatusRef::OK, std::ptr::null_mut());
        }
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle()),
    }
}

/// The original getServiceInfo and ComponentInfo.isEnabled reads for this ComponentName.
/// # Safety
/// Manager, component, and the result Parcel/callback are borrowed live through return.
// API: M:android.content.pm.PackageManager#getServiceInfo(android.content.ComponentName,int), M:android.content.pm.ComponentInfo#isEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_service_info_enabled(owner: *const c_void,
    name: *const Reference, flags: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (|| {
        let name = name.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = intent_projection::component(name)?;
        (*owner.cast::<super::NativeContextPackageManager>())
            .optional_service_info_facts(&component, i64::from(flags))
    })().map_err(Error::Original).and_then(|info| {
        let enabled = info.map_or(-1, |info| i32::from(info.componentEnabled && info.applicationState.enabled));
        parcel_value(parcel, &enabled)
    });
    complete(result, receive, output);
}

/// Original no-argument UserManager.isUserUnlocked on the same cached manager.
/// # Safety
/// Manager is its producer-issued live SDK lease; Parcel and completion remain borrowed.
// API: M:android.os.UserManager#isUserUnlocked()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_is_user_unlocked(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextUserManager>()).is_context_user_unlocked()
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original no-argument UserManager.isManagedProfile on the same cached manager.
/// # Safety
/// Producer-issued manager, Parcel and completion are synchronously borrowed.
// API: M:android.os.UserManager#isManagedProfile()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_is_managed_profile(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextUserManager>()).is_context_managed_profile()
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original same cached UserManager getProfiles(user), with its Remote-only
/// rethrow already performed by that actual manager before serialization.
/// # Safety
/// owner is the live Reference issued by this module's UserManager projection;
/// the empty Parcel and completion are borrowed for this synchronous call.
// API: M:android.os.UserManager#getProfiles(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_profiles(owner: *const c_void,
    user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextUserManager>()).profiles(user)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original instance low-RAM query, using the process-shared Build decision.
/// # Safety
/// Producer-issued ActivityManager, Parcel and completion are synchronously borrowed.
// API: M:android.app.ActivityManager#isLowRamDevice()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_activity_manager_is_low_ram_device(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextActivityManager>()).is_low_ram_device()
        .map_err(|error| Error::Original(super::context_failure::boundary(error)))
        .and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PowerManager.userActivity(long,int,int), including this manager's live display.
/// # Safety
/// Same producer-issued manager and synchronous completion are borrowed until return.
// API: M:android.os.PowerManager#userActivity(long,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_user_activity(owner: *const c_void,
    when: i64, event: i32, flags: i32, receive: Complete, output: *mut c_void) {
    complete((*owner.cast::<super::NativeContextPowerManager>())
        .user_activity_with_event(when, event, flags).map_err(Error::Framework), receive, output);
}

/// # Safety
/// Same Context-selected PowerManager stays retained through Binder and return.
// API: M:android.os.PowerManager#isPowerSaveMode()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_is_power_save_mode(
    owner: *const c_void, output: *mut bool,
) -> *mut c_void {
    match (*owner.cast::<super::NativeContextPowerManager>()).is_power_save_mode() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(status) => native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}

/// # Safety
/// Same Context-selected PowerManager stays retained through Binder and return.
// API: M:android.os.PowerManager#setPowerSaveModeEnabled(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_set_power_save_mode_enabled(
    owner: *const c_void, mode: bool, output: *mut bool,
) -> *mut c_void {
    match (*owner.cast::<super::NativeContextPowerManager>()).set_power_save_mode_enabled(mode) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(status) => native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}

/// Ordered activityInfo.packageName values consumed by the original Partner
/// queryBroadcastReceivers call, not a second client-side package resolver.
/// # Safety
/// Manager, original Intent Reference and result Parcel are live synchronous borrows.
// API: M:android.content.pm.PackageManager#queryBroadcastReceivers(android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_query_receiver_packages(owner: *const c_void,
    intent: *const Reference, flags: i64, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (|| {
        let reference = intent.as_ref()
            .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
        let intent = intent_projection::receiver_intent(reference).map_err(Error::Original)?;
        let packages = (*owner.cast::<super::NativeContextPackageManager>())
            .query_broadcast_receiver_package_names(&intent, flags).map_err(Error::Original)?;
        parcel_value(parcel, &packages)
    })();
    complete(result, receive, output);
}

/// Original newWakeLock on the same Context-selected PowerManager.
///
/// # Safety
/// Manager, tag and synchronous reference/error sink are borrowed live.
// API: M:android.os.PowerManager#newWakeLock(int,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_new_wake_lock(owner: *const c_void,
    flags: i32, tag: Text, receive: ReferenceResult, output: *mut c_void) {
    reference_result((*owner.cast::<super::NativeContextPowerManager>())
        .new_wake_lock(flags, text(tag).expect("non-null WakeLock tag"))
        .map(Some).map_err(Error::Framework), receive, output);
}
/// Original WakeLock.acquire on its same count/held/token owner.
///
/// # Safety
/// Original WakeLock and synchronous completion remain live until return.
// API: M:android.os.PowerManager.WakeLock#acquire()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_wake_lock_acquire(owner: *const c_void,
    receive: Complete, output: *mut c_void) {
    complete((*owner.cast::<crate::native_power_manager_client::PowerWakeLock>()).acquire()
        .map_err(Error::Framework), receive, output);
}
/// Original timed acquire on the same token, counts, and PowerManager Handler.
/// # Safety
/// Owner is a live reference returned by the same newWakeLock SDK entry.
// API: M:android.os.PowerManager.WakeLock#acquire(long)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_wake_lock_acquire_with_timeout(
    owner: *const c_void, timeout: i64, receive: Complete, output: *mut c_void,
) {
    let owner = owner.cast::<crate::native_power_manager_client::PowerWakeLock>();
    Arc::increment_strong_count(owner);
    let owner = Arc::from_raw(owner);
    complete(owner.acquire_with_timeout(timeout).map_err(Error::Framework), receive, output);
}
/// Original WakeLock.release, with its original release failure taking precedence at the caller.
///
/// # Safety
/// Same borrowed original WakeLock contract as acquire.
// API: M:android.os.PowerManager.WakeLock#release()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_wake_lock_release(owner: *const c_void,
    receive: Complete, output: *mut c_void) {
    complete((*owner.cast::<crate::native_power_manager_client::PowerWakeLock>()).release()
        .map_err(Error::Framework), receive, output);
}

/// Original non-refcounted mode changes this same WakeLock's counting policy.
/// # Safety
/// The loan was issued by PowerManager.newWakeLock and remains live through return.
// API: M:android.os.PowerManager.WakeLock#setReferenceCounted(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_wake_lock_set_reference_counted(owner: *const c_void,
    counted: bool) {
    (*owner.cast::<crate::native_power_manager_client::PowerWakeLock>()).set_reference_counted(counted);
}

/// Query the same Context's PowerManager and retain its original Binder failure.
/// # Safety
/// Manager operand and the synchronous result callback are borrowed live.
// API: M:android.os.PowerManager#isInteractive()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_is_interactive(owner: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPowerManager>()).is_interactive()
        .map_err(Error::Framework).and_then(|interactive| parcel_value(parcel, &interactive));
    complete(result, receive, output);
}

/// Wake using the Context's original op package identity.
/// # Safety
/// Manager, details String and synchronous callback operands are live for this call.
// API: M:android.os.PowerManager#wakeUp(long,int,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_wake_up(owner: *const c_void,
    when: i64, reason: i32, details: Text, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPowerManager>())
        .wake_up(when, reason, text(details).expect("required wake-up details")).map_err(Error::Framework);
    complete(result, receive, output);
}


unsafe fn broadcast_intent(raw: *mut c_void) -> Result<crate::native_intent::Intent, Error> {
    let parcel = BorrowedParcel::from_raw(raw.cast())
        .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
    parcel.set_data_position(0).map_err(|error| Error::Framework(error.into()))?;
    let value = native_context_sdk_abi::Intent::read_from(&parcel)
        .map_err(|error| Error::Framework(error.into()))?;
    Ok(crate::native_intent::Intent {
        action: value.action, flags: value.flags,
        data: crate::native_intent::IntentData {
            scheme_specific_part: value.data.scheme_specific_part, ..Default::default() },
        extra_uid: value.extra_uid, extra_user_handle: value.extra_user_handle,
        extra_user: value.extra_user, extra_subscription_index: value.extra_subscription_index,
        extra_slot_index: value.extra_slot_index,
        extra_changed_package_list: value.extra_changed_package_list,
        extra_device_type: value.extra_device_type, extra_is_active: value.extra_is_active,
        extra_realtime_ns: value.extra_realtime_ns,
        extra_input_method_id: value.extra_input_method_id,
        extra_changed_component_name: value.extra_changed_component_name,
        extra_changed_component_name_list: value.extra_changed_component_name_list,
        extra_dont_kill_app: value.extra_dont_kill_app,
        extra_from_foreground_app: value.extra_from_foreground_app,
        extra_app_widget_ids: value.extra_app_widget_ids,
        extra_app_widget_id: value.extra_app_widget_id,
        extra_resource_type: value.extra_resource_type,
        extra_account_name: value.extra_account_name,
        extra_account_type: value.extra_account_type,
        extra_dock_state: value.extra_dock_state,
        extra_reason: value.extra_reason, ..Default::default()
    })
}
/// Original ordered broadcast with the actual null result receiver and selected Intent.
///
/// # Safety
/// Context, input values and completion remain live through the original synchronous send.
// API: M:android.content.Context#sendOrderedBroadcastAsUser(android.content.Intent,android.os.UserHandle,String,android.content.BroadcastReceiver,android.os.Handler,int,String,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_send_ordered_broadcast(context: *const c_void,
    intent: *mut c_void, user: i32, permission: Text, receive: Complete, output: *mut c_void) {
    let result = broadcast_intent(intent).and_then(|intent| {
        (*context.cast::<NativeApplicationContext>()).send_ordered_broadcast_as_user_no_result(
            intent, user, text(permission), 0).map_err(Error::Original)
    });
    complete(result, receive, output);
}
/// Original no-user, no-options broadcast on this exact Context.
/// # Safety
/// Context, value Parcel and completion are synchronously borrowed until return.
// API: M:android.content.Context#sendBroadcast(android.content.Intent)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_send_broadcast(context: *const c_void,
    intent: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = broadcast_intent(intent).and_then(|intent|
        (*context.cast::<NativeApplicationContext>()).send_broadcast(intent).map_err(Error::Original));
    complete(result, receive, output);
}

/// Original unordered stats broadcast with its actual BroadcastOptions delivery fields.
///
/// # Safety
/// Same Context/value borrowing as the ordered overload; caller owns Binder identity finally.
// API: M:android.content.Context#sendBroadcastAsUser(android.content.Intent,android.os.UserHandle,String,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_send_broadcast(context: *const c_void,
    intent: *mut c_void, user: i32, permission: Text, policy: i32, defer: bool,
    receive: Complete, output: *mut c_void) {
    let result = broadcast_intent(intent).and_then(|intent| {
        (*context.cast::<NativeApplicationContext>()).send_broadcast_as_user_delivery_options(
            intent, user, text(permission), policy, defer).map_err(Error::Original)
    });
    complete(result, receive, output);
}

/// Original PackageManager.getApplicationInfo: only its reached packageName and UID values.
///
/// # Safety
/// Owner and inputs are borrowed, and the output Parcel/result sink remain live until return.
// API: M:android.content.pm.PackageManager#getApplicationInfo(String,android.content.pm.PackageManager.ApplicationInfoFlags)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_application_package_name_and_uid(
    owner: *const c_void, package: Text, flags: i64, parcel: *mut c_void,
    receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>())
        .application_package_name_and_uid(text(package).expect("non-null package"), flags)
        .map_err(Error::Framework).and_then(|value| {
            let mut parcel = BorrowedParcel::from_raw(parcel.cast())
                .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?;
            parcel.write(&value.is_some()).map_err(|error| Error::Framework(error.into()))?;
            if let Some((package, uid)) = value {
                parcel.write(&package).and_then(|()| parcel.write(&uid))
                    .map_err(|error| Error::Framework(error.into()))?;
            }
            Ok(())
        });
    complete(result, receive, output);
}


/// Original registerReceiver on this exact attached Context, not a substituted Application.
///
/// # Safety
/// Receiver/input are borrowed live; Handler is null or one transferred original Handler lease.
// API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter,String,android.os.Handler,int), M:android.content.Context#registerReceiverForAllUsers(android.content.BroadcastReceiver,android.content.IntentFilter,String,android.os.Handler), M:android.content.Context#registerReceiverForAllUsers(android.content.BroadcastReceiver,android.content.IntentFilter,String,android.os.Handler,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_register_receiver(context: *const c_void,
    receiver: *const Reference, input: *mut c_void, handler: *const c_void,
    for_all_users: bool, return_sticky: bool) -> *mut c_void {
    // The Handler transfers before any fallible parsing/registrar work.
    let handler = if handler.is_null() { None } else {
        Some(native_handler_runtime::Handler::from_owned_native_handle(handler))
    };
    let result = (|| -> Result<(), CallbackFailure> {
        let mut parcel = BorrowedParcel::from_raw(input.cast())
            .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(
                binder::StatusCode::UNEXPECTED_NULL.into()))?;
        parcel.set_data_position(0).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let registration = native_context_sdk_abi::ReceiverRegistrationSpec::read_from(&parcel)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let context = &*context.cast::<NativeApplicationContext>();
        let user_id = if for_all_users { -1 } else { context.registration_user_id() };
        let sticky = context.receiver_registrar()?
            .register(context, &*receiver, registration, handler.as_ref(), user_id, return_sticky)?;
        parcel.set_data_position(0).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        parcel.write(&sticky.is_some()).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        if let Some(sticky) = sticky {
            sticky.write_to(&mut parcel).map_err(|error|
                native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original registerReceiver(null, filter) on this same Context.
/// # Safety
/// Context/Parcel remain live through the synchronous call; result slots are writable.
// API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_query_sticky(
    context: *const c_void, input: *mut c_void, present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let parcel = BorrowedParcel::from_raw(input.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        parcel.set_data_position(0).map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let registration = native_context_sdk_abi::ReceiverRegistrationSpec::read_from(&parcel)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let context = &*context.cast::<NativeApplicationContext>();
        let sticky = context.receiver_registrar()?.query_sticky(context, registration)?;
        present.write(sticky.is_some());
        if let Some(sticky) = sticky { output.write(sticky); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original unregisterReceiver, parameterized by this Context and the same receiver object.
/// # Safety
/// Both are constructor-issued objects kept live through this synchronous SDK call.
// API: M:android.content.Context#unregisterReceiver(android.content.BroadcastReceiver)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_receiver_unregister(context: *const c_void,
    receiver: *const Reference) -> *mut c_void {
    (*context.cast::<NativeApplicationContext>()).unregister_receiver_sdk(&*receiver)
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}


unsafe fn resources_result(result: Result<Option<native_system_resources_client::Resources>,
    native_system_resources_client::ResourceReadError>, receive: native_context_sdk_abi::ResourcesResult,
    output: *mut c_void, failure: *const native_resources_read_abi::ReadFailure) -> bool {
    let result = result.and_then(|value| value.map(|resources|
        resources.sdk_view(crate::native_system_resources::system_sdk_view)).transpose());
    match result {
        Ok(value) => {
            receive(output, value.as_ref().map_or(std::ptr::null(), std::ptr::from_ref));
            true
        }
        Err(error) => {
            let failure = &*failure;
            (failure.report)(failure.context, i32::from(error.not_found), error.message.as_ptr(),
                error.message.len(), error.original.as_ref().map_or(std::ptr::null(), |value| value));
            false
        }
    }
}

/// Original named preferences on this actual Context. All package/file cache,
/// loading and mode effects stay in ContextImpl/SharedPreferencesImpl.
///
/// # Safety
/// Context, required UTF-16 name and synchronous output remain live through
/// return. Success transfers the existing preferences handle; failure transfers
/// exactly one owned original CallbackFailure.
// API: M:android.content.Context#getSharedPreferences(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_shared_preferences(context: *const c_void,
    name: native_context_sdk_abi::Utf16, mode: u32,
    receive: unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef, *mut c_void),
    output: *mut c_void) {
    let result = (|| {
        let units = if name.len == 0 { &[] } else {
            std::slice::from_raw_parts(name.data, name.len)
        };
        // The selected original CommonPreferences name is a non-null ASCII
        // literal. Keep the existing Native path/String representation boundary
        // explicit for unrepresentable names; never replace them with empty.
        let name = String::from_utf16(units).map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, error)))?;
        (*context.cast::<NativeApplicationContext>()).get_shared_preferences_named_mode(&name, mode)
    })();
    match result {
        Ok(preferences) => receive(output, preferences.into_raw(), StatusRef::OK, std::ptr::null_mut()),
        Err(error) => receive(output, std::ptr::null_mut(), StatusRef::OK, error.into_owned_handle()),
    }
}

/// Original Context.getDatabasePath on this exact Provider/APP Context. The result
/// borrows the already constructed File's original CoreOj SDK capability.
///
/// # Safety
/// Context, non-null UTF-16 name and synchronous completion stay live through
/// return. Success may retain the File only using its producer-issued operations;
/// an error transfers exactly one owned original CallbackFailure.
// API: M:android.content.Context#getDatabasePath(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_database_path(context: *const c_void,
    name: native_context_sdk_abi::Utf16,
    receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
        StatusRef, *mut c_void), output: *mut c_void) {
    let units = if name.len == 0 { &[] } else {
        std::slice::from_raw_parts(name.data, name.len)
    };
    match (*context.cast::<NativeApplicationContext>()).get_database_path_utf16(units) {
        Ok(file) => receive(output, file.as_reference(), StatusRef::OK, std::ptr::null_mut()),
        Err(error) => receive(output, std::ptr::null(), StatusRef::OK, error.into_owned_handle()),
    }
}

/// Original getCacheDir with this Context's cached File and private-directory effects.
/// # Safety
/// Context and result sink are synchronous; only producer-issued File operations retain it.
// API: M:android.content.Context#getCacheDir()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_cache_dir(context: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
        StatusRef, *mut c_void), output: *mut c_void) {
    match (*context.cast::<NativeApplicationContext>()).get_cache_dir_file() {
        Ok(file) => receive(output, file.as_reference(), StatusRef::OK, std::ptr::null_mut()),
        Err(error) => receive(output, std::ptr::null(), StatusRef::OK, error.into_owned_handle()),
    }
}

/// Same ContextImpl.mFilesDir File, constructed before its original ensure
/// operation. The nullable API slot is distinct from a retained Throwable.
/// # Safety
/// Context and receive/output remain borrowed through this synchronous API.
// API: M:android.content.Context#getFilesDir()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_files_dir(context: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
        StatusRef, *mut c_void), output: *mut c_void) {
    match (*context.cast::<NativeApplicationContext>()).get_files_dir_file() {
        Ok(file) => receive(output, file.as_reference(), StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle()),
    }
}

// Same immutable ProviderInfo value returned by the actual PackageManager Binder. The APP
// retains it through an opaque Android API reference, never a private Rust layout or DTO.
struct ProviderInfoObject(crate::native_package_client::ProviderComponent);

/// Original metadata-key provider query on this Context's cached PackageManager.
/// # Safety
/// Manager, strings and synchronous result sink remain live; references are borrowed
/// only during receive, which may retain the returned ProviderInfo objects.
// API: M:android.content.pm.PackageManager#queryContentProviders(String,int,int,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_query_content_providers(
    owner: *const c_void, process: Text, uid: i32, flags: i64, key: Text,
    receive: unsafe extern "C" fn(*mut c_void, *const Reference, usize, *mut c_void),
    output: *mut c_void) {
    match (*owner.cast::<super::NativeContextPackageManager>())
        .query_content_providers_with_metadata(text(process), uid, flags, text(key)) {
        Ok(providers) => {
            let references: Vec<_> = providers.into_iter().map(|info|
                reference(ProviderInfoObject(info))).collect();
            receive(output, references.as_ptr(), references.len(), std::ptr::null_mut());
        },
        Err(failure) => receive(output, std::ptr::null(), 0, failure.into_owned_handle()),
    }
}

/// Same ProviderInfo's inherited packageName, without a second Package query.
/// # Safety
/// Owner and synchronous borrowed text sink remain live until return.
// API: F:android.content.pm.PackageItemInfo#packageName
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_provider_info_package_name(owner: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize), output: *mut c_void) {
    let package = &(*owner.cast::<ProviderInfoObject>()).0.packageName;
    receive(output, package.as_ptr(), package.len());
}

/// Original createPackageContextAsUser(package, flags, UserHandle), preserving the
/// checked NameNotFoundException for a missing package.
/// # Safety
/// Context and package remain live; receive borrows the result synchronously.
// API: M:android.content.Context#createPackageContextAsUser(String,int,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_package_context_as_user(context: *const c_void,
    package: Text, flags: i32, user: i32, receive: native_context_sdk_abi::PackageContextResult,
    output: *mut c_void) {
    let context = &*context.cast::<NativeApplicationContext>();
    let package = text(package).expect("non-null package name");
    match context.create_package_context_as_user(package, flags, user) {
        Ok(Some(value)) => receive(output, &value.for_application_attach(), false,
            StatusRef::OK, std::ptr::null_mut()),
        Ok(None) => receive(output, std::ptr::null(), true, StatusRef::OK,
            super::context_failure::package_name_not_found(package).into_owned_handle()),
        Err(failure) => receive(output, std::ptr::null(), false, StatusRef::OK,
            failure.into_owned_handle()),
    }
}

/// Original PackageManager.getDefaultActivityIcon().
/// # Safety
/// Manager stays live; output receives one owned Drawable Reference when present.
// API: M:android.content.pm.PackageManager#getDefaultActivityIcon()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_default_activity_icon(
    owner: *const c_void, present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).default_activity_icon();
    match result {
        Ok(Some(drawable)) => { present.write(true); output.write(native_drawable_client::class_abi::DrawableValue::from_owner(drawable)); std::ptr::null_mut() }
        Ok(None) => { present.write(false); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original PackageItemInfo/ComponentInfo.loadIcon(PackageManager) for a received ActivityInfo.
/// # Safety
/// Manager, ApplicationInfo and package slice stay live; output receives one owned Drawable value.
// API: M:android.content.pm.PackageItemInfo#loadIcon(android.content.pm.PackageManager)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_load_activity_icon(
    owner: *const c_void, application: *const Reference,
    package: *const u16, package_length: usize, declared_icon: i32,
    present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    let result = (|| {
        let application = application.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = &*application.as_ptr().cast::<native_application_info_client::ApplicationInfo>();
        let package = if package_length == 0 { &[][..] } else { std::slice::from_raw_parts(package, package_length) };
        (*owner.cast::<super::NativeContextPackageManager>())
            .load_activity_icon(package, declared_icon, application)
    })();
    match result {
        Ok(Some(drawable)) => { present.write(true); output.write(native_drawable_client::class_abi::DrawableValue::from_owner(drawable)); std::ptr::null_mut() }
        Ok(None) => { present.write(false); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original ApplicationInfo getResourcesForApplication overload, on the received
/// ApplicationInfo's own resource paths rather than a second package query.
/// # Safety
/// Manager, ApplicationInfo and sink remain live; a non-null view is borrowed only during receive.
// API: M:android.content.pm.PackageManager#getResourcesForApplication(android.content.pm.ApplicationInfo)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_resources_for_application_info(
    owner: *const c_void, application: *const Reference,
    receive: unsafe extern "C" fn(*mut c_void,
        *const native_system_resources_client::ResourcesSdkView, bool, *mut c_void),
    output: *mut c_void) {
    let result = (|| {
        let application = application.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = &*application.as_ptr().cast::<native_application_info_client::ApplicationInfo>();
        let fields = application.generated_fields().ok_or_else(||
            super::context_failure::boundary("received ApplicationInfo generated fields are unavailable"))?;
        let resources = fields.resources.as_ref().ok_or_else(|| super::context_failure::boundary(
            "received ApplicationInfo resource fields are unavailable"))?;
        (*owner.cast::<super::NativeContextPackageManager>()).resources_for_resolved_application(resources)
    })();
    match result {
        Ok(resources) => {
            let view = resources.sdk_view();
            receive(output, &view, false, std::ptr::null_mut());
        },
        Err(failure) => {
            let missing = native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::NameNotFound);
            receive(output, std::ptr::null(), missing, failure.into_owned_handle());
        },
    }
}

/// Original String getResourcesForApplication overload, retaining the actual Resources.
/// # Safety
/// Manager, package and sink remain live; a non-null view is borrowed only during receive.
// API: M:android.content.pm.PackageManager#getResourcesForApplication(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_resources_for_application(
    owner: *const c_void, package: Text,
    receive: unsafe extern "C" fn(*mut c_void,
        *const native_system_resources_client::ResourcesSdkView, bool, *mut c_void),
    output: *mut c_void) {
    match (*owner.cast::<super::NativeContextPackageManager>())
        .resources_for_application(text(package).expect("required application package")) {
        Ok(resources) => {
            let view = resources.sdk_view();
            receive(output, &view, false, std::ptr::null_mut());
        },
        Err(failure) => {
            let missing = native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::NameNotFound);
            receive(output, std::ptr::null(), missing, failure.into_owned_handle());
        },
    }
}

/// Original resolveContentProvider on this cached PackageManager and Context user.
/// # Safety
/// Manager and authority borrow the call; returned object has its original reference ops.
// API: M:android.content.pm.PackageManager#resolveContentProvider(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_resolve_content_provider(
    owner: *const c_void, authority: Text, flags: i64, receive: ReferenceResult, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>())
        .resolve_content_provider(text(authority), flags).map_err(Error::Framework)
        .map(|info| info.map(|info| reference(ProviderInfoObject(info))));
    api_reference_result(result, receive, output);
}

/// Original PackageItemInfo.loadXmlMetaData: same resolved ApplicationInfo resources,
/// BaseBundle metadata classification and PackageManager.getXml catch contract.
/// # Safety
/// Both issuer-owned objects and the key stay borrowed through completion. A nonnull parser
/// transfers one owned handle; failure transfers one original CF, never a diagnostic class.
// API: M:android.content.pm.PackageItemInfo#loadXmlMetaData(android.content.pm.PackageManager,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_provider_info_load_xml_metadata(info: *const c_void,
    manager: *const c_void, key: Text,
    receive: unsafe extern "C" fn(*mut c_void, *mut c_void, StatusRef, *mut c_void), output: *mut c_void) {
    let result = (|| {
        let provider = &(*info.cast::<ProviderInfoObject>()).0;
        let key = text(key).expect("nonnull original metadata name");
        use native_bundle_object_client::{ProjectedMetadataIntError, ProjectedMetadataScalar, Text};
        let scalar = match provider.metadata.iter().find(|entry| entry.name == key) {
            None => ProjectedMetadataScalar { present: false, kind: 0, bits: 0,
                text: Text { data: std::ptr::null(), length: 0 } },
            Some(entry) => ProjectedMetadataScalar { present: true, kind: entry.kind, bits: entry.bits,
                text: Text { data: entry.text.as_ptr(), length: entry.text.len() } },
        };
        let id = native_bundle_object_client::projected_metadata_get_int(key, scalar)
            .map_err(|error| match error {
                ProjectedMetadataIntError::InvalidCarrier(status) => super::context_failure::boundary(
                    format!("Provider metadata carrier is invalid: {status:?}")),
                ProjectedMetadataIntError::Log(original) => original,
            })? as u32;
        if id == 0 { return Ok(None); }
        (*manager.cast::<super::NativeContextPackageManager>())
            .xml_for_resolved_application(&provider.packageName, id, &provider.applicationResources)
            .map_err(super::system_service_registry::PackageXmlError::into_callback_failure)
    })();
    match result {
        Ok(parser) => receive(output, parser.map_or(std::ptr::null_mut(),
            native_system_resources_client::XmlResourceParser::into_raw), StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null_mut(), StatusRef::OK, original.into_owned_handle()),
    }
}

/// Original getFileStreamPath, retaining the selected Context and original File.
///
/// # Safety
/// Context, present UTF-16 units and result sink are borrowed synchronously.
/// Success may retain the File through its operations; failure transfers one CF.
// API: M:android.content.Context#getFileStreamPath(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_file_stream_path(context: *const c_void,
    name: native_context_sdk_abi::Utf16, present: bool,
    receive: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
        StatusRef, *mut c_void), output: *mut c_void) {
    let units = if name.len == 0 { &[] } else {
        std::slice::from_raw_parts(name.data, name.len)
    };
    match (*context.cast::<NativeApplicationContext>())
        .get_file_stream_path_utf16(present.then_some(units)) {
        Ok(file) => receive(output, file.as_reference(), StatusRef::OK, std::ptr::null_mut()),
        Err(error) => receive(output, std::ptr::null(), StatusRef::OK, error.into_owned_handle()),
    }
}
/// Original getResources, returning this exact Context/LoadedApk binding.
///
/// # Safety
/// Context and synchronous result/failure sinks remain live; the receiver retains the handle.
// API: M:android.content.Context#getResources()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_resources(context: *const c_void,
    receive: native_context_sdk_abi::ResourcesResult, output: *mut c_void,
    failure: *const native_resources_read_abi::ReadFailure) -> bool {
    resources_result((*context.cast::<NativeApplicationContext>()).context_resources(),
        receive, output, failure)
}
/// The same getResources return as an owned API view for another original
/// Android constructor argument. It does not call getResources a second time.
/// # Safety
/// Context and output/present are live; absent leaves output uninitialized.
// API: M:android.content.Context#getResources()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_resources_view(context: *const c_void,
    present: *mut bool, output: *mut native_system_resources_client::ResourcesSdkView) -> *mut c_void {
    present.write(false);
    let result = (|| {
        let context = context.cast::<NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if let Some(resources) = resources {
            let view = resources.sdk_view(crate::native_system_resources::system_sdk_view)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            output.write(view);
            present.write(true);
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original SubscriptionManager.getResourcesForSubId on the selected Context.
///
/// # Safety
/// Same synchronous borrowing as getResources; no substitute Context or cache is created.
// API: M:android.telephony.SubscriptionManager#getResourcesForSubId(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_subscription_resources(context: *const c_void,
    sub_id: i32, root_locale: bool, receive: native_context_sdk_abi::ResourcesResult,
    output: *mut c_void, failure: *const native_resources_read_abi::ReadFailure) -> bool {
    let result = (*context.cast::<NativeApplicationContext>())
        .subscription_resources_for_sub_id(sub_id, root_locale).map_err(|original| {
            let message = original.to_string();
            let status = native_binder_failure_sdk::callback_failure_to_status(original);
            native_system_resources_client::ResourceReadError {
                not_found: false, message, original: status.local_exception().cloned(),
            }
        });
    resources_result(result, receive, output, failure)
}

/// Original netd_service on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_netd_service(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeApplicationContext>()).netd_service()
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original is_data_capable on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.telephony.TelephonyManager#isDataCapable()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager_is_data_capable(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextTelephonyManager>()).is_data_capable()
        .map_err(|error| Error::Original(super::context_failure::boundary(error))).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original active_modem_count on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.telephony.TelephonyManager#getActiveModemCount()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager_active_modem_count(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextTelephonyManager>()).active_modem_count()
        .map_err(|error| Error::Original(super::context_failure::boundary(error))).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// # Safety
/// The TelephonyManager owner, Parcel and completion are borrowed for the synchronous query.
// API: M:android.telephony.TelephonyManager#getSimState(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager_sim_state_for_slot(
    owner: *const c_void, slot: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextTelephonyManager>()).sim_state_for_slot(slot)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original carrier_service_package_for_logical_slot on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.telephony.TelephonyManager#getCarrierServicePackageNameForLogicalSlot(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager_carrier_service_package_for_logical_slot(owner: *const c_void, slot: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextTelephonyManager>()).carrier_service_package_for_logical_slot(slot)
        .map_err(|error| Error::Original(error.into_callback_failure())).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original check_carrier_privileges_for_package_any_phone on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.telephony.TelephonyManager#checkCarrierPrivilegesForPackageAnyPhone(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager_check_carrier_privileges_for_package_any_phone(owner: *const c_void, package: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextTelephonyManager>()).check_carrier_privileges_for_package_any_phone(text(package))
        .map_err(|error| Error::Original(error.into_callback_failure())).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original subscriber_id on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.telephony.TelephonyManager#getSubscriberId()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager_subscriber_id(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextTelephonyManager>()).subscriber_id()
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original complete_active_subscription_id_list on the same Context-selected API object.
///
/// # Safety
/// Owner, values, writable Parcel and callback remain live until synchronous completion.
// API: M:android.telephony.SubscriptionManager#getCompleteActiveSubscriptionIdList()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_subscription_manager_complete_active_subscription_id_list(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextSubscriptionManager>()).complete_active_subscription_id_list()
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original createPackageContext(package,0), through this Context's attached ActivityThread.
///
/// # Safety
/// Context, package bytes and completion are live until the synchronous return.
// API: M:android.content.Context#createPackageContext(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_package_context(context: *const c_void,
    package: Text, user: u32, receive: native_context_sdk_abi::PackageContextResult,
    output: *mut c_void) {
    let context = &*context.cast::<NativeApplicationContext>();
    let package = text(package).expect("non-null package name");
    match context.create_package_context_resource_only(package, user as i32) {
        Ok(Some(value)) => receive(output, &value.for_application_attach(), false,
            StatusRef::OK, std::ptr::null_mut()),
        Ok(None) => receive(output, std::ptr::null(), true, StatusRef::OK,
            super::context_failure::package_name_not_found(package).into_owned_handle()),
        Err(failure) => receive(output, std::ptr::null(), false, StatusRef::OK,
            failure.into_owned_handle()),
    }
}

/// Original DE Context around this same LoadedApk, not an APP path rewrite.
/// # Safety
/// Context is live and receive/output remain borrowed through synchronous completion.
// API: M:android.content.Context#createDeviceProtectedStorageContext()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_device_protected_context(context: *const c_void,
    receive: ContextResult, output: *mut c_void) {
    let value = (*context.cast::<NativeApplicationContext>()).create_device_protected_storage_context();
    receive(output, &value.for_application_attach(), StatusRef::OK, std::ptr::null_mut());
}

// Error transport is not exception classification: Status keeps its exact fields/readout;
// non-Status failures keep the allocating owner's opaque Throwable or explicit old P1.
enum Error { Framework(binder::Status), Original(CallbackFailure) }
impl From<binder::Status> for Error {
    fn from(value: binder::Status) -> Self { Self::Framework(value) }
}
impl From<CallbackFailure> for Error {
    fn from(value: CallbackFailure) -> Self { Self::Original(value) }
}
fn appops_error(error: NativeAppOpsConstructionError) -> Error {
    match error {
        NativeAppOpsConstructionError::Framework(status) => Error::Framework(status),
        original => Error::Original(CallbackFailure::new(original)),
    }
}
unsafe fn complete(result: Result<(), Error>, receive: Complete, output: *mut c_void) {
    match result {
        Ok(()) => receive(output, StatusRef::OK, std::ptr::null_mut()),
        Err(Error::Framework(status)) => receive(output, StatusRef::borrow(&status), std::ptr::null_mut()),
        Err(Error::Original(failure)) => receive(output, StatusRef::OK, failure.into_owned_handle()),
    }
}
unsafe fn reference<T>(value: T) -> Reference {
    unsafe { reference_with_class(value, None) }
}

unsafe fn reference_with_class<T>(value: T, class: Option<ReferenceClass>) -> Reference {
    // Retention is part of getSystemService's returned original API object lease.
    // API: M:android.content.Context#getSystemService(Class<T>)
    unsafe extern "C" fn retain<T>(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<T>());
    }
    // API: M:android.content.Context#getSystemService(Class<T>)
    unsafe extern "C" fn release<T>(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<T>()));
    }
    let data = Arc::into_raw(Arc::new(value)).cast();
    match class {
        Some(class) => unsafe { Reference::from_class_parts(data, retain::<T>, release::<T>, class) },
        None => unsafe { Reference::from_raw_parts(data, retain::<T>, release::<T>) },
    }
}

unsafe fn shared_manager_reference<T: Send + Sync>(value: T, class: ReferenceClass) -> Reference {
    unsafe { reference_with_class(value, Some(class)) }
}

impl super::NativeContextDropBoxManager {
    /// Platform call on the same Context-selected manager without a new C ABI,
    /// manager lookup, retained side table or reconstructed Binder/Context state.
    /// # Safety
    /// Reference is the live typed DropBoxManager lease issued by
    /// native_context_sdk_dropbox_manager. The opaque layout is decoded only here.
    pub unsafe fn add_data_from_context_reference(reference: &Reference, tag: &str,
        bytes: &[u8], flags: i32) -> Result<(), super::DropBoxAddError> {
        (*reference.as_ptr().cast::<Self>()).add_data(tag, bytes, flags)
    }
}
impl super::NativeContextUserManager {
    /// Transfers the original Context-selected manager to its paired SDK type.
    pub(crate) fn into_sdk(self) -> ::native_context_sdk::UserManager {
        let reference = unsafe { shared_manager_reference(self, ReferenceClass::CONTEXT_USER_MANAGER) };
        ::native_context_sdk::UserManager::from_owner_reference(reference).expect("original UserManager lease")
    }
}
impl super::NativeContextPowerManager {
    /// Transfers the original Context-selected manager to its paired SDK type.
    pub(crate) fn into_sdk(self) -> ::native_context_sdk::PowerManager {
        let reference = unsafe { shared_manager_reference(self, ReferenceClass::CONTEXT_POWER_MANAGER) };
        ::native_context_sdk::PowerManager::from_owner_reference(reference).expect("original PowerManager lease")
    }
}
impl super::NativeContextLauncherApps {
    /// Transfers the original Context-selected manager to its paired SDK type.
    pub(crate) fn into_sdk(self) -> ::native_context_sdk::LauncherApps {
        let reference = unsafe { shared_manager_reference(self, ReferenceClass::CONTEXT_LAUNCHER_APPS) };
        ::native_context_sdk::LauncherApps::from_owner_reference(reference).expect("original LauncherApps lease")
    }
}
impl super::NativeContextPackageManager {
    /// Transfers the original Context-selected manager to its paired SDK type.
    pub(crate) fn into_sdk(self) -> ::native_context_sdk::PackageManager {
        let reference = unsafe { shared_manager_reference(self, ReferenceClass::CONTEXT_PACKAGE_MANAGER) };
        ::native_context_sdk::PackageManager::from_owner_reference(reference).expect("original PackageManager lease")
    }
}

unsafe fn manager_result<T>(result: binder::Result<Option<T>>, receive: ContextObjectResult<T>, output: *mut c_void) {
    match result {
        Ok(manager) => unsafe {
            receive(output, manager.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                StatusRef::OK, std::ptr::null_mut());
        },
        Err(status) => unsafe {
            receive(output, std::ptr::null(), StatusRef::borrow(&status), std::ptr::null_mut());
        },
    }
}

unsafe fn reference_result<T>(result: Result<Option<T>, Error>, receive: ReferenceResult,
    output: *mut c_void) {
    match result {
        Ok(value) => {
            let value = value.map(|value| reference(value));
            receive(output, value.as_ref().map_or(std::ptr::null(), |value| value),
                StatusRef::OK, std::ptr::null_mut());
        }
        Err(Error::Framework(status)) => receive(output, std::ptr::null(),
            StatusRef::borrow(&status), std::ptr::null_mut()),
        Err(Error::Original(failure)) => receive(output, std::ptr::null(),
            StatusRef::OK, failure.into_owned_handle()),
    }
}

/// Original COUNTRY_DETECTOR_SERVICE lookup through the shared StaticServiceFetcher.
/// # Safety
/// Context is its live Frame-issued instance; receive/output are synchronous borrowed storage.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_country_detector(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).country_detector()
        .map(|manager| manager.map(|manager| manager.sdk_reference())).map_err(Error::Original);
    api_reference_result(result, receive, output);
}
unsafe fn text<'a>(value: Text) -> Option<&'a str> {
    if !value.present { None } else {
        let bytes = if value.len == 0 { &[] } else { std::slice::from_raw_parts(value.bytes, value.len) };
        Some(std::str::from_utf8_unchecked(bytes))
    }
}
unsafe fn parcel_value<T: Serialize + ?Sized>(output: *mut c_void, value: &T) -> Result<(), Error> {
    BorrowedParcel::from_raw(output.cast()).ok_or_else(||
        Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))?
        .write(value).map_err(|error| Error::Framework(error.into()))
}

/// Original Context TELECOM_SERVICE cache lookup; construction does not query Telecom.
/// # Safety
/// Context and synchronous result sink stay live for this call.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telecom_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    reference_result((*context.cast::<NativeApplicationContext>()).telecom_manager()
        .map_err(Error::Framework), receive, output);
}

/// Original TelecomManager default/system getter; null remains a successful null String.
/// # Safety
/// Manager, writable Parcel and synchronous result sink stay live.
// API: M:android.telecom.TelecomManager#getDefaultDialerPackage(), M:android.telecom.TelecomManager#getSystemDialerPackage()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telecom_dialer_package(manager: *const c_void,
    system: bool, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*manager.cast::<super::NativeContextTelecomManager>()).dialer_package(system)
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original LoadedApk ApplicationInfo targetSdk read, at the caller's existing read point.
///
/// # Safety
/// Context and empty writable AParcel are borrowed through the synchronous completion.
// API: M:android.content.Context#getApplicationInfo()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_application_target_sdk(context: *const c_void,
    parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).application_target_sdk()
        .map_err(|error| Error::Original(super::context_failure::boundary(error)))
        .and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original createContextAsUser(UserHandle,flags) on the same package Context,
/// including the existing system/ALL branch and the actual resource-package path.
///
/// # Safety
/// The source Context and output callback remain live through the synchronous call.
// API: M:android.content.Context#createContextAsUser(android.os.UserHandle,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_context_as_user(context: *const c_void,
    user: i32, flags: i32, receive: ContextResult, output: *mut c_void) {
    let context = &*context.cast::<NativeApplicationContext>();
    match context.create_context_as_user(user, flags) {
        Ok(value) => receive(output, &value.for_application_attach(),
            StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK,
            original.into_owned_handle()),
    }
}

/// Original Context.createDisplayContext on this exact retained Display.
/// # Safety
/// Context/Display are the paired SDK issuers' live handles; receive is synchronous.
// API: M:android.content.Context#createDisplayContext(android.view.Display)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_display_context(context: *const c_void,
    display: *const native_display_client::Display, receive: ContextResult, output: *mut c_void) {
    let display = display.as_ref().cloned();
    let result = (*context.cast::<NativeApplicationContext>()).create_display_context(display);
    match result {
        Ok(value) => receive(output, &value.for_application_attach(), StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle()),
    }
}

/// Original Context.createTokenContext with the same plain or WindowTokenClient Binder.
/// # Safety
/// Context/token/display are live original SDK issuer loans; receive is synchronous.
// API: M:android.content.Context#createTokenContext(android.os.IBinder,android.view.Display)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_token_context(context: *const c_void,
    token: *const c_void, display: *const native_display_client::Display, receive: ContextResult, output: *mut c_void) {
    let display = display.as_ref().cloned();
    let result = (|| {
        if display.is_none() { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Display must not be null".to_utf16_vec()))); }
        // Borrowed input: retain before adopting the matching Binder lease once.
        extern "C" { fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder); }
        if token.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        AIBinder_incStrong(token.cast_mut().cast());
        let token = binder::unstable_api::new_spibinder(token.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        (*context.cast::<NativeApplicationContext>()).create_token_context(super::TokenContextBinder::Binder(token), display)
    })();
    match result {
        Ok(value) => receive(output, &value.for_application_attach(), StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle()),
    }
}

/// Original nullable-argument check before ContextImpl's configuration derivation.
/// # Safety
/// Context and the optional same-owner Configuration Reference are borrowed;
/// output and receive remain live through the synchronous completion.
// API: M:android.content.Context#createConfigurationContext(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_create_configuration_context(context: *const c_void,
    configuration: *const Reference, receive: ContextResult, output: *mut c_void) {
    let result = (|| {
        let configuration = configuration.as_ref().ok_or_else(||
            native_throwable_sdk::illegal_argument_message(Some(
                &"overrideConfiguration must not be null".to_utf16_vec())))?;
        let configuration = crate::native_configuration::ConfigurationReference::from_borrowed_reference(configuration)?;
        (*context.cast::<NativeApplicationContext>()).create_configuration_context_object(&configuration)
    })();
    match result {
        Ok(value) => receive(output, &value.for_application_attach(), StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle()),
    }
}

/// Original package_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getPackageManager()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager(context: *const c_void,
    receive: ContextObjectResult<::native_context_sdk::PackageManager>, output: *mut c_void) {
    let context = unsafe { &*context.cast::<NativeApplicationContext>() };
    let result = context.package_manager().map(|manager| manager.map(super::NativeContextPackageManager::into_sdk));
    unsafe { manager_result(result, receive, output) };
}

/// Original appops_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_appops_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).appops_manager()
        .map_err(appops_error);
    reference_result(result, receive, output);
}

/// Original same Context-local WallpaperManager. Its inward receiver and outward
/// component lease are supplied by that allocating owner's existing SDK view.
/// # Safety
/// context is the retained ContextImpl-issued payload and receive is synchronous.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_wallpaper_manager(context: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void,
        *const native_wallpaper_manager_client::WallpaperManagerSdkView, StatusRef, *mut c_void),
    output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).wallpaper_manager()
        .map_err(|error| error.into_callback_failure())
        .and_then(|manager| manager.map(|manager| manager.sdk_view()).transpose());
    match result {
        Ok(view) => receive(output, view.as_ref().map_or(std::ptr::null(), |view| view),
            StatusRef::OK, std::ptr::null_mut()),
        Err(original) => receive(output, std::ptr::null(), StatusRef::OK, original.into_owned_handle()),
    }
}

/// Original user_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager(context: *const c_void,
    receive: ContextObjectResult<::native_context_sdk::UserManager>, output: *mut c_void) {
    let context = unsafe { &*context.cast::<NativeApplicationContext>() };
    let result = context.user_manager().map(|manager| manager.map(super::NativeContextUserManager::into_sdk));
    unsafe { manager_result(result, receive, output) };
}

/// Original system_config_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_system_config_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).system_config_manager().map(Some)
        .map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original power_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_manager(context: *const c_void,
    receive: ContextObjectResult<::native_context_sdk::PowerManager>, output: *mut c_void) {
    let context = unsafe { &*context.cast::<NativeApplicationContext>() };
    let result = context.power_manager().map(|manager| manager.map(super::NativeContextPowerManager::into_sdk));
    unsafe { manager_result(result, receive, output) };
}

/// Original alarm_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_alarm_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).alarm_manager()
        .map_err(Error::Framework);
    reference_result(result, receive, output);
}

/// Original pac_proxy_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pac_proxy_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).pac_proxy_manager()
        .map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original telephony_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_telephony_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).telephony_manager()
        .map_err(Error::Framework);
    reference_result(result, receive, output);
}

/// Original subscription_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_subscription_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).subscription_manager().map(Some)
        .map_err(Error::Framework);
    reference_result(result, receive, output);
}

/// Original notification_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_notification_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).notification_manager()
        .map_err(Error::Framework);
    reference_result(result, receive, output);
}

/// Original dropbox_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_dropbox_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).dropbox_manager()
        .map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original stats_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_stats_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).stats_manager().map(|manager| Some(manager.sdk_reference()))
        .map_err(Error::Framework);
    api_reference_result(result, receive, output);
}

/// Original AppPredictionManager CachedServiceFetcher nullable result.
/// # Safety
/// Context and synchronous result collector remain live throughout this call.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_prediction_manager(context:*const c_void,
    receive:ReferenceResult,output:*mut c_void){
    let result=(*context.cast::<NativeApplicationContext>()).app_prediction_manager()
        .map_err(Error::Original);
    api_reference_result(result,receive,output);
}

/// Original activity_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_activity_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).activity_manager().map(Some)
        .map_err(Error::Framework);
    reference_result(result, receive, output);
}

/// Original same-Context cached SliceManager selection, including real absent-service logging.
/// # Safety
/// Context and synchronous result sink borrow the original owner; references have resident ops.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_slice_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).slice_manager()
        .map_err(Error::Original);
    reference_result(result, receive, output);
}

/// Original device_policy_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).device_policy_manager()
        .map_err(Error::Framework);
    reference_result(result, receive, output);
}

/// Original DevicePolicyManager.getMaximumTimeToLock(null, user) at Keyguard's timeout query.
/// # Safety
/// Manager is a live Context-issued reference; the output Parcel and result sink are borrowed.
// API: M:android.app.admin.DevicePolicyManager#getMaximumTimeToLock(android.content.ComponentName,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_maximum_time_to_lock(owner: *const c_void,
    user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let value = (*owner.cast::<super::NativeContextDevicePolicyManager>()).maximum_time_to_lock(user)
        .map_err(Error::Framework).and_then(|time| parcel_value(parcel, &time));
    complete(value, receive, output);
}

fn device_policy_error(status: binder::Status) -> Error {
    Error::Framework(if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status })
}

/// # Safety
/// Borrows the actual Context-selected manager through synchronous completion.
// API: M:android.app.admin.DevicePolicyManager#reportSuccessfulPasswordAttempt(int), M:android.app.admin.DevicePolicyManager#reportFailedPasswordAttempt(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_report_password_attempt(
    owner: *const c_void, user: i32, matched: bool, receive: Complete, output: *mut c_void) {
    complete((*owner.cast::<super::NativeContextDevicePolicyManager>())
        .report_password_attempt(user, matched).map_err(device_policy_error), receive, output);
}

/// # Safety
/// Borrows the actual Context-selected manager through synchronous completion.
// API: M:android.app.admin.DevicePolicyManager#reportKeyguardSecured(int), M:android.app.admin.DevicePolicyManager#reportKeyguardDismissed(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_report_keyguard_event(
    owner: *const c_void, user: i32, secured: bool, receive: Complete, output: *mut c_void) {
    complete((*owner.cast::<super::NativeContextDevicePolicyManager>())
        .report_keyguard_event(user, secured).map_err(device_policy_error), receive, output);
}

/// # Safety
/// The actual manager, writable Parcel and completion sink remain live until return.
// API: M:android.app.admin.DevicePolicyManager#isSecondaryLockscreenEnabled(android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_is_secondary_lockscreen_enabled(
    owner: *const c_void, user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    complete((*owner.cast::<super::NativeContextDevicePolicyManager>())
        .is_secondary_lockscreen_enabled(user).map_err(device_policy_error)
        .and_then(|enabled| parcel_value(parcel, &enabled)), receive, output);
}

/// Original tethering_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_tethering_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).tethering_manager().map(|manager| Some(manager.sdk_reference()))
        .map_err(Error::Original);
    api_reference_result(result, receive, output);
}

/// Original network_policy_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_network_policy_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).network_policy_manager()
        .map(|manager| manager.map(|manager| manager.sdk_reference())).map_err(Error::Original);
    api_reference_result(result, receive, output);
}

/// Original network_stats_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_network_stats_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).network_stats_manager()
        .map(|manager| manager.map(|manager| manager.sdk_reference())).map_err(Error::Original);
    api_reference_result(result, receive, output);
}

/// Original connectivity_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_connectivity_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).connectivity_manager()
        .map(|manager| manager.map(|manager| manager.sdk_reference())).map_err(Error::Original);
    api_reference_result(result, receive, output);
}

/// Original dns_resolver_service_manager selection from this exact Context and cache.
///
/// # Safety
/// Context/output remain live through synchronous completion; result is a borrowed original
/// reference which may be retained only with its supplied C operations.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_dns_resolver_service_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).dns_resolver_service_manager()
        .map(|manager| manager.map(|manager| manager.as_abi().clone())).map_err(Error::Original);
    api_reference_result(result, receive, output);
}

/// Original audio class getter on the same device-scoped Context.
/// # Safety
/// Same live ContextImpl and writable output for an owned cached AudioManager.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_audio_manager(
    context: *const c_void, output: *mut crate::native_audio_manager_client::AudioManagerReference,
) {
    output.write((*context.cast::<NativeApplicationContext>()).audio_manager_sdk_reference());
}

/// Original IMM class getter on this same Context/display, without a second IMM instance.
///
/// # Safety
/// Context is its live producer-issued object; output and present are writable for
/// the synchronous call. On success with present=true, output owns one SDK lease.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_input_method_manager(context: *const c_void,
    output: *mut native_input_method_manager_client::InputMethodManager, present: *mut bool)
    -> *mut c_void {
    match (*context.cast::<NativeApplicationContext>()).input_method_manager() {
        Ok(manager) => {
            present.write(manager.is_some());
            if let Some(manager) = manager {
                output.write(crate::native_input_method_manager::InputMethodManager::sdk_reference(&manager));
            }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original TSM class getter, preserving its Registry ServiceNotFound catch and cache.
///
/// # Safety
/// Context and synchronous completion remain live; the receiver may retain a
/// successful borrowed reference only through its original retain operation.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_text_services_manager(context: *const c_void,
    receive: ReferenceResult, output: *mut c_void) {
    let result = (*context.cast::<NativeApplicationContext>()).text_services_manager()
        .map(|value| value.map(|manager| manager.sdk_reference())).map_err(Error::Original);
    api_reference_result(result, receive, output);
}

unsafe fn api_reference_result(result: Result<Option<Reference>, Error>, receive: ReferenceResult,
    output: *mut c_void) {
    match result {
        Ok(value) => receive(output, value.as_ref().map_or(std::ptr::null(), |value| value),
            StatusRef::OK, std::ptr::null_mut()),
        Err(error) => reference_result::<()>(Err(error), receive, output),
    }
}

/// Original Context.check_permission on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.Context#checkPermission(String,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_check_permission(owner: *const c_void, permission: Text, pid: i32, uid: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<NativeApplicationContext>()).check_permission(text(permission), pid, uid)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original Context.check_calling_or_self_permission on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.Context#checkCallingOrSelfPermission(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_check_calling_or_self_permission(owner: *const c_void, permission: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<NativeApplicationContext>()).check_calling_or_self_permission(text(permission).expect("required permission"))
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original Context.enforce_calling_or_self_permission on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.Context#enforceCallingOrSelfPermission(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_enforce_calling_or_self_permission(owner: *const c_void, permission: Text, message: Text, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<NativeApplicationContext>()).enforce_calling_or_self_permission(text(permission).expect("required permission"), text(message))
        .map_err(Error::Framework);
    complete(result, receive, output);
}

/// # Safety
/// The original Context, text loans and completion context stay live through this call.
// API: M:android.content.Context#enforceCallingPermission(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_enforce_calling_permission(
    owner: *const c_void, permission: Text, message: Text, receive: Complete, output: *mut c_void,
) {
    let result = (*owner.cast::<NativeApplicationContext>())
        .enforce_calling_permission(text(permission).expect("required permission"), text(message))
        .map_err(Error::Framework);
    complete(result, receive, output);
}

/// Original PackageManager.installed_package_permissions_as_user on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#getInstalledPackagesAsUser(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_installed_package_permissions_as_user(owner: *const c_void, flags: i64, user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).installed_package_permissions_as_user(flags, user)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PackageManager.package_permissions_as_user on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#getPackageInfo(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_package_permissions_as_user(owner: *const c_void, package: Text, user: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).package_permissions_as_user(text(package).expect("required package"), user)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PackageManager.connectivity_resource_activities on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#queryIntentActivities(android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_connectivity_resource_activities(owner: *const c_void, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).connectivity_resource_activities()
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PackageManager.package_info_match_apex on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#getPackageInfo(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_package_info_match_apex(owner: *const c_void,
    package: Text, parcel: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, bool, StatusRef, *mut c_void), output: *mut c_void) {
    let package = text(package).expect("required package");
    let (missing, result) = match (*owner.cast::<super::NativeContextPackageManager>())
        .package_info_match_apex(package) {
        Ok(Some(value)) => (false, parcel_value(parcel, &value)),
        Ok(None) => {
            // ApplicationPackageManager throws only after the original shared cache returns
            // null. Capture here, not in the independently updated module catching it.
            let message: Vec<u16> = package.to_utf16_vec();
            let constructor = crate::native_package_manager_name_not_found_exception_sdk_owner::
                native_package_manager_name_not_found_exception_sdk_new_message(
                    message.as_ptr(), message.len());
            let missing = constructor.failure.is_null();
            (missing, Err(Error::Original(native_throwable_sdk::constructor_failure(constructor))))
        }
        Err(status) => (false, Err(Error::Framework(status))),
    };
    match result {
        Ok(()) => receive(output, false, StatusRef::OK, std::ptr::null_mut()),
        Err(Error::Framework(status)) => receive(output, false, StatusRef::borrow(&status), std::ptr::null_mut()),
        Err(Error::Original(failure)) => receive(output, missing, StatusRef::OK, failure.into_owned_handle()),
    }
}

/// Original PackageManager.packages_for_uid on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#getPackagesForUid(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_packages_for_uid(owner: *const c_void, uid: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).packages_for_uid(uid)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PackageManager.name_for_uid on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#getNameForUid(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_name_for_uid(owner: *const c_void, uid: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).name_for_uid(uid)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PackageManager.has_system_feature on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.content.pm.PackageManager#hasSystemFeature(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_has_system_feature(owner: *const c_void, name: Text, version: i32, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextPackageManager>()).has_system_feature(text(name), version)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original PackageManager.isSafeMode on the same Context-cached APM object.
/// # Safety
/// Owner is retained through return; output is exclusive and written only on success.
// API: M:android.content.pm.PackageManager#isSafeMode()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_is_safe_mode(owner: *const c_void,
    output: *mut bool) -> *mut c_void {
    match (*owner.cast::<super::NativeContextPackageManager>()).is_safe_mode() {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original AppOpsManager.check_package on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.app.AppOpsManager#checkPackage(int,String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_app_ops_manager_check_package(owner: *const c_void, uid: i32, package: Text, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextAppOpsManager>()).check_package(uid, text(package).expect("required package"))
        .map_err(|error| Error::Framework(error.into_status()));
    complete(result, receive, output);
}

/// Original UserManager.user_handles on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.os.UserManager#getUserHandles(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_manager_user_handles(owner: *const c_void, exclude_dying: bool, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextUserManager>()).user_handles(exclude_dying)
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original SystemConfigManager.system_permission_uids on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.os.SystemConfigManager#getSystemPermissionUids(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_system_config_manager_system_permission_uids(owner: *const c_void, permission: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::SystemConfigManager>()).system_permission_uids(text(permission))
        .map_err(Error::Original).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

/// Original DevicePolicyManager.is_device_owner_app on the selected original API object.
///
/// # Safety
/// Owner, arguments, output AParcel and completion context remain live through this
/// synchronous call; the client never reads the allocating owner's Rust object layout.
// API: M:android.app.admin.DevicePolicyManager#isDeviceOwnerApp(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_device_policy_manager_is_device_owner_app(owner: *const c_void, package: Text, parcel: *mut c_void, receive: Complete, output: *mut c_void) {
    let result = (*owner.cast::<super::NativeContextDevicePolicyManager>()).is_device_owner_app(text(package))
        .map_err(Error::Framework).and_then(|value| parcel_value(parcel, &value));
    complete(result, receive, output);
}

fn drawable_reference(drawable:DrawableInstanceHandle)->Reference{
    crate::native_graphics_drawable::sdk::reference(&Arc::new(std::sync::Mutex::new(drawable)))
}
/// Original Context.getDrawable with its actual Resources/Theme and same owner result.
/// # Safety
/// Context and both output slots are synchronous issuer loans.
// API: M:android.content.Context#getDrawable(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_drawable(
    context: *const c_void, id: u32, output: *mut native_drawable_client::class_abi::DrawableValue, present: *mut bool,
) -> *mut c_void {
    let result = (*context.cast::<NativeApplicationContext>()).context_drawable(id);
    match result {
        Ok(drawable) => {
            present.write(drawable.is_some());
            if let Some(drawable) = drawable {
                output.write(native_drawable_client::class_abi::DrawableValue::from_owner(drawable_reference(drawable)));
            }
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
/// Folded actual DPM.getResources().getDrawable chain with the original Supplier result.
/// The original ResourcesManager field remains in that same cached DPM, and cannot
/// escape through a newly allocated facade from this selected call.
/// # Safety
/// Issuer manager, texts, source and synchronous Supplier/output slots remain live.
// API: M:android.app.admin.DevicePolicyManager#getResources(), M:android.app.admin.DevicePolicyResourcesManager#getDrawable(String,String,String,java.util.function.Supplier<android.graphics.drawable.Drawable>)
#[no_mangle]
// Four original API arguments plus Native synchronous Supplier/source/result metadata.
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn native_context_sdk_device_policy_resources_drawable(manager:*const c_void,
    id:Text,style:Text,drawable_source:Text,
    default:unsafe extern "C" fn(*mut c_void,*mut Reference,*mut bool)->*mut c_void,
    default_object:*mut c_void,source:*const Reference,output:*mut native_drawable_client::class_abi::DrawableValue,present:*mut bool)->*mut c_void{
    let result=(||{
        let _root=source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id=text(id).ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"drawableId can't be null".to_utf16_vec())))?;
        let style=text(style).ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"drawableStyle can't be null".to_utf16_vec())))?;
        let drawable_source=text(drawable_source).ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"drawableSource can't be null".to_utf16_vec())))?;
        let resources=(*manager.cast::<super::NativeContextDevicePolicyManager>()).resources();
        let drawable=resources.get_drawable(id,style,drawable_source,
            ||native_device_config_read::get_boolean("device_policy_manager","disable_resources_updatability",false)
                .map_err(native_device_config_read::AppError::into_callback_failure),
            |drawable|drawable.map(drawable_reference),
            ||{
                let mut value=std::mem::MaybeUninit::uninit();let mut supplied=false;
                let failure=default(default_object,value.as_mut_ptr(),&mut supplied);
                if !failure.is_null(){return Err(CallbackFailure::from_owned_handle(failure));}
                Ok(if supplied{Some(value.assume_init())}else{None})
            })?;
        present.write(drawable.is_some());
        if let Some(drawable)=drawable{output.write(native_drawable_client::class_abi::DrawableValue::from_owner(drawable));}
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original synchronous PowerManager.getPowerSaveState on the same selected Binder.
/// # Safety
/// The live manager and writable outputs are borrowed through return. A true presence
/// initializes every scalar field in the value slot.
// API: M:android.os.PowerManager#getPowerSaveState(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_power_get_power_save_state(owner: *const c_void,
    service_type: i32, present: *mut bool, output: *mut native_context_sdk_abi::PowerSaveState)
    -> *mut c_void {
    let result = (*owner.cast::<super::NativeContextPowerManager>()).power_save_state(service_type);
    match result {
        Ok(Some(value)) => {
            output.write(native_context_sdk_abi::PowerSaveState {
                battery_saver_enabled: value.battery_saver_enabled(),
                global_battery_saver_enabled: value.global_battery_saver_enabled(),
                location_mode: value.location_mode(),
                sound_trigger_mode: value.sound_trigger_mode(),
                brightness_factor: value.brightness_factor(),
            });
            present.write(true);
            std::ptr::null_mut()
        }
        Ok(None) => {
            present.write(false);
            std::ptr::null_mut()
        }
        Err(status) => native_binder_failure_sdk::status_to_callback_failure(status).into_owned_handle(),
    }
}
