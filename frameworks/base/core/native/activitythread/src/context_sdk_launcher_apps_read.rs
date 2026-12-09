// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public LauncherApps/LauncherActivityInfo/Info API projections. The APP
//! receives references to the actual Frame objects, not Package wire DTOs.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
use super::super::super::{NativeContextLauncherApps, system_service_registry::launcher_apps::activity_info};
use super::super::super::{NativeContextPackageManager, NativeContextPackageInstaller};
use native_application_abi::Reference;
use native_application_info_client::ApplicationInfo;
use native_activity_info_config::Utf16ActivityInfo;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::Arc;
use crate::native_package_installer_client::SessionInfo;

type ListReceiver = unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;

/// Original getShortcutIconDrawable resource/null branches, on this SAME
/// received ShortcutInfo rather than an APP icon/resource DTO.
/// # Safety
/// Manager/value are canonical API loans; output is written only when found.
// API: M:android.content.pm.LauncherApps#getShortcutIconDrawable(android.content.pm.ShortcutInfo,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_shortcut_icon(manager_ref:*const Reference,
    shortcut:*const Reference,density:i32,output:*mut native_drawable_client::class_abi::DrawableValue,present:*mut bool)->*mut c_void{
    complete((||{
        let shortcut=shortcut.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let shortcut=crate::native_shortcut_info::received::original(shortcut)?;
        let icon=manager(manager_ref)?.original_shortcut_icon(shortcut,density)?;
        present.write(icon.is_some());if let Some(icon)=icon{output.write(native_drawable_client::class_abi::DrawableValue::from_owner(icon));}Ok(())
    })())
}

/// Original default-selector getShortcuts, returning the actual Framework
/// received ShortcutInfo objects, not a copied APP snapshot or minimum DTO.
/// # Safety
/// The retained manager and synchronous list receiver remain live through return.
// API: M:android.content.pm.LauncherApps#getShortcuts(android.content.pm.LauncherApps.ShortcutQuery,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_shortcuts(manager_ref:*const Reference,
    flags:i32,user:i32,user_present:bool,context:*mut c_void,receive:ListReceiver)->*mut c_void {
    complete((||{
        let values=manager(manager_ref)?.original_shortcuts(flags,user_present.then_some(user))?;
        let references=values.into_iter().map(crate::native_shortcut_info::received::reference).collect::<Vec<_>>();
        let result=receive(context,references.as_ptr(),references.len());
        if result.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(result))}
    })())
}
/// Original same-service hasShortcutHostPermission and Remote-only rethrow.
/// # Safety
/// manager_ref is retained, output is exclusive and written only on success.
// API: M:android.content.pm.LauncherApps#hasShortcutHostPermission()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_shortcut_host_permission(manager_ref:*const Reference,
    output:*mut bool)->*mut c_void {
    complete((||{output.write(manager(manager_ref)?.original_has_shortcut_host_permission()?);Ok(())})())
}
unsafe fn manager<'a>(reference: *const Reference) -> Result<&'a NativeContextLauncherApps, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(&*reference.as_ptr().cast::<NativeContextLauncherApps>())
}
unsafe fn text<'a>(units: *const u16, length: usize, present: bool) -> Option<&'a [u16]> {
    present.then(|| if length == 0 { &[] } else { std::slice::from_raw_parts(units, length) })
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn session_reference(value: Arc<SessionInfo>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain_session, release_session) }
}
// API: M:android.content.pm.LauncherApps#getAllPackageInstallerSessions()
unsafe extern "C" fn retain_session(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SessionInfo>());
}
// API: M:android.content.pm.LauncherApps#getAllPackageInstallerSessions()
unsafe extern "C" fn release_session(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<SessionInfo>()));
}
/// Original bulk session list with the actual PackageInstaller.SessionInfo
/// values, not the old LauncherApps summary DTO or PNG persistence projection.
/// # Safety
/// The callback borrows the array and retains any same-object entries it saves.
// API: M:android.content.pm.LauncherApps#getAllPackageInstallerSessions()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_all_sessions(manager_ref: *const Reference,
    context: *mut c_void, receive: ListReceiver) -> *mut c_void {
    complete((|| {
        let references = manager(manager_ref)?.original_all_sessions()?.into_iter()
            .map(session_reference).collect::<Vec<_>>();
        let result = receive(context, references.as_ptr(), references.len());
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })())
}
/// Same ApplicationPackageManager's lazily cached PackageInstaller, including
/// the original constructor arguments and Remote-only system-server rethrow.
/// # Safety
/// manager is its canonical PackageManager reference and output is writable.
// API: M:android.content.pm.PackageManager#getPackageInstaller()
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_package_installer(manager: *const Reference,
    output: *mut Reference) -> *mut c_void {
    complete((|| {
        let installer = (*(*manager).as_ptr().cast::<NativeContextPackageManager>()).package_installer()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(installer).cast(),
            retain_installer, release_installer ) });
        Ok(())
    })())
}
// API: M:android.content.pm.PackageManager#getPackageInstaller()
unsafe extern "C" fn retain_installer(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContextPackageInstaller>());
}
// API: M:android.content.pm.PackageManager#getPackageInstaller()
unsafe extern "C" fn release_installer(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeContextPackageInstaller>()));
}
/// Original session ID of this same returned value.
/// # Safety
/// value is a live SessionInfo reference issued by the original API above.
// API: M:android.content.pm.PackageInstaller.SessionInfo#getSessionId()
#[no_mangle]
pub unsafe extern "C" fn native_installer_session_info_sdk_id(value: *const Reference) -> i32 {
    (*(*value).as_ptr().cast::<SessionInfo>()).session_id()
}
/// Original UserHandle field of this same value.
/// # Safety
/// value is a live SessionInfo reference issued by this owner.
// API: M:android.content.pm.PackageInstaller.SessionInfo#getUser()
#[no_mangle]
pub unsafe extern "C" fn native_installer_session_info_sdk_user(value: *const Reference) -> i32 {
    (*(*value).as_ptr().cast::<SessionInfo>()).user()
}
/// Original stored SessionInfo progress, without a fresh installer read.
/// # Safety
/// value is this Frame owner's retained same SessionInfo.
// API: M:android.content.pm.PackageInstaller.SessionInfo#getProgress()
#[no_mangle]
pub unsafe extern "C" fn native_installer_session_info_sdk_progress(value: *const Reference) -> f32 {
    (*(*value).as_ptr().cast::<SessionInfo>()).progress()
}
/// Original nullable installer package String, without another package query.
/// # Safety
/// value and synchronous borrowed text receiver remain live through return.
// API: M:android.content.pm.PackageInstaller.SessionInfo#getInstallerPackageName()
#[no_mangle]
pub unsafe extern "C" fn native_installer_session_info_sdk_installer_package(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let text = (*(*value).as_ptr().cast::<SessionInfo>()).installer_package_name();
    receive(context, text.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        text.as_ref().map_or(0, Vec::len), text.is_some())
}
/// Original nullable application package String of this same session value.
/// # Safety
/// value and synchronous borrowed text receiver remain live through return.
// API: M:android.content.pm.PackageInstaller.SessionInfo#getAppPackageName()
#[no_mangle]
pub unsafe extern "C" fn native_installer_session_info_sdk_app_package(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let text = (*(*value).as_ptr().cast::<SessionInfo>()).app_package_name();
    receive(context, text.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        text.as_ref().map_or(0, Vec::len), text.is_some())
}
unsafe fn list(manager_ref: *const Reference, package: (*const u16, usize, bool),
    user: i32, user_present: bool, shortcut: bool,
    context: *mut c_void, receive: ListReceiver) -> Result<(), CallbackFailure> {
    let (package, package_length, package_present) = package;
    let entries = manager(manager_ref)?.original_activity_list(
        text(package, package_length, package_present), user_present.then_some(user), shortcut)?;
    let references = entries.into_iter().map(activity_info::reference).collect::<Vec<_>>();
    let result = receive(context, references.as_ptr(), references.len());
    if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
}
/// Original getActivityList, including its nonnull empty result and original wrapper construction.
/// # Safety
/// References/loans are paired and live through this synchronous API call; receiver
/// retains each borrowed object before return and never takes ownership of the array.
// API: M:android.content.pm.LauncherApps#getActivityList(String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_activity_list(manager: *const Reference,
    package: *const u16, package_length: usize, package_present: bool, user: i32,
    user_present: bool, context: *mut c_void, receive: ListReceiver) -> *mut c_void {
    complete(list(manager, (package, package_length, package_present), user, user_present,
        false, context, receive))
}
/// Same original shortcut-config query; it is not a launch intent or activity fallback.
/// # Safety
/// Same synchronous reference/receiver contract as getActivityList.
// API: M:android.content.pm.LauncherApps#getShortcutConfigActivityList(String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_shortcut_config_activity_list(manager: *const Reference,
    package: *const u16, package_length: usize, package_present: bool, user: i32,
    user_present: bool, context: *mut c_void, receive: ListReceiver) -> *mut c_void {
    complete(list(manager, (package, package_length, package_present), user, user_present,
        true, context, receive))
}
/// Original resolveActivity reads only the same Intent's component, never reparsing it.
/// # Safety
/// All API references are same-cohort borrows; output initializes only when found.
// API: M:android.content.pm.LauncherApps#resolveActivity(android.content.Intent,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_resolve_activity(manager_ref: *const Reference,
    intent: *const Reference, user: i32, user_present: bool, output: *mut Reference,
    found: *mut bool) -> *mut c_void {
    complete((|| {
        let value = manager(manager_ref)?.original_resolve_activity(intent.as_ref(), user_present.then_some(user))?;
        found.write(value.is_some());
        if let Some(value) = value { output.write(activity_info::reference(value)); }
        Ok(())
    })())
}
/// Original nullable package argument and profile warning before the actual service read.
/// # Safety
/// manager is its original reference; text is borrowed through return, output writable.
// API: M:android.content.pm.LauncherApps#isPackageEnabled(String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_package_enabled(manager_ref: *const Reference,
    package: *const u16, length: usize, present: bool, user: i32, user_present: bool,
    output: *mut bool) -> *mut c_void {
    complete((|| {
        output.write(manager(manager_ref)?.original_package_enabled(text(package, length, present),
            user_present.then_some(user))?); Ok(())
    })())
}
/// Original nullable component and retained service, without an APP Package lookup.
/// # Safety
/// All references are same-cohort API loans and output is writable.
// API: M:android.content.pm.LauncherApps#isActivityEnabled(android.content.ComponentName,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_activity_enabled(manager_ref: *const Reference,
    component: *const Reference, user: i32, user_present: bool, output: *mut bool) -> *mut c_void {
    complete((|| {
        output.write(manager(manager_ref)?.original_activity_enabled(component.as_ref(),
            user_present.then_some(user))?); Ok(())
    })())
}
/// Original requireNonNull/package lookup/checked NameNotFound sequence.
/// # Safety
/// Output receives exactly one owned same-generated ApplicationInfo on success.
// API: M:android.content.pm.LauncherApps#getApplicationInfo(String,int,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_launcher_apps_application_info(manager_ref: *const Reference,
    package: *const u16, length: usize, present: bool, flags: i32, user: i32,
    user_present: bool, output: *mut Reference) -> *mut c_void {
    complete((|| {
        let value = manager(manager_ref)?.original_application_info(text(package, length, present),
            flags, user_present.then_some(user))?;
        output.write(activity_info::application_reference(value)); Ok(())
    })())
}

/// Same immutable ComponentName field, not an allocation reconstructed from its names.
/// # Safety
/// value is a retained LauncherActivityInfo issued by this same owner.
// API: M:android.content.pm.LauncherActivityInfo#getComponentName()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_component(value: *const Reference,
    output: *mut Reference) {
    let component = (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).component.clone();
    output.write(crate::native_component_name_sdk_owner::reference(component));
}
/// Same original UserHandle allocation and its immutable identifier projection.
/// # Safety
/// value is the live original LauncherActivityInfo.
// API: M:android.content.pm.LauncherActivityInfo#getUser()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_user(value: *const Reference,
    output: *mut Reference, identifier: *mut i32) {
    let info=&*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>();
    output.write(crate::native_user_handle_object::reference(info.original_user.clone()));
    identifier.write(info.user);
}
/// Original IncrementalStatesInfo progress from this actual result, not a ready constant.
/// # Safety
/// value is the live original LauncherActivityInfo.
// API: M:android.content.pm.LauncherActivityInfo#getLoadingProgress()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_progress(value: *const Reference) -> f32 {
    (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).progress
}
/// Same actual ActivityInfo allocation on every repeated getter.
/// # Safety
/// value is this owner's live LauncherActivityInfo; output is uninitialized storage.
// API: M:android.content.pm.LauncherActivityInfo#getActivityInfo()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_activity_info(value: *const Reference,
    output: *mut Reference) {
    output.write(activity_info::activity_reference(
        (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).activity.clone()));
}
/// Same nested ApplicationInfo retained by getActivityInfo().applicationInfo.
/// # Safety
/// value is this owner's live LauncherActivityInfo; output is uninitialized storage.
// API: M:android.content.pm.LauncherActivityInfo#getApplicationInfo()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_application_info(value: *const Reference,
    output: *mut Reference) {
    output.write(activity_info::application_reference(
        (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).activity.original_application_info().clone()));
}
/// Original nullable ActivityInfo.name String contents.
/// # Safety
/// value/receiver remain live until synchronous return.
// API: M:android.content.pm.LauncherActivityInfo#getName()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_name(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let name = (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).activity.original_name();
    receive(context, name.map_or(std::ptr::null(), Vec::as_ptr), name.map_or(0, Vec::len), name.is_some())
}
/// Original ActivityInfo.loadLabel using this object's constructor-captured PM.
/// The existing Resources plain-CharSequence limitation remains explicit.
/// # Safety
/// value and callback loan remain live through the synchronous result delivery.
// API: M:android.content.pm.LauncherActivityInfo#getLabel()
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_label(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    complete((|| {
        let label = (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).label()?;
        let result = receive(context, label.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
            label.as_ref().map_or(0, |text| text.len()), label.is_some());
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })())
}
/// Original density icon read and ComponentInfo.loadIcon fallback. The result
/// is the canonical Drawable SDK issuer from its actual shared owner.
/// # Safety
/// value is its real LauncherActivityInfo; outputs are exclusively writable.
// API: M:android.content.pm.LauncherActivityInfo#getIcon(int)
#[no_mangle]
pub unsafe extern "C" fn native_launcher_activity_info_sdk_icon(value: *const Reference,
    density: i32, output: *mut native_drawable_client::class_abi::DrawableValue, found: *mut bool) -> *mut c_void {
    complete((|| {
        let icon = (*(*value).as_ptr().cast::<activity_info::LauncherActivityInfo>()).icon(density)?;
        found.write(icon.is_some());
        if let Some(icon) = icon { output.write(native_drawable_client::class_abi::DrawableValue::from_owner(icon)); }
        Ok(())
    })())
}

/// Original public uid field.
/// # Safety
/// value is a retained original received ApplicationInfo of this same issuer.
// API: F:android.content.pm.ApplicationInfo#uid
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_uid(value: *const Reference) -> i32 {
    (*(*value).as_ptr().cast::<ApplicationInfo>()).uid()
}
/// Original public flags field.
/// # Safety
/// value is a retained original received ApplicationInfo of this same issuer.
// API: F:android.content.pm.ApplicationInfo#flags
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_flags(value: *const Reference) -> i32 {
    (*(*value).as_ptr().cast::<ApplicationInfo>()).flags()
}
/// Original public enabled field of this received ApplicationInfo.
/// # Safety
/// value is this issuer's live generated ApplicationInfo.
// API: F:android.content.pm.ApplicationInfo#enabled
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_enabled(value: *const Reference) -> bool {
    (*(*value).as_ptr().cast::<ApplicationInfo>()).generated_fields()
        .expect("received package ApplicationInfo").enabled
}
/// Original SystemApi isInstantApp on the same received ApplicationInfo.
/// # Safety
/// value belongs to this same original ApplicationInfo SDK issuer.
// API: M:android.content.pm.ApplicationInfo#isInstantApp()
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_is_instant(value: *const Reference) -> bool {
    (*(*value).as_ptr().cast::<ApplicationInfo>()).is_instant_app()
}
/// Original public targetSdkVersion field.
/// # Safety
/// value is a retained original received ApplicationInfo of this same issuer.
// API: F:android.content.pm.ApplicationInfo#targetSdkVersion
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_target_sdk(value: *const Reference) -> i32 {
    (*(*value).as_ptr().cast::<ApplicationInfo>()).generated_fields()
        .expect("received package ApplicationInfo").target_sdk_version
}

/// Original inherited packageName field, without a later service query.
/// # Safety
/// value is this issuer's received ApplicationInfo; receiver borrows through return.
// API: F:android.content.pm.PackageItemInfo#packageName
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_package_name(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let package = &(*(*value).as_ptr().cast::<ApplicationInfo>()).generated_fields()
        .expect("received package ApplicationInfo").package_name;
    receive(context, package.as_ptr(), package.len(), true)
}
/// Original inherited packageName field of this same ActivityInfo.
/// # Safety
/// value is this issuer's received ActivityInfo; receiver borrows through return.
// API: F:android.content.pm.PackageItemInfo#packageName
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_package_name(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let package = (*(*value).as_ptr().cast::<Utf16ActivityInfo>()).original_package_name();
    receive(context, package.map_or(std::ptr::null(), Vec::as_ptr), package.map_or(0, Vec::len), package.is_some())
}
/// Original inherited name field of this same ActivityInfo.
/// # Safety
/// value is this issuer's received ActivityInfo; receiver borrows through return.
// API: F:android.content.pm.PackageItemInfo#name
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_name(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let name = (*(*value).as_ptr().cast::<Utf16ActivityInfo>()).original_name();
    receive(context, name.map_or(std::ptr::null(), Vec::as_ptr), name.map_or(0, Vec::len), name.is_some())
}

/// Original same nested ApplicationInfo public field.
/// # Safety
/// value is the original received ActivityInfo; output is writable uninitialized storage.
// API: F:android.content.pm.ComponentInfo#applicationInfo
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_application_info(value: *const Reference,
    output: *mut Reference) {
    output.write(activity_info::application_reference(
        (*(*value).as_ptr().cast::<Utf16ActivityInfo>()).original_application_info().clone()));
}

/// Same original PackageManager -> UserManager user-label API, including null.
/// # Safety
/// manager is its cached APM reference; text/receiver are synchronous loans.
// API: M:android.content.pm.PackageManager#getUserBadgedLabel(CharSequence,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_user_badged_label(manager: *const Reference,
    label: *const u16, length: usize, present: bool, user: i32, user_present: bool,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    complete((|| {
        let manager = &*(*manager).as_ptr().cast::<NativeContextPackageManager>();
        let label = manager.original_user_badged_label(text(label, length, present), user_present.then_some(user))?;
        let result = receive(context, label.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            label.as_ref().map_or(0, Vec::len), label.is_some());
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })())
}
/// Original unbadged-user result aliases the same nullable Drawable allocation.
/// # Safety
/// manager/icon are same-cohort API references; output initializes only if found.
// API: M:android.content.pm.PackageManager#getUserBadgedIcon(android.graphics.drawable.Drawable,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_user_badged_icon(manager: *const Reference,
    icon: *const Reference, user: i32, user_present: bool, output: *mut native_drawable_client::class_abi::DrawableValue,
    found: *mut bool) -> *mut c_void {
    complete((|| {
        let manager = &*(*manager).as_ptr().cast::<NativeContextPackageManager>();
        let icon = manager.original_user_badged_icon(icon.as_ref(), user_present.then_some(user))?;
        found.write(icon.is_some());
        if let Some(icon) = icon { output.write(native_drawable_client::class_abi::DrawableValue::from_owner(icon)); }
        Ok(())
    })())
}
