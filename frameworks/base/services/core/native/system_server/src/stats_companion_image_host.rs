// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin forwarding of the original system Context/ActivityThread to the StatsD APEX image.
//! Service policy, UID-map encoding, registration state and publication remain in that image.

use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, BroadcastResult, NativeBroadcastReceiver,
    NativeRegisteredReceiver, NativeSystemActivityThread, ReceiverRegistrationSpec,
    SendBroadcastOptions, SendBroadcastRequest,
};
use native_framework::native_alarm_manager_client::OnAlarmListener;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, HandlerThread};
use native_framework::native_intent::{Intent, IntentFilter};
use native_settings_client::{
    NativeDeviceConfigProperties,
};
use native_device_config_read::NativeDeviceConfigListenerRegistration;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_stats_companion_image_bindgen as abi;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;

type View = abi::NativeStatsCompanionUtf8ViewV1;
type ErrorBuffer = abi::NativeStatsCompanionErrorBufferV1;
type BinderStatus = abi::NativeStatsCompanionBinderStatusV1;
type HostOperations = abi::NativeStatsCompanionHostOperationsV1;
const OK: i32 = 0;
const HOST_FAILURE: i32 = 2;

extern "C" {
    fn native_handler_runtime_failure_clone(failure: *const c_void) -> *mut c_void;
    fn native_handler_runtime_failure_release(failure: *mut c_void);
    fn native_system_server_stats_companion_image_open_v1(
        image:*mut c_void,
        host: *mut *mut c_void,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_system_server_stats_companion_image_construct_v1(
        host: *mut c_void,
        dependencies: *const HostOperations,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_system_server_stats_companion_image_start_v1(
        host: *mut c_void,
        error: *mut ErrorBuffer,
        failure: *mut *mut c_void,
    ) -> i32;
    fn native_system_server_stats_companion_image_phase_v1(
        host: *mut c_void,
        phase: i32,
        error: *mut ErrorBuffer,
        failure: *mut *mut c_void,
    ) -> i32;
    fn native_system_server_stats_companion_image_close_v1(host: *mut c_void);
    fn native_system_server_stats_companion_sha256_v1(
        input: *const u8,
        size: usize,
        output: *mut u8,
        error: *mut ErrorBuffer,
    ) -> i32;
    fn native_framework_binder_attach_local(
        binder: *mut c_void,
        descriptor: *const u8,
        length: usize,
        context: *mut c_void,
        table: *const c_void,
        release: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> bool;
}

fn view(value: &str) -> View {
    View {
        data: value.as_ptr(),
        size: value.len(),
    }
}
unsafe fn text<'a>(value: View) -> Result<&'a str, String> {
    if value.size == 0 {
        return Ok("");
    }
    if value.data.is_null() || value.size > isize::MAX as usize {
        return Err("invalid StatsCompanion UTF-8 view".to_owned());
    }
    std::str::from_utf8(std::slice::from_raw_parts(value.data, value.size))
        .map_err(|error| error.to_string())
}
unsafe fn values<'a, T>(data: *const T, count: usize) -> Result<&'a [T], String> {
    if count == 0 {
        return Ok(&[]);
    }
    if data.is_null() || count > isize::MAX as usize / std::mem::size_of::<T>() {
        return Err("invalid StatsCompanion array view".to_owned());
    }
    Ok(std::slice::from_raw_parts(data, count))
}
unsafe fn failure(error: *mut ErrorBuffer, message: impl AsRef<str>) -> i32 {
    if let Some(error) = error.as_mut() {
        let bytes = message.as_ref().as_bytes();
        error.size = bytes.len();
        if !error.data.is_null() {
            ptr::copy_nonoverlapping(bytes.as_ptr(), error.data, bytes.len().min(error.capacity));
        }
    }
    HOST_FAILURE
}
unsafe fn string_result(error: *mut ErrorBuffer, result: Result<(), String>) -> i32 {
    match result {
        Ok(()) => OK,
        Err(message) => failure(error, message),
    }
}

struct ErrorStorage {
    bytes: Vec<u8>,
    buffer: ErrorBuffer,
}
impl ErrorStorage {
    fn new() -> Self {
        let mut bytes = vec![0; 4096];
        let buffer = ErrorBuffer {
            data: bytes.as_mut_ptr(),
            capacity: bytes.len(),
            size: 0,
        };
        Self { bytes, buffer }
    }
    fn result(&self, code: i32) -> Result<(), String> {
        if code == OK {
            return Ok(());
        }
        let size = self.buffer.size.min(self.bytes.len());
        let message = String::from_utf8_lossy(&self.bytes[..size]);
        Err(if self.buffer.size > size {
            format!(
                "{message} [diagnostic truncated: {} bytes]",
                self.buffer.size
            )
        } else if message.is_empty() {
            format!("StatsCompanion image operation failed: {code}")
        } else {
            message.into_owned()
        })
    }
}

unsafe extern "C" fn release_status_message(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<String>()));
}

// Retains the actual APEX-owned Status when its producer has no Throwable readout. Only the
// producer describes/destroys it; Rust layout and allocator ownership do not cross this ABI.
struct StatsOwnedFailure(abi::NativeStatsCompanionOwnedBinderFailureV1);
unsafe impl Send for StatsOwnedFailure {}
unsafe impl Sync for StatsOwnedFailure {}
impl std::fmt::Display for StatsOwnedFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn emit(output: *mut c_void, text: *const u8, size: usize) {
            if size != 0 {
                (*output.cast::<String>()).push_str(&String::from_utf8_lossy(
                    std::slice::from_raw_parts(text, size)));
            }
        }
        let mut description = String::new();
        if let Some(describe) = self.0.describe {
            unsafe { describe(self.0.context, (&mut description as *mut String).cast(), Some(emit)); }
        }
        f.write_str(&description)
    }
}
impl std::fmt::Debug for StatsOwnedFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for StatsOwnedFailure {}
impl Drop for StatsOwnedFailure {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy { unsafe { destroy(self.0.context); } }
    }
}
unsafe extern "C" fn capture_binder_failure(_context: *mut c_void,
    failure: abi::NativeStatsCompanionOwnedBinderFailureV1) -> *mut c_void {
    let owned = StatsOwnedFailure(failure);
    let mut original: abi::NativeStatsCompanionOriginalExceptionV1 = std::mem::zeroed();
    if owned.0.acquire_local_exception.map_or(false, |acquire|
        acquire(owned.0.context, &mut original) != 0) {
        let release = original.release.expect("Stats original exception release");
        if let Some(readout) = original.readout
            .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() {
            if readout.print_stack.is_some() {
                // acquire_local_exception transferred one original lease. Its own object,
                // not the Status wrapper, is the context for every borrowed readout operation.
                return CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                    error: native_thread_abi::Failure { payload: original.object,
                        destroy: Some(release), describe: readout.describe },
                    thread_death: readout.thread_death, print_stack: readout.print_stack,
                    readout: native_thread_abi::BorrowedException {
                        context: original.object, operations: *readout },
                }).into_owned_handle();
            }
        }
        release(original.object);
    }
    CallbackFailure::new(owned).into_owned_handle()
}
unsafe extern "C" fn clone_failure(_context: *mut c_void, failure: *mut c_void) -> *mut c_void {
    native_handler_runtime_failure_clone(failure)
}
unsafe extern "C" fn release_failure(_context: *mut c_void, failure: *mut c_void) {
    native_handler_runtime_failure_release(failure);
}
unsafe fn binder_result(status: *mut BinderStatus, result: binder::Result<()>) -> i32 {
    let Some(output) = status.as_mut() else { return HOST_FAILURE; };
    // This carries every field available from the original NDK Status unchanged across this
    // image boundary. It does not recover raw C++ codes already pruned by an upstream NDK edge.
    *output = std::mem::zeroed();
    match result {
        Ok(()) => OK,
        Err(error) => {
            let message = Box::new(error.exception_message());
            output.exception_code = error.exception_code() as i32;
            output.transaction_error = error.transaction_error() as i32;
            output.service_specific_error = error.service_specific_error();
            output.request_size = error.transaction_request_size().unwrap_or(0);
            output.request_size_present = u8::from(error.transaction_request_size().is_some());
            output.message = view(&message);
            output.message_context = Box::into_raw(message).cast();
            output.release_message = Some(release_status_message);
            output.failure = match native_framework::native_binder_death::proxy::into_uncaught_exception(error) {
                Ok(failure) => CallbackFailure::from_uncaught(failure),
                Err(status) => CallbackFailure::new(status),
            }.into_owned_handle();
            HOST_FAILURE
        }
    }
}
unsafe fn callback_result(status: *mut BinderStatus, result: Result<(), CallbackFailure>) -> i32 {
    let Some(output) = status.as_mut() else { return HOST_FAILURE; };
    *output = std::mem::zeroed();
    match result {
        Ok(()) => OK,
        Err(failure) => {
            // This scalar is diagnostic only. The image retains and returns the original
            // shared failure, never reconstructing it from this generic status shape.
            output.exception_code = binder::ExceptionCode::ILLEGAL_STATE as i32;
            output.failure = failure.into_owned_handle();
            HOST_FAILURE
        }
    }
}
fn diagnostic_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}
fn broadcast_failure(error: native_framework::native_activity_thread_runtime::BroadcastSendError) -> CallbackFailure {
    use native_framework::native_activity_thread_runtime::BroadcastSendError;
    match &error {
        BroadcastSendError::RemoteFromSystemServer(status) | BroadcastSendError::Exception(status) => {
            if let Some(original) = native_framework::native_binder_death::proxy::uncaught_exception(status) {
                return unsafe { CallbackFailure::from_uncaught(original) };
            }
        }
        BroadcastSendError::InvalidArgument(_) => {}
    }
    CallbackFailure::new(error)
}
fn null_manager(name: &str) -> binder::Status {
    binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some(format!("{name} is null")),
    )
}

unsafe extern "C" fn sha256(
    _context: *mut c_void,
    input: abi::NativeStatsCompanionBytesViewV1,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    let input = match values(input.data, input.size) {
        Ok(input) => input,
        Err(message) => return failure(error, message),
    };
    native_system_server_stats_companion_sha256_v1(input.as_ptr(), input.len(), output, error)
}

struct ContextLease {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    device_config: SystemServerDeviceConfig,
}
unsafe fn context<'a>(opaque: *mut c_void) -> &'a ContextLease {
    &*opaque.cast::<ContextLease>()
}
unsafe extern "C" fn release_context(opaque: *mut c_void) {
    drop(Box::from_raw(opaque.cast::<ContextLease>()));
}
unsafe extern "C" fn enforce_permission(
    opaque: *mut c_void,
    permission: View,
    message_present: u8,
    message: View,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let result: Result<binder::Result<()>, String> = (|| {
        let permission = text(permission)?;
        let message = if message_present != 0 {
            Some(text(message)?)
        } else {
            None
        };
        Ok(context(opaque)
            .context
            .enforce_calling_or_self_permission(permission, message))
    })();
    match result {
        Ok(result) => binder_result(status, result),
        Err(message) => failure(error, message),
    }
}
unsafe extern "C" fn check_permission(
    opaque: *mut c_void,
    permission: View,
    pid: i32,
    uid: i32,
    output: *mut i32,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let permission = match text(permission) {
        Ok(value) => value,
        Err(message) => return failure(error, message),
    };
    binder_result(
        status,
        context(opaque)
            .context
            .check_permission(Some(permission), pid, uid)
            .map(|result| *output = result),
    )
}

struct Task(abi::NativeStatsCompanionTaskV1);
// The image supplies a Send callback lease and remains process-loaded until all callbacks die.
unsafe impl Send for Task {}
impl Task {
    fn run(self) -> Result<(), CallbackFailure> {
        unsafe {
            if let Some(run) = self.0.run {
                let failure = run(self.0.context);
                if !failure.is_null() {
                    return Err(CallbackFailure::from_owned_handle(failure));
                }
            }
        }
        Ok(())
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        unsafe {
            if let Some(destroy) = self.0.destroy {
                destroy(self.0.context);
            }
        }
    }
}
struct HandlerLease {
    thread: HandlerThread,
    handler: Handler,
}
// Thread's body and failures stay in their producing images/shared Runtime. This adapter
// supplies no worker pool, Looper, thread name, priority or independent exception policy.
unsafe extern "C" fn run_thread_task(opaque: *mut c_void, _: *const c_void)
    -> native_thread_client::UncaughtFailure {
    let task = &*opaque.cast::<Task>();
    let failure = task.0.run.expect("image Thread body")(task.0.context);
    if failure.is_null() { return native_thread_client::UncaughtFailure::success(); }
    let failure = CallbackFailure::from_owned_handle(failure);
    if let Some(original) = failure.uncaught() { return original; }
    native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure {
            payload: Box::into_raw(Box::new(failure)).cast(),
            destroy: Some(release_thread_failure), describe: Some(describe_thread_failure),
        },
        thread_death: false, print_stack: Some(print_thread_failure),
        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
    }
}
unsafe extern "C" fn release_thread_failure(opaque: *mut c_void) {
    drop(Box::from_raw(opaque.cast::<CallbackFailure>()));
}
unsafe extern "C" fn describe_thread_failure(opaque: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let description = (*opaque.cast::<CallbackFailure>()).to_string();
    emit(output, description.as_ptr(), description.len());
}
unsafe extern "C" fn print_thread_failure(_: *const c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(
        native_throwable_print_abi::FormatCode::UnsupportedReadout)
}
unsafe extern "C" fn release_thread_task(opaque: *mut c_void) {
    drop(Box::from_raw(opaque.cast::<Task>()));
}
#[derive(Debug)]
enum ThreadFailure {
    Construction(native_thread_client::ConstructionError),
    Start(native_thread_client::StartResult),
}
impl std::fmt::Display for ThreadFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Construction(error) => write!(output, "Thread constructor: {error:?}"),
            Self::Start(error) => write!(output, "Thread.start: {error:?}"),
        }
    }
}
impl std::error::Error for ThreadFailure {}
unsafe extern "C" fn create_thread(_context: *mut c_void,
    task: abi::NativeStatsCompanionTaskV1, output: *mut *mut c_void,
    status: *mut BinderStatus, _error: *mut ErrorBuffer) -> i32 {
    *output = ptr::null_mut();
    let run = native_thread_client::Run {
        context: Box::into_raw(Box::new(Task(task))).cast(),
        invoke: run_thread_task, release: release_thread_task,
    };
    let result = match native_thread_client::Thread::create_unnamed(Some(run)) {
        Ok(thread) => { *output = Box::into_raw(Box::new(thread)).cast(); Ok(()) }
        Err(error) => {
            release_thread_task(run.context);
            Err(match error.uncaught() {
                Some(original) => CallbackFailure::from_uncaught(original),
                None => CallbackFailure::new(ThreadFailure::Construction(error)),
            })
        }
    };
    callback_result(status, result)
}
unsafe extern "C" fn start_thread(_context: *mut c_void, thread: *mut c_void,
    status: *mut BinderStatus, _error: *mut ErrorBuffer) -> i32 {
    let result = (*thread.cast::<native_thread_client::Thread>()).start();
    callback_result(status, if result.code == 0 { Ok(()) } else {
        Err(match native_thread_client::start_failure_uncaught(&result) {
            Some(original) => CallbackFailure::from_uncaught(original),
            None => CallbackFailure::new(ThreadFailure::Start(result)),
        })
    })
}
unsafe extern "C" fn release_thread(_context: *mut c_void, thread: *mut c_void) {
    drop(Box::from_raw(thread.cast::<native_thread_client::Thread>()));
}
unsafe extern "C" fn create_handler(
    _context: *mut c_void,
    name: View,
    priority: i32,
    output: *mut *mut c_void,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    *output = ptr::null_mut();
    let name = match text(name) { Ok(name) => name, Err(message) => return failure(error, message) };
    callback_result(
        status,
        (|| {
            let thread =
                HandlerThread::start(name, priority)
                    .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
            let handler = thread.thread_handler()?;
            *output = Box::into_raw(Box::new(HandlerLease { thread, handler })).cast();
            Ok(())
        })(),
    )
}
unsafe extern "C" fn schedule_handler(
    _context: *mut c_void,
    handler: *mut c_void,
    task: abi::NativeStatsCompanionTaskV1,
    error: *mut ErrorBuffer,
) -> i32 {
    let task = Task(task);
    let handler = &*handler.cast::<HandlerLease>();
    string_result(
        error,
        HandlerExecutor::new(&handler.handler)
            .execute_fallible(move || task.run())
            .map_err(|error| error.to_string()),
    )
}
unsafe extern "C" fn quit_handler(
    _context: *mut c_void,
    handler: *mut c_void,
    safely: u8,
    error: *mut ErrorBuffer,
) -> i32 {
    string_result(
        error,
        (*handler.cast::<HandlerLease>())
            .thread
            .quit(safely != 0)
            .map(|_| ()) // Existing glue completion reports exceptions, not the ignored bool.
            .map_err(|error| error.to_string()),
    )
}
unsafe extern "C" fn release_handler(_context: *mut c_void, handler: *mut c_void) {
    drop(Box::from_raw(handler.cast::<HandlerLease>()));
}
unsafe extern "C" fn schedule_main(
    opaque: *mut c_void,
    task: abi::NativeStatsCompanionTaskV1,
    error: *mut ErrorBuffer,
) -> i32 {
    let task = Task(task);
    string_result(
        error,
        context(opaque)
            .activity_thread
            .main_executor()
            .execute_fallible(move || task.run())
            .map_err(|error| error.to_string()),
    )
}
unsafe extern "C" fn elapsed(_context: *mut c_void) -> u64 {
    native_framework::native_handler_runtime::elapsed_realtime_millis()
}

unsafe extern "C" fn get_alarm_manager(
    opaque: *mut c_void,
    output: *mut *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    *output = ptr::null_mut();
    binder_result(
        status,
        context(opaque).context.alarm_manager().map(|manager| {
            if let Some(manager) = manager {
                *output = Box::into_raw(Box::new(manager)).cast();
            }
        }),
    )
}
unsafe extern "C" fn release_alarm_manager(_context: *mut c_void, manager: *mut c_void) {
    if !manager.is_null() {
        drop(Box::from_raw(manager.cast::<NativeContextAlarmManager>()));
    }
}
struct AlarmCallback(abi::NativeStatsCompanionAlarmCallbackV1);
unsafe impl Send for AlarmCallback {}
unsafe impl Sync for AlarmCallback {}
impl AlarmCallback {
    fn run(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { self.0.on_alarm.expect("image alarm callback")(self.0.context) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
impl Drop for AlarmCallback {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy {
            unsafe { destroy(self.0.context); }
        }
    }
}
unsafe extern "C" fn create_alarm_listener(
    _context: *mut c_void,
    callback: abi::NativeStatsCompanionAlarmCallbackV1,
    output: *mut *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    *output = ptr::null_mut();
    let callback = AlarmCallback(callback);
    let listener = OnAlarmListener::new(move || callback.run());
    *output = Box::into_raw(Box::new(listener)).cast();
    binder_result(status, Ok(()))
}
unsafe extern "C" fn set_alarm(
    _context: *mut c_void,
    manager: *mut c_void,
    listener: *mut c_void,
    handler: *mut c_void,
    trigger: i64,
    tag: View,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let tag = match text(tag) {
        Ok(tag) => tag,
        Err(message) => return failure(error, message),
    };
    let result = manager
        .cast::<NativeContextAlarmManager>()
        .as_ref()
        .ok_or_else(|| null_manager("AlarmManager"))
        .and_then(|manager| manager.set_listener(3, trigger, 0, 0, Some(tag),
            &*listener.cast(), Some(&(*handler.cast::<HandlerLease>()).handler), None));
    binder_result(status, result)
}
unsafe extern "C" fn cancel_alarm(
    _context: *mut c_void,
    manager: *mut c_void,
    listener: *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    binder_result(
        status,
        manager
            .cast::<NativeContextAlarmManager>()
            .as_ref()
            .ok_or_else(|| null_manager("AlarmManager"))
            .and_then(|manager| manager.cancel_listener(&*listener.cast())),
    )
}
unsafe extern "C" fn release_alarm_listener(_context: *mut c_void, listener: *mut c_void) {
    drop(Box::from_raw(listener.cast::<OnAlarmListener>()));
}
unsafe extern "C" fn create_wake_lock(
    opaque: *mut c_void,
    tag: View,
    output: *mut *mut c_void,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    *output = ptr::null_mut();
    let tag = match text(tag) {
        Ok(tag) => tag,
        Err(message) => return failure(error, message),
    };
    binder_result(
        status,
        context(opaque)
            .context
            .power_manager()
            .and_then(|manager| manager.ok_or_else(|| null_manager("PowerManager")))
            .and_then(|manager| {
                manager
                    .new_partial_wake_lock(tag)
                    .map_err(binder::Status::from)
            })
            .map(|wake_lock| *output = Box::into_raw(Box::new(wake_lock)).cast()),
    )
}
unsafe extern "C" fn acquire_wake_lock(
    _context: *mut c_void,
    wake_lock: *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    binder_result(
        status,
        (*wake_lock.cast::<native_framework::native_power_manager_client::PowerWakeLock>())
            .acquire(),
    )
}
unsafe extern "C" fn release_wake_lock(
    _context: *mut c_void,
    wake_lock: *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    binder_result(
        status,
        (*wake_lock.cast::<native_framework::native_power_manager_client::PowerWakeLock>())
            .release(),
    )
}
unsafe extern "C" fn destroy_wake_lock(_context: *mut c_void, wake_lock: *mut c_void) {
    drop(Box::from_raw(
        wake_lock.cast::<native_framework::native_power_manager_client::PowerWakeLock>(),
    ));
}

unsafe extern "C" fn visit_users(
    opaque: *mut c_void,
    exclude_dying: u8,
    visitor_context: *mut c_void,
    visitor: abi::NativeStatsCompanionVisitUsersV1,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let result = context(opaque)
        .context
        .user_manager()
        .and_then(|manager| manager.ok_or_else(|| null_manager("UserManager")))
        .and_then(|manager| manager.user_handles(exclude_dying != 0));
    match result {
        Ok(users) => {
            binder_result(status, Ok(()));
            visitor.unwrap()(visitor_context, users.as_ptr(), users.len(), error)
        }
        Err(error) => binder_result(status, Err(error)),
    }
}
fn package_views(
    packages: &[native_framework::native_package_client::StatsdPackageInfo],
) -> Vec<abi::NativeStatsCompanionPackageInfoV1> {
    packages
        .iter()
        .map(|package| abi::NativeStatsCompanionPackageInfoV1 {
            package_name: view(&package.packageName),
            uid: package.uid,
            version_code: package.versionCode,
            version_name_present: u8::from(package.versionName.is_some()),
            reserved: [0; 7],
            version_name: view(package.versionName.as_deref().unwrap_or("")),
            installer_package_name: view(&package.installerPackageName),
            signing_certificate_blob: abi::NativeStatsCompanionBytesViewV1 {
                data: package.signingCertificateBlob.as_ptr(),
                size: package.signingCertificateBlob.len(),
            },
        })
        .collect()
}
unsafe extern "C" fn visit_uid_map(
    opaque: *mut c_void,
    users: *const i32,
    user_count: usize,
    visitor_context: *mut c_void,
    visitor: abi::NativeStatsCompanionVisitPackagesV1,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let users = match values(users, user_count) {
        Ok(users) => users,
        Err(message) => return failure(error, message),
    };
    let result = context(opaque)
        .context
        .package_manager()
        .and_then(|manager| manager.ok_or_else(|| null_manager("PackageManager")))
        .and_then(|manager| manager.statsd_uid_map_packages(users));
    match result {
        Ok(packages) => {
            binder_result(status, Ok(()));
            let views = package_views(&packages);
            visitor.unwrap()(visitor_context, views.as_ptr(), views.len(), error)
        }
        Err(error) => binder_result(status, Err(error)),
    }
}
unsafe extern "C" fn visit_package(
    opaque: *mut c_void,
    package: View,
    uid: i32,
    visitor_context: *mut c_void,
    visitor: abi::NativeStatsCompanionVisitPackagesV1,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let package = match text(package) {
        Ok(package) => package,
        Err(message) => return failure(error, message),
    };
    let result = context(opaque)
        .context
        .package_manager()
        .and_then(|manager| manager.ok_or_else(|| null_manager("PackageManager")))
        .and_then(|manager| manager.statsd_package_info(package, uid));
    match result {
        Ok(package) => {
            binder_result(status, Ok(()));
            let packages: Vec<_> = package.into_iter().collect();
            let views = package_views(&packages);
            visitor.unwrap()(visitor_context, views.as_ptr(), views.len(), error)
        }
        Err(error) => binder_result(status, Err(error)),
    }
}

struct CallbackLease {
    context: *mut c_void,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
}
unsafe impl Send for CallbackLease {}
unsafe impl Sync for CallbackLease {}
impl Drop for CallbackLease {
    fn drop(&mut self) {
        unsafe {
            if let Some(release) = self.release {
                release(self.context);
            }
        }
    }
}
struct Receiver {
    callback: abi::NativeStatsCompanionBroadcastCallbackV1,
    _lease: Arc<CallbackLease>,
}
unsafe impl Send for Receiver {}
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let package = delivery.intent.data.scheme_specific_part.as_deref();
        let forwarded = abi::NativeStatsCompanionBroadcastDeliveryV1 {
            action: view(delivery.intent.action.as_deref().unwrap_or("")),
            intent_flags: delivery.intent.flags,
            package_name_present: u8::from(package.is_some()),
            reserved: [0; 3],
            package_name: view(package.unwrap_or("")),
            owner_payload: abi::NativeStatsCompanionBytesViewV1 {
                data: delivery.owner_payload.as_ptr(),
                size: delivery.owner_payload.len(),
            },
        };
        let mut error = ErrorStorage::new();
        let mut failure = ptr::null_mut();
        let code = unsafe {
            self.callback.on_receive.unwrap()(self.callback.context, &forwarded,
                &mut error.buffer, &mut failure)
        };
        if !failure.is_null() {
            return Err(native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original(unsafe {
                CallbackFailure::from_owned_handle(failure)
            }));
        }
        error.result(code).map_err(Into::into)
    }
}
unsafe extern "C" fn register_receiver(
    opaque: *mut c_void,
    spec: *const abi::NativeStatsCompanionReceiverSpecV1,
    callback: abi::NativeStatsCompanionBroadcastCallbackV1,
    output: *mut *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    *output = ptr::null_mut();
    // The image transfers one callback reference on entry, not on successful AMS return.
    // Validation failure releases it here; once Context has retained the dispatcher, that
    // dispatcher/queued Args retain it even if registration throws and no handle is returned.
    let lease = Arc::new(CallbackLease {
        context: callback.context,
        release: callback.destroy,
    });
    callback_result(
        status,
        (|| {
            let spec = spec.as_ref().ok_or_else(|| diagnostic_failure("missing receiver spec"))?;
            let mut filter = IntentFilter::default();
            for action in values(spec.actions, spec.action_count).map_err(diagnostic_failure)? {
                filter.add_action(text(*action).map_err(diagnostic_failure)?);
            }
            if spec.package_data_scheme != 0 {
                filter.add_data_scheme("package");
            }
            let receiver = Receiver {
                callback,
                _lease: lease.clone(),
            };
            let (registration, _sticky) = context(opaque).activity_thread.register_receiver(
                Some(Box::new(receiver)),
                ReceiverRegistrationSpec {
                    filter,
                    package_name: "android".to_owned(),
                    feature_id: None,
                    receiver_id: None,
                    required_permission: None,
                    user_id: spec.user_id,
                    flags: spec.flags,
                },
            ).map_err(|error| error.into_callback_failure())?;
            let registration =
                registration.ok_or_else(|| diagnostic_failure("ActivityThread returned no registered receiver"))?;
            *output = Box::into_raw(Box::new(registration)).cast();
            Ok(())
        })(),
    )
}
unsafe extern "C" fn unregister_receiver(
    _context: *mut c_void,
    receiver: *mut c_void,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    callback_result(
        status,
        (*receiver.cast::<NativeRegisteredReceiver>()).unregister_typed()
            .map_err(|error| error.into_callback_failure()),
    )
}
unsafe extern "C" fn release_receiver(_context: *mut c_void, receiver: *mut c_void) {
    drop(Box::from_raw(receiver.cast::<NativeRegisteredReceiver>()));
}
unsafe extern "C" fn send_broadcast(
    opaque: *mut c_void,
    request: *const abi::NativeStatsCompanionBroadcastRequestV1,
    status: *mut BinderStatus,
    _error: *mut ErrorBuffer,
) -> i32 {
    callback_result(
        status,
        (|| {
            let request = request.as_ref().ok_or_else(|| diagnostic_failure("missing broadcast request"))?;
            let mut intent = Intent::with_action(text(request.action).map_err(diagnostic_failure)?);
            intent.flags = request.intent_flags;
            let required_permissions = values(
                request.required_permissions,
                request.required_permission_count,
            ).map_err(diagnostic_failure)?
            .iter()
            .map(|permission| text(*permission).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>().map_err(diagnostic_failure)?;
            context(opaque)
                .activity_thread
                .send_broadcast(SendBroadcastRequest {
                    calling_package: "android".to_owned(),
                    calling_feature_id: None,
                    intent,
                    owner_payload: Vec::new(),
                    resolved_type: None,
                    required_permissions,
                    excluded_permissions: Vec::new(),
                    excluded_packages: Vec::new(),
                    app_op: None,
                    options: SendBroadcastOptions::default(),
                    result_to: None,
                    initial_result: BroadcastResult::default(),
                    ordered: false,
                    sticky: false,
                    user_id: request.user_id,
                    broadcast_allow_list: None,
                    timeout_exempt: false,
                    share_identity: false,
                })
                .map(|_| ())
                .map_err(broadcast_failure)
        })(),
    )
}

fn property_views(
    properties: &NativeDeviceConfigProperties,
) -> Vec<abi::NativeStatsCompanionDeviceConfigPropertyV1> {
    properties
        .properties
        .iter()
        .map(
            |(name, value)| abi::NativeStatsCompanionDeviceConfigPropertyV1 {
                name: view(name),
                value_present: u8::from(value.is_some()),
                reserved: [0; 7],
                value: view(value.as_deref().unwrap_or("")),
            },
        )
        .collect()
}
struct DeviceConfigCallback {
    callback: abi::NativeStatsCompanionDeviceConfigCallbackV1,
    _lease: Arc<CallbackLease>,
}
unsafe impl Send for DeviceConfigCallback {}
unsafe impl Sync for DeviceConfigCallback {}
impl DeviceConfigCallback {
    fn on_properties_changed(&self, properties: NativeDeviceConfigProperties) -> Result<(), CallbackFailure> {
        let views = property_views(&properties);
        let mut error = ErrorStorage::new();
        let mut failure = ptr::null_mut();
        let code = unsafe {
            self.callback.on_properties.unwrap()(
                self.callback.context,
                view(&properties.namespace),
                properties.generation,
                views.as_ptr(),
                views.len(),
                &mut error.buffer,
                &mut failure,
            )
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        error.result(code).map_err(|message| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)))
    }
}
unsafe extern "C" fn register_device_config(
    opaque: *mut c_void,
    namespace: View,
    package: View,
    callback: abi::NativeStatsCompanionDeviceConfigCallbackV1,
    output: *mut *mut c_void,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    *output = ptr::null_mut();
    let namespace = match text(namespace) {
        Ok(value) => value,
        Err(message) => return failure(error, message),
    };
    if text(package) != Ok("android") {
        return failure(
            error,
            "StatsCompanion must retain its system Context DeviceConfig identity",
        );
    }
    let retain = match callback.retain {
        Some(retain) => retain,
        None => return failure(error, "DeviceConfig callback retain is missing"),
    };
    retain(callback.context);
    let lease = Arc::new(CallbackLease {
        context: callback.context,
        release: callback.destroy,
    });
    let listener = Arc::new(DeviceConfigCallback {
        callback,
        _lease: lease,
    });
    let executor = context(opaque).activity_thread.main_executor();
    binder_result(
        status,
        context(opaque)
            .device_config
            .register_handler_namespace_listener(namespace, executor,
                Arc::new(move |properties| listener.on_properties_changed(properties)))
            .map(|registration| {
                *output = Box::into_raw(Box::new(registration)).cast();
            }),
    )
}
unsafe extern "C" fn release_device_config(_context: *mut c_void, registration: *mut c_void) {
    drop(Box::from_raw(
        registration.cast::<NativeDeviceConfigListenerRegistration>(),
    ));
}
unsafe extern "C" fn read_device_config(
    opaque: *mut c_void,
    namespace: View,
    package: View,
    visitor_context: *mut c_void,
    visitor: abi::NativeStatsCompanionVisitDeviceConfigPropertiesV1,
    status: *mut BinderStatus,
    error: *mut ErrorBuffer,
) -> i32 {
    let namespace = match text(namespace) {
        Ok(value) => value,
        Err(message) => return failure(error, message),
    };
    if text(package) != Ok("android") {
        return failure(
            error,
            "StatsCompanion must retain its system Context DeviceConfig identity",
        );
    }
    match context(opaque)
        .device_config
        .read_properties(namespace, &[])
    {
        Ok(properties) => {
            binder_result(status, Ok(()));
            let views = property_views(&properties);
            visitor.unwrap()(
                visitor_context,
                view(&properties.namespace),
                properties.generation,
                views.as_ptr(),
                views.len(),
                error,
            )
        }
        Err(error) => binder_result(status, Err(error)),
    }
}
unsafe extern "C" fn attach_local(
    _context: *mut c_void,
    binder: *mut abi::AIBinder,
    descriptor: View,
    local_context: *mut c_void,
    table: *const c_void,
    release: Option<unsafe extern "C" fn(*mut c_void)>,
    error: *mut ErrorBuffer,
) -> i32 {
    if native_framework_binder_attach_local(
        binder.cast(),
        descriptor.data,
        descriptor.size,
        local_context,
        table,
        release,
    ) {
        OK
    } else {
        failure(error, "StatsManager local interface attachment rejected")
    }
}
unsafe extern "C" fn clear_identity(_context: *mut c_void) -> i64 {
    native_framework::native_binder_process::clear_calling_identity()
}
unsafe extern "C" fn restore_identity(_context: *mut c_void, token: i64) {
    native_framework::native_binder_process::restore_calling_identity(token);
}
unsafe extern "C" fn calling_pid(_context: *mut c_void) -> i32 {
    binder::ThreadState::get_calling_pid()
}
unsafe extern "C" fn calling_uid(_context: *mut c_void) -> i32 {
    binder::ThreadState::get_calling_uid() as i32
}
unsafe extern "C" fn remote_exception(_context: *mut c_void, status: *const BinderStatus) -> u8 {
    let status = &*status;
    if !status.failure.is_null() {
        let failure = CallbackFailure::from_owned_handle(
            native_handler_runtime_failure_clone(status.failure));
        if let Some(original) = failure.uncaught() {
            let runtime_exception = original.readout.operations.runtime_exception;
            if let Some(destroy) = original.error.destroy { destroy(original.error.payload); }
            if runtime_exception { return 0; }
        }
    }
    u8::from(
        native_framework::native_binder_death::BinderFailure {
            exception_code: status.exception_code,
            transaction_error: status.transaction_error,
            service_specific_error: status.service_specific_error,
            message: String::new(),
        }
        .is_remote_aidl_exception(),
    )
}

fn operations(context: *mut c_void) -> HostOperations {
    HostOperations {
        struct_size: std::mem::size_of::<HostOperations>() as u32,
        abi_version: 1,
        context,
        release: Some(release_context),
        enforce_calling_or_self_permission: Some(enforce_permission),
        check_permission: Some(check_permission),
        create_handler_thread: Some(create_handler),
        schedule_handler: Some(schedule_handler),
        quit_handler: Some(quit_handler),
        release_handler: Some(release_handler),
        schedule_context_main: Some(schedule_main),
        elapsed_realtime_millis: Some(elapsed),
        get_alarm_manager: Some(get_alarm_manager),
        release_alarm_manager: Some(release_alarm_manager),
        create_alarm_listener: Some(create_alarm_listener),
        set_exact_elapsed_realtime_alarm: Some(set_alarm),
        cancel_alarm: Some(cancel_alarm),
        release_alarm_listener: Some(release_alarm_listener),
        create_partial_wake_lock: Some(create_wake_lock),
        acquire_wake_lock: Some(acquire_wake_lock),
        release_wake_lock: Some(release_wake_lock),
        destroy_wake_lock: Some(destroy_wake_lock),
        visit_user_handles: Some(visit_users),
        visit_uid_map_packages: Some(visit_uid_map),
        visit_package_info: Some(visit_package),
        register_receiver: Some(register_receiver),
        unregister_receiver: Some(unregister_receiver),
        release_receiver: Some(release_receiver),
        send_broadcast: Some(send_broadcast),
        register_device_config_listener: Some(register_device_config),
        release_device_config_listener: Some(release_device_config),
        read_device_config_properties: Some(read_device_config),
        sha256: Some(sha256),
        attach_stats_manager_local_interface: Some(attach_local),
        clear_calling_identity: Some(clear_identity),
        restore_calling_identity: Some(restore_identity),
        calling_pid: Some(calling_pid),
        calling_uid: Some(calling_uid),
        is_remote_aidl_exception: Some(remote_exception),
        capture_binder_failure: Some(capture_binder_failure),
        clone_failure: Some(clone_failure),
        release_failure: Some(release_failure),
        create_thread: Some(create_thread),
        start_thread: Some(start_thread),
        release_thread: Some(release_thread),
    }
}

pub(crate) struct StatsCompanionLifecycle {
    host: *mut c_void,
    // Released after Drop destroys the foreign lifecycle object.
    _image: Arc<native_framework::native_activity_thread_runtime::native_library::NativeLibrary>,
}
// Only the SystemServiceManager main-thread lifecycle invokes this image table. Concurrent Binder
// and listener callbacks retain their own original owner leases, not this mutable lifecycle state.
unsafe impl Send for StatsCompanionLifecycle {}
unsafe impl Sync for StatsCompanionLifecycle {}
impl StatsCompanionLifecycle {
    pub(crate) fn new(
        activity_thread: Arc<NativeSystemActivityThread>,
        device_config: SystemServerDeviceConfig,
    ) -> Result<Self, native_framework::native_activity_thread_runtime::ActivityThreadStartupError> {
        let path=if cfg!(target_pointer_width="64"){
            c"/system/lib64/libnative_stats_companion_service.so"}else{
            c"/system/lib/libnative_stats_companion_service.so"};
        let image=Arc::new(native_framework::native_activity_thread_runtime::native_library::NativeLibrary::open_platform(path)
            .map_err(native_framework::native_activity_thread_runtime::ActivityThreadStartupError::from)?);
        let lease = Box::into_raw(Box::new(ContextLease {
            context: activity_thread.application_context(),
            activity_thread,
            device_config,
        }))
        .cast();
        let mut host = ptr::null_mut();
        let mut error = ErrorStorage::new();
        let result = unsafe {
            let code =
                native_system_server_stats_companion_image_open_v1(image.as_raw(),&mut host, &mut error.buffer);
            error.result(code).and_then(|_| {
                let code = native_system_server_stats_companion_image_construct_v1(
                    host,
                    &operations(lease),
                    &mut error.buffer,
                );
                error.result(code)
            })
        };
        if let Err(message) = result {
            unsafe {
                native_system_server_stats_companion_image_close_v1(host);
                release_context(lease);
            }
            return Err(message.into());
        }
        Ok(Self { host,_image:image })
    }
}
impl SystemService for StatsCompanionLifecycle {
    fn name(&self) -> &'static str {
        "com.android.server.stats.StatsCompanion$Lifecycle"
    }
    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|error| match error {
            SystemServicePhaseFailure::Diagnostic(message) => message,
            SystemServicePhaseFailure::Original(failure) => failure.to_string(),
        })
    }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        let mut error = ErrorStorage::new();
        let mut failure = ptr::null_mut();
        let code = unsafe {
            native_system_server_stats_companion_image_start_v1(self.host, &mut error.buffer, &mut failure)
        };
        if !failure.is_null() {
            return Err(SystemServicePhaseFailure::Original(unsafe {
                CallbackFailure::from_owned_handle(failure)
            }));
        }
        error.result(code).map_err(SystemServicePhaseFailure::Diagnostic)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| match error {
            SystemServicePhaseFailure::Diagnostic(message) => message,
            SystemServicePhaseFailure::Original(failure) => failure.to_string(),
        })
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        let mut error = ErrorStorage::new();
        let mut failure = ptr::null_mut();
        let code = unsafe {
            native_system_server_stats_companion_image_phase_v1(
                self.host, phase, &mut error.buffer, &mut failure)
        };
        if !failure.is_null() {
            return Err(SystemServicePhaseFailure::Original(unsafe {
                CallbackFailure::from_owned_handle(failure)
            }));
        }
        error.result(code).map_err(SystemServicePhaseFailure::Diagnostic)
    }
}
impl Drop for StatsCompanionLifecycle {
    fn drop(&mut self) {
        unsafe {
            native_system_server_stats_companion_image_close_v1(self.host);
        }
    }
}
