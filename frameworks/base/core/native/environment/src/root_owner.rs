// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Environment.java
// Copyright (C) 2007 The Android Open Source Project

//! Environment's shared root/data/partition Files, with original getenv/File semantics.

#[cfg(native_framework_libcore)]
use crate::native_system_environment;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::{FilePath, PathError, QueryError};
use once_cell::sync::Lazy;
use std::{ffi::{c_void, CStr}, sync::Arc};

#[cfg(target_os = "android")]
struct UserEnvironment { user_id: i32 }
#[cfg(target_os = "android")]
fn process_user_id() -> i32 {
    extern "C" { fn getuid() -> u32; }
    (unsafe { getuid() } / 100_000) as i32
}
// Original Environment.sCurrentUser; the process main entry replaces it after specialization.
// Only the selected user identity is retained. Paths/volumes are queried at every original call.
#[cfg(target_os = "android")]
static CURRENT_USER: Lazy<std::sync::Mutex<UserEnvironment>> =
    Lazy::new(|| std::sync::Mutex::new(UserEnvironment { user_id: process_user_id() }));

/// Original ActivityThread.main / Environment class initialization entry.
/// No StorageManager lookup, File query, Handler or Binder identity change occurs here.
#[cfg(target_os = "android")]
pub fn init_for_current_user() {
    *CURRENT_USER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        UserEnvironment { user_id: process_user_id() };
}

#[cfg(target_os = "android")]
/// Original current-user path from the first StorageVolume's retained File.
pub fn external_storage_directory() -> Result<FilePath, native_handler_runtime::CallbackFailure> {
    let user = CURRENT_USER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).user_id;
    // Original sUserRequired remains false in this selected process path. Its unconsumed
    // hidden setter is not replaced with an invented configuration/readiness check.
    let volumes = crate::native_storage_manager::get_volume_list(user, 1 << 8)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut files = Vec::new();
    // UserEnvironment allocates the whole File[] before dereferencing its first volume.
    files.try_reserve_exact(volumes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for volume in volumes {
        let volume = volume.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        files.push(volume.path_file().clone());
    }
    files.first().cloned().ok_or_else(|| {
        let message = "length=0; index=0".to_utf16_vec();
        native_throwable_sdk::array_index_out_of_bounds_message(Some(&message))
    })
}

/// Original getExternalStorageDirectory, retaining the same StorageVolume.mPath File.
/// # Safety
/// callback is synchronous/non-unwinding. Its FileReference is borrowed only during the call;
/// the receiver retains before return. Any non-null failure is transferred exactly once.
// API: M:android.os.Environment#getExternalStorageDirectory()
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_environment_external_storage_directory(
    context: *mut c_void,
    callback: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
        *mut c_void),
) {
    match external_storage_directory() {
        Ok(file) => callback(context, file.as_reference(), std::ptr::null_mut()),
        Err(original) => callback(context, std::ptr::null(), original.into_owned_handle()),
    }
}

#[cfg_attr(not(native_framework_libcore), allow(dead_code))] // Host SDK only reads getDataDirectory.
enum RootFailure {
    Environment(native_system_environment::Failure),
    Path(PathError),
    Query(QueryError),
}
// Immutable retained failure and original policy payload; no callback is invoked by cloning.
unsafe impl Send for RootFailure {}
unsafe impl Sync for RootFailure {}

#[cfg_attr(not(native_framework_libcore), allow(dead_code))] // Preserve original host initialization order.
struct Roots { root: FilePath, data: FilePath, oem: FilePath, odm: FilePath,
    vendor: FilePath, product: FilePath, system_ext: FilePath }
fn directory(name: &'static [u8], default: &str) -> Result<FilePath, Arc<RootFailure>> {
    let name = CStr::from_bytes_with_nul(name).expect("constant environment name");
    let value = native_system_environment::get_constant(name)
        .map_err(|cause| Arc::new(RootFailure::Environment(cause)))?;
    let fallback: Vec<u16> = default.to_utf16_vec();
    FilePath::new(Some(value.as_ref().map_or(&fallback, |value| value.as_utf16())))
        .map_err(|cause| Arc::new(RootFailure::Path(cause)))
}
static ROOTS: Lazy<Result<Roots, Arc<RootFailure>>> = Lazy::new(|| {
    // Preserve declaration order among the roots consumed by current Android owners.
    // Unrelated expand/storage/cache/APEX paths do not become dependencies through VM clinit.
    Ok(Roots { root: directory(b"ANDROID_ROOT\0", "/system")?,
        data: directory(b"ANDROID_DATA\0", "/data")?,
        oem: directory(b"OEM_ROOT\0", "/oem")?, odm: directory(b"ODM_ROOT\0", "/odm")?,
        vendor: directory(b"VENDOR_ROOT\0", "/vendor")?, product: directory(b"PRODUCT_ROOT\0", "/product")?,
        system_ext: directory(b"SYSTEM_EXT_ROOT\0", "/system_ext")? })
});

/// Borrows Environment.DIR_ANDROID_DATA; missing uses /data, empty/relative is not rejected.
/// # Safety
/// Outputs must be writable; a returned non-null failure is owned by the caller.
// API: M:android.os.Environment#getDataDirectory()
#[no_mangle]
pub unsafe extern "C" fn native_environment_data_path(path: *mut *const u16,
    length: *mut usize) -> *const c_void {
    match &*ROOTS {
        Ok(roots) => { *path = roots.data.as_utf16().as_ptr(); *length = roots.data.as_utf16().len(); std::ptr::null() }
        Err(cause) => Arc::into_raw(cause.clone()).cast(),
    }
}

/// # Safety
/// Releases one owned reference returned or retained by this owner.
// API: M:android.os.Environment#getDataDirectory()
#[no_mangle]
pub unsafe extern "C" fn native_environment_root_failure_release(cause: *mut c_void) {
    drop(Arc::from_raw(cause.cast::<RootFailure>()));
}
/// Diagnostic only; the underlying original cause remains retained until final release.
/// # Safety
/// cause is live; callback/context accept a synchronous borrowed UTF-8 buffer.
// API: M:android.os.Environment#getDataDirectory()
#[no_mangle]
pub unsafe extern "C" fn native_environment_root_failure_describe(cause: *const c_void,
    context: *mut c_void, callback: unsafe extern "C" fn(*mut c_void, *const u8, usize))
{
    let message = describe_failure(&*cause.cast::<RootFailure>());
    callback(context, message.as_ptr(), message.len());
}

fn describe_failure(cause: &RootFailure) -> String {
    match cause {
        RootFailure::Environment(error) => format!("Environment root getenv allocation: code={}, length={}", error.code, error.length),
        RootFailure::Path(error) => format!("Environment root File construction: {error:?}"),
        RootFailure::Query(QueryError::Allocation(error)) => error.to_string(),
        RootFailure::Query(QueryError::FileSystem(query)) => format!("Environment root File.lastModified: status={}", query.status()),
    }
}

#[cfg(native_framework_libcore)]
fn query_failure(cause: &RootFailure) -> Option<&native_file_path_client::FailureReference> {
    match cause {
        RootFailure::Path(PathError::Null(query) | PathError::Allocation(query)
            | PathError::Initialization(query)) => Some(query.as_reference()),
        RootFailure::Query(QueryError::FileSystem(query)) => Some(query.as_reference()),
        RootFailure::Query(QueryError::Allocation(query)) => Some(query.as_reference()),
        _ => None,
    }
}

#[cfg(native_framework_libcore)]
mod directories;
#[cfg(native_framework_libcore)]
pub use directories::{
    DirectoryError, Partition, data_misc_directory, data_platform_path, data_system_directory,
    data_system_platform_path, legacy_external_storage_directory, partition_platform_path,
    user_config_directory, user_system_directory,
};

/// Retains the original Environment or File query failure.
#[cfg(native_framework_libcore)]
#[derive(Clone)]
pub struct Failure(Arc<RootFailure>);

#[cfg(native_framework_libcore)]
impl PartialEq for Failure {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}

#[cfg(native_framework_libcore)]
impl Eq for Failure {}

#[cfg(native_framework_libcore)]
impl Failure {
    /// Transfers the original File Throwable and its retained cause to the thread boundary.
    pub fn into_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        let Some(query) = query_failure(&self.0) else { return Err(self); };
        let readout = query.readout;
        if readout.context.is_null() { return Err(self); }
        Ok(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: Arc::into_raw(self.0).cast_mut().cast(),
                destroy: Some(native_environment_root_failure_release),
                describe: None,
            },
            thread_death: readout.operations.thread_death,
            print_stack: None,
            readout,
        })
    }
}

#[cfg(native_framework_libcore)]
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&describe_failure(&self.0))
    }
}

#[cfg(native_framework_libcore)]
impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

#[cfg(native_framework_libcore)]
impl std::error::Error for Failure {}

#[cfg(native_framework_libcore)]
fn roots() -> Result<&'static Roots, Failure> {
    ROOTS.as_ref().map_err(|failure| Failure(failure.clone()))
}

/// Borrows the normalized File path of the original data partition.
#[cfg(native_framework_libcore)]
pub fn data_path() -> Result<&'static [u16], Failure> {
    Ok(roots()?.data.as_utf16())
}

/// The original Environment File for this partition, through its path.
#[cfg(native_framework_libcore)]
pub fn partition_path(partition: Partition) -> Result<&'static [u16], Failure> {
    let roots = roots()?;
    let file = match partition {
        Partition::Root => &roots.root,
        Partition::Vendor => &roots.vendor,
        Partition::Odm => &roots.odm,
        Partition::Product => &roots.product,
        Partition::SystemExt => &roots.system_ext,
        Partition::Oem => &roots.oem,
    };
    Ok(file.as_utf16())
}

/// Original File.lastModified on Environment's same process root.
#[cfg(native_framework_libcore)]
pub fn last_modified() -> Result<i64, Failure> {
    roots()?.root.last_modified().map_err(|error| Failure(Arc::new(RootFailure::Query(error))))
}
