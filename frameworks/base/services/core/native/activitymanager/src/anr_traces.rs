// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production ANR stack collection through Android's debuggerd/tombstoned owner.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_runtime::app_errors::{AnrTraceSource, AnrTraceRequest, AnrTraceResult,
    AnrExecutor, submit_anr_callable};
#[cfg(native_services_image)]
use native_framework::native_future_task::{FutureTask, Completion, Value, GetError};
#[cfg(not(native_services_image))]
use native_future_task_client::{FutureTask, Callable, Completion, Value, GetError};
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::RunnableTask;
#[cfg(native_services_image)]
use native_future_task_abi::RustCallable;
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::Task;
use native_framework::{AsyncSupply, Exceptional, Stage};
use native_file_path_client::FilePath;
use std::ffi::c_void;
use crate::native_activity_manager_runtime::process::ProcessAnrFields;
use native_framework::native_process_cpu_tracker_client::ProcessCpuTracker;
use native_thread_client::SleepError;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::PathBuf;

pub(crate) use crate::native_stack_traces_dump_helper::date_failure;
use crate::native_stack_traces_dump_helper::{anr_file_date_format,file_failure,DateFormatCall,format_date_callback,native_io_callback,HeaderCall,WriteHeaders,header_callback};
const RESULT_CAPACITY: usize = 512;

fn trace_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}


pub(crate) fn log_anr_exception(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    log_anr_failure(message, failure, false)
}
pub(crate) fn log_anr_failure(message: &str, failure: &CallbackFailure, cause: bool) -> Result<(), CallbackFailure> {
    let mut readout = native_framework::native_throwable_sdk::borrowed_readout(failure)
        .ok_or_else(|| failure.clone())?;
    if cause {
        readout = unsafe { readout.cause() }.map_err(|_| failure.clone())?
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    }
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 5,
        &"ActivityManager".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(|error| native_framework::native_log_output::LogPrintFailure::into_callback_failure(error))
}



extern "C" {
    fn native_activity_manager_predump_anr_trace(pid: i32, path: *mut c_char, capacity: usize,
        error: *mut c_char, error_capacity: usize, latency: *const c_void,
        progress: unsafe extern "C" fn(*const c_void, i32, i32)) -> i32;
    fn native_activity_manager_collect_anr_trace(
        first: *const i32, first_count: usize, headers: *mut c_void, write_headers: Option<WriteHeaders>,
        collection: *mut c_void,
        temp_path: Option<unsafe extern "C" fn(*mut c_void, i64, *mut c_char, usize) -> i32>,
        collect_pids: unsafe extern "C" fn(*mut c_void, i32, *mut usize) -> *const i32,
        report_io: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> bool,
        progress: Option<unsafe extern "C" fn(*mut c_void, i32, i32, *mut usize) -> *const u8>,
        first_pid_end: *mut i64, path: *mut c_char, path_capacity: usize,
        error: *mut c_char, error_capacity: usize, format_context: *mut c_void,
        format_date: unsafe extern "C" fn(*mut c_void, i64, *mut c_char, usize) -> bool,
    ) -> i32;

}

/// Android production implementation of `StackTracesDumpHelper` for Native processes.
#[derive(Default)]
pub struct NativeAnrTraceSource;

/// StackTracesDumpHelper's nullable file plus text appended to the Watchdog report.
pub struct WatchdogTrace {
    /// The created ANR trace file, or null when file creation failed.
    pub trace_file: Option<PathBuf>,
    /// The original helper's creation-failure text appended to the Watchdog report.
    pub creation_exception: String,
}

impl NativeAnrTraceSource {
    /// Watchdog's original helper call: its inline auxiliary executor samples CPU before
    /// attempting ANR file creation. An empty lastPids means no extra process qualifies,
    /// but every rejected working PID is still logged in original sorted order.
    pub fn collect_watchdog(first_pids: &[i32], native_pids: &[i32],
        cpu: &ProcessCpuTracker, subject: &str, critical_events: &str) -> Result<WatchdogTrace, CallbackFailure> {
        let _formatter = anr_file_date_format()?;
        let extra = Stage::<Vec<i32>>::new();
        // Watchdog supplies Runnable::run: AsyncSupply catches the same original failure
        // and completes its future before file creation, on this very calling thread.
        AsyncSupply::new(extra.clone(), || {
            cpu.init().map_err(stage_failure)?;
            match native_thread_client::sleep(200, 0) {
                Ok(()) | Err(SleepError::Interrupted) => {},
                Err(error) => return Err(stage_failure(trace_failure(format!(
                    "Watchdog CPU sampling Thread.sleep failed: {error:?}")))),
            }
            cpu.update().map_err(stage_failure)?;
            for pid in cpu.working_pids() {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                    "ActivityManager", &format!("Skipping next CPU consuming process, not a java proc: {pid}"));
            }
            Ok(Some(Arc::new(Vec::new())))
        }).run().map_err(|error| from_exceptional(&error))?;
        let mut collect_extra = || collect_extra_pids(Some(&extra));
        // The existing native dump bridge asks for extra pids only at the original final
        // group, after file creation/first/native dumps and before footer/pruning. Failed
        // creation or an expired deadline does not inspect this completed future.
        let trace = crate::native_stack_traces_dump_helper::dump_stack_traces_with_extra_pids(
            first_pids, Some(native_pids), Some(subject), Some(critical_events), &mut collect_extra)?;
        let trace_file=trace.trace_file.map(|file| String::from_utf16(file.as_utf16())
            .map(PathBuf::from).map_err(|_|trace_failure("Watchdog trace bridge returned non-UTF-8 path")))
            .transpose()?;
        Ok(WatchdogTrace {trace_file,creation_exception:trace.creation_exception})
    }
}

impl AnrTraceSource for NativeAnrTraceSource {
    fn predump(&self, process: &ProcessAnrFields,
        latency: &Arc<native_framework::native_timeout_record::AnrLatencyTracker>)
        -> Result<Option<native_file_path_client::FilePath>, CallbackFailure> {
        let _formatter = anr_file_date_format()?;
        latency.dump_stack_traces_temp_file_started();
        let result = self.predump_inner(process, latency);
        latency.dump_stack_traces_temp_file_ended();
        result
    }
    fn collect(&self, request: &AnrTraceRequest<'_>, executor: &AnrExecutor,
        first_pid_dump: &FutureTask) -> Result<AnrTraceResult, CallbackFailure> {
        let _formatter = anr_file_date_format()?;
        request.latency.dump_stack_traces_started();
        let result = self.collect_inner(request, executor, first_pid_dump);
        request.latency.dump_stack_traces_ended();
        result
    }
}
impl NativeAnrTraceSource {
    fn predump_inner(&self, process: &ProcessAnrFields,
        latency: &Arc<native_framework::native_timeout_record::AnrLatencyTracker>)
        -> Result<Option<FilePath>, CallbackFailure> {
        // Original StackTracesDumpHelper class initialization precedes this static method.
        let _formatter = anr_file_date_format()?;
        let mut path = [0 as c_char; RESULT_CAPACITY];
        let mut error = [0 as c_char; RESULT_CAPACITY];
        let result = unsafe { native_activity_manager_predump_anr_trace(process.pid,
            path.as_mut_ptr(), path.len(), error.as_mut_ptr(), error.len(),
            Arc::as_ptr(latency).cast(), predump_progress) };
        if result != 0 {
            // The pre-existing fd bridge has only its Native result/errno text.
            // This is NOT a reconstructed IOException or a closed File.createTempFile
            // failure path; migration of that Java File operation remains explicit P1.
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Native temporary ANR dump file creation failed: {message}"));
            latency.dump_stack_traces_temp_file_creation_failed();
            return Ok(None);
        }
        let path = unsafe { CStr::from_ptr(path.as_ptr()) }.to_str()
            .map_err(|_| trace_failure("ANR predump returned a non-UTF-8 path"))?;
        native_file_path_client::FilePath::new(Some(&path.to_utf16_vec()))
            .map(Some).map_err(|error| file_failure(error.into()))
    }
    fn collect_inner(&self, request: &AnrTraceRequest<'_>, executor: &AnrExecutor,
        first_pid_dump: &FutureTask) -> Result<AnrTraceResult, CallbackFailure> {
        let formatter = anr_file_date_format()?;
        // Original order: memory -> critical snapshot -> logAnr -> PSI -> local true tracker.
        let memory = super::procfs_memory::build_memory_headers(request.process.pid)?;
        let class = if request.process.pid == std::process::id() as i32 {
            crate::native_critical_event_log::ProcessClass::SYSTEM_SERVER
        } else { match request.process.application_info_flags {
            None => crate::native_critical_event_log::ProcessClass::PROCESS_CLASS_UNKNOWN,
            Some(flags) if flags.public & 1 != 0 => crate::native_critical_event_log::ProcessClass::SYSTEM_APP,
            Some(_) => crate::native_critical_event_log::ProcessClass::DATA_APP,
        } };
        request.latency.critical_event_log_started();
        let critical = crate::native_critical_event_log::CriticalEventLog::process_shared().map_err(CallbackFailure::new)?;
        let critical_events = critical.log_lines_for_trace_file(class,
            &request.process.key.process_name, request.process.key.uid as i32);
        request.latency.critical_event_log_ended();
        critical.log_anr(request.reason, class, &request.process.key.process_name,
            request.process.key.uid as i32, request.process.pid);
        (request.prepare_report_before_psi)()?;
        request.latency.current_psi_state_called();
        let report = crate::native_resource_pressure_util::current_psi_state()
            .map_err(|error| error.into_callback_failure())?;
        request.latency.current_psi_state_returned();
        let cpu = Arc::new(ProcessCpuTracker::new(true));
        let system_app = request.process.application_info_flags.map_or(false,
            |flags| flags.public & 1 != 0 || flags.private & (1 << 21) != 0);
        let call = NativePidsCall { process: request.process.key.process_name.clone(),
            all: system_app && !request.silent && !request.only_dump_self, latency: request.latency.clone() };
        #[cfg(native_services_image)]
        let native_pids = submit_anr_callable(executor, call)?;
        #[cfg(not(native_services_image))]
        let native_pids = submit_anr_callable(executor, Callable {
            context: Box::into_raw(Box::new(call)).cast(),
            invoke: collect_native_pids, release: release_native_pids_call,
        })?;
        // Original supplyAsync begins before creation of the main trace File. Its dep,
        // supplier and true CPU tracker remain the same objects across queued execution.
        let extra_pids = if request.silent { None } else {
            let future = Stage::new();
            let tracker = cpu.clone();
            let last = request.last_pids.clone();
            let latency = request.latency.clone();
            let supplier: PidsSupplier = Box::new(move || {
                latency.process_cpu_tracker_methods_called();
                let result = (|| {
                tracker.init().map_err(stage_failure)?;
                match native_thread_client::sleep(200, 0) {
                    Ok(()) | Err(SleepError::Interrupted) => {},
                    Err(error) => return Err(stage_failure(trace_failure(format!("ANR CPU Thread.sleep: {error:?}")))),
                }
                tracker.update().map_err(stage_failure)?;
                let mut extra = Vec::new();
                for pid in tracker.working_pids() {
                    if extra.len() >= 2 { break; }
                    if last.contains(&pid) { extra.push(pid); }
                    else { native_framework::native_log_output::info(
                        native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("Skipping next CPU consuming process, not a java proc: {pid}")); }
                }
                latency.process_cpu_tracker_methods_returned();
                Ok(Some(Arc::new(extra)))
                })();
                result
            });
            let action = AsyncSupply::new(future.clone(), supplier);
            #[cfg(native_services_image)]
            {
                let task = RunnableTask::new(Arc::new(ExtraPidsTask(action)));
                match executor.execute_task(&task) {
                    Ok(true) => {}
                    Ok(false) => return Err(trace_failure("Original ANR supplyAsync rejection failure is unavailable")),
                    Err(original) => return Err(unsafe { CallbackFailure::from_uncaught(original) }),
                }
            }
            #[cfg(not(native_services_image))]
            {
                let task = unsafe { Task::new(native_thread_client::Run {
                    context: Box::into_raw(Box::new(action)).cast(), invoke: run_extra_pids,
                    release: release_extra_pids,
                }) };
                executor.execute(&task).map_err(|error| match error.into_uncaught() {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => trace_failure("Original ANR supplyAsync rejection failure is unavailable"),
                })?;
            }
            Some(future)
        };
        let mut headers="Subject: ".to_utf16_vec();
        headers.extend_from_slice(request.reason);headers.push(10);
        if let Some(memory)=memory{headers.extend(memory.encode_utf16());headers.extend([10,10]);}
        headers.extend(critical_events.encode_utf16());
        let mut header=HeaderCall::new(&headers);
        let mut call = CollectionCall { first_pid_dump, native_pids, extra_pids,
            temp_file: None, temp_value: None, native_value: None, pids: None, error: None,
            latency: request.latency.clone(), csv: None };
        let mut path = [0 as c_char; RESULT_CAPACITY];
        let mut error = [0 as c_char; RESULT_CAPACITY];
        let mut date = DateFormatCall::new(formatter)?;
        let mut first_pid_end = -1;
        let code = unsafe { native_activity_manager_collect_anr_trace(
            request.first_pids.as_ptr(), request.first_pids.len(), (&mut header as *mut HeaderCall<'_>).cast(), Some(header_callback()),
            (&mut call as *mut CollectionCall<'_>).cast(), Some(wait_temp_path), wait_pids, native_io_callback(), Some(collection_progress),
            &mut first_pid_end, path.as_mut_ptr(), path.len(), error.as_mut_ptr(), error.len(),
            (&mut date as *mut DateFormatCall<'_>).cast(), format_date_callback()) };
        if let Some(error) = header.error { return Err(error); }
        if let Some(error) = call.error { return Err(error); }
        if let Some(error) = date.file_error { return Err(error); }
        if let Some(error) = date.error { return Err(date_failure(error)); }
        let mut result = AnrTraceResult { trace: None, first_pid_end, creation_exception: String::new(),
            report, critical_events, cpu };
        if code != 0 {
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            // Do not infer a Throwable class from this older Native errno carrier.
            // Original File/NIO creation and Throwable printing remain a declared P1.
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Native ANR dump file creation failed: {message}"));
            result.creation_exception = format!("----- Native ANR dump file creation failed -----\n{message}\n");
            request.latency.anr_skipped_dump_stack_traces();
            return Ok(result);
        }
        let path = unsafe { CStr::from_ptr(path.as_ptr()) }.to_str()
            .map_err(|_| trace_failure("ANR trace bridge returned a non-UTF-8 path"))?;
        let file = date.file.ok_or_else(|| trace_failure("Successful ANR creation has no original File"))?;
        if file.as_utf16() != path.to_utf16_vec() {
            return Err(trace_failure("ANR bridge path differs from its original File"));
        }
        result.trace = Some(file);
        Ok(result)
    }
}

fn stage_failure(error: CallbackFailure) -> Exceptional {
    match Exceptional::from_stage_failure(error.into_future_completion()) {
        Ok(error) => error,
        Err(_) => unreachable!("exceptional callback completion cannot be normal"),
    }
}
fn from_exceptional(error: &Exceptional) -> CallbackFailure {
    let cause = error.retained_cause();
    unsafe { CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: cause.context, destroy: cause.release,
            describe: cause.describe }, thread_death: cause.readout.operations.thread_death,
        print_stack: cause.print_stack, readout: cause.readout }) }
}
type PidsSupplier = Box<dyn FnOnce() -> Result<Option<Arc<Vec<i32>>>, Exceptional> + Send>;
type ExtraPidsAction = AsyncSupply<Vec<i32>, PidsSupplier>;
fn finish_extra_pids(action: &ExtraPidsAction) -> native_thread_client::UncaughtFailure {
    match action.run() {
        Ok(()) => native_thread_client::UncaughtFailure::success(),
        Err(error) => crate::native_activity_manager_runtime::app_errors::anr_uncaught_failure(from_exceptional(&error)),
    }
}

#[cfg(native_services_image)]
struct ExtraPidsTask(ExtraPidsAction);

#[cfg(native_services_image)]
impl native_thread_client::RustRun for ExtraPidsTask {
    unsafe fn run(&self, _: *const c_void) -> native_thread_client::UncaughtFailure {
        finish_extra_pids(&self.0)
    }
}

// API: M:java.util.concurrent.CompletableFuture#supplyAsync(java.util.function.Supplier<U>,java.util.concurrent.Executor)
#[cfg(not(native_services_image))]
unsafe extern "C" fn run_extra_pids(context: *mut c_void, _: *const c_void) -> native_thread_client::UncaughtFailure {
    finish_extra_pids(&*context.cast::<ExtraPidsAction>())
}

// API: M:java.util.concurrent.CompletableFuture#supplyAsync(java.util.function.Supplier<U>,java.util.concurrent.Executor)
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_extra_pids(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<ExtraPidsAction>()));
}

struct NativePidsCall {
    process: String,
    all: bool,
    latency: Arc<native_framework::native_timeout_record::AnrLatencyTracker>,
}

impl NativePidsCall {
    fn complete(&self) -> Completion {
        self.latency.native_pid_collection_started();
        let result = crate::native_watchdog::native_stack_command_pids(if self.all { None } else { Some(&self.process) });
        if result.is_ok() { self.latency.native_pid_collection_ended(); }
        match result {
            Ok(pids) => Completion::normal(pids.map_or_else(Value::null, |pids| Value::from_arc(Arc::new(pids)))),
            Err(failure) => failure.into_future_completion(),
        }
    }
}

#[cfg(native_services_image)]
impl RustCallable for NativePidsCall {
    unsafe fn call(&self, _: *const c_void) -> Completion { self.complete() }
}

// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[cfg(not(native_services_image))]
unsafe extern "C" fn collect_native_pids(context: *mut c_void, _: *const c_void) -> Completion {
    (*context.cast::<NativePidsCall>()).complete()
}

// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_native_pids_call(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<NativePidsCall>()));
}

struct CollectionCall<'a> {
    first_pid_dump: &'a FutureTask,
    native_pids: FutureTask,
    extra_pids: Option<Stage<Vec<i32>>>,
    temp_file: Option<FilePath>,
    temp_value: Option<Value>,
    native_value: Option<Value>,
    pids: Option<Arc<Vec<i32>>>,
    error: Option<CallbackFailure>,
    latency: Arc<native_framework::native_timeout_record::AnrLatencyTracker>,
    csv: Option<String>,
}
pub(crate) fn future_warning(error: GetError, execution: &str, interrupted: &str, timeout: Option<&str>)
    -> Result<(), CallbackFailure> {
    let is_execution = error.is_execution();
    let message = if is_execution { execution } else if error.is_interrupted() { interrupted }
        else if let (true, Some(message)) = (error.is_timeout(), timeout) { message }
        else { return Err(unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) }); };
    let failure = unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) };
    log_anr_failure(message, &failure, is_execution)
}
// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn wait_temp_path(context: *mut c_void, remaining: i64,
    output: *mut c_char, capacity: usize) -> i32 {
    let call = &mut *context.cast::<CollectionCall<'_>>();
    let value = match call.first_pid_dump.get_timeout_millis(remaining) {
        Ok(value) => value,
        Err(error) => return match future_warning(error,
            "Failed to collect the first pid's predump to the main ANR file",
            "Interrupted while collecting the first pid's predump to the main ANR file",
            Some("Copying the first pid timed out")) {
                Ok(()) => 0, Err(error) => { call.error = Some(error); -1 },
            },
    };
    if value.as_ptr().is_null() { return 0; }
    // This Callable alone issued Arc<FilePath>; keep that Value, the original File,
    // and the entire Future until all C++ reads/copy/unlink and foreign RETURN.
    let file = &*value.as_ptr().cast::<FilePath>();
    let path = match String::from_utf16(file.as_utf16()) {
        Ok(path) => path,
        Err(_) => { call.error = Some(trace_failure("ANR private temp pathname is not UTF-16")); return -1; },
    };
    if path.len() >= capacity { call.error = Some(trace_failure("ANR temp pathname capacity")); return -1; }
    std::ptr::copy_nonoverlapping(path.as_ptr(), output.cast::<u8>(), path.len());
    *output.add(path.len()) = 0;
    call.temp_file = Some(file.clone());
    call.temp_value = Some(value);
    1
}
// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn wait_pids(context: *mut c_void, group: i32, count: *mut usize) -> *const i32 {
    let call = &mut *context.cast::<CollectionCall<'_>>();
    if group == 0 {
        match call.native_pids.get() {
            Ok(value) => {
                call.native_value = Some(value);
                let value = call.native_value.as_ref().unwrap();
                if value.as_ptr().is_null() { *count = 0; return std::ptr::null(); }
                let pids = &*value.as_ptr().cast::<Vec<i32>>();
                *count = pids.len(); return pids.as_ptr();
            },
            Err(error) => match future_warning(error, "Failed to collect native pids",
                "Interrupted while collecting native pids", None) {
                Ok(()) => { *count = 0; return std::ptr::null(); },
                Err(error) => { call.error = Some(error); *count = usize::MAX; return std::ptr::null(); },
            },
        }
    }
    let result = collect_extra_pids(call.extra_pids.as_ref());
    match result {
        Ok(pids) => { call.pids = pids; *count = call.pids.as_ref().map_or(0, |pids| pids.len());
            call.pids.as_ref().map_or(std::ptr::null(), |pids| pids.as_ptr()) },
        Err(error) => { call.error = Some(error); *count = usize::MAX; std::ptr::null() },
    }
}
fn collect_extra_pids(future: Option<&Stage<Vec<i32>>>) -> Result<Option<Arc<Vec<i32>>>, CallbackFailure> {
    let Some(future) = future else { return Ok(None); };
    // A14 calls collectPids, then get again. The first caught wait does not remove
    // the second read or its original ExecutionException/InterruptedException catch.
    let first = stage_pids(future)?;
    Ok(stage_pids(future)?.or(first))
}
fn stage_pids(future: &Stage<Vec<i32>>) -> Result<Option<Arc<Vec<i32>>>, CallbackFailure> {
    match future.get() {
        Ok(value) => Ok(value),
        Err(error) => {
            if let Some(cause) = error.execution_cause() {
                log_anr_exception("Failed to collect extra pids", &from_exceptional(&cause))?;
            } else if error.is_interrupted() {
                log_anr_exception("Interrupted while collecting extra pids", &from_exceptional(&error))?;
            } else { return Err(from_exceptional(&error)); }
            Ok(None)
        },
    }
}

/// No trace File was created. Reuse debuggerd's Native backend for the original
/// alleged culprit only; no SIGQUIT may be sent to a process without ART's handler.
pub(crate) fn dump_primary_to_log(pid: i32) -> Result<(), CallbackFailure> {
    extern "C" { fn native_activity_manager_dump_anr_to_log(pid: i32, context: *mut c_void,
        line: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> i32; }
    // ABI-INTEROP: dump_backtrace_to_file_timeout
    unsafe extern "C" fn line(_: *mut c_void, text: *const u8, length: usize) {
        let text = String::from_utf8_lossy(std::slice::from_raw_parts(text, length));
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
            "ActivityManager", &text);
    }
    // The backend reports actual I/O/dump failure and partial output. A negative return
    // is not an invented Java Throwable and does not change the original policy action.
    let _status = unsafe { native_activity_manager_dump_anr_to_log(pid, std::ptr::null_mut(), line) };
    Ok(())
}

// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn predump_progress(context:*const c_void,event:i32,pid:i32) {
    let latency=&*context.cast::<native_framework::native_timeout_record::AnrLatencyTracker>();
    match event { 0=>latency.dumping_pid_started(pid), 1=>latency.dumping_pid_ended(),
        2=>latency.dump_stack_traces_temp_file_timed_out(), _=>unreachable!("same bridge progress") }
}
// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn collection_progress(context:*mut c_void,event:i32,pid:i32,len:*mut usize)->*const u8 {
    let call=&mut *context.cast::<CollectionCall<'_>>();
    *len=0;
    match event {
        0=>call.latency.copying_first_pid_started(),
        1=>call.latency.copying_first_pid_ended(pid!=0),
        2=>call.latency.dumping_first_pids_started(), 3=>call.latency.dumping_first_pids_ended(),
        4=>call.latency.dumping_native_pids_started(), 5=>call.latency.dumping_native_pids_ended(),
        6=>call.latency.dumping_extra_pids_started(), 7=>call.latency.dumping_extra_pids_ended(),
        8=>call.latency.dumping_pid_started(pid), 9=>call.latency.dumping_pid_ended(),
        10=>match call.latency.dump_as_comma_separated_array_with_header() {
            Ok(csv)=>{call.csv=Some(csv);let csv=call.csv.as_ref().unwrap();*len=csv.len();return csv.as_ptr();},
            Err(error)=>{call.error=Some(error);*len=usize::MAX;},
        },
        _=>unreachable!("same bridge progress"),
    }
    std::ptr::null()
}
