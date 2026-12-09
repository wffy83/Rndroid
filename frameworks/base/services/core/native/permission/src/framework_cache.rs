// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionManager.checkPermission: one process-wide cache, original AMS recomputation.

#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
use binder::{ExceptionCode, FromIBinder, Status, Strong};
use native_activity_manager_compat_aidl::aidl::android::app::IActivityManager::IActivityManager;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    INativePackageManager::INativePackageManager;
use property_cache::{PropertyInvalidatedCache, QueryError};
use once_cell::sync::Lazy;
use std::ffi::c_void;
use native_context_abi::StatusRef;
use std::sync::atomic::{AtomicBool, Ordering};

static CACHE: Lazy<PropertyInvalidatedCache> = Lazy::new(|| {
    PropertyInvalidatedCache::new("cache_key.package_info", "checkPermission", 2048)
        .expect("fixed Permission cache names contain no NUL")
});
static SHOULD_WARN_MISSING_AM: AtomicBool = AtomicBool::new(true);
static LAST_INDICATOR_UPDATE: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);
static INDICATOR_PACKAGES: Lazy<[std::sync::Mutex<Option<String>>; 6]> =
    Lazy::new(|| std::array::from_fn(|_| std::sync::Mutex::new(None)));
mod indicator_ids {
    include!(concat!(env!("OUT_DIR"), "/permission_indicator_resource_ids.rs"));
}

/// PermissionManager's original process-shared indicator cache. No mutex covers a Context
/// callback or the whole refresh: timestamp and each array assignment remain separate, including
/// partial state after getString throws and concurrent callers observing an ongoing refresh.
///
/// # Safety
/// Context, output and failure callbacks must remain valid for this synchronous call; callbacks
/// must not unwind, and borrowed strings/exception references must be retained before returning.
#[no_mangle]
pub unsafe extern "C" fn native_permission_framework_indicator_packages(
    context: *const native_context_abi::ContextStrings,
    emit: native_resources_read_abi::Strings, output: *mut c_void,
    failure: *const native_resources_read_abi::ReadFailure,
) -> i32 {
    use indicator_ids::*;
    let ids = [CONFIG_SYSTEMAMBIENTAUDIOINTELLIGENCE, CONFIG_SYSTEMUIINTELLIGENCE,
        CONFIG_SYSTEMAUDIOINTELLIGENCE, CONFIG_SYSTEMNOTIFICATIONINTELLIGENCE,
        CONFIG_SYSTEMTEXTINTELLIGENCE, CONFIG_SYSTEMVISUALINTELLIGENCE];
    let now = native_system_clock_client::elapsed_realtime();
    let last = LAST_INDICATOR_UPDATE.load(Ordering::Relaxed);
    if last == -1 || now.wrapping_sub(last) > 15000 {
        LAST_INDICATOR_UPDATE.store(now, Ordering::Relaxed);
        for (index, id) in ids.into_iter().enumerate() {
            match (*context).string(id) {
                Ok(value) => *INDICATOR_PACKAGES[index].lock().unwrap_or_else(|e| e.into_inner()) = Some(value),
                Err(error) => {
                    let code = if error.not_found { 1 } else { 2 };
                    ((*failure).report)((*failure).context, code, error.message.as_ptr(),
                        error.message.len(), error.original.as_ref().map_or(std::ptr::null(), |e| e));
                    return code;
                }
            }
        }
    }
    let mut names = vec!["android".to_owned()];
    for slot in INDICATOR_PACKAGES.iter() {
        if let Some(value) = slot.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            if !names.contains(&value) { names.push(value); }
        }
    }
    // ArraySet iterates signed String hash order, preserving insertion order on collisions.
    names.sort_by_key(|name| name.encode_utf16().fold(0_i32,
        |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))));
    for name in names { emit(output, name.as_ptr(), name.len()); }
    0
}
static PACKAGE_NAME_CACHE: Lazy<PropertyInvalidatedCache> = Lazy::new(|| {
    PropertyInvalidatedCache::new("cache_key.package_info", "checkPackageNamePermission", 16)
        .expect("fixed Permission cache names contain no NUL")
});

/// Original constructor action; does not disable the separate checkPermission cache.
#[no_mangle]
pub extern "C" fn native_permission_framework_disable_package_name_cache() {
    Lazy::force(&PACKAGE_NAME_CACHE);
    property_cache::disable_local("checkPackageNamePermission")
        .expect("fixed Permission cache name contains no NUL");
}

fn check_package(permission: Option<&str>, package: Option<&str>, user: i32)
    -> binder::Result<i32>
{
    // Original equality is (nullable permission, nullable package, user). Length-prefix each
    // non-null string so embedded NULs and adjacent strings cannot alias another query.
    let mut key = user.to_le_bytes().to_vec();
    for value in [permission, package] {
        key.push(u8::from(value.is_some()));
        if let Some(value) = value {
            key.extend_from_slice(&(value.len() as u64).to_le_bytes());
            key.extend_from_slice(value.as_bytes());
        }
    }
    match PACKAGE_NAME_CACHE.query(&key, user < 0, || -> binder::Result<Option<Vec<u8>>> {
        // PermissionManager uses ActivityThread.sPackageManager, not permissionmgr lookup or
        // the caller's ApplicationPackageManager.mPM. Keep the same Binder identity.
        let service = crate::native_activity_thread_package_manager::get_package_manager()
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ActivityThread PackageManager is null")))?;
        let service: Strong<dyn INativePackageManager> = native_package_uid_abi::from_original_binder(service)?;
        service.r#checkPermission(permission, package, user)
            .map(|value| Some(value.to_le_bytes().to_vec()))
    }) {
        Ok(Some(value)) if value.len() == 4 => Ok(i32::from_le_bytes(value.try_into().unwrap())),
        Err(QueryError::Recompute(error)) => Err(error),
        _ => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("PermissionManager package-name cache result protocol failed"))),
    }
}

fn check_uncached(permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<i32> {
    let Some(service) = crate::native_activity_manager_framework_client::get_service()? else {
        let app_id = uid % 100_000;
        let permission = permission.unwrap_or("null");
        if matches!(app_id, 0 | 1000) {
            // Original volatile check/store, not compare-exchange: concurrent misses can warn.
            if SHOULD_WARN_MISSING_AM.load(Ordering::SeqCst) {
                crate::native_log_output::warning(crate::native_log_output::SYSTEM, "android.permission.PermissionManager",
                    &format!("Missing ActivityManager; assuming {uid} holds {permission}"));
                SHOULD_WARN_MISSING_AM.store(false, Ordering::SeqCst);
            }
            return Ok(0);
        }
        crate::native_log_output::warning(crate::native_log_output::SYSTEM, "android.permission.PermissionManager",
            &format!("Missing ActivityManager; assuming {uid} does not hold {permission}"));
        return Ok(-1);
    };
    SHOULD_WARN_MISSING_AM.store(true, Ordering::SeqCst);
    let service: Strong<dyn IActivityManager> = FromIBinder::try_from(service)?;
    service.r#checkPermission(permission, pid, uid).map_err(|error|
        if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error })
}

fn check(permission: Option<&str>, pid: i32, uid: i32) -> binder::Result<i32> {
    // PermissionQuery equality excludes pid. Preserve null versus empty permission names.
    let mut key = uid.to_le_bytes().to_vec();
    key.push(u8::from(permission.is_some()));
    if let Some(permission) = permission { key.extend_from_slice(permission.as_bytes()); }
    match CACHE.query(&key, false, || {
        check_uncached(permission, pid, uid).map(|value| Some(value.to_le_bytes().to_vec()))
    }) {
        Ok(Some(value)) if value.len() == 4 => Ok(i32::from_le_bytes(value.try_into().unwrap())),
        Err(QueryError::Recompute(error)) => Err(error),
        _ => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("PermissionManager cache result protocol failed"))),
    }
}

/// Borrowed original status; consumers retain its exception lease before this callback returns.
pub type ResultCallback = unsafe extern "C" fn(*mut c_void, i32, StatusRef);

/// Original PermissionManager.checkPackageNamePermission with its separate shared cache.
/// # Safety
/// Present strings must be valid UTF-8 buffers for the call; zero lengths permit null pointers.
/// Callback/context must be valid and must not unwind or retain borrowed status messages.
#[no_mangle]
pub unsafe extern "C" fn native_permission_framework_check_package_name_permission(
    permission: *const u8, permission_length: usize, permission_present: u8,
    package: *const u8, package_length: usize, package_present: u8, user: i32,
    callback: ResultCallback, context: *mut c_void,
) {
    let permission = if permission_present == 0 { None } else {
        let bytes = if permission_length == 0 { &[] }
            else { std::slice::from_raw_parts(permission, permission_length) };
        Some(std::str::from_utf8_unchecked(bytes))
    };
    let package = if package_present == 0 { None } else {
        let bytes = if package_length == 0 { &[] }
            else { std::slice::from_raw_parts(package, package_length) };
        Some(std::str::from_utf8_unchecked(bytes))
    };
    match check_package(permission, package, user) {
        Ok(value) => callback(context, value, StatusRef::OK),
        Err(status) => callback(context, 0, StatusRef::borrow(&status)),
    }
}

/// Executes the original cached PermissionManager query synchronously under the caller identity.
/// # Safety
/// Non-null permission bytes must be valid UTF-8 for the call. Callback/context must remain
/// valid, must not unwind, and must not retain the borrowed status message.
#[no_mangle]
pub unsafe extern "C" fn native_permission_framework_check_permission(
    permission: *const u8, length: usize, present: u8, pid: i32, uid: i32,
    callback: ResultCallback, context: *mut c_void,
) {
    let permission = if present == 0 { None } else {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(permission, length) };
        Some(std::str::from_utf8_unchecked(bytes))
    };
    match check(permission, pid, uid) {
        Ok(value) => callback(context, value, StatusRef::OK),
        Err(status) => callback(context, 0, StatusRef::borrow(&status)),
    }
}

/// Disables all checkPermission instances by the original cache name in the shared owner.
#[no_mangle]
pub extern "C" fn native_permission_framework_disable_cache() {
    // disablePermissionCache references the static cache before disableLocal in the original.
    Lazy::force(&CACHE);
    property_cache::disable_local("checkPermission")
        .expect("fixed Permission cache name contains no NUL");
}
