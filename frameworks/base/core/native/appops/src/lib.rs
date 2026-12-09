// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared AppOpsManager Framework behavior. State queries remain in AppOpsService.
mod manager;
mod watchers;
mod historical;
/// Original NoThrow policy through a borrowed same-owner manager handle.
/// # Safety
/// `manager` is the live reference issued by this owner's constructor; the caller
/// retains its outward Context and handle until this synchronous call returns.
#[cfg(target_os = "android")]
pub unsafe fn note_op_no_throw(manager: &native_application_abi::Reference,
    code: i32, uid: i32, package: Option<&str>, tag: Option<&str>, message: Option<&str>)
    -> binder::Result<i32> {
    (*manager.as_ptr().cast::<manager::AppOpsManager>()).note_no_throw(code, uid, package, tag, message)
        .map_err(rethrow_note_remote)
}
/// Original proxy NoThrow overload; the permission closure borrows the SAME original Context.
/// # Safety
/// Same live owner-handle contract as note_op_no_throw. No argument or closure escapes.
#[cfg(target_os = "android")]
pub unsafe fn note_proxy_op_no_throw(manager: &native_application_abi::Reference,
    code: i32,
    source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
    message: Option<&str>, skip_proxy: bool, check_context_permission: impl FnOnce() -> binder::Result<bool>)
    -> binder::Result<i32> {
    (*manager.as_ptr().cast::<manager::AppOpsManager>()).note_proxy_no_throw(
        code, source, message, skip_proxy, check_context_permission).map_err(rethrow_note_remote)
}
#[cfg(target_os = "android")]
fn rethrow_note_remote(error: binder::Status) -> binder::Status {
    if native_binder_death::is_remote_aidl_exception_status(&error) {
        native_binder_death::remote_exception::rethrow_from_system_server(error)
    } else { error }
}
/// Original explicit-token startOpNoThrow using this SAME Context-cached manager.
/// # Safety
/// The owner-issued manager reference remains live throughout this synchronous call.
#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
pub unsafe fn start_op_no_throw(manager: &native_application_abi::Reference,
    token: &binder::SpIBinder, code: i32, uid: i32, package: Option<&str>,
    start_if_default: bool, tag: Option<&str>, message: Option<&str>,
    attribution_flags: i32, chain_id: i32) -> binder::Result<i32> {
    (*manager.as_ptr().cast::<manager::AppOpsManager>()).start_no_throw(token, code, uid,
        package, start_if_default, tag, message, attribution_flags, chain_id)
        .map_err(rethrow_note_remote)
}
/// Original startProxyOpNoThrow; its permission closure borrows this manager's Context.
/// # Safety
/// Same borrowed owner-handle contract; neither inputs nor closure escape this call.
#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
pub unsafe fn start_proxy_op_no_throw(manager: &native_application_abi::Reference,
    token: &binder::SpIBinder, code: i32,
    source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
    message: Option<&str>, skip_proxy: bool, proxy_flags: i32, proxied_flags: i32,
    chain_id: i32, check_context_permission: impl FnOnce() -> binder::Result<bool>)
    -> binder::Result<i32> {
    (*manager.as_ptr().cast::<manager::AppOpsManager>()).start_proxy_no_throw(token, code,
        source, message, skip_proxy, proxy_flags, proxied_flags, chain_id,
        check_context_permission).map_err(rethrow_note_remote)
}
use crate::native_appops_framework_metadata_client::permission_to_op as built_in_permission_to_op;
use native_context_abi::StatusRef;
use std::ffi::c_void;
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static INCOMPLETE_LEAF: LocalExceptionReadout = LocalExceptionReadout { describe: None,
    ..LEAF
};

// Producer-owned unchecked failure; preserves the original Throwable reference across C calls.
fn runtime_failure(class: &'static str, message: &str) -> binder::Status {
    runtime_failure_code(class, message, binder::ExceptionCode::ILLEGAL_STATE)
}

fn runtime_failure_code(class: &'static str, message: &str, code: binder::ExceptionCode)
    -> binder::Status {
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8(class, Some(message));
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE_LEAF };
    let thrown = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    binder::Status::new_exception_str(code, Some(message))
        .with_local_exception(thrown)
}

/// Result of the original service query followed by AppOpsManager's mode policy.
#[derive(Debug)]
pub enum PackageCheckError<E> {
    /// The unchanged error from the backing query.
    Service(E),
    /// SecurityException constructed by the Framework after a returned mode.
    Denied(binder::Status),
}

/// Check the original caller's package. The service query runs once before mode comparison.
pub fn check_package<E>(
    uid: i32,
    package: &str,
    query: impl FnOnce() -> Result<i32, E>,
) -> Result<(), PackageCheckError<E>> {
    let mode = query().map_err(PackageCheckError::Service)?;
    check_package_mode(uid, package, mode).map_err(PackageCheckError::Denied)
}

#[inline(never)]
fn check_package_mode(uid: i32, package: &str, mode: i32) -> binder::Result<()> {
    if mode == 0 {
        return Ok(());
    }
    let message = format!("Package {package} does not belong to {uid}");
    // The message is evaluated before Throwable captures its stack in this owner.
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("java.lang.SecurityException", Some(&message));
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE_LEAF };
    let thrown = unsafe {
        binder::LocalException::from_owned(
            leaf::native_throwable_leaf_create(description, trace),
            (readout as *const LocalExceptionReadout).cast(),
            leaf::native_throwable_leaf_retain,
            leaf::native_throwable_leaf_release,
        )
    };
    let error = binder::Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(&message))
        .with_local_exception(thrown);
    Err(error)
}

/// Returns the original mode policy result to the AppOpsManager SDK.
/// # Safety
/// The input is valid UTF-8 for length bytes, with null allowed for zero length.
/// Status and exception references remain valid through the synchronous callback.
// API: M:android.app.AppOpsManager#checkPackage(int,String)
#[no_mangle]
pub unsafe extern "C" fn native_appops_framework_check_package_mode(
    uid: i32,
    package: *const u8,
    length: usize,
    mode: i32,
    callback: unsafe extern "C" fn(*mut c_void, StatusRef, *const binder::LocalException),
    context: *mut c_void,
) {
    let bytes = if length == 0 { &[] } else { unsafe { std::slice::from_raw_parts(package, length) } };
    let package = unsafe { std::str::from_utf8_unchecked(bytes) };
    match check_package_mode(uid, package, mode) {
        Ok(()) => unsafe { callback(context, StatusRef::OK, std::ptr::null()) },
        Err(error) => {
            let exception = error.local_exception().map_or(std::ptr::null(), |value| value);
            unsafe { callback(context, StatusRef::borrow(&error), exception) };
        }
    }
}
/// AppOpsManager.checkOp's MODE_ERRORED policy, after its ordinary Binder checkOperation.
/// The original SecurityException and stack originate in this shared Framework owner.
/// # Safety
/// Package bytes are valid UTF-8 and all pointers remain borrowed for the synchronous callback;
/// the callback copies any retained exception and must not unwind.
#[no_mangle]
pub unsafe extern "C" fn native_appops_framework_check_op_mode(code: i32, uid: i32,
    package: *const u8, length: usize, mode: i32, output: *mut c_void,
    callback: unsafe extern "C" fn(*mut c_void, i32, StatusRef, *const binder::LocalException)) {
    if mode != 2 {
        callback(output, mode, StatusRef::OK, std::ptr::null());
        return;
    }
    let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, length));
    // These are the six op strings in SmsApplication.DEFAULT_APP_EXCLUSIVE_APPOPS. The Java
    // error uses AppOpInfo.simpleName, not the public "android:" operation name.
    let op = match code {
        14 => "READ_SMS", 15 => "WRITE_SMS", 16 => "RECEIVE_SMS",
        19 => "RECEIVE_WAP_PUSH", 20 => "SEND_SMS", 57 => "READ_CELL_BROADCASTS",
        _ => "Unknown",
    };
    let message = format!("{package} from uid {uid} not allowed to perform {op}");
    let trace = native_stack_trace_capture();
    let description = Description::utf8("java.lang.SecurityException", Some(&message));
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE_LEAF };
    let thrown = binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release);
    let error = binder::Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(&message));
    callback(output, mode, StatusRef::borrow(&error), &thrown);
}

#[cfg(not(native_framework_image))]
fn host_health_permission(permission: &str) -> binder::Result<bool> {
    extern "C" {
        fn native_health_is_permission(permission: *const u8, length: usize,
            callback: unsafe extern "C" fn(*mut c_void, u8, StatusRef), context: *mut c_void);
    }
    unsafe extern "C" fn health(context: *mut c_void, value: u8, status: StatusRef) {
        let result = unsafe { status.copy_result() }.map(|()| value != 0);
        unsafe { *context.cast::<Option<binder::Result<bool>>>() = Some(result) };
    }
    let mut classification: Option<binder::Result<bool>> = None;
    unsafe {
        native_health_is_permission(
            permission.as_ptr(),
            permission.len(),
            health,
            (&mut classification as *mut Option<binder::Result<bool>>).cast(),
        );
    }
    classification.expect("synchronous Health permission classification")
}

fn permission_mapping(permission: Option<&str>) -> binder::Result<Option<(i32, &'static str)>> {
    let Some(permission) = permission else {
        return Ok(None);
    };
    if let Some((code, name)) = built_in_permission_to_op(permission) {
        return Ok(Some((code as i32, name)));
    }
    #[cfg(native_framework_image)]
    let health = crate::native_health_connect::is_permission(permission)?;
    #[cfg(not(native_framework_image))]
    let health = host_health_permission(permission)?;
    Ok(health.then_some((126, "android:read_write_health_data")))
}

/// Original null and unmapped values return OP_NONE.
pub fn permission_to_op_code(permission: Option<&str>) -> binder::Result<i32> {
    permission_mapping(permission).map(|entry| entry.map_or(-1, |(code, _)| code))
}

/// Code and canonical name from the same original permission lookup.
pub fn permission_to_op_entry(permission: &str) -> binder::Result<Option<(i32, String)>> {
    permission_mapping(Some(permission)).map(|entry| entry.map(|(code, name)| (code, name.to_owned())))
}

/// Borrowed canonical op name, code (-1 for OP_NONE), and Binder failure.
pub type PermissionOpResult = unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, StatusRef);

/// Original permissionToOpCode; null does not invoke Health. Non-null also supplies the
/// permissionToOp string result from the same Framework metadata.
/// # Safety
/// A present permission must be valid UTF-8 for length bytes; zero length permits null.
/// callback/context are valid synchronously and do not unwind or retain borrowed data.
#[no_mangle]
pub unsafe extern "C" fn native_appops_framework_permission_to_op(permission: *const u8,
    length: usize, present: u8, callback: PermissionOpResult, context: *mut c_void) {
    let permission = (present != 0).then(|| {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(permission, length) };
        std::str::from_utf8_unchecked(bytes)
    });
    match permission_mapping(permission) {
        Ok(Some((code, name))) => callback(context, code, name.as_ptr(), name.len(), StatusRef::OK),
        Ok(None) => callback(context, -1, std::ptr::null(), 0, StatusRef::OK),
        Err(error) => callback(context, -1, std::ptr::null(), 0, StatusRef::borrow(&error)),
    }
}
