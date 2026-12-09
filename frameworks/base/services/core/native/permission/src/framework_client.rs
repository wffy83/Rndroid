// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Owner-specific Native Framework clients for the three Permission service names.

#[cfg(native_framework_libcore)]
use crate::native_appops_framework::permission_to_op_code;
#[cfg(not(native_framework_libcore))]
use native_appops_framework_client::permission_to_op_code;
#[cfg(not(native_framework_libcore))]
extern crate self as native_permission_framework_client;
#[cfg(not(native_framework_libcore))]
extern crate native_attribution_source_client;
#[cfg(not(native_framework_libcore))]
extern crate native_binder_proxy_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

mod canonical;
mod checker_binder;
pub use checker_binder::IPermissionChecker;
pub use canonical::{create_permission_checker_binder, create_permission_manager_binder};

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use std::ffi::c_void;
use binder::unstable_api::{new_spibinder, AIBinder};

type PermissionCheckResult = unsafe extern "C" fn(
    *mut c_void, i32, native_context_abi::StatusRef,
);
extern "C" {
    fn native_permission_framework_indicator_packages(context: *const native_context_abi::ContextStrings,
        emit: native_resources_read_abi::Strings, output: *mut c_void,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
}

/// Shared PermissionManager.getIndicatorExemptedPackages; does not look up permissionmgr.
pub fn indicator_exempted_packages(context: &native_context_abi::ContextStrings)
    -> Result<Vec<String>, native_resources_read_abi::ResourceReadError> {
    unsafe extern "C" fn emit(output: *mut c_void, bytes: *const u8, length: usize) {
        (*output.cast::<Vec<String>>()).push(std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(bytes, length)).to_owned());
    }
    let mut names = Vec::<String>::new();
    let mut error = None;
    let status = unsafe { native_permission_framework_indicator_packages(context, emit,
        (&mut names as *mut Vec<String>).cast(),
        &native_resources_read_abi::ReadFailure::receiver(&mut error)) };
    if status == 0 { Ok(names) }
    else { Err(error.expect("PermissionManager indicator query returned no Resources error")) }
}
extern "C" {
    fn native_activity_thread_get_permission_manager() -> *mut AIBinder;
    fn native_permission_framework_check_permission(permission: *const u8, length: usize,
        present: u8, pid: i32, uid: i32, callback: PermissionCheckResult, context: *mut c_void);
    fn native_permission_framework_check_package_name_permission(
        permission: *const u8, permission_length: usize, permission_present: u8,
        package: *const u8, package_length: usize, package_present: u8, user: i32,
        callback: PermissionCheckResult, context: *mut c_void);
    fn native_permission_framework_disable_cache();
    fn native_permission_framework_disable_package_name_cache();
}

unsafe extern "C" fn receive_permission_result(context: *mut c_void, value: i32,
        status: native_context_abi::StatusRef) {
        *context.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
}

/// PermissionManager.checkPermission, not PermissionManagerService.checkUidPermission.
/// The shared cache excludes pid from equality, but preserves it for the AMS recomputation.
pub fn check_permission(permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<i32> {
    let mut result: Option<binder::Result<i32>> = None;
    let bytes = permission.unwrap_or("").as_bytes();
    unsafe { native_permission_framework_check_permission(bytes.as_ptr(), bytes.len(),
        u8::from(permission.is_some()), pid, uid, receive_permission_result,
        (&mut result as *mut Option<binder::Result<i32>>).cast()) };
    result.unwrap_or_else(|| Err(binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_STATE, Some("PermissionManager result callback missing"))))
}

/// PermissionManager.checkPackageNamePermission. Negative users bypass the shared cache but
/// still reach the original Package/Permission call; null and empty names remain distinct.
pub fn check_package_name_permission(permission: Option<&str>, package: Option<&str>, user: i32)
    -> binder::Result<i32>
{
    let mut result: Option<binder::Result<i32>> = None;
    let permission_bytes = permission.unwrap_or("").as_bytes();
    let package_bytes = package.unwrap_or("").as_bytes();
    unsafe { native_permission_framework_check_package_name_permission(
        permission_bytes.as_ptr(), permission_bytes.len(), u8::from(permission.is_some()),
        package_bytes.as_ptr(), package_bytes.len(), u8::from(package.is_some()), user,
        receive_permission_result, (&mut result as *mut Option<binder::Result<i32>>).cast()) };
    result.unwrap_or_else(|| Err(binder::Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_STATE, Some("PermissionManager result callback missing"))))
}

/// Disables the original named permission cache for this process's loaded images.
pub fn disable_permission_cache() {
    unsafe { native_permission_framework_disable_cache() };
}

/// PermissionManager.disablePackageNamePermissionCache, independent of checkPermission.
pub fn disable_package_name_permission_cache() {
    unsafe { native_permission_framework_disable_package_name_cache() };
}

use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativeLegacyPermissionManager::INativeLegacyPermissionManager;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
pub use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::NativePermissionDefinition::NativePermissionDefinition;
pub use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::NativePermissionGroup::NativePermissionGroup;
pub use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::NativeSplitPermission::NativeSplitPermission;

/// ServiceManager name of the Native PermissionManager facade.
pub const PERMISSION_MANAGER_SERVICE: &str = "permissionmgr";
/// ServiceManager name of Android's permission-checker facade.
pub const PERMISSION_CHECKER_SERVICE: &str = "permission_checker";
/// ServiceManager name of the legacy PermissionManager facade.
pub const LEGACY_PERMISSION_SERVICE: &str = "legacy_permission";

// Raw typed client, not Context.getSystemService. Shared Framework ServiceManager owns bootstrap
// caching, proxy reference and lookup diagnostics; no private ServiceManager state belongs here.
// Keep absence separate from interface-conversion failure for CachedServiceFetcher construction.
fn find_interface<T: binder::FromIBinder + ?Sized>(name: &str)
    -> binder::Result<Option<binder::Strong<T>>>
{
    // Such a name cannot identify a registered service; never truncate it to another name.
    if name.as_bytes().contains(&0) { return Ok(None); }
    let Some(service) = native_framework_service_manager::get_service(name).ok().flatten() else {
        return Ok(None);
    };
    binder::FromIBinder::try_from(service).map(Some).map_err(binder::Status::from)
}

fn require_service<T>(service: Option<T>) -> binder::Result<T> {
    service.ok_or_else(|| binder::Status::from(binder::StatusCode::NAME_NOT_FOUND))
}

/// Synchronous client matching Android's Binder-thread call semantics.
#[derive(Clone)]
pub struct PermissionManagerClient {
    service: binder::Strong<dyn INativePermissionManager>,
}

impl PermissionManagerClient {
    /// Retains an already evaluated original service reference without another lookup.
    /// AppGlobals consumers keep their nullable result until their own dereference point.
    pub fn from_service(service: binder::Strong<dyn INativePermissionManager>) -> Self {
        Self { service }
    }

    /// Original PermissionManager catch boundary, preserving non-RemoteException failures.
    pub fn is_registered_attribution_source(&self,
        source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState)
        -> binder::Result<bool> {
        self.service.isRegisteredAttributionSource(source).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// ActivityThread's process-cached reference, distinct from the Context constructor lookup.
    pub fn activity_thread_service() -> binder::Result<Option<binder::Strong<dyn INativePermissionManager>>> {
        let Some(service) = (unsafe { new_spibinder(native_activity_thread_get_permission_manager()) }) else {
            return Ok(None);
        };
        binder::FromIBinder::try_from(service).map(Some).map_err(binder::Status::from)
    }

    /// Connects to the production `permissionmgr` service.
    pub fn connect() -> binder::Result<Self> {
        Self::connect_to(PERMISSION_MANAGER_SERVICE)
    }

    /// Connects to an explicitly named PermissionManager service.
    pub fn connect_to(name: &str) -> binder::Result<Self> {
        Ok(Self {
            service: require_service(find_interface::<dyn INativePermissionManager>(name)?)?,
        })
    }

    /// Non-waiting raw lookup. None denotes only a missing service, not a failed interface cast.
    /// Context's original fetcher must perform its own missing-service diagnostic and caching.
    pub fn find() -> binder::Result<Option<Self>> {
        find_interface::<dyn INativePermissionManager>(PERMISSION_MANAGER_SERVICE)
            .map(|service| service.map(|service| Self { service }))
    }

    /// Checks one permission against a complete Android UID.
    pub fn check_uid_permission(&self, uid: u32, permission_name: &str) -> binder::Result<bool> {
        let uid = i32::try_from(uid).map_err(|_| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Android UID exceeds signed Binder range"),
            )
        })?;
        Ok(self.service.r#checkUidPermission(uid, permission_name)? == 0)
    }

    /// Returns the visible definition of one permission, when present.
    pub fn permission_definition(
        &self,
        permission_name: &str,
        operation_package_name: &str,
    ) -> binder::Result<Option<NativePermissionDefinition>> {
        self.service
            .r#getPermissionDefinition(permission_name, operation_package_name)
    }

    /// Returns one visible flags=0 group. None is the Framework's NameNotFound outcome; Binder
    /// failures remain errors, so a caller must not cache them as missing permission metadata.
    pub fn permission_group(&self, group_name: &str)
        -> binder::Result<Option<NativePermissionGroup>>
    {
        self.service.r#getPermissionGroup(group_name)
    }

    /// Returns the connected PermissionManager Binder interface.
    pub fn service(&self) -> &binder::Strong<dyn INativePermissionManager> {
        &self.service
    }
}

/// Synchronous client for Android's `permission_checker` service.
#[derive(Clone)]
pub struct PermissionCheckerClient {
    service: binder::Strong<dyn IPermissionChecker>,
}

impl PermissionCheckerClient {
    /// Original PermissionChecker.checkOpForDataDelivery through this same cached
    /// manager, with the caller's unmodified source and nullable message.
    pub fn check_op_for_data_delivery(
        &self,
        op: i32,
        source: &crate::native_attribution_source_client::StateObject,
        message: Option<&str>,
    ) -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.service.check_op(op, source, message, true, false)
            .map_err(|error| {
                let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error };
                native_binder_death::failure::status_to_callback_failure(error)
            })
    }

    /// PermissionChecker's datasource delivery entry through this SAME cached
    /// PermissionCheckerManager. Context construction (service then PackageManager)
    /// has already happened; the original non-op fast path still calls that Context.
    /// This reached entry has null message, delivery=true, start=false and op=OP_NONE.
    pub fn check_permission_for_data_delivery_from_data_source(
        &self,
        permission: &str,
        source: &crate::native_attribution_source_client::StateObject,
        check_context: impl FnOnce(&str, i32, i32)
            -> Result<i32, native_handler_runtime::CallbackFailure>,
    ) -> Result<i32, native_handler_runtime::CallbackFailure> {
        // Original PermissionCheckerManager.checkPermission: the AppOps conversion
        // precedes both the fast Context check and the service try/catch.
        let op = permission_to_op_code(Some(permission))
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        if op == -1 {
            if let Some(next) = source.next.first() {
                return check_context(permission, next.pid, next.uid)
                    .map(|result| if result == 0 { 0 } else { 2 });
            }
        }
        self.service.check_permission(permission, source, None, true, false, true, -1)
            .map_err(|error| {
                let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error };
                native_binder_death::failure::status_to_callback_failure(error)
            })
    }

    /// Connects to the production `permission_checker` service.
    pub fn connect() -> binder::Result<Self> {
        require_service(Self::find()?)
    }

    /// Non-waiting raw lookup, retaining absence separately from Binder interface failures.
    pub fn find() -> binder::Result<Option<Self>> {
        find_interface::<dyn IPermissionChecker>(PERMISSION_CHECKER_SERVICE)
            .map(|service| service.map(|service| Self { service }))
    }

    /// Returns the connected permission-checker Binder interface.
    pub fn service(&self) -> &binder::Strong<dyn IPermissionChecker> {
        &self.service
    }
}

/// Synchronous client for Android's `legacy_permission` service.
#[derive(Clone)]
pub struct LegacyPermissionManagerClient {
    service: binder::Strong<dyn INativeLegacyPermissionManager>,
}

impl LegacyPermissionManagerClient {
    /// LegacyPermissionManager's original catch boundary, not a raw backend invocation.
    pub fn check_device_identifier_access(&self, package: Option<&str>, message: Option<&str>,
        feature: Option<&str>, pid: i32, uid: i32) -> binder::Result<i32> {
        self.service.checkDeviceIdentifierAccess(package, message, feature, pid, uid)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    /// Connects to the production `legacy_permission` service.
    pub fn connect() -> binder::Result<Self> {
        require_service(Self::find()?)
    }

    /// Non-waiting raw lookup for the Context-owned LegacyPermissionManager construction.
    pub fn find() -> binder::Result<Option<Self>> {
        find_interface::<dyn INativeLegacyPermissionManager>(LEGACY_PERMISSION_SERVICE)
            .map(|service| service.map(|service| Self { service }))
    }

    /// Returns the connected legacy PermissionManager Binder interface.
    pub fn service(&self) -> &binder::Strong<dyn INativeLegacyPermissionManager> {
        &self.service
    }
}
