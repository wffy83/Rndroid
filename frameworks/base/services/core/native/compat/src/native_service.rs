// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{CompatAuthority, CompatError, LOG_COMPAT_CHANGE, PLATFORM_COMPAT_NATIVE_SERVICE};
use native_framework::native_binder_process::BinderTransactionContext;
use std::ffi::{c_char, c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::Arc;

#[repr(C)]
struct NativePlatformCompatCallbacks {
    context: *const c_void,
    drop_context: unsafe extern "C" fn(*const c_void),
    report_change_by_package:
        unsafe extern "C" fn(*const c_void, i64, *const c_char, i32, *mut c_char, usize) -> i32,
    report_change_by_uid: unsafe extern "C" fn(*const c_void, i64, i32, *mut c_char, usize) -> i32,
    is_change_enabled_by_package: unsafe extern "C" fn(
        *const c_void,
        i64,
        *const c_char,
        i32,
        *mut bool,
        *mut c_char,
        usize,
    ) -> i32,
    is_change_enabled_by_uid:
        unsafe extern "C" fn(*const c_void, i64, i32, *mut bool, *mut c_char, usize) -> i32,
}

extern "C" {
    fn native_platform_compat_service_create(
        callbacks: *const NativePlatformCompatCallbacks,
    ) -> *mut c_void;
    fn native_platform_compat_service_destroy(service: *mut c_void);
    fn native_platform_compat_service_publish(
        service: *mut c_void,
        error: *mut c_char,
        error_capacity: usize,
    ) -> i32;
}

pub struct NativePlatformCompatService {
    handle: *mut c_void,
}

unsafe impl Send for NativePlatformCompatService {}

impl NativePlatformCompatService {
    pub fn new(authority: Arc<CompatAuthority>) -> Result<Self, CompatError> {
        let context = Arc::into_raw(authority).cast::<c_void>();
        let callbacks = NativePlatformCompatCallbacks {
            context,
            drop_context,
            report_change_by_package,
            report_change_by_uid,
            is_change_enabled_by_package,
            is_change_enabled_by_uid,
        };
        let handle = unsafe { native_platform_compat_service_create(&callbacks) };
        if handle.is_null() {
            unsafe { drop(Arc::from_raw(context.cast::<CompatAuthority>())) };
            return Err(CompatError::Failed(
                "could not construct platform_compat_native Binder".to_owned(),
            ));
        }
        Ok(Self { handle })
    }

    pub fn publish(&mut self) -> Result<(), CompatError> {
        let mut error: [c_char; 512] = [0; 512];
        let status = unsafe {
            native_platform_compat_service_publish(self.handle, error.as_mut_ptr(), error.len())
        };
        if status == 0 {
            return Ok(());
        }
        let message = unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        Err(CompatError::Failed(if message.is_empty() {
            format!("could not publish {PLATFORM_COMPAT_NATIVE_SERVICE}")
        } else {
            message
        }))
    }
}

impl Drop for NativePlatformCompatService {
    fn drop(&mut self) {
        unsafe { native_platform_compat_service_destroy(self.handle) }
    }
}

unsafe extern "C" fn drop_context(context: *const c_void) {
    if !context.is_null() {
        drop(Arc::from_raw(context.cast::<CompatAuthority>()));
    }
}

unsafe extern "C" fn report_change_by_package(
    context: *const c_void,
    change_id: i64,
    package_name: *const c_char,
    user_id: i32,
    error: *mut c_char,
    error_capacity: usize,
) -> i32 {
    ffi_call(error, error_capacity, || {
        let authority = authority(context)?;
        let package_name = parse_package_name(package_name)?;
        let transaction = BinderTransactionContext::capture();
        authority.enforce_permission(
            LOG_COMPAT_CHANGE,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )?;
        authority.report_change_by_package_name(change_id, package_name, user_id)
    })
}

unsafe extern "C" fn report_change_by_uid(
    context: *const c_void,
    change_id: i64,
    uid: i32,
    error: *mut c_char,
    error_capacity: usize,
) -> i32 {
    ffi_call(error, error_capacity, || {
        let authority = authority(context)?;
        let transaction = BinderTransactionContext::capture();
        authority.enforce_permission(
            LOG_COMPAT_CHANGE,
            transaction.calling_pid(),
            transaction.calling_uid(),
        )?;
        authority.report_change_by_uid(change_id, uid);
        Ok(())
    })
}

unsafe extern "C" fn is_change_enabled_by_package(
    context: *const c_void,
    change_id: i64,
    package_name: *const c_char,
    user_id: i32,
    enabled: *mut bool,
    error: *mut c_char,
    error_capacity: usize,
) -> i32 {
    ffi_call(error, error_capacity, || {
        if enabled.is_null() {
            return Err(CompatError::InvalidArgument(
                "null result pointer from platform_compat_native".to_owned(),
            ));
        }
        let authority = authority(context)?;
        let package_name = parse_package_name(package_name)?;
        let transaction = BinderTransactionContext::capture();
        authority
            .enforce_query_permissions(transaction.calling_pid(), transaction.calling_uid())?;
        *enabled = authority.is_change_enabled_by_package_name(change_id, package_name, user_id)?;
        Ok(())
    })
}

unsafe extern "C" fn is_change_enabled_by_uid(
    context: *const c_void,
    change_id: i64,
    uid: i32,
    enabled: *mut bool,
    error: *mut c_char,
    error_capacity: usize,
) -> i32 {
    ffi_call(error, error_capacity, || {
        if enabled.is_null() {
            return Err(CompatError::InvalidArgument(
                "null result pointer from platform_compat_native".to_owned(),
            ));
        }
        let authority = authority(context)?;
        let transaction = BinderTransactionContext::capture();
        *enabled = authority.is_change_enabled_by_uid_for_caller(change_id, uid,
            transaction.calling_pid(), transaction.calling_uid())?;
        Ok(())
    })
}

fn ffi_call(
    error: *mut c_char,
    error_capacity: usize,
    operation: impl FnOnce() -> Result<(), CompatError>,
) -> i32 {
    match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(Ok(())) => 0,
        Ok(Err(failure)) => {
            write_error(error, error_capacity, &failure.to_string());
            failure.native_status()
        }
        Err(_) => {
            write_error(
                error,
                error_capacity,
                "Native PlatformCompat panicked at the C ABI boundary",
            );
            3
        }
    }
}

unsafe fn authority<'a>(context: *const c_void) -> Result<&'a CompatAuthority, CompatError> {
    context
        .cast::<CompatAuthority>()
        .as_ref()
        .ok_or_else(|| CompatError::Failed("null PlatformCompat callback context".to_owned()))
}

unsafe fn parse_package_name<'a>(value: *const c_char) -> Result<&'a str, CompatError> {
    if value.is_null() {
        return Err(CompatError::InvalidArgument(
            "null PlatformCompat package name".to_owned(),
        ));
    }
    CStr::from_ptr(value)
        .to_str()
        .map_err(|_| CompatError::InvalidArgument("package name is not UTF-8".to_owned()))
}

fn write_error(output: *mut c_char, capacity: usize, message: &str) {
    if output.is_null() || capacity == 0 {
        return;
    }
    let bytes = message.as_bytes();
    let length = bytes.len().min(capacity - 1);
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), output.cast::<u8>(), length);
        *output.add(length) = 0;
    }
}
