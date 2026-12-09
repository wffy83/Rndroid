// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PMS's one published Binder. The original Property Parcelable body and
//! nullable UTF-16 protected-broadcast query are manual; existing Native methods
//! delegate to their same generated
//! dispatch and the same service object, without another Binder or registration.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use super::{NativePackageManagerService, INativePackageManager};
use super::{NativeActivityOptionIntent, NativeActivityOptionsSlice};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, StatusCode};
use native_framework::{native_binder_failure_sdk as failure_sdk, native_binder_death::proxy,
    native_framework_binder_dispatch_client::{Endpoint, Transaction},
    native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply},
    native_handler_runtime::CallbackFailure, native_package_uid_abi};
use std::{ffi::c_void, sync::Once};

pub(super) struct PackageManagerReceiver {
    pub(super) service: NativePackageManagerService,
}
impl Interface for PackageManagerReceiver {}
/// Original IInterface cap on the one PMS Binder. The resident receiver does
/// not retain this escaping strong cap, so this adds no Binder ownership cycle.
pub(super) struct DirectPackageInterface(pub(super) Binder<PackageManagerReceiver>);
impl Interface for DirectPackageInterface {
    fn as_binder(&self) -> binder::SpIBinder { self.0.as_binder() }
}
fn endpoint(code: u32) -> Endpoint {
    let (method_name, trace_name) = if code == native_package_uid_abi::IS_PROTECTED_BROADCAST {
        ("isProtectedBroadcast", "AIDL::java::IPackageManager::isProtectedBroadcast::server")
    } else if code == native_package_uid_abi::GET_APPLICATION_PROPERTY {
        ("getPropertyAsUser", "AIDL::java::IPackageManager::getPropertyAsUser::server")
    } else {
        ("queryProperty", "AIDL::java::IPackageManager::queryProperty::server")
    };
    Endpoint { binder_class: "com.android.server.pm.PackageManagerService$IPackageManagerImpl",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) }
}
// Callback registered on this original NDK class, invoked by its C++ transaction
// ingress before interface validation; not an owner-to-owner Rust C bridge.
// ABI-INTEROP: AIBinder_Class_define
extern "C" fn before_header(code: u32, _data: *const c_void, _reply: *mut c_void,
    flags: u32, _context: *mut c_void) -> *mut c_void {
    if code == native_package_uid_abi::QUERY_APPLICATION_PROPERTY
        || code == native_package_uid_abi::IS_PROTECTED_BROADCAST
        || code == native_package_uid_abi::GET_APPLICATION_PROPERTY {
        native_framework::native_framework_binder_dispatch_client::preopen(endpoint(code), flags)
    } else { std::ptr::null_mut() }
}
fn original_failure(mut dispatch: Transaction, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>, failure: CallbackFailure) -> Result<(), StatusCode> {
    let original = failure_sdk::callback_failure_local_exception(failure.clone());
    match dispatch.report_original_oneway_exception(&original, false) {
        Some(true) => { dispatch.finish(data, reply); return Ok(()); },
        Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
        None => {}
    }
    let result = unsafe { recovery::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result {
        Ok(result) => Ok(result),
        Err(failure) => unsafe { recovery::escape_original_sync_failure(
            dispatch.platform_session(), failure) },
    };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
impl Remotable for PackageManagerReceiver {
    fn get_descriptor() -> &'static str { native_package_uid_abi::DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original PMS class") }
    }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        self.service.dump(file, args)
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if code != native_package_uid_abi::QUERY_APPLICATION_PROPERTY
            && code != native_package_uid_abi::IS_PROTECTED_BROADCAST
            && code != native_package_uid_abi::GET_APPLICATION_PROPERTY {
            // Keep declare_binder_interface!'s original native wrapper policy,
            // as well as the same generated dispatch, on every existing slot.
            return match native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
                INativePackageManager::on_transact(&self.service, code, data, reply) {
                Err(StatusCode::UNEXPECTED_NULL) => reply.write(&binder::Status::new_exception(
                    binder::ExceptionCode::NULL_POINTER, None)),
                result => result,
            };
        }
        let mut dispatch = Transaction::enter(endpoint(code))?;
        let result = (|| -> Result<(), CallbackFailure> {
            let name = proxy::read_string16(data);
            if code == native_package_uid_abi::GET_APPLICATION_PROPERTY {
                let package = proxy::read_string16(data);
                let user = proxy::read_int(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let property = self.service.get_application_property(name.as_deref(), package.as_deref(), user)?;
                proxy::write_no_exception(reply).map_err(failure_sdk::status_to_callback_failure)?;
                proxy::write_int(reply, i32::from(property.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                return match property {
                    Some(property) => property.write_to_parcel(reply, 1),
                    None => Ok(()),
                };
            }
            native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
            if code == native_package_uid_abi::IS_PROTECTED_BROADCAST {
                let protected = self.service.authority.is_protected_broadcast_utf16(name.as_deref())
                    .map_err(|message| failure_sdk::status_to_callback_failure(
                        super::illegal_state(message)))?;
                proxy::write_no_exception(reply).map_err(failure_sdk::status_to_callback_failure)?;
                return proxy::write_int(reply, i32::from(protected))
                    .map_err(failure_sdk::status_to_callback_failure);
            }
            let properties = self.service.authority.query_application_property(name.as_deref())?;
            proxy::write_no_exception(reply).map_err(failure_sdk::status_to_callback_failure)?;
            proxy::write_int(reply, 1).map_err(failure_sdk::status_to_callback_failure)?;
            native_framework::native_package_manager_property::write_list_to_parcel(properties, reply, 1)
        })();
        if let Err(failure) = result { return original_failure(dispatch, data, reply, failure); }
        dispatch.finish(data, reply);
        Ok(())
    }
}

// Same direct local IInterface on the same Binder allocation. These mechanical
// delegates deliberately do not serialize results or enter Binder dispatch.
impl INativePackageManager for DirectPackageInterface {
    fn r#queryIntentActivityOptions(&self, caller_package: Option<&str>, caller_class: Option<&str>,
        specifics: Option<&[Option<NativeActivityOptionIntent>]>, query: &NativeActivityOptionIntent,
        flags: i64, user: i32) -> binder::Result<NativeActivityOptionsSlice> {
        self.0.service.r#queryIntentActivityOptions(caller_package, caller_class, specifics, query, flags, user)
    }
fn r#getInstallerPackageName(&self, package: &str) -> binder::Result<Option<String>> { self.0.service.r#getInstallerPackageName(package) }
fn r#getSplashScreenTheme(&self, package: &str, user: i32) -> binder::Result<Option<Vec<u16>>> { self.0.service.r#getSplashScreenTheme(package, user) }
fn r#querySearchActivities(&self, action: &str, package: Option<&str>, component_package: Option<&str>, component_class: Option<&str>, flags: i64, user: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeSearchActivity::NativeSearchActivity>> { self.0.service.r#querySearchActivities(action, package, component_package, component_class, flags, user) }
fn r#resolveActivityInfo(&self, action: Option<&str>, categories: &[String], data_uri: Option<&str>, resolved_type: Option<&str>, package: Option<&str>, component_package: Option<&str>, component_class: Option<&str>, intent_flags: i32, flags: i64, user: i32) -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeActivityInfo::NativeActivityInfo>> { self.0.service.r#resolveActivityInfo(action, categories, data_uri, resolved_type, package, component_package, component_class, intent_flags, flags, user) }
fn r#getActivityInfo(&self, package: &str, class: &str, flags: i64, user: i32) -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeActivityInfo::NativeActivityInfo>> { self.0.service.r#getActivityInfo(package, class, flags, user) }
fn r#getHomeActivities(&self) -> binder::Result<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeHomeActivities::NativeHomeActivities> { self.0.service.r#getHomeActivities() }
fn r#queryReceiverPackageNames(&self, action: Option<&str>, intent_flags: i32, flags: i64, user: i32) -> binder::Result<Vec<String>> { self.0.service.r#queryReceiverPackageNames(action, intent_flags, flags, user) }
fn r#isSafeMode(&self) -> binder::Result<bool> { self.0.service.r#isSafeMode() }
fn r#getInstalledPackageInfos(&self, flags: i64, user: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativePackageInfo::NativePackageInfo>> { self.0.service.r#getInstalledPackageInfos(flags, user) }
fn r#getPackageInfoOriginal(&self, package: Option<&[u16]>, flags: i64, user: i32) -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativePackageInfo::NativePackageInfo>> { self.0.service.r#getPackageInfoOriginal(package, flags, user) }
fn r#overrideLabelAndIcon(&self, package: Option<&str>, class: Option<&str>,
    label: Option<&[u16]>, icon: i32, user: i32) -> binder::Result<()> {
    self.0.service.r#overrideLabelAndIcon(package, class, label, icon, user)
}
fn r#restoreLabelAndIcon(&self, package: Option<&str>, class: Option<&str>, user: i32)
    -> binder::Result<()> { self.0.service.r#restoreLabelAndIcon(package, class, user) }
fn r#getPackageUidWithFlags(&self, package: Option<&str>, flags: i64, user: i32) -> binder::Result<i32> { self.0.service.r#getPackageUidWithFlags(package, flags, user) }
fn r#queryShortcutActivities(&self, package: &str, class: Option<&str>, main: bool, flags: i64, user: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeShortcutActivity::NativeShortcutActivity>> { self.0.service.r#queryShortcutActivities(package, class, main, flags, user) }
fn r#getShortcutActivityMetadata(&self, package: &str, class: &str, user: i32) -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeShortcutActivity::NativeShortcutActivity>> { self.0.service.r#getShortcutActivityMetadata(package, class, user) }
fn r#getAppStandbyBatteryStatsUid(&self, package: Option<&str>, user: i32) -> binder::Result<i32> { self.0.service.r#getAppStandbyBatteryStatsUid(package, user) }
fn r#getWellbeingPackageName(&self) -> binder::Result<Option<String>> { self.0.service.r#getWellbeingPackageName() }
fn r#getAppStandbyHeadlessCandidates(&self) -> binder::Result<Vec<String>> { self.0.service.r#getAppStandbyHeadlessCandidates() }
fn r#queryAppStandbySystemLauncherPackages(&self) -> binder::Result<Vec<String>> { self.0.service.r#queryAppStandbySystemLauncherPackages() }
fn r#queryAppContentProviders(&self, _arg_process: Option<&str>, _arg_uid: i32, _arg_flags: i64, _arg_metadata_key: Option<&str>) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_23_NativeProviderComponent>> { self.0.service.r#queryAppContentProviders(_arg_process, _arg_uid, _arg_flags, _arg_metadata_key) }
fn r#resolveAppContentProvider(&self, _arg_authority: Option<&str>, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_23_NativeProviderComponent>> { self.0.service.r#resolveAppContentProvider(_arg_authority, _arg_flags, _arg_user_id) }
fn r#getAppProviderInfo(&self, _arg_package_name: &str, _arg_class_name: &str, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_23_NativeProviderComponent>> { self.0.service.r#getAppProviderInfo(_arg_package_name, _arg_class_name, _arg_flags, _arg_user_id) }
fn r#getAppComponentEnabledSetting(&self, _arg_package_name: &str, _arg_class_name: &str, _arg_user_id: i32) -> binder::Result<i32> { self.0.service.r#getAppComponentEnabledSetting(_arg_package_name, _arg_class_name, _arg_user_id) }
fn r#getPackageUidForUser(&self, _arg_package_name: Option<&str>, _arg_user_id: i32) -> binder::Result<i32> { self.0.service.r#getPackageUidForUser(_arg_package_name, _arg_user_id) }
fn r#getSystemComponentEnabledSetting(&self, _arg_package_name: &str, _arg_class_name: &str, _arg_user_id: i32) -> binder::Result<i32> { self.0.service.r#getSystemComponentEnabledSetting(_arg_package_name, _arg_class_name, _arg_user_id) }
fn r#getApplicationInfo(&self, _arg_package_name: &str, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_21_NativeApplicationInfo>> { self.0.service.r#getApplicationInfo(_arg_package_name, _arg_flags, _arg_user_id) }
fn r#hasSha256SigningCertificate(&self, _arg_package_name: &str, _arg_certificate: &[u8]) -> binder::Result<bool> { self.0.service.r#hasSha256SigningCertificate(_arg_package_name, _arg_certificate) }
fn r#getPermissionControllerPackageName(&self) -> binder::Result<String> { self.0.service.r#getPermissionControllerPackageName() }
fn r#getPackageIdentity(&self, _arg_package_name: &str) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_21_NativePackageIdentity>> { self.0.service.r#getPackageIdentity(_arg_package_name) }
fn r#getPackagesForUid(&self, _arg_uid: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_21_NativePackageIdentity>> { self.0.service.r#getPackagesForUid(_arg_uid) }
fn r#getDeclaredPermissions(&self, _arg_package_name: &str, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_32_NativePackageDeclaredPermissions>> { self.0.service.r#getDeclaredPermissions(_arg_package_name, _arg_user_id) }
fn r#checkPermission(&self, _arg_permission_name: Option<&str>, _arg_package_name: Option<&str>, _arg_user_id: i32) -> binder::Result<i32> { self.0.service.r#checkPermission(_arg_permission_name, _arg_package_name, _arg_user_id) }
fn r#checkUidPermission(&self, _arg_permission_name: &str, _arg_uid: i32) -> binder::Result<i32> { self.0.service.r#checkUidPermission(_arg_permission_name, _arg_uid) }
fn r#getDefaultPermissionPackages(&self) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_30_NativeDefaultPermissionPackage>> { self.0.service.r#getDefaultPermissionPackages() }
fn r#getDefaultPermissionPackage(&self, _arg_package_name: &str) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_30_NativeDefaultPermissionPackage>> { self.0.service.r#getDefaultPermissionPackage(_arg_package_name) }
fn r#hasSystemFeature(&self, _arg_name: Option<&str>, _arg_version: i32) -> binder::Result<bool> { self.0.service.r#hasSystemFeature(_arg_name, _arg_version) }
fn r#getDefaultPermissionServicePackages(&self, _arg_action: &str, _arg_default_category: bool, _arg_user_id: i32) -> binder::Result<Vec<String>> { self.0.service.r#getDefaultPermissionServicePackages(_arg_action, _arg_default_category, _arg_user_id) }
fn r#resolveDefaultPermissionActivity(&self, _arg_action: &str, _arg_categories: &[String], _arg_data_uri: Option<&str>, _arg_mime_type: Option<&str>, _arg_package_name: Option<&str>, _arg_user_id: i32) -> binder::Result<Option<String>> { self.0.service.r#resolveDefaultPermissionActivity(_arg_action, _arg_categories, _arg_data_uri, _arg_mime_type, _arg_package_name, _arg_user_id) }
fn r#getDefaultPermissionProviderPackage(&self, _arg_authority: &str, _arg_user_id: i32) -> binder::Result<Option<String>> { self.0.service.r#getDefaultPermissionProviderPackage(_arg_authority, _arg_user_id) }
fn r#querySystemServiceComponents(&self, _arg_action: &str, _arg_package_name: Option<&[u16]>, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_22_NativeServiceComponent>> { self.0.service.r#querySystemServiceComponents(_arg_action, _arg_package_name, _arg_user_id) }
fn r#querySystemServiceComponentsWithExtraFlags(&self, _arg_action: &str, _arg_package_name: Option<&[u16]>, _arg_user_id: i32, _arg_extra_flags: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_22_NativeServiceComponent>> { self.0.service.r#querySystemServiceComponentsWithExtraFlags(_arg_action, _arg_package_name, _arg_user_id, _arg_extra_flags) }
fn r#getSystemServiceComponent(&self, _arg_package_name: &[u16], _arg_class_name: &[u16], _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_22_NativeServiceComponent>> { self.0.service.r#getSystemServiceComponent(_arg_package_name, _arg_class_name, _arg_user_id) }
fn r#getSystemServiceApplicationInfo(&self, _arg_package_name: &[u16], _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_28_NativeServiceApplicationInfo>> { self.0.service.r#getSystemServiceApplicationInfo(_arg_package_name, _arg_user_id) }
fn r#resolveAppOpsActivityRecognizerService(&self, _arg_package_name: &str) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_37_NativeAppOpsActivityRecognizerService>> { self.0.service.r#resolveAppOpsActivityRecognizerService(_arg_package_name) }
fn r#getStatsdUidMapPackages(&self, _arg_user_ids: &[i32]) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_23_NativeStatsdPackageInfo>> { self.0.service.r#getStatsdUidMapPackages(_arg_user_ids) }
fn r#getStatsdPackageInfo(&self, _arg_package_name: &str, _arg_uid: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_23_NativeStatsdPackageInfo>> { self.0.service.r#getStatsdPackageInfo(_arg_package_name, _arg_uid) }
fn r#getBinderCallsStatsTrustedPackages(&self) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_29_NativeBinderCallsStatsPackage>> { self.0.service.r#getBinderCallsStatsTrustedPackages() }
fn r#getPackageInfo(&self, _arg_package_name: Option<&str>, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_17_NativePackageInfo>> { self.0.service.r#getPackageInfo(_arg_package_name, _arg_flags, _arg_user_id) }
fn r#setComponentEnabledSetting(&self, _arg_package_name: &str, _arg_class_name: &str, _arg_new_state: i32, _arg_flags: i32, _arg_user_id: i32) -> binder::Result<()> { self.0.service.r#setComponentEnabledSetting(_arg_package_name, _arg_class_name, _arg_new_state, _arg_flags, _arg_user_id) }
fn r#getAttentionServicePackageName(&self) -> binder::Result<Option<String>> { self.0.service.r#getAttentionServicePackageName() }
fn r#getSystemCaptionsServicePackageName(&self) -> binder::Result<Option<String>> { self.0.service.r#getSystemCaptionsServicePackageName() }
fn r#queryAppBindingServiceComponents(&self, _arg_action: &str, _arg_package_name: &[u16], _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_22_NativeServiceComponent>> { self.0.service.r#queryAppBindingServiceComponents(_arg_action, _arg_package_name, _arg_user_id) }
fn r#getPackageNamesForUid(&self, _arg_uid: i32) -> binder::Result<Option<Vec<Option<String>>>> { self.0.service.r#getPackageNamesForUid(_arg_uid) }
fn r#getSdkSandboxPackageName(&self) -> binder::Result<Option<String>> { self.0.service.r#getSdkSandboxPackageName() }
fn r#querySystemKeyboardLayoutReceivers(&self) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_28_NativeKeyboardLayoutReceiver>> { self.0.service.r#querySystemKeyboardLayoutReceivers() }
fn r#getServicesSystemSharedLibraryPackageName(&self) -> binder::Result<Option<String>> { self.0.service.r#getServicesSystemSharedLibraryPackageName() }
fn r#getUsageInstalledPackagesAsUser(&self, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_31_NativeUsageInstalledPackageInfo>> { self.0.service.r#getUsageInstalledPackagesAsUser(_arg_user_id) }
fn r#getInstalledPackagePermissionsAsUser(&self, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_26_NativeInstalledPackageInfo>> { self.0.service.r#getInstalledPackagePermissionsAsUser(_arg_flags, _arg_user_id) }
fn r#getPackagesHoldingPermissions(&self, _arg_permissions: &[String], _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_26_NativeInstalledPackageInfo>> { self.0.service.r#getPackagesHoldingPermissions(_arg_permissions, _arg_flags, _arg_user_id) }
fn r#getServiceInfo(&self, _arg_package_name: &str, _arg_class_name: &str, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_24_NativeServiceResolveInfo>> { self.0.service.r#getServiceInfo(_arg_package_name, _arg_class_name, _arg_flags, _arg_user_id) }
fn r#getAppStandbyInstalledPackagesForSystemUser(&self) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_32_NativeAppStandbyInstalledPackage>> { self.0.service.r#getAppStandbyInstalledPackagesForSystemUser() }
fn r#getAppStandbyInstalledSystemApplications(&self) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_36_NativeAppStandbyInstalledApplication>> { self.0.service.r#getAppStandbyInstalledSystemApplications() }
fn r#queryNetworkStackServices(&self, _arg_context_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_34_NativeNetworkStackServiceCandidate>> { self.0.service.r#queryNetworkStackServices(_arg_context_user_id) }
fn r#querySyncAdapterServices(&self, _arg_user_id: i32, _arg_allow_instant: bool) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_24_NativeSyncAdapterService>> { self.0.service.r#querySyncAdapterServices(_arg_user_id, _arg_allow_instant) }
fn r#querySystemResourceActivities(&self, _arg_action: &str, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_22_NativeResourceActivity>> { self.0.service.r#querySystemResourceActivities(_arg_action, _arg_user_id) }
fn r#queryUpgradeSetupActivities(&self, flags: i64, user_id: i32) -> binder::Result<Vec<String>> { self.0.service.r#queryUpgradeSetupActivities(flags, user_id) }
fn r#getPackagePermissionsAsUser(&self, _arg_package_name: &str, _arg_user_id: i32) -> binder::Result<Option<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_26_NativeInstalledPackageInfo>> { self.0.service.r#getPackagePermissionsAsUser(_arg_package_name, _arg_user_id) }
fn r#getNameForUid(&self, _arg_uid: i32) -> binder::Result<Option<String>> { self.0.service.r#getNameForUid(_arg_uid) }
fn r#hasSystemUidErrors(&self) -> binder::Result<bool> { self.0.service.r#hasSystemUidErrors() }
fn r#resolveExplicitActivity(&self, _arg_package_name: &str, _arg_class_name: &str, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<String>> { self.0.service.r#resolveExplicitActivity(_arg_package_name, _arg_class_name, _arg_flags, _arg_user_id) }
fn r#resolveActivity(&self, _arg_action: Option<&str>, _arg_categories: &[String], _arg_data_uri: Option<&str>, _arg_resolved_type: Option<&str>, _arg_package_name: Option<&str>, _arg_component_package: Option<&str>, _arg_component_class: Option<&str>, _arg_intent_flags: i32, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Option<String>> { self.0.service.r#resolveActivity(_arg_action, _arg_categories, _arg_data_uri, _arg_resolved_type, _arg_package_name, _arg_component_package, _arg_component_class, _arg_intent_flags, _arg_flags, _arg_user_id) }
fn r#getApplicationBooleanProperty(&self, _arg_property_name: &str, _arg_package_name: &str, _arg_user_id: i32) -> binder::Result<i32> { self.0.service.r#getApplicationBooleanProperty(_arg_property_name, _arg_package_name, _arg_user_id) }
fn r#getPackageInstaller(&self) -> binder::Result<Option<binder::SpIBinder>> { self.0.service.r#getPackageInstaller() }
fn r#querySmsApplicationComponents(&self, _arg_action: &str, _arg_kind: i32, _arg_data_uri: Option<&str>, _arg_mime_type: Option<&str>, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_29_NativeSmsApplicationComponent>> { self.0.service.r#querySmsApplicationComponents(_arg_action, _arg_kind, _arg_data_uri, _arg_mime_type, _arg_flags, _arg_user_id) }
fn r#getHarmfulAppWarning(&self, _arg_package_name: &str, _arg_user_id: i32) -> binder::Result<Option<String>> { self.0.service.r#getHarmfulAppWarning(_arg_package_name, _arg_user_id) }
fn r#isPackageSuspendedForUser(&self, _arg_package_name: &str, _arg_user_id: i32) -> binder::Result<bool> { self.0.service.r#isPackageSuspendedForUser(_arg_package_name, _arg_user_id) }
fn r#setPackageStoppedState(&self, _arg_package_name: &str, _arg_stopped: bool, _arg_user_id: i32) -> binder::Result<()> { self.0.service.r#setPackageStoppedState(_arg_package_name, _arg_stopped, _arg_user_id) }
fn r#queryIntentServices(&self, _arg_action: Option<&str>, _arg_categories: &[String], _arg_data_uri: Option<&str>, _arg_resolved_type: Option<&str>, _arg_package_name: Option<&str>, _arg_component_package: Option<&str>, _arg_component_class: Option<&str>, _arg_intent_flags: i32, _arg_flags: i64, _arg_user_id: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::mangled::_3_com_7_android_6_server_2_pm_13_nativepackage_24_NativeServiceResolveInfo>> { self.0.service.r#queryIntentServices(_arg_action, _arg_categories, _arg_data_uri, _arg_resolved_type, _arg_package_name, _arg_component_package, _arg_component_class, _arg_intent_flags, _arg_flags, _arg_user_id) }
fn r#getApplicationEnabledSetting(&self, _arg_package_name: &str, _arg_user_id: i32) -> binder::Result<i32> { self.0.service.r#getApplicationEnabledSetting(_arg_package_name, _arg_user_id) }
fn r#setApplicationEnabledSetting(&self, _arg_package_name: &str, _arg_new_state: i32, _arg_flags: i32, _arg_user_id: i32, _arg_calling_package: Option<&str>) -> binder::Result<()> { self.0.service.r#setApplicationEnabledSetting(_arg_package_name, _arg_new_state, _arg_flags, _arg_user_id, _arg_calling_package) }
fn r#queryWidgetReceivers(&self, package: Option<&str>, component_package: Option<&str>,
    class: Option<&str>, flags: i64, user: i32) -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeReceiverResolveInfo::NativeReceiverResolveInfo>> {
    self.0.service.r#queryWidgetReceivers(package, component_package, class, flags, user)
}
fn r#getReceiverInfo(&self, package: &str, class: &str, flags: i64, user: i32) -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeReceiverResolveInfo::NativeReceiverResolveInfo>> { self.0.service.r#getReceiverInfo(package, class, flags, user) }
fn r#isInstantPackage(&self, package: &str, user: i32) -> binder::Result<bool> { self.0.service.r#isInstantPackage(package, user) }
fn r#getCanonicalPackageNames(&self, names: &[String]) -> binder::Result<Vec<String>> { self.0.service.r#getCanonicalPackageNames(names) }
}
