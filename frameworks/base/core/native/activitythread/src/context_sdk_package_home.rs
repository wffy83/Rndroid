// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original cached ApplicationPackageManager's ActivityInfo API result path.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[cfg(native_framework_libcore)]
use crate::native_package_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use super::intent_projection::{component, intent};
use super::super::{NativeContextPackageManager, system_service_registry::launcher_apps::activity_info};
use native_activity_info_config::{GeneratedActivityFields, Utf16ActivityInfo};
use native_application_info_client::{ApplicationInfo, GeneratedApplicationFields};
use std::sync::Arc;
fn result_reference(info:native_package_client::package_home::NativeActivityInfo)->Reference{
    crate::native_activity_info_query_owner::reference(crate::native_activity_info_query_owner::PackageQueryInfo::new(
        info.packageName.to_utf16_vec(),info.name.to_utf16_vec(),info.configChanges))
}

pub(in crate::native_context_impl) fn generated_activity_info(
    info: native_package_client::package_home::NativeActivityInfo,
) -> Utf16ActivityInfo {
    let package = info.packageName.to_utf16_vec();
    let application = Arc::new(ApplicationInfo::from_generated(
        info.applicationUid, info.applicationFlags, info.applicationCreateTimestamp,
        GeneratedApplicationFields {
            name: info.applicationName, package_name: package.clone(),
            private_flags: info.applicationPrivateFlags, target_sdk_version: info.targetSdkVersion,
            enabled: info.applicationEnabled, category: -1,
            label_resource_id: info.applicationLabelResourceId,
            non_localized_label: info.applicationNonLocalizedLabel,
            icon_resource_id: info.applicationIconResourceId, resources: info.applicationResources,
        },
    ));
    Utf16ActivityInfo::from_generated(application, GeneratedActivityFields {
        package, name: info.name.to_utf16_vec(), flags: info.flags,
        label_resource_id: info.labelResourceId, non_localized_label: info.nonLocalizedLabel,
        icon_resource_id: info.iconResourceId, enabled: info.enabled,
        exported: info.exported, direct_boot_aware: info.directBootAware,
    })
}
// API: M:android.content.pm.PackageManager#resolveActivity(android.content.Intent,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_resolve_activity_info(owner:*const c_void,
    value:*const Reference,flags:i64,out:*mut Reference,found:*mut bool)->*mut c_void{
    found.write(false);
    let result=(||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info=(*owner.cast::<super::super::NativeContextPackageManager>()).resolve_activity_info(&intent(value)?,flags)?;
        if let Some(info)=info{out.write(result_reference(info));found.write(true);}Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: M:android.content.pm.PackageManager#getActivityInfo(android.content.ComponentName,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_activity_info(owner:*const c_void,
    value:*const Reference,flags:i64,out:*mut Reference)->*mut c_void{
    let result=(||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value=component(value)?;
        match (*owner.cast::<super::super::NativeContextPackageManager>()).activity_info(&value,flags)?{
            Some(info)=>{out.write(result_reference(info));Ok(())},
            None=>{let message:Vec<u16>=value.to_string().to_utf16_vec();
                let result=crate::native_package_manager_name_not_found_exception_sdk_owner::native_package_manager_name_not_found_exception_sdk_new_message(
                    message.as_ptr(),message.len());Err(native_throwable_sdk::constructor_failure(result))},
        }
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Returns the received original ActivityInfo of the requested task user.
/// # Safety
/// The manager/component are live SDK loans and both outputs are writable.
// API: M:android.content.pm.IPackageManager#getActivityInfo(android.content.ComponentName,long,int)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_package_manager_task_activity_info(owner: *const c_void,
    value: *const Reference, user: i32, output: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| {
        present.write(false);
        let Some(value) = value.as_ref() else { return Ok(()); };
        let manager = &*owner.cast::<NativeContextPackageManager>();
        let Some(info) = manager.activity_info_for_task(&component(value)?, user)? else { return Ok(()); };
        output.write(activity_info::activity_reference(Arc::new(generated_activity_info(info))));
        present.write(true);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Loads the same ActivityInfo's label from its original PackageManager.
/// # Safety
/// The received references and callback loan are retained until return.
// API: M:android.content.pm.PackageItemInfo#loadLabel(android.content.pm.PackageManager)
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_load_label(owner: *const c_void,
    value: *const Reference, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void) -> *mut c_void {
    let result = (|| {
        let manager = &*owner.cast::<NativeContextPackageManager>();
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = activity_info::activity_from_reference(value)?;
        let text = activity_info::activity_label(manager, info)?;
        let result = receive(context, text.as_ref().map_or(std::ptr::null(), |units| units.as_ptr()),
            text.as_ref().map_or(0, |units| units.len()), text.is_some());
        if result.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(result)) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Loads the Drawable of the received ActivityInfo on the same PackageManager.
/// # Safety
/// References are live same-issuer objects and outputs are writable.
// API: M:android.content.pm.PackageItemInfo#loadIcon(android.content.pm.PackageManager)
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_load_icon(owner: *const c_void,
    value: *const Reference, output: *mut native_drawable_client::class_abi::DrawableValue, present: *mut bool) -> *mut c_void {
    let result = (|| {
        let manager = &*owner.cast::<NativeContextPackageManager>();
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let drawable = manager.generated_activity_icon(activity_info::activity_from_reference(value)?)?;
        present.write(drawable.is_some());
        if let Some(drawable) = drawable { output.write(native_drawable_client::class_abi::DrawableValue::from_owner(drawable)); }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// `value` is a live generated ActivityInfo reference, and `output` is writable.
// API: M:android.content.pm.ComponentInfo#getIconResource()
#[no_mangle]
pub unsafe extern "C" fn native_activity_info_sdk_icon_resource(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    let result = (|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = activity_info::activity_from_reference(value)?;
        let icon = info.declared_icon_resource_id();
        output.write(if icon != 0 { icon } else {
            info.original_application_info().generated_fields()
                .expect("generated ActivityInfo retains generated ApplicationInfo").icon_resource_id
        });
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
