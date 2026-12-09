// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SmsApplication's three same-Context manager leases; candidate selection stays in the APP.
use super::{NativeApplicationContext, NativeContextAppOpsManager, NativeContextPackageManager,
    NativeContextRoleManager, NativeContextTelephonyManager};
use native_application_abi::{Reference, SmsAppOpsManager, SmsAppOpsManagerResult,
    SmsComponentResult, SmsComponentView, SmsPackageManager, SmsPackageManagerResult,
    SmsRoleManager, SmsRoleManagerResult, SmsTelephonyManager, SmsTelephonyManagerResult};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

#[derive(Debug)]
struct SmsResourceFailure { not_found: bool, message: String }
impl std::fmt::Display for SmsResourceFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Telephony SMS-capability Resources read failed (not_found={}): {}",
            self.not_found, self.message)
    }
}
impl std::error::Error for SmsResourceFailure {}

unsafe fn text<'a>(data: *const u8, length: usize) -> &'a str {
    std::str::from_utf8_unchecked(if length == 0 { &[] }
        else { std::slice::from_raw_parts(data, length) })
}
fn status_failure(status: binder::Status) -> *mut c_void {
    native_binder_death::failure::status_to_callback_failure(status).into_owned_handle()
}
unsafe extern "C" fn retain_pm(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContextPackageManager>());
}
unsafe extern "C" fn release_pm(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeContextPackageManager>()));
}
unsafe extern "C" fn query_pm(data: *const c_void, action: *const u8, action_len: usize,
    kind: i32, uri: *const u8, uri_len: usize, has_uri: bool,
    mime: *const u8, mime_len: usize, has_mime: bool, flags: i64, user: i32,
    emit: SmsComponentResult, output: *mut c_void) -> *mut c_void {
    let result = (*data.cast::<NativeContextPackageManager>()).query_sms_application_components(
        text(action, action_len), kind, has_uri.then(|| text(uri, uri_len)),
        has_mime.then(|| text(mime, mime_len)), flags, user);
    match result {
        Ok(rows) => {
            for row in &rows {
                let permission = row.permission.as_deref();
                let view = SmsComponentView {
                    package: row.packageName.as_ptr(), package_len: row.packageName.len(),
                    class: row.className.as_ptr(), class_len: row.className.len(), uid: row.uid,
                    permission: permission.map_or(std::ptr::null(), str::as_ptr),
                    permission_len: permission.map_or(0, str::len),
                    has_permission: permission.is_some(),
                };
                emit(output, &view);
            }
            std::ptr::null_mut()
        }
        Err(status) => status_failure(status),
    }
}
pub(super) unsafe extern "C" fn sms_package_manager(data: *const c_void,
    emit: SmsPackageManagerResult, output: *mut c_void) -> *mut c_void {
    match (*data.cast::<NativeApplicationContext>()).package_manager() {
        Ok(Some(manager)) => {
            let lease = SmsPackageManager { object: unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(manager)).cast(), retain_pm,
                release_pm ) }, query: query_pm };
            emit(output, &lease);
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(status) => status_failure(status),
    }
}

unsafe extern "C" fn retain_role(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContextRoleManager>());
}
unsafe extern "C" fn release_role(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeContextRoleManager>()));
}
unsafe extern "C" fn role_available(data: *const c_void, role: *const u8,
    length: usize, output: *mut bool) -> *mut c_void {
    match (*data.cast::<NativeContextRoleManager>()).is_role_available(text(role, length)) {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(status) => status_failure(status),
    }
}
unsafe extern "C" fn sms_holder(data: *const c_void, user: i32,
    emit: native_application_abi::NullableStringReceiver,
    output: *mut c_void) -> *mut c_void {
    match (*data.cast::<NativeContextRoleManager>()).sms_role_holder(user) {
        Ok(value) => {
            emit(output, value.as_deref().map_or(std::ptr::null(), str::as_ptr),
                value.as_deref().map_or(0, str::len), value.is_some());
            std::ptr::null_mut()
        }
        Err(status) => status_failure(status),
    }
}
pub(super) unsafe extern "C" fn sms_role_manager(data: *const c_void,
    emit: SmsRoleManagerResult, output: *mut c_void) -> *mut c_void {
    match (*data.cast::<NativeApplicationContext>()).role_manager() {
        Ok(Some(manager)) => {
            let lease = SmsRoleManager { object: unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(manager)).cast(), retain_role,
                release_role ) }, is_available: role_available, sms_holder };
            emit(output, &lease);
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(status) => status_failure(status),
    }
}

unsafe extern "C" fn retain_appops(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContextAppOpsManager>());
}
unsafe extern "C" fn release_appops(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeContextAppOpsManager>()));
}
unsafe extern "C" fn unsafe_check(data: *const c_void, code: i32, uid: i32,
    package: *const u8, length: usize, output: *mut i32) -> *mut c_void {
    match (*data.cast::<NativeContextAppOpsManager>()).unsafe_check_op(code, uid,
        text(package, length)) {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(error) => status_failure(error.into_status()),
    }
}
pub(super) unsafe extern "C" fn sms_appops_manager(data: *const c_void,
    emit: SmsAppOpsManagerResult, output: *mut c_void) -> *mut c_void {
    match (*data.cast::<NativeApplicationContext>()).appops_manager() {
        Ok(Some(manager)) => {
            let lease = SmsAppOpsManager { object: unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(manager)).cast(), retain_appops,
                release_appops ) }, unsafe_check };
            emit(output, &lease);
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(super::NativeAppOpsConstructionError::Framework(status)) => status_failure(status),
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}

/// Original Resources error and retained LocalException cross the shared Runtime boundary.
pub(super) unsafe extern "C" fn boolean_classified(data: *const c_void, id: u32,
    output: *mut bool) -> *mut c_void {
    match (*data.cast::<NativeApplicationContext>()).context_boolean_classified(id) {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(mut error) => if let Some(original) = error.original.take() {
            let code = if error.not_found { binder::ExceptionCode::ILLEGAL_ARGUMENT }
                else { binder::ExceptionCode::ILLEGAL_STATE };
            status_failure(binder::Status::new_exception_str(code, Some(&error.message))
                .with_local_exception(original))
        } else { CallbackFailure::new(SmsResourceFailure {
            not_found: error.not_found, message: error.message,
        }).into_owned_handle() },
    }
}

unsafe extern "C" fn retain_telephony(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContextTelephonyManager>());
}
unsafe extern "C" fn release_telephony(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeContextTelephonyManager>()));
}
unsafe extern "C" fn is_sms_capable(data: *const c_void, output: *mut bool) -> *mut c_void {
    match (*data.cast::<NativeContextTelephonyManager>()).sms_capable_checked() {
        Ok(value) => { *output = value; std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}
/// Getter and Resources read are separate: SmsApplication gets Telephony then Role before read.
pub(super) unsafe extern "C" fn sms_telephony_manager(data: *const c_void,
    emit: SmsTelephonyManagerResult, output: *mut c_void) -> *mut c_void {
    let context = &*data.cast::<NativeApplicationContext>();
    match context.services.telephony(context) {
        Ok(Some(manager)) => {
            let lease = SmsTelephonyManager { object: unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(manager)).cast(), retain_telephony,
                release_telephony ) }, is_sms_capable };
            emit(output, &lease);
            std::ptr::null_mut()
        }
        Ok(None) => std::ptr::null_mut(),
        Err(status) => status_failure(status),
    }
}
