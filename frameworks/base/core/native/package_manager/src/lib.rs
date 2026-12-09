// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackageManager.java
// Copyright (C) 2006 The Android Open Source Project

//! PackageManager/ ApplicationPackageManager's shared Framework caches.
//! Each original process cache belongs here; Package state remains behind its Binder.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::AsNative;
use binder::{ExceptionCode, Status, Strong};
use binder::binder_impl::{Deserialize, Parcel};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    INativePackageManager::INativePackageManager;
use crate::native_property_invalidated_cache::{self as cache, AutoCorker, PropertyInvalidatedCache, QueryError};
use crate::native_system_properties_write::Error as PropertyWriteError;
use once_cell::sync::Lazy;
use std::ffi::{c_char, c_void, CStr};
use std::sync::Arc;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    {NativeApplicationInfo::NativeApplicationInfo,
        NativeDefaultPermissionPackage::NativeDefaultPermissionPackage,
        NativePackageDeclaredPermissions::NativePackageDeclaredPermissions,
        NativePackageInfo::NativePackageInfo};
#[cfg(target_os = "android")]
mod package_info;
#[cfg(target_os = "android")]
pub use package_info::OriginalPackageInfo;
#[cfg(not(target_os = "android"))]
/// Existing native-host value projection; no Android received-object module is loaded there.
pub type OriginalPackageInfo = NativePackageInfo;
fn received_package_info(value: NativePackageInfo) -> Arc<OriginalPackageInfo> {
    #[cfg(target_os = "android")]
    { Arc::new(OriginalPackageInfo::new(value)) }
    #[cfg(not(target_os = "android"))]
    { Arc::new(value) }
}
mod uid_query;
pub use uid_query::{cached_package_names_for_uid, package_uid_for_user, sdk_sandbox_package_name};
mod home_api;
/// Original RegisteredServicesCache implementation shared by Account and Sync specializations.
pub mod registered_services_cache;
pub use uid_query::check_uid_permission;

const PACKAGE_INFO_PROPERTY: &CStr = c"cache_key.package_info";
const SYSTEM_FEATURES_PROPERTY: &CStr = c"cache_key.has_system_feature";
const PACKAGES_FOR_UID_PROPERTY: &CStr = c"cache_key.get_packages_for_uid";

static PACKAGE_INFO: Lazy<PropertyInvalidatedCache> = Lazy::new(||
    PropertyInvalidatedCache::register(PACKAGE_INFO_PROPERTY, c"getPackageInfo", 64));
static APPLICATION_INFO: Lazy<PropertyInvalidatedCache> = Lazy::new(||
    PropertyInvalidatedCache::register(PACKAGE_INFO_PROPERTY, c"getApplicationInfo", 32));
static CACHE_AUTO_CORKER: Lazy<Arc<AutoCorker>> = Lazy::new(||
    AutoCorker::new(PACKAGE_INFO_PROPERTY, 50));

// The original two-argument constructor uses the property as the cache name.
static SYSTEM_FEATURES: Lazy<PropertyInvalidatedCache> = Lazy::new(||
    PropertyInvalidatedCache::register(SYSTEM_FEATURES_PROPERTY, SYSTEM_FEATURES_PROPERTY, 256));

fn system_feature(name: Option<&str>, version: i32) -> binder::Result<Option<Vec<u8>>> {
    let mut key = version.to_le_bytes().to_vec();
    key.push(u8::from(name.is_some()));
    if let Some(name) = name { key.extend_from_slice(name.as_bytes()); }
    match SYSTEM_FEATURES.query(&key, false, || -> binder::Result<Option<Vec<u8>>> {
        let service = crate::native_activity_thread_package_manager::get_package_manager()
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ActivityThread PackageManager is null")))?;
        let service: Strong<dyn INativePackageManager> = native_package_uid_abi::from_original_binder(service)?;
        let mut parcel = Parcel::new();
        parcel.write(&service.hasSystemFeature(name, version)?)?;
        Ok(Some(parcel.marshal()?))
    }) {
        Ok(value) => Ok(value),
        Err(QueryError::Recompute(error)) => Err(error),
        Err(QueryError::Protocol(_)) => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("System feature cache result protocol failed"))),
    }
}

/// PackageManager's shared ApplicationInfo projection for the original flags and user.
pub(crate) fn application_info(package: &str, flags: i64, user: i32)
    -> binder::Result<Option<NativeApplicationInfo>> {
    let mut key = flags.to_le_bytes().to_vec();
    key.extend_from_slice(&user.to_le_bytes());
    key.push(1);
    key.extend_from_slice(package.as_bytes());
    let result = APPLICATION_INFO.query(&key, false, || -> binder::Result<Option<Vec<u8>>> {
        let service = crate::native_activity_thread_package_manager::get_package_manager()
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ActivityThread PackageManager is null")))?;
        let service: Strong<dyn INativePackageManager> = native_package_uid_abi::from_original_binder(service)?;
        service.getApplicationInfo(package, flags, user)?.map(|info| {
            let mut parcel = Parcel::new();
            parcel.write(&info)?;
            parcel.marshal()
        }).transpose().map_err(Status::from)
    });
    let value = match result {
        Ok(value) => Ok(value),
        Err(QueryError::Recompute(error)) => Err(rethrow_cached_fact_failure(error)),
        Err(QueryError::Protocol(_)) => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("ApplicationInfo cache result protocol failed"))),
    }?;
    decode_cached_value(value)
}

/// Signature(String)'s original ASCII hex decoder.
pub(crate) fn parse_signature(text: &str) -> binder::Result<Vec<u8>> {
    let input = text.as_bytes();
    let invalid = |message: String| Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message));
    if input.len() % 2 != 0 {
        return Err(invalid(format!("text size {} is not even", input.len())));
    }
    let digit = |byte: u8| -> binder::Result<u8> {
        match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            b'A'..=b'F' => Ok(byte - b'A' + 10),
            _ => Err(invalid(format!("Invalid character {} in hex string", byte as i8))),
        }
    };
    let mut signature = Vec::with_capacity(input.len() / 2);
    for pair in input.chunks_exact(2) {
        signature.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Ok(signature)
}

pub(crate) fn has_system_feature(name: Option<&str>, version: i32) -> binder::Result<bool> {
    decode_cached_value(system_feature(name, version).map_err(project_package_status)?)?
        .ok_or_else(|| Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("Null System feature cache result")))
}

/// Original ApplicationPackageManager cache property invalidation.
pub fn invalidate_system_feature_cache() -> Result<(), PropertyWriteError> {
    cache::invalidate(SYSTEM_FEATURES_PROPERTY)
}

/// Disable the original named cache in this process, including future instances.
pub fn disable_system_feature_cache() {
    Lazy::force(&SYSTEM_FEATURES);
    cache::disable_cache_by_name(SYSTEM_FEATURES_PROPERTY);
}

/// PackageManager.invalidatePackageInfoCache with the legacy service diagnostic.
pub fn invalidate_package_info_cache() -> Result<(), String> {
    CACHE_AUTO_CORKER.auto_cork()
        .map_err(|error| format!("PackageInfo cache invalidation failed: {}", error.legacy_code()))
}

/// The same AutoCorker with the original property or Handler failure retained.
pub fn invalidate_package_info_cache_original()
    -> Result<(), native_handler_runtime::CallbackFailure> {
    CACHE_AUTO_CORKER.auto_cork().map_err(cache::Failure::into_callback_failure)
}

/// Explicit PackageManager interval sharing the original AutoCorker's cork count.
pub fn cork_package_info_cache() -> Result<(), i32> {
    cache::cork_status(PACKAGE_INFO_PROPERTY)
}

/// Final matching uncork invalidates through the original property owner.
pub fn uncork_package_info_cache() -> Result<(), i32> {
    cache::uncork_status(PACKAGE_INFO_PROPERTY)
}

extern "C" {
    fn AStatus_getMessage(status: *const c_void) -> *const c_char;
}

/// ApplicationPackageManager's original cached PackageInfo object, shared with its
/// actual Context/SDK reader. Null name is distinct from empty in the original query key.
/// The result is this cache entry's Arc, never a second frontend allocation or query.
pub fn package_info_original(package: Option<&str>, user: i32, flags: i64)
    -> binder::Result<Option<Arc<OriginalPackageInfo>>> {
    let mut key = flags.to_le_bytes().to_vec();
    key.extend_from_slice(&user.to_le_bytes());
    key.push(u8::from(package.is_some()));
    if let Some(package) = package { key.extend_from_slice(package.as_bytes()); }
    // PACKAGE_INFO owns this handle and its same original PackageInfo allocation.
    // Original misses recompute outside the cache lock; concurrent misses are not serialized.
    let result = PACKAGE_INFO.query_object(&key, false, || {
            let service = crate::native_activity_thread_package_manager::get_package_manager()
                .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                    Some("ActivityThread PackageManager is null")))?;
            let service: Strong<dyn INativePackageManager> =
                native_package_uid_abi::from_original_binder(service)?;
            let value = if matches!(flags, 0 | 0x2000) {
                let units = package.map(|package| package.to_utf16_vec());
                service.getPackageInfoOriginal(units.as_deref(), flags, user)
            } else { service.getPackageInfo(package, flags, user) };
            value.map(|value| value.map(received_package_info))
        });
    result.map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error })
}

/// Same PackageInfoQuery/cache for the Android String input. Valid scalar names
/// share EXACTLY the existing key and result; unpaired UTF-16 keeps its own
/// lossless original name rather than being converted to a different package.
#[cfg(target_os = "android")]
pub fn package_info_original_utf16(package: Option<&[u16]>, user: i32, flags: i64)
    -> binder::Result<Option<Arc<OriginalPackageInfo>>> {
    let Some(package) = package else { return package_info_original(None, user, flags); };
    if let Ok(scalar) = String::from_utf16(package) {
        return package_info_original(Some(&scalar), user, flags);
    }
    let mut key=flags.to_le_bytes().to_vec();
    key.extend_from_slice(&user.to_le_bytes()); key.extend_from_slice(&[1,255]);
    // 255 cannot start an existing valid UTF-8 key. No valid-name alias or
    // nullable-name collision is introduced by this native key representation.
    for unit in package { key.extend_from_slice(&unit.to_le_bytes()); }
    let result = PACKAGE_INFO.query_object(&key, false, || {
            let service=crate::native_activity_thread_package_manager::get_package_manager()
                .ok_or_else(||Status::new_exception_str(ExceptionCode::NULL_POINTER,
                    Some("ActivityThread PackageManager is null")))?;
            let service:Strong<dyn INativePackageManager>=native_package_uid_abi::from_original_binder(service)?;
            service.getPackageInfoOriginal(Some(package),flags,user)
                .map(|value|value.map(received_package_info))
        });
    result.map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else {error})
}

fn package_info(package: &str, user: i32, flags: i64) -> binder::Result<Option<Vec<u8>>> {
    if !matches!(flags, 0x2000_b000 | 0x1000) {
        // These existing internal consumers inspect only version/system/metadata values.
        // Marshal the same cached object; the opaque API reader above keeps its identity.
        return package_info_original(Some(package), user, flags)?.map(|info| {
            let mut parcel = Parcel::new();
            #[cfg(target_os = "android")]
            parcel.write(&info.parcel_value())?;
            #[cfg(not(target_os = "android"))]
            parcel.write(info.as_ref())?;
            parcel.marshal().map_err(Status::from)
        }).transpose();
    }
    // PackageInfoQuery equality includes flags even if they do not affect the projection.
    // GET_PERMISSIONS alone does not enter APM.updateFlagsForPackage's component branch.
    let mut key = flags.to_le_bytes().to_vec();
    key.extend_from_slice(&user.to_le_bytes());
    key.push(1); // Non-null package; keep the original null/empty distinction in the key format.
    key.extend_from_slice(package.as_bytes());
    match PACKAGE_INFO.query(&key, false, || -> binder::Result<Option<Vec<u8>>> {
        // PM.getPackageInfoAsUserUncached uses ActivityThread's field, not an APM object's mPM.
        let service = crate::native_activity_thread_package_manager::get_package_manager()
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("ActivityThread PackageManager is null")))?;
        let service: Strong<dyn INativePackageManager> = native_package_uid_abi::from_original_binder(service)?;
        // Only strings/flags/nulls: use the mature Parcel encoding, not a new persistent format.
        let mut parcel = Parcel::new();
        if flags == 0x2000_b000 {
            let Some(info) = service.getDefaultPermissionPackage(package)? else { return Ok(None); };
            parcel.write(&info)?;
        } else if flags == 0x1000 {
            let Some(info) = service.getDeclaredPermissions(package, user)? else { return Ok(None); };
            parcel.write(&info)?;
        } else {
            let Some(info) = service.getPackageInfo(Some(package), flags, user)? else { return Ok(None); };
            parcel.write(&info)?;
        }
        Ok(Some(parcel.marshal()?))
    }) {
        Ok(value) => Ok(value),
        Err(QueryError::Recompute(error)) => Err(error),
        Err(QueryError::Protocol(_)) => Err(Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("PackageManager cache result protocol failed"))),
    }
}

/// PackageInfo facts retain the original cache key, decode, and remote-exception projection.
pub(crate) fn package_info_facts(package: &str, user: i32, flags: i64)
    -> binder::Result<Option<NativePackageInfo>> {
    decode_cached_value(package_info(package, user, flags).map_err(rethrow_cached_fact_failure)?)
}

pub(crate) fn declared_permissions(package: &str, user: i32)
    -> binder::Result<Option<NativePackageDeclaredPermissions>> {
    decode_cached_value(package_info(package, user, 0x1000).map_err(project_package_status)?)
}

pub(crate) fn default_permission_package(package: &str)
    -> binder::Result<Option<NativeDefaultPermissionPackage>> {
    decode_cached_value(package_info(package, 0, 0x2000_b000).map_err(project_package_status)?)
}

fn decode_cached_value<T: Deserialize>(value: Option<Vec<u8>>) -> binder::Result<Option<T>> {
    value.map(|bytes| Parcel::unmarshal(&bytes).and_then(|parcel| parcel.read()).map_err(Status::from))
        .transpose()
}

fn rethrow_cached_fact_failure(error: Status) -> Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else {
        error
    }
}

// These legacy scalar/projection readers expose only the original exception class,
// message, and transport/service code. The fact readers above preserve the full status.
fn project_package_status(status: Status) -> Status {
    let message = unsafe { CStr::from_ptr(AStatus_getMessage(status.as_native().cast())) };
    match status.exception_code() {
        ExceptionCode::TRANSACTION_FAILED => Status::from(status.transaction_error()),
        ExceptionCode::SERVICE_SPECIFIC =>
            Status::new_service_specific_error(status.service_specific_error(), Some(message)),
        exception @ (ExceptionCode::SECURITY | ExceptionCode::BAD_PARCELABLE
            | ExceptionCode::ILLEGAL_ARGUMENT | ExceptionCode::NULL_POINTER
            | ExceptionCode::ILLEGAL_STATE | ExceptionCode::NETWORK_MAIN_THREAD
            | ExceptionCode::UNSUPPORTED_OPERATION | ExceptionCode::PARCELABLE) =>
            Status::new_exception(exception, Some(message)),
        _ => Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
            Some("Unknown PackageManager C exception code")),
    }
}

/// PackageManager.disablePackageInfoCache affects the original named cache in this process.
pub fn disable_package_info_cache() {
    Lazy::force(&PACKAGE_INFO);
    cache::disable_cache_by_name(c"getPackageInfo");
}

/// PackageManager.disableApplicationInfoCache also affects instances constructed later.
pub fn disable_application_info_cache() {
    Lazy::force(&APPLICATION_INFO);
    cache::disable_cache_by_name(c"getApplicationInfo");
}

/// ApplicationPackageManager.disableGetPackagesForUidCache is process-local.
pub fn disable_packages_for_uid_cache() {
    uid_query::initialize();
    cache::disable_cache_by_name(PACKAGES_FOR_UID_PROPERTY);
}

/// ApplicationPackageManager.invalidateGetPackagesForUidCache invalidates its property.
pub fn invalidate_packages_for_uid_cache() -> Result<(), PropertyWriteError> {
    cache::invalidate(PACKAGES_FOR_UID_PROPERTY)
}
