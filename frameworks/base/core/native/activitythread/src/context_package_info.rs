// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original received PackageInfo objects, including each SAME nested
//! ApplicationInfo. Package lookup/filtering remains in PMS; these are Frame
//! API instances, not an APP copy of Package authority or an extra cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{NativeContextPackageManager, launcher_apps::activity_info};
use native_application_abi::Reference;
use native_application_info_client::ApplicationInfo;
use native_handler_runtime::CallbackFailure;
use crate::native_package_framework_cache::OriginalPackageInfo as ReceivedPackageInfo;
use std::{ffi::c_void, sync::Arc};

type ListReceiver = unsafe extern "C" fn(*mut c_void, *const Reference, usize) -> *mut c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
fn reference(value: Arc<ReceivedPackageInfo>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) }
}
// API: M:android.content.pm.PackageManager#getInstalledPackages(int)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ReceivedPackageInfo>()); }
// API: M:android.content.pm.PackageManager#getInstalledPackages(int)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ReceivedPackageInfo>())); }
fn remote(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(
        if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error })
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original getPackageInfo on the same shared PackageInfo cache, preserving
/// the cache's actual object on hits and its checked null-result exception.
/// # Safety
/// Nullable String units and manager are live through return; output receives
/// one owned canonical reference on success only.
// API: M:android.content.pm.PackageManager#getPackageInfo(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_package_info(manager: *const Reference,
    name:*const u16,length:usize,present:bool,flags:i32,output:*mut Reference)->*mut c_void {
    complete((|| {
        let manager=&*(*manager).as_ptr().cast::<NativeContextPackageManager>();
        let name=present.then(||if length==0{&[][..]}else{std::slice::from_raw_parts(name,length)});
        let value=crate::native_package_framework_cache::package_info_original_utf16(name,
            manager.context.user_id() as i32,i64::from(flags))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let value=value.ok_or_else(|| native_throwable_sdk::constructor_failure(
            crate::native_package_manager_name_not_found_exception_sdk_owner::
                native_package_manager_name_not_found_exception_sdk_new_message(
                    name.map_or(std::ptr::null(),<[u16]>::as_ptr),name.map_or(0,<[u16]>::len))))?;
        output.write(reference(value));
        Ok(())
    })())
}

/// Original Context-user getInstalledPackages(MATCH_UNINSTALLED_PACKAGES).
/// This flag requests no component details, so APM.updateFlagsForPackage has
/// no implicit-Direct-Boot callback and passes the exact flags unchanged.
/// # Safety
/// The canonical manager and synchronous list receiver remain live through return.
// API: M:android.content.pm.PackageManager#getInstalledPackages(int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_pm_installed_package_infos(manager: *const Reference,
    flags: i32, context: *mut c_void, receive: ListReceiver) -> *mut c_void {
    complete((|| {
        let manager = &*(*manager).as_ptr().cast::<NativeContextPackageManager>();
        let values = manager.fields.client.installed_package_infos(i64::from(flags),
            manager.context.user_id() as i32).map_err(remote)?;
        let references = values.into_iter().map(|value|
            reference(Arc::new(ReceivedPackageInfo::new(value)))).collect::<Vec<_>>();
        let result = receive(context, references.as_ptr(), references.len());
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })())
}
/// Original public PackageInfo.packageName field.
/// # Safety
/// value and its synchronous UTF-16 receiver are retained through return.
// API: F:android.content.pm.PackageInfo#packageName
#[no_mangle]
pub unsafe extern "C" fn native_package_info_sdk_package_name(value: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let name = (*(*value).as_ptr().cast::<ReceivedPackageInfo>()).packageName
        .to_utf16_vec();
    receive(context, name.as_ptr(), name.len(), true)
}
/// Original public low 32-bit versionCode field, not getLongVersionCode().
/// # Safety
/// value is a retained received PackageInfo of this Frame issuer.
// API: F:android.content.pm.PackageInfo#versionCode
#[no_mangle]
pub unsafe extern "C" fn native_package_info_sdk_version_code(value: *const Reference) -> i32 {
    (*(*value).as_ptr().cast::<ReceivedPackageInfo>()).versionCode as i32
}
/// Original public lastUpdateTime field.
/// # Safety
/// value is this issuer's live received PackageInfo.
// API: F:android.content.pm.PackageInfo#lastUpdateTime
#[no_mangle]
pub unsafe extern "C" fn native_package_info_sdk_last_update_time(value: *const Reference) -> i64 {
    (*(*value).as_ptr().cast::<ReceivedPackageInfo>()).lastUpdateTime
}
/// Original nullable public applicationInfo field, keeping the SAME allocation
/// on repeated reads. No ApplicationInfo or resources lookup is performed.
/// # Safety
/// output is written only when present becomes true; value is retained through return.
// API: F:android.content.pm.PackageInfo#applicationInfo
#[no_mangle]
pub unsafe extern "C" fn native_package_info_sdk_application_info(value: *const Reference,
    output: *mut Reference, present: *mut bool) {
    let application = &(*(*value).as_ptr().cast::<ReceivedPackageInfo>()).application;
    present.write(application.is_some());
    if let Some(application) = application {
        output.write(activity_info::application_reference(application.clone()));
    }
}

/// Original inherited loadLabel, with the receiver's actual generated fields
/// and nullable PackageManager at the original dereference positions.
/// # Safety
/// value/nullable manager are canonical borrowed API objects; text borrows only through receive.
// API: M:android.content.pm.PackageItemInfo#loadLabel(android.content.pm.PackageManager)
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_load_label(value:*const Reference,
    manager:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void{
    complete((||{
        let application=&*(*value).as_ptr().cast::<ApplicationInfo>();
        let manager=manager.as_ref().map(|manager|&*manager.as_ptr().cast::<NativeContextPackageManager>());
        let label=super::package_text::generated_application_label(manager,application)?;
        let result=receive(context,label.as_ref().map_or(std::ptr::null(),|label|label.as_ptr()),
            label.as_ref().map_or(0,|label|label.len()),label.is_some());
        if result.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(result))}
    })())
}
/// Original PackageItemInfo.loadIcon -> APM.loadItemIcon on this SAME
/// ApplicationInfo. Canonical Drawables keep their own original issuer/state.
/// # Safety
/// All references are live API loans; output is initialized only when present is true.
// API: M:android.content.pm.PackageItemInfo#loadIcon(android.content.pm.PackageManager)
#[no_mangle]
pub unsafe extern "C" fn native_application_info_sdk_load_icon(value:*const Reference,
    manager:*const Reference,output:*mut native_drawable_client::class_abi::DrawableValue,present:*mut bool)->*mut c_void{
    complete((||{
        let application=&*(*value).as_ptr().cast::<ApplicationInfo>();
        let manager=manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let icon=(*manager.as_ptr().cast::<NativeContextPackageManager>()).application_icon(application)?;
        present.write(icon.is_some());if let Some(icon)=icon{output.write(native_drawable_client::class_abi::DrawableValue::from_owner(icon));}Ok(())
    })())
}
