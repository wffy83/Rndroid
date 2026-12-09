// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe image-side client for the StatsCompanion system_server host table.

use binder::unstable_api::{AIBinder, AsNative};
use binder::Status;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use crate::lock;

const ABI_VERSION: u32 = 1;
const OK: i32 = 0;
const HOST_FAILURE: i32 = 2;
const ERROR_CAPACITY: usize = 1024;

pub(crate) const PACKAGE_RECEIVER: u32 = 1;
pub(crate) const USER_RECEIVER: u32 = 2;
pub(crate) const SHUTDOWN_RECEIVER: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct Utf8View { data: *const u8, size: usize }
#[repr(C)]
#[derive(Clone, Copy)]
struct BytesView { data: *const u8, size: usize }
#[repr(C)]
struct ErrorBuffer { data: *mut u8, capacity: usize, size: usize }
#[repr(C)]
struct BinderStatus {
    exception_code: i32,
    transaction_error: i32,
    service_specific_error: i32,
    request_size: i32,
    request_size_present: u8,
    reserved: [u8; 3],
    message: Utf8View,
    message_context: *mut c_void,
    release_message: Option<unsafe extern "C" fn(*mut c_void)>,
    failure: *mut c_void,
}
#[repr(C)]
struct OriginalException {
    object: *mut c_void,
    readout: *const c_void,
    retain: Option<unsafe extern "C" fn(*mut c_void)>,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
}
#[repr(C)]
struct OwnedBinderFailure {
    context: *mut c_void,
    describe: Option<unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u8, usize))>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    acquire_local_exception: Option<unsafe extern "C" fn(*const c_void, *mut OriginalException) -> u8>,
}
#[repr(C)]
struct Task {
    context: *mut c_void,
    run: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}
#[repr(C)]
struct AlarmCallback {
    context: *mut c_void,
    on_alarm: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}
#[repr(C)]
struct BroadcastDelivery {
    action: Utf8View,
    intent_flags: u32,
    package_name_present: u8,
    reserved: [u8; 3],
    package_name: Utf8View,
    owner_payload: BytesView,
}
#[repr(C)]
struct BroadcastCallback {
    context: *mut c_void,
    on_receive: Option<unsafe extern "C" fn(
        *mut c_void, *const BroadcastDelivery, *mut ErrorBuffer, *mut *mut c_void) -> i32>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
}
#[repr(C)]
struct ReceiverSpec {
    kind: u32,
    actions: *const Utf8View,
    action_count: usize,
    package_data_scheme: u8,
    reserved: [u8; 3],
    user_id: i32,
    flags: u32,
}
#[repr(C)]
struct DeviceConfigProperty {
    name: Utf8View,
    value_present: u8,
    reserved: [u8; 7],
    value: Utf8View,
}
#[repr(C)]
struct DeviceConfigCallback {
    context: *mut c_void,
    on_properties: Option<unsafe extern "C" fn(*mut c_void, Utf8View, u64,
        *const DeviceConfigProperty, usize, *mut ErrorBuffer, *mut *mut c_void) -> i32>,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    retain: Option<unsafe extern "C" fn(*mut c_void)>,
}
#[repr(C)]
struct BroadcastRequest {
    action: Utf8View,
    intent_flags: u32,
    user_id: i32,
    required_permissions: *const Utf8View,
    required_permission_count: usize,
}
#[repr(C)]
struct PackageInfo {
    package_name: Utf8View,
    uid: i32,
    version_code: i64,
    version_name_present: u8,
    reserved: [u8; 7],
    version_name: Utf8View,
    installer_package_name: Utf8View,
    signing_certificate_blob: BytesView,
}

type VisitUsers = unsafe extern "C" fn(
    *mut c_void, *const i32, usize, *mut ErrorBuffer) -> i32;
type VisitPackages = unsafe extern "C" fn(
    *mut c_void, *const PackageInfo, usize, *mut ErrorBuffer) -> i32;
type VisitDeviceConfigProperties = unsafe extern "C" fn(
    *mut c_void, Utf8View, u64, *const DeviceConfigProperty, usize,
    *mut ErrorBuffer) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct HostOperations {
    struct_size: u32,
    abi_version: u32,
    context: *mut c_void,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
    enforce_calling_or_self_permission: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, u8, Utf8View, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    check_permission: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, i32, i32, *mut i32, *mut BinderStatus,
        *mut ErrorBuffer) -> i32>,
    create_handler_thread: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, i32, *mut *mut c_void, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    schedule_handler: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, Task, *mut ErrorBuffer) -> i32>,
    quit_handler: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, u8, *mut ErrorBuffer) -> i32>,
    release_handler: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    schedule_context_main: Option<unsafe extern "C" fn(
        *mut c_void, Task, *mut ErrorBuffer) -> i32>,
    elapsed_realtime_millis: Option<unsafe extern "C" fn(*mut c_void) -> u64>,
    get_alarm_manager: Option<unsafe extern "C" fn(
        *mut c_void, *mut *mut c_void, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    release_alarm_manager: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    create_alarm_listener: Option<unsafe extern "C" fn(
        *mut c_void, AlarmCallback, *mut *mut c_void, *mut BinderStatus,
        *mut ErrorBuffer) -> i32>,
    set_exact_elapsed_realtime_alarm: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, *mut c_void, *mut c_void, i64, Utf8View, *mut BinderStatus,
        *mut ErrorBuffer) -> i32>,
    cancel_alarm: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, *mut c_void, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    release_alarm_listener: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    create_partial_wake_lock: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, *mut *mut c_void, *mut BinderStatus,
        *mut ErrorBuffer) -> i32>,
    acquire_wake_lock: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    release_wake_lock: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    destroy_wake_lock: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    visit_user_handles: Option<unsafe extern "C" fn(
        *mut c_void, u8, *mut c_void, VisitUsers, *mut BinderStatus,
        *mut ErrorBuffer) -> i32>,
    visit_uid_map_packages: Option<unsafe extern "C" fn(
        *mut c_void, *const i32, usize, *mut c_void, VisitPackages,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    visit_package_info: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, i32, *mut c_void, VisitPackages,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    register_receiver: Option<unsafe extern "C" fn(
        *mut c_void, *const ReceiverSpec, BroadcastCallback, *mut *mut c_void,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    unregister_receiver: Option<unsafe extern "C" fn(
        *mut c_void, *mut c_void, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    release_receiver: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    send_broadcast: Option<unsafe extern "C" fn(
        *mut c_void, *const BroadcastRequest, *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    register_device_config_listener: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, Utf8View, DeviceConfigCallback, *mut *mut c_void,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    release_device_config_listener: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    read_device_config_properties: Option<unsafe extern "C" fn(
        *mut c_void, Utf8View, Utf8View, *mut c_void, VisitDeviceConfigProperties,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    sha256: Option<unsafe extern "C" fn(
        *mut c_void, BytesView, *mut u8, *mut ErrorBuffer) -> i32>,
    attach_stats_manager_local_interface: Option<unsafe extern "C" fn(
        *mut c_void, *mut AIBinder, Utf8View, *mut c_void, *const c_void,
        unsafe extern "C" fn(*mut c_void), *mut ErrorBuffer) -> i32>,
    clear_calling_identity: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    restore_calling_identity: Option<unsafe extern "C" fn(*mut c_void, i64)>,
    calling_pid: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    calling_uid: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    is_remote_aidl_exception: Option<unsafe extern "C" fn(
        *mut c_void, *const BinderStatus) -> u8>,
    capture_binder_failure: Option<unsafe extern "C" fn(*mut c_void, OwnedBinderFailure) -> *mut c_void>,
    clone_failure: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void>,
    release_failure: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    create_thread: Option<unsafe extern "C" fn(*mut c_void, Task, *mut *mut c_void,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    start_thread: Option<unsafe extern "C" fn(*mut c_void, *mut c_void,
        *mut BinderStatus, *mut ErrorBuffer) -> i32>,
    release_thread: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
}

fn view(value: &str) -> Utf8View { Utf8View { data: value.as_ptr(), size: value.len() } }
unsafe fn bytes<'a>(value: BytesView) -> Result<&'a [u8], String> {
    if value.size != 0 && value.data.is_null() { return Err("null byte view".to_owned()); }
    Ok(if value.size == 0 { &[] } else { std::slice::from_raw_parts(value.data, value.size) })
}
unsafe fn text(value: Utf8View) -> Result<String, String> {
    let bytes = bytes(BytesView { data: value.data, size: value.size })?;
    std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| "invalid UTF-8 host view".to_owned())
}
fn error_buffer(bytes: &mut [u8]) -> ErrorBuffer {
    ErrorBuffer { data: bytes.as_mut_ptr(), capacity: bytes.len(), size: 0 }
}
fn host_error(code: i32, error: &ErrorBuffer, bytes: &[u8]) -> String {
    if error.size <= error.capacity && error.size <= bytes.len() {
        if let Ok(message) = std::str::from_utf8(&bytes[..error.size]) {
            if !message.is_empty() { return message.to_owned(); }
        }
    }
    format!("StatsCompanion host operation failed: {code}")
}
fn empty_status() -> BinderStatus {
    BinderStatus { exception_code: 0, transaction_error: 0, service_specific_error: 0,
        request_size: 0, request_size_present: 0, reserved: [0; 3],
        message: Utf8View { data: std::ptr::null(), size: 0 },
        message_context: std::ptr::null_mut(), release_message: None, failure: std::ptr::null_mut() }
}
unsafe fn binder_result(host: &StatsHost, code: i32, status: &BinderStatus, error: &ErrorBuffer,
    bytes: &[u8]) -> binder::Result<()> {
    struct MessageLease<'a>(&'a BinderStatus);
    impl Drop for MessageLease<'_> {
        fn drop(&mut self) {
            if let Some(release) = self.0.release_message {
                unsafe { release(self.0.message_context) };
            }
        }
    }
    let _lease = MessageLease(status);
    let failure = if status.exception_code != 0 {
        let message = text(status.message).unwrap_or_else(|failure| failure);
        Some(Status::from_ndk_fields(status.exception_code, status.transaction_error,
            status.service_specific_error, Some(&message),
            (status.request_size_present != 0).then_some(status.request_size)))
    } else if code != OK || !status.failure.is_null() { Some(Status::new_exception_str(
        binder::ExceptionCode::ILLEGAL_STATE, Some(host_error(code, error, bytes)))) }
    else { None };
    match failure {
        Some(failure) => Err(if status.failure.is_null() { failure } else {
            let object = Arc::into_raw(Arc::new(HostFailureLease {
                host: host.clone(), failure: status.failure,
            })).cast_mut().cast();
            failure.with_local_exception(binder::LocalException::from_owned(
                object, std::ptr::null(), retain_host_failure, release_host_failure)
                .with_class(&HOST_FAILURE_CLASS))
        }),
        None => Ok(()),
    }
}

// The original Host failure is opaque in the APEX. This lease is used only to carry it back
// unchanged to the Host's typed callback boundary, never as a fabricated Throwable/readout.
struct HostFailureLease { host: StatsHost, failure: *mut c_void }
static HOST_FAILURE_CLASS: binder::LocalExceptionClass = binder::LocalExceptionClass::new();
unsafe impl Send for HostFailureLease {}
unsafe impl Sync for HostFailureLease {}
impl Drop for HostFailureLease {
    fn drop(&mut self) { unsafe {
        self.host.ops().release_failure.unwrap()(self.host.ops().context, self.failure);
    } }
}
unsafe extern "C" fn retain_host_failure(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<HostFailureLease>());
}
unsafe extern "C" fn release_host_failure(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<HostFailureLease>()));
}
fn host_failure(status: &Status) -> Option<&HostFailureLease> {
    let object = status.local_exception()?.object_with_class(&HOST_FAILURE_CLASS)?;
    // The same Status keeps the original Arc alive for the returned borrow.
    Some(unsafe { &*object.cast::<HostFailureLease>() })
}
unsafe extern "C" fn describe_binder_failure(context: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let message = (*context.cast::<Status>()).to_string();
    emit(output, message.as_ptr(), message.len());
}
unsafe extern "C" fn destroy_binder_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Status>()));
}
unsafe extern "C" fn acquire_binder_exception(context: *const c_void,
    output: *mut OriginalException) -> u8 {
    let Some(exception) = (*context.cast::<Status>()).local_exception() else { return 0; };
    let (object, readout, retain, release) = exception.clone().into_raw_parts();
    *output = OriginalException { object, readout, retain: Some(retain), release: Some(release) };
    1
}

struct HostInner { ops: HostOperations }
unsafe impl Send for HostInner {}
unsafe impl Sync for HostInner {}
impl Drop for HostInner {
    fn drop(&mut self) { unsafe { self.ops.release.unwrap()(self.ops.context) }; }
}

#[derive(Clone)]
pub(crate) struct StatsHost(Arc<HostInner>);
impl StatsHost {
    pub(crate) unsafe fn adopt(operations: *const HostOperations) -> Result<Self, String> {
        let operations = operations.as_ref().ok_or_else(|| "null StatsCompanion host".to_owned())?;
        if operations.struct_size as usize != std::mem::size_of::<HostOperations>()
            || operations.abi_version != ABI_VERSION || operations.context.is_null() {
            return Err("invalid StatsCompanion host header".to_owned());
        }
        let required = [operations.release.is_some(), operations.enforce_calling_or_self_permission.is_some(),
            operations.check_permission.is_some(), operations.create_handler_thread.is_some(),
            operations.schedule_handler.is_some(), operations.quit_handler.is_some(),
            operations.release_handler.is_some(), operations.schedule_context_main.is_some(),
            operations.elapsed_realtime_millis.is_some(), operations.get_alarm_manager.is_some(),
            operations.release_alarm_manager.is_some(), operations.create_alarm_listener.is_some(),
            operations.set_exact_elapsed_realtime_alarm.is_some(), operations.cancel_alarm.is_some(),
            operations.release_alarm_listener.is_some(),
            operations.create_partial_wake_lock.is_some(), operations.acquire_wake_lock.is_some(),
            operations.release_wake_lock.is_some(), operations.destroy_wake_lock.is_some(),
            operations.visit_user_handles.is_some(), operations.visit_uid_map_packages.is_some(),
            operations.visit_package_info.is_some(), operations.register_receiver.is_some(),
            operations.unregister_receiver.is_some(), operations.release_receiver.is_some(),
            operations.send_broadcast.is_some(), operations.register_device_config_listener.is_some(),
            operations.release_device_config_listener.is_some(),
            operations.read_device_config_properties.is_some(),
            operations.sha256.is_some(),
            operations.attach_stats_manager_local_interface.is_some(),
            operations.clear_calling_identity.is_some(), operations.restore_calling_identity.is_some(),
            operations.calling_pid.is_some(), operations.calling_uid.is_some(),
            operations.is_remote_aidl_exception.is_some(), operations.capture_binder_failure.is_some(),
            operations.clone_failure.is_some(), operations.release_failure.is_some(),
            operations.create_thread.is_some(), operations.start_thread.is_some(),
            operations.release_thread.is_some()];
        if required.iter().any(|present| !present) {
            return Err("StatsCompanion host omitted a required operation".to_owned());
        }
        Ok(Self(Arc::new(HostInner { ops: *operations })))
    }

    fn ops(&self) -> &HostOperations { &self.0.ops }

    pub(crate) fn capture_failure(&self, status: Status) -> *mut c_void {
        if let Some(original) = host_failure(&status) { return unsafe {
            original.host.ops().clone_failure.unwrap()(original.host.ops().context, original.failure)
        }; }
        unsafe { self.ops().capture_binder_failure.unwrap()(self.ops().context, OwnedBinderFailure {
            context: Box::into_raw(Box::new(status)).cast(), describe: Some(describe_binder_failure),
            destroy: Some(destroy_binder_failure), acquire_local_exception: Some(acquire_binder_exception),
        }) }
    }


    pub(crate) fn enforce_calling_or_self_permission(&self, permission: &str,
        message: Option<&str>) -> binder::Result<()> {
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().enforce_calling_or_self_permission.unwrap()(
            self.ops().context, view(permission), u8::from(message.is_some()),
            view(message.unwrap_or("")), &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes) }
    }

    pub(crate) fn check_permission(&self, permission: &str, pid: i32, uid: i32)
        -> binder::Result<i32> {
        let mut result = 0;
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().check_permission.unwrap()(self.ops().context,
            view(permission), pid, uid, &mut result, &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        Ok(result)
    }

    pub(crate) fn elapsed_realtime_millis(&self) -> u64 {
        unsafe { self.ops().elapsed_realtime_millis.unwrap()(self.ops().context) }
    }

    pub(crate) fn sha256(&self, input: &[u8]) -> Result<[u8; 32], String> {
        let mut output = [0_u8; 32];
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe {
            self.ops().sha256.unwrap()(
                self.ops().context,
                BytesView {
                    data: input.as_ptr(),
                    size: input.len(),
                },
                output.as_mut_ptr(),
                &mut error,
            )
        };
        if code == OK {
            Ok(output)
        } else {
            Err(host_error(code, &error, &bytes))
        }
    }

    pub(crate) fn clear_calling_identity(&self) -> HostIdentity {
        let token = unsafe { self.ops().clear_calling_identity.unwrap()(self.ops().context) };
        HostIdentity { host: self.clone(), token, _thread_affinity: PhantomData }
    }

    pub(crate) fn calling_pid(&self) -> i32 {
        unsafe { self.ops().calling_pid.unwrap()(self.ops().context) }
    }

    pub(crate) fn calling_uid(&self) -> i32 {
        unsafe { self.ops().calling_uid.unwrap()(self.ops().context) }
    }
}

pub(crate) struct HostIdentity {
    host: StatsHost,
    token: i64,
    _thread_affinity: PhantomData<Rc<()>>,
}
impl Drop for HostIdentity {
    fn drop(&mut self) { unsafe { self.host.ops().restore_calling_identity.unwrap()(
        self.host.ops().context, self.token) }; }
}

struct TaskContext { host: StatsHost, work: Option<Box<dyn FnOnce() -> binder::Result<()> + Send>> }
unsafe extern "C" fn run_task(context: *mut c_void) -> *mut c_void {
    let context = &mut *context.cast::<TaskContext>();
    match context.work.take().map(|work| work()) {
        Some(Err(status)) => context.host.capture_failure(status),
        _ => std::ptr::null_mut(),
    }
}
unsafe extern "C" fn destroy_task(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<TaskContext>()));
}
fn task(host: &StatsHost, work: impl FnOnce() -> binder::Result<()> + Send + 'static) -> Task {
    Task { context: Box::into_raw(Box::new(TaskContext { host: host.clone(), work: Some(Box::new(work)) })).cast(),
        run: Some(run_task), destroy: Some(destroy_task) }
}

// Original Thread reference, separate from HandlerThread and its Looper.
pub(crate) struct HostThread { host: StatsHost, raw: NonNull<c_void> }
impl HostThread {
    pub(crate) fn create(host: &StatsHost,
        work: impl FnOnce() -> binder::Result<()> + Send + 'static) -> binder::Result<Self> {
        let mut raw = std::ptr::null_mut();
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { host.ops().create_thread.unwrap()(host.ops().context,
            task(host, work), &mut raw, &mut status, &mut error) };
        unsafe { binder_result(host, code, &status, &error, &bytes)?; }
        Ok(Self { host: host.clone(), raw: NonNull::new(raw).expect("constructed Thread") })
    }
    pub(crate) fn start(&self) -> binder::Result<()> {
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.host.ops().start_thread.unwrap()(self.host.ops().context,
            self.raw.as_ptr(), &mut status, &mut error) };
        unsafe { binder_result(&self.host, code, &status, &error, &bytes) }
    }
}
impl Drop for HostThread {
    fn drop(&mut self) { unsafe { self.host.ops().release_thread.unwrap()(
        self.host.ops().context, self.raw.as_ptr()); } }
}

struct HandlerInner { host: StatsHost, raw: NonNull<c_void> }
unsafe impl Send for HandlerInner {}
unsafe impl Sync for HandlerInner {}
impl Drop for HandlerInner {
    fn drop(&mut self) { unsafe { self.host.ops().release_handler.unwrap()(
        self.host.ops().context, self.raw.as_ptr()) }; }
}
#[derive(Clone)]
pub(crate) struct HostHandler(Arc<HandlerInner>);
impl HostHandler {
    pub(crate) fn start(host: &StatsHost, name: &str, priority: i32) -> binder::Result<Self> {
        let mut raw = std::ptr::null_mut();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let mut status = empty_status();
        let code = unsafe { host.ops().create_handler_thread.unwrap()(
            host.ops().context, view(name), priority, &mut raw, &mut status, &mut error) };
        unsafe { binder_result(host, code, &status, &error, &bytes)?; }
        let raw = NonNull::new(raw).ok_or_else(|| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some("host returned a null Handler")))?;
        Ok(Self(Arc::new(HandlerInner { host: host.clone(), raw })))
    }

    pub(crate) fn execute_fallible(&self,
        work: impl FnOnce() -> binder::Result<()> + Send + 'static) -> Result<(), String> {
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.0.host.ops().schedule_handler.unwrap()(
            self.0.host.ops().context, self.0.raw.as_ptr(), task(&self.0.host, work), &mut error) };
        if code == OK { Ok(()) } else { Err(host_error(code, &error, &bytes)) }
    }

    pub(crate) fn quit(&self, safely: bool) -> Result<(), String> {
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.0.host.ops().quit_handler.unwrap()(
            self.0.host.ops().context, self.0.raw.as_ptr(), u8::from(safely), &mut error) };
        if code == OK { Ok(()) } else { Err(host_error(code, &error, &bytes)) }
    }
}

struct AlarmContext {
    host: StatsHost,
    callback: Arc<dyn Fn() -> binder::Result<()> + Send + Sync>,
}
unsafe extern "C" fn on_alarm(context: *mut c_void) -> *mut c_void {
    let callback = &*context.cast::<AlarmContext>();
    match (callback.callback)() {
        Ok(()) => std::ptr::null_mut(),
        Err(status) => callback.host.capture_failure(status),
    }
}
unsafe extern "C" fn destroy_alarm(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<AlarmContext>()));
}

struct AlarmListenerInner { host: StatsHost, raw: NonNull<c_void> }
unsafe impl Send for AlarmListenerInner {}
unsafe impl Sync for AlarmListenerInner {}
impl Drop for AlarmListenerInner {
    fn drop(&mut self) { unsafe { self.host.ops().release_alarm_listener.unwrap()(
        self.host.ops().context, self.raw.as_ptr()) }; }
}
#[derive(Clone)]
pub(crate) struct HostAlarmListener(Arc<AlarmListenerInner>);
impl HostAlarmListener {
    pub(crate) fn create(host: &StatsHost,
        callback: impl Fn() -> binder::Result<()> + Send + Sync + 'static) -> binder::Result<Self> {
        let callback = Box::new(AlarmContext {
            host: host.clone(), callback: Arc::new(callback),
        });
        let context = Box::into_raw(callback).cast();
        let mut raw = std::ptr::null_mut();
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { host.ops().create_alarm_listener.unwrap()(host.ops().context,
            AlarmCallback { context, on_alarm: Some(on_alarm), destroy: Some(destroy_alarm) },
            &mut raw, &mut status, &mut error) };
        if let Err(status) = unsafe { binder_result(host, code, &status, &error, &bytes) } {
            unsafe { destroy_alarm(context) };
            return Err(status);
        }
        if raw.is_null() {
            unsafe { destroy_alarm(context) };
            return Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("host returned a null alarm listener")));
        }
        Ok(Self(Arc::new(AlarmListenerInner {
            host: host.clone(), raw: NonNull::new(raw).expect("checked alarm listener") })))
    }

    pub(crate) fn set_exact_elapsed_realtime(&self, manager: &HostAlarmManager,
        handler: &HostHandler, trigger_millis: i64, tag: &str) -> binder::Result<()> {
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.0.host.ops().set_exact_elapsed_realtime_alarm.unwrap()(
            self.0.host.ops().context, manager.0.raw.as_ptr(), self.0.raw.as_ptr(),
            handler.0.raw.as_ptr(), trigger_millis, view(tag),
            &mut status, &mut error) };
        unsafe { binder_result(&self.0.host, code, &status, &error, &bytes) }
    }

    pub(crate) fn cancel(&self, manager: &HostAlarmManager) -> binder::Result<()> {
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.0.host.ops().cancel_alarm.unwrap()(self.0.host.ops().context,
            manager.0.raw.as_ptr(), self.0.raw.as_ptr(), &mut status, &mut error) };
        unsafe { binder_result(&self.0.host, code, &status, &error, &bytes) }
    }
}

struct AlarmManagerInner { host: StatsHost, raw: NonNull<c_void> }
unsafe impl Send for AlarmManagerInner {}
unsafe impl Sync for AlarmManagerInner {}
impl Drop for AlarmManagerInner {
    fn drop(&mut self) { unsafe { self.host.ops().release_alarm_manager.unwrap()(
        self.host.ops().context, self.raw.as_ptr()) }; }
}
#[derive(Clone)]
pub(crate) struct HostAlarmManager(Arc<AlarmManagerInner>);
impl StatsHost {
    pub(crate) fn alarm_manager(&self) -> binder::Result<Option<HostAlarmManager>> {
        let mut raw = std::ptr::null_mut();
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().get_alarm_manager.unwrap()(self.ops().context,
            &mut raw, &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        Ok(NonNull::new(raw).map(|raw| HostAlarmManager(Arc::new(AlarmManagerInner {
            host: self.clone(), raw,
        }))))
    }
}

pub(crate) struct HostWakeLock { host: StatsHost, raw: NonNull<c_void> }
unsafe impl Send for HostWakeLock {}
// All PowerManager.WakeLock operations retain the original shared owner's monitor.
unsafe impl Sync for HostWakeLock {}
impl HostWakeLock {
    pub(crate) fn create(host: &StatsHost, tag: &str) -> binder::Result<Self> {
        let mut raw = std::ptr::null_mut();
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { host.ops().create_partial_wake_lock.unwrap()(host.ops().context,
            view(tag), &mut raw, &mut status, &mut error) };
        unsafe { binder_result(host, code, &status, &error, &bytes)?; }
        let raw = NonNull::new(raw).ok_or_else(|| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some("host returned a null wake lock")))?;
        Ok(Self { host: host.clone(), raw })
    }
    pub(crate) fn acquire(&self) -> binder::Result<()> {
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.host.ops().acquire_wake_lock.unwrap()(self.host.ops().context,
            self.raw.as_ptr(), &mut status, &mut error) };
        unsafe { binder_result(&self.host, code, &status, &error, &bytes)?; }
        Ok(())
    }
    pub(crate) fn release(&self) -> binder::Result<()> {
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.host.ops().release_wake_lock.unwrap()(self.host.ops().context,
            self.raw.as_ptr(), &mut status, &mut error) };
        unsafe { binder_result(&self.host, code, &status, &error, &bytes)?; }
        Ok(())
    }
}
impl Drop for HostWakeLock {
    fn drop(&mut self) {
        // Finalization belongs to the shared PowerManager.WakeLock owner, not an extra
        // release() that would mutate the original reference counters on failed start.
        unsafe { self.host.ops().destroy_wake_lock.unwrap()(
            self.host.ops().context, self.raw.as_ptr()) };
    }
}

#[derive(Clone)]
pub(crate) struct HostPackageInfo {
    pub(crate) package_name: String,
    pub(crate) uid: i32,
    pub(crate) version_code: i64,
    pub(crate) version_name: Option<String>,
    pub(crate) installer_package_name: String,
    pub(crate) signing_certificate_blob: Vec<u8>,
}

unsafe extern "C" fn visit_users(context: *mut c_void, users: *const i32, count: usize,
    error: *mut ErrorBuffer) -> i32 {
    let output = &mut *context.cast::<Result<Vec<i32>, String>>();
    if count != 0 && users.is_null() {
        let message = "null user array".to_owned();
        *output = Err(message.clone());
        return write_callback_result(Err(message), error);
    }
    *output = Ok(if count == 0 { Vec::new() } else {
        std::slice::from_raw_parts(users, count).to_vec()
    });
    (*error).size = 0;
    OK
}

unsafe fn copy_packages(packages: *const PackageInfo, count: usize)
    -> Result<Vec<HostPackageInfo>, String> {
    if count != 0 && packages.is_null() { return Err("null package array".to_owned()); }
    let packages = if count == 0 { &[] } else { std::slice::from_raw_parts(packages, count) };
    packages.iter().map(|info| Ok(HostPackageInfo {
        package_name: text(info.package_name)?, uid: info.uid, version_code: info.version_code,
        version_name: if info.version_name_present == 0 { None } else { Some(text(info.version_name)?) },
        installer_package_name: text(info.installer_package_name)?,
        signing_certificate_blob: bytes(info.signing_certificate_blob)?.to_vec(),
    })).collect()
}
unsafe extern "C" fn visit_packages(context: *mut c_void, packages: *const PackageInfo,
    count: usize, error: *mut ErrorBuffer) -> i32 {
    let output = &mut *context.cast::<Result<Vec<HostPackageInfo>, String>>();
    *output = copy_packages(packages, count);
    match output {
        Ok(_) => write_callback_result(Ok(()), error),
        Err(message) => write_callback_result(Err(message.clone()), error),
    }
}

impl StatsHost {
    pub(crate) fn user_handles(&self, exclude_dying: bool) -> binder::Result<Vec<i32>> {
        let mut output = Ok(Vec::new());
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().visit_user_handles.unwrap()(self.ops().context,
            u8::from(exclude_dying), (&mut output as *mut Result<Vec<i32>, String>).cast(),
            visit_users, &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        output.map_err(|message| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message)))
    }
    pub(crate) fn uid_map_packages(&self, users: &[i32])
        -> binder::Result<Vec<HostPackageInfo>> {
        let mut output = Ok(Vec::new());
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().visit_uid_map_packages.unwrap()(self.ops().context,
            users.as_ptr(), users.len(), (&mut output as *mut Result<Vec<HostPackageInfo>, String>).cast(),
            visit_packages, &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        output.map_err(|message| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message)))
    }
    pub(crate) fn package_info(&self, package_name: &str, uid: i32)
        -> binder::Result<Option<HostPackageInfo>> {
        let mut output = Ok(Vec::new());
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().visit_package_info.unwrap()(self.ops().context,
            view(package_name), uid,
            (&mut output as *mut Result<Vec<HostPackageInfo>, String>).cast(), visit_packages,
            &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        let mut output = output.map_err(|message| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message)))?;
        if output.len() > 1 { return Err(Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some("host returned multiple package records"))); }
        Ok(output.pop())
    }
}

pub(crate) struct HostBroadcastDelivery {
    pub(crate) action: String,
    pub(crate) intent_flags: u32,
    pub(crate) package_name: Option<String>,
    pub(crate) owner_payload: Vec<u8>,
}
struct ReceiverContext {
    host: StatsHost,
    callback: Arc<dyn Fn(HostBroadcastDelivery) -> binder::Result<()> + Send + Sync>,
}
unsafe extern "C" fn receive_broadcast(context: *mut c_void,
    delivery: *const BroadcastDelivery, error: *mut ErrorBuffer, failure: *mut *mut c_void) -> i32 {
    if failure.is_null() { return write_callback_result(Err("null broadcast failure output".to_owned()), error); }
    *failure = std::ptr::null_mut();
    let result = (|| -> Result<HostBroadcastDelivery, String> {
        let delivery = delivery.as_ref().ok_or_else(|| "null broadcast delivery".to_owned())?;
        let delivery = HostBroadcastDelivery {
            action: text(delivery.action)?, intent_flags: delivery.intent_flags,
            package_name: if delivery.package_name_present == 0 { None } else {
                Some(text(delivery.package_name)?)
            }, owner_payload: bytes(delivery.owner_payload)?.to_vec(),
        };
        Ok(delivery)
    })();
    let delivery = match result {
        Ok(delivery) => delivery,
        Err(message) => return write_callback_result(Err(message), error),
    };
    let callback = &*context.cast::<ReceiverContext>();
    match (callback.callback)(delivery) {
        Ok(()) => OK,
        Err(status) => { *failure = callback.host.capture_failure(status); HOST_FAILURE }
    }
}
unsafe extern "C" fn destroy_receiver(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<ReceiverContext>()));
}
fn write_callback_result(result: Result<(), String>, error: *mut ErrorBuffer) -> i32 {
    let Some(error) = (unsafe { error.as_mut() }) else { return HOST_FAILURE; };
    match result {
        Ok(()) => { error.size = 0; OK }
        Err(message) => {
            let length = message.len().min(error.capacity);
            if length != 0 && !error.data.is_null() {
                unsafe { std::ptr::copy_nonoverlapping(message.as_ptr(), error.data, length) };
            }
            error.size = length;
            HOST_FAILURE
        }
    }
}

struct ReceiverInner { host: StatsHost, raw: NonNull<c_void>, registered: Mutex<bool> }
unsafe impl Send for ReceiverInner {}
unsafe impl Sync for ReceiverInner {}
impl Drop for ReceiverInner {
    fn drop(&mut self) {
        // Original Context retains registered receivers independently of local references.
        // Only the explicit death/linkToDeath-failure paths unregister; partial sayHi failure
        // must not unregister receivers whose registration already succeeded.
        unsafe { self.host.ops().release_receiver.unwrap()(self.host.ops().context, self.raw.as_ptr()) };
    }
}
#[derive(Clone)]
pub(crate) struct HostReceiver(Arc<ReceiverInner>);
impl HostReceiver {
    pub(crate) fn register(host: &StatsHost, kind: u32, actions: &[&str], package_scheme: bool,
        user_id: i32, flags: u32,
        callback: impl Fn(HostBroadcastDelivery) -> binder::Result<()> + Send + Sync + 'static)
        -> binder::Result<Self> {
        let action_views = actions.iter().map(|action| view(action)).collect::<Vec<_>>();
        let spec = ReceiverSpec { kind, actions: action_views.as_ptr(),
            action_count: action_views.len(), package_data_scheme: u8::from(package_scheme),
            reserved: [0; 3], user_id, flags };
        let context = Box::into_raw(Box::new(ReceiverContext { host: host.clone(), callback: Arc::new(callback) })).cast();
        let mut raw = std::ptr::null_mut();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let mut status = empty_status();
        let code = unsafe { host.ops().register_receiver.unwrap()(host.ops().context, &spec,
            BroadcastCallback { context, on_receive: Some(receive_broadcast),
                destroy: Some(destroy_receiver) }, &mut raw, &mut status, &mut error) };
        // Host consumed callback on entry, including failure after dispatcher creation.
        unsafe { binder_result(host, code, &status, &error, &bytes)?; }
        if raw.is_null() {
            // The host consumed this callback on entry and may have retained its dispatcher
            // before the failing AMS call. Destroying it here would leave a dangling callback.
            return Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("host returned a null receiver")));
        }
        Ok(Self(Arc::new(ReceiverInner { host: host.clone(),
            raw: NonNull::new(raw).expect("checked receiver"), registered: Mutex::new(true) })))
    }
    fn unregister_inner(inner: &ReceiverInner) -> binder::Result<()> {
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let mut status = empty_status();
        let code = unsafe { inner.host.ops().unregister_receiver.unwrap()(
            inner.host.ops().context, inner.raw.as_ptr(), &mut status, &mut error) };
        unsafe { binder_result(&inner.host, code, &status, &error, &bytes)?; }
        *lock(&inner.registered) = false;
        Ok(())
    }
    pub(crate) fn unregister(&self) -> binder::Result<()> { Self::unregister_inner(&self.0) }
}

impl StatsHost {
    pub(crate) fn send_broadcast(&self, action: &str, intent_flags: u32, user_id: i32,
        required_permissions: &[&str]) -> binder::Result<()> {
        let permissions = required_permissions.iter().map(|permission| view(permission)).collect::<Vec<_>>();
        let request = BroadcastRequest { action: view(action), intent_flags, user_id,
            required_permissions: permissions.as_ptr(), required_permission_count: permissions.len() };
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let mut status = empty_status();
        let code = unsafe { self.ops().send_broadcast.unwrap()(self.ops().context, &request, &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes) }
    }
}

pub(crate) type HostDeviceConfigProperties = Vec<(String, Option<String>)>;
struct DeviceConfigContext {
    host: StatsHost,
    callback: Arc<dyn Fn(HostDeviceConfigProperties) -> binder::Result<()> + Send + Sync>,
}
unsafe fn copy_properties(properties: *const DeviceConfigProperty, count: usize)
    -> Result<HostDeviceConfigProperties, String> {
    if count != 0 && properties.is_null() { return Err("null DeviceConfig properties".to_owned()); }
    let properties = if count == 0 { &[] } else { std::slice::from_raw_parts(properties, count) };
    properties.iter().map(|property| Ok((text(property.name)?,
        if property.value_present == 0 { None } else { Some(text(property.value)?) }))).collect()
}
unsafe extern "C" fn device_config_callback(context: *mut c_void, _namespace: Utf8View,
    _generation: u64, properties: *const DeviceConfigProperty, count: usize,
    error: *mut ErrorBuffer, failure: *mut *mut c_void) -> i32 {
    if failure.is_null() { return write_callback_result(Err("null callback failure output".to_owned()), error); }
    *failure = std::ptr::null_mut();
    let properties = match copy_properties(properties, count) {
        Ok(properties) => properties,
        Err(message) => return write_callback_result(Err(message), error),
    };
    let callback = &*context.cast::<DeviceConfigContext>();
    match (callback.callback)(properties) {
        Ok(()) => OK,
        Err(status) => {
            *failure = callback.host.capture_failure(status);
            HOST_FAILURE
        }
    }
}
unsafe extern "C" fn destroy_device_config(context: *mut c_void) {
    Arc::decrement_strong_count(context.cast::<DeviceConfigContext>());
}
unsafe extern "C" fn retain_device_config(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<DeviceConfigContext>());
}
struct DeviceConfigInner { host: StatsHost, raw: NonNull<c_void> }
unsafe impl Send for DeviceConfigInner {}
unsafe impl Sync for DeviceConfigInner {}
impl Drop for DeviceConfigInner {
    fn drop(&mut self) { unsafe { self.host.ops().release_device_config_listener.unwrap()(
        self.host.ops().context, self.raw.as_ptr()) }; }
}
pub(crate) struct HostDeviceConfigRegistration(#[allow(dead_code)] Arc<DeviceConfigInner>);

unsafe extern "C" fn visit_properties(context: *mut c_void, _namespace: Utf8View,
    _generation: u64, properties: *const DeviceConfigProperty, count: usize,
    error: *mut ErrorBuffer) -> i32 {
    let output = &mut *context.cast::<Result<HostDeviceConfigProperties, String>>();
    *output = copy_properties(properties, count);
    match output {
        Ok(_) => write_callback_result(Ok(()), error),
        Err(message) => write_callback_result(Err(message.clone()), error),
    }
}
impl StatsHost {
    pub(crate) fn register_device_config_listener(&self, namespace: &str, calling_package: &str,
        callback: impl Fn(HostDeviceConfigProperties) -> binder::Result<()> + Send + Sync + 'static)
        -> binder::Result<HostDeviceConfigRegistration> {
        let context = Arc::into_raw(Arc::new(DeviceConfigContext {
            host: self.clone(), callback: Arc::new(callback),
        })).cast_mut().cast();
        let mut raw = std::ptr::null_mut();
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().register_device_config_listener.unwrap()(self.ops().context,
            view(namespace), view(calling_package), DeviceConfigCallback { context,
                on_properties: Some(device_config_callback), destroy: Some(destroy_device_config),
                retain: Some(retain_device_config) },
            &mut raw, &mut status, &mut error) };
        // Release only our input reference. The Framework may have retained the listener
        // before incrementNamespace failed; failure does not undo that original mutation.
        unsafe { destroy_device_config(context) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        if raw.is_null() {
            return Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("host returned a null DeviceConfig registration")));
        }
        Ok(HostDeviceConfigRegistration(Arc::new(DeviceConfigInner { host: self.clone(),
            raw: NonNull::new(raw).expect("checked DeviceConfig registration") })))
    }
    pub(crate) fn read_device_config_properties(&self, namespace: &str, calling_package: &str)
        -> binder::Result<HostDeviceConfigProperties> {
        let mut output = Ok(Vec::new());
        let mut status = empty_status();
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        let code = unsafe { self.ops().read_device_config_properties.unwrap()(self.ops().context,
            view(namespace), view(calling_package),
            (&mut output as *mut Result<HostDeviceConfigProperties, String>).cast(),
            visit_properties, &mut status, &mut error) };
        unsafe { binder_result(self, code, &status, &error, &bytes)?; }
        output.map_err(|message| Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(message)))
    }
}

extern "C" { fn AStatus_getMessage(status: *const c_void) -> *const std::ffi::c_char; }
fn status_view(status: &Status) -> (BinderStatus, Vec<u8>) {
    let message = unsafe {
        let raw = AStatus_getMessage(status.as_native().cast());
        if raw.is_null() { Vec::new() } else { std::ffi::CStr::from_ptr(raw).to_bytes().to_vec() }
    };
    (BinderStatus { exception_code: status.exception_code() as i32,
        transaction_error: status.raw_transaction_error(),
        service_specific_error: status.service_specific_error(),
        request_size: status.transaction_request_size().unwrap_or(0),
        request_size_present: u8::from(status.transaction_request_size().is_some()),
        reserved: [0; 3], message: Utf8View { data: message.as_ptr(), size: message.len() },
        message_context: std::ptr::null_mut(), release_message: None,
        failure: host_failure(status).map_or(std::ptr::null_mut(), |lease| lease.failure) }, message)
}
impl StatsHost {
    pub(crate) unsafe fn attach_stats_manager_local_interface(&self, binder: &binder::SpIBinder,
        descriptor: &str, context: *mut c_void, table: *const c_void,
        release: unsafe extern "C" fn(*mut c_void)) -> bool {
        let mut bytes = vec![0; ERROR_CAPACITY];
        let mut error = error_buffer(&mut bytes);
        self.ops().attach_stats_manager_local_interface.unwrap()(self.ops().context,
            binder.as_native() as *mut AIBinder, view(descriptor), context, table, release,
            &mut error) == OK
    }
    pub(crate) fn is_remote_aidl_exception(&self, status: &Status) -> bool {
        let (status, _message) = status_view(status);
        unsafe { self.ops().is_remote_aidl_exception.unwrap()(self.ops().context, &status) != 0 }
    }
}
