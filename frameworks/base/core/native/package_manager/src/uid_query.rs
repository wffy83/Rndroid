// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ApplicationPackageManager.GetPackagesForUidResult's one shared process cache.
use super::*;
use native_package_uid_abi::{from_original_binder, local_interface};
#[cfg(not(native_framework_libcore))]
use native_package_uid_abi::{Complete, StatusRef};

static PACKAGES_FOR_UID: Lazy<PropertyInvalidatedCache> = Lazy::new(||
    PropertyInvalidatedCache::register(PACKAGES_FOR_UID_PROPERTY, PACKAGES_FOR_UID_PROPERTY, 32));
pub(super) fn initialize() { Lazy::force(&PACKAGES_FOR_UID); }

/// ActivityManager.checkUidPermission calls AppGlobals' retained PackageManager. For the
/// system-server local Binder this uses the same Package owner table without an extra transact;
/// a remote proxy performs the existing owner-specific Binder transaction at this call site.
pub fn check_uid_permission(permission: &str, uid: i32) -> binder::Result<bool> {
    let service = crate::native_activity_thread_package_manager::get_package_manager()
        .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("ActivityThread PackageManager is null")))?;
    if let Some(local) = local_interface(&service) {
        return local.r#checkUidPermission(permission, uid).map(|value| value == 0);
    }
    let result = if !service.is_remote() {
        Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Package local UID-permission table is absent")))
    } else {
        from_original_binder(service)?.r#checkUidPermission(permission, uid)
    };
    result.map(|value| value == 0).map_err(|error| {
        if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error }
    })
}

/// Process-local ActivityManager Framework call into the same PackageManager cache DSO.
/// It is made at `UidRecord.updateHasInternetPermission`, never pre-fetched by the host.
/// # Safety
/// The UTF-8 name and output callback remain valid until this synchronous call returns.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_package_framework_check_uid_permission(
    permission: *const u8, length: usize, uid: i32, complete: Complete, output: *mut c_void,
) {
    let result = (|| -> binder::Result<Vec<u8>> {
        let bytes = if permission.is_null() {
            return Err(Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("permission name is null")));
        } else { std::slice::from_raw_parts(permission, length) };
        let permission = std::str::from_utf8(bytes).map_err(|_| Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some("permission name is not UTF-8")))?;
        let granted = check_uid_permission(permission, uid)?;
        let mut parcel = Parcel::new();
        parcel.write(&granted).map_err(Status::from)?;
        parcel.marshal().map_err(Status::from)
    })();
    match result {
        Ok(bytes) => complete(output, StatusRef::OK, bytes.as_ptr(), bytes.len()),
        Err(error) => complete(output, StatusRef::borrow(&error), std::ptr::null(), 0),
    }
}

fn rethrow_package_error(error: Status) -> Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else {
        error
    }
}

/// Original ApplicationPackageManager.getPackageUidAsUser with flags=0.
pub fn package_uid_for_user(service: binder::SpIBinder, package: Option<&str>, user: i32)
    -> binder::Result<Option<i32>> {
    let result = if let Some(local) = local_interface(&service) {
        local.getPackageUidForUser(package, user)
    } else if !service.is_remote() {
        Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Package local UID query table is absent")))
    } else {
        from_original_binder(service).map_err(Status::from)
            .and_then(|service| service.getPackageUidForUser(package, user))
    };
    result.map(|uid| (uid >= 0).then_some(uid)).map_err(rethrow_package_error)
}

/// ApplicationPackageManager's uncached sandbox-package lookup through its retained mPM.
pub fn sdk_sandbox_package_name(service: binder::SpIBinder) -> binder::Result<Option<String>> {
    let result = if let Some(local) = local_interface(&service) {
        local.getSdkSandboxPackageName()
    } else if !service.is_remote() {
        Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Package local query table is absent")))
    } else {
        from_original_binder(service).map_err(Status::from)
            .and_then(|service| service.getSdkSandboxPackageName())
    };
    result.map_err(rethrow_package_error)
}

fn recompute(uid: i32) -> binder::Result<Vec<u8>> {
    // Original recompute uses ActivityThread's process PM, not the instance's mPM.
    let service = crate::native_activity_thread_package_manager::get_package_manager()
        .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("ActivityThread PackageManager is null")))?;
    let names = if let Some(local) = local_interface(&service) {
        local.getPackageNamesForUid(uid)?
    } else {
        if !service.is_remote() {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Package local UID query table is absent")));
        }
        from_original_binder(service)?.getPackageNamesForUid(uid).map_err(rethrow_package_error)?
    };
    let mut parcel = Parcel::new();
    parcel.write(&names)?;
    Ok(parcel.marshal()?)
}
/// Original shared ApplicationPackageManager UID cache. Null remains a cached result.
pub fn cached_package_names_for_uid(uid: i32) -> binder::Result<Option<Vec<String>>> {
    let bytes = match PACKAGES_FOR_UID.query(&uid.to_le_bytes(), false,
        || recompute(uid).map(Some)) {
        Ok(Some(bytes)) => bytes,
        Err(QueryError::Recompute(error)) => return Err(error),
        _ => return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("Package UID wrapper cache result protocol failed"))),
    };
    Parcel::unmarshal(&bytes)?.read().map_err(Status::from)
}
