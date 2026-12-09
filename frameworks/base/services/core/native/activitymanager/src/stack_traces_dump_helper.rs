// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/StackTracesDumpHelper.java
// Copyright (C) 2023 The Android Open Source Project

//! StackTracesDumpHelper's single services.jar formatter/File and Native fd backend.
//! AMS owns ANR queues, CPU/latency and report policy; ordinary WM calls do not.

#[cfg(not(native_services_image))]
extern crate self as native_stack_traces_dump_helper;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::FilePath;
use native_framework::native_core_oj::native_simple_date_format_numeric::{Error as DateFormatError, NumericDateFormat};
use native_framework::native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::{ffi::{c_void,CStr},os::raw::c_char,sync::Arc};
const RESULT_CAPACITY:usize=512;
fn trace_failure(message:impl Into<String>)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message.into()))
}
static ANR_FILE_DATE_FORMAT: OnceCell<Result<NumericDateFormat, CallbackFailure>> = OnceCell::new();

/// The original class formatter, initialized once before every static helper entry.
pub fn anr_file_date_format() -> Result<&'static NumericDateFormat, CallbackFailure> {
    ANR_FILE_DATE_FORMAT.get_or_init(|| NumericDateFormat::anr_file().map_err(date_failure))
        .as_ref().map_err(Clone::clone)
}

/// Transfers the original File producer carrier without inferring an exception class.
pub fn file_failure(error: native_file_path_client::OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn date_readout(error: &DateFormatError) -> native_throwable_print_abi::BorrowedException {
    match error {
        DateFormatError::Calendar(_) => error.calendar_exception_readout()
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE),
        DateFormatError::Locale(error) => error.exception_readout()
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE),
        _ => native_throwable_print_abi::BorrowedException::UNAVAILABLE,
    }
}

/// Preserves the owned Calendar/Locale error and its original print/readout operations.
pub fn date_failure(error: DateFormatError) -> CallbackFailure {
    // These callbacks belong to the resident system_server implementation; the owned
    // formatter error retains the actual Calendar/Locale producer and its readout.
    // API: M:java.text.DateFormat#format(java.util.Date)
    unsafe extern "C" fn release(context: *mut std::ffi::c_void) {
        drop(Box::from_raw(context.cast::<DateFormatError>()));
    }
    // API: M:java.text.DateFormat#format(java.util.Date)
    unsafe extern "C" fn describe(context: *const std::ffi::c_void, output: *mut std::ffi::c_void,
        emit: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
        let error = &*context.cast::<DateFormatError>();
        let readout = date_readout(error);
        if let Some(describe) = readout.operations.describe {
            describe(readout.context, output, emit);
        } else {
            let text = error.to_string();
            emit(output, text.as_ptr(), text.len());
        }
    }
    // API: M:java.text.DateFormat#format(java.util.Date)
    unsafe extern "C" fn print(context: *const std::ffi::c_void,
        target: *const native_throwable_print_abi::PrintStreamOrWriter)
        -> native_throwable_print_abi::CallResult {
        let readout = date_readout(&*context.cast::<DateFormatError>());
        match readout.operations.print_stack {
            Some(print) => print(readout.context, target),
            None => native_throwable_print_abi::CallResult::FormatCode(
                native_throwable_print_abi::FormatCode::UnsupportedReadout),
        }
    }
    let readout = date_readout(&error);
    let original = native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(release), describe: Some(describe) },
        thread_death: readout.operations.thread_death, print_stack: Some(print), readout,
    };
    unsafe { CallbackFailure::from_uncaught(original) }
}

/// Per-invocation roots shared with the synchronous original C++ file-creation callback.
pub struct DateFormatCall<'a> {
    formatter: &'a NumericDateFormat,
    /// Formatting failure captured without crossing the C++ language boundary.
    pub error: Option<DateFormatError>,
    /// Original File constructor failure, retaining its source through foreign RETURN.
    pub file_error: Option<CallbackFailure>,
    directory: FilePath,
    /// The actual filename callback's File allocation, retained through dump and return.
    pub file: Option<FilePath>,
}

impl<'a> DateFormatCall<'a> {
    /// Constructs only the original directory File; the child is created by the callback.
    pub fn new(formatter:&'a NumericDateFormat)->Result<Self,CallbackFailure>{
        Ok(Self { formatter,error:None,file_error:None,
            directory:FilePath::new(Some(&"/data/anr".to_utf16_vec()))
                .map_err(|error|file_failure(error.into()))?,file:None })
    }
}
/// Existing C++ callback type; it is a language boundary, not a Rust-owner API.
pub type FormatDate=unsafe extern "C" fn(*mut c_void,i64,*mut c_char,usize)->bool;
/// Borrows the one original callback implementation from this services helper.
pub fn format_date_callback()->FormatDate {format_anr_file_date}
// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn format_anr_file_date(context: *mut std::ffi::c_void,
    millis: i64, output: *mut c_char, capacity: usize) -> bool {
    let call = &mut *context.cast::<DateFormatCall<'_>>();
    let value = match call.formatter.format_one(millis) {
        Ok(value) => value,
        Err(error) => { call.error = Some(error); return false; }
    };
    // Original new File(tracesDir, prefix+formattedDate) precedes createNewFile and
    // every header/dump. Keep that same File for the eventual original return.
    call.file = match call.directory.child(Some(&format!("anr_{value}").to_utf16_vec())) {
        Ok(file) => Some(file),
        Err(error) => { call.file_error = Some(file_failure(error.into())); return false; },
    };
    if output.is_null() || value.len() >= capacity {
        call.error = Some(DateFormatError::Callback);
        return false;
    }
    std::ptr::copy_nonoverlapping(value.as_ptr(), output.cast::<u8>(), value.len());
    *output.add(value.len()) = 0;
    true
}

/// Temporary original String.getBytes(UTF_8) call state. No field/image/queue
/// roots are created here; the synchronous caller retains the header units.
pub struct HeaderCall<'a> {
    units:&'a[u16],
    /// Original encoder failure retained through the fd callback and foreign RETURN.
    pub error:Option<CallbackFailure>,
}
impl<'a> HeaderCall<'a> {
    /// Borrows the actual header until the same fd bridge returns.
    pub fn new(units:&'a[u16])->Self{Self{units,error:None}}
}
/// Same fd append callback; it synchronously consumes the borrowed byte span.
pub type HeaderReceiver=unsafe extern "C" fn(*const c_void,*const u8,usize)->bool;
/// Existing C++ language boundary: format bytes at the original write point.
pub type WriteHeaders=unsafe extern "C" fn(*mut c_void,*const c_void,HeaderReceiver)->bool;
/// Supplies the original helper's shared UTF-8 output callback to both consumers.
pub fn header_callback()->WriteHeaders{write_headers}
// ABI-INTEROP: write
unsafe extern "C" fn write_headers(context:*mut c_void,writer:*const c_void,receive:HeaderReceiver)->bool{
    // End the context borrow before crossing either Core or the fd/I/O callback.
    let units=(*context.cast::<HeaderCall<'_>>()).units;
    match native_string_factory_sdk::utf8_bytes(units){
        Ok(bytes)=>receive(writer,bytes.as_ptr(),bytes.len()),
        Err(original)=>{(*context.cast::<HeaderCall<'_>>()).error=Some(original);false},
    }
}

extern "C" {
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

/// Original nullable File and optional creation-failure report text. File identity
/// is the allocation issued in the shared filename callback, never re-created by path.
pub struct StackTraceDump {
    /// Null only when original file creation failed. Dumps may leave a partial file.
    pub trace_file:Option<FilePath>,
    /// Existing Native creation diagnostic; this does not claim an IOException readout.
    pub creation_exception:String,
}
/// native / borrowed / completed native PID input / synchronous bridge return.
/// extra / borrowed / original extra-future get/catch at the final dump group / bridge return.
/// extra_value / member / same returned PID array across native dumping / bridge return.
/// error / member / original callback failure through foreign RETURN / caller transfer.
struct DirectPids<'a> {
    native: Option<&'a [i32]>,
    extra: Option<&'a mut dyn FnMut() -> Result<Option<Arc<Vec<i32>>>, CallbackFailure>>,
    extra_value: Option<Arc<Vec<i32>>>,
    error: Option<CallbackFailure>,
}
// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn direct_pids(context:*mut c_void,group:i32,count:*mut usize)->*const i32{
    let call = &mut *context.cast::<DirectPids<'_>>();
    if group == 0 {
        *count = call.native.map_or(0, <[i32]>::len);
        return call.native.map_or(std::ptr::null(), <[i32]>::as_ptr);
    }
    // The native bridge invokes this source once for its final group. The callback is
    // synchronous and cannot access this private context or replace its retained array.
    let result = match call.extra.as_mut() { Some(extra) => extra(), None => Ok(None) };
    match result {
        Ok(value) => {
            call.extra_value = value;
            *count = call.extra_value.as_ref().map_or(0, |pids| pids.len());
            call.extra_value.as_ref().map_or(std::ptr::null(), |pids| pids.as_ptr())
        },
        Err(error) => { call.error = Some(error); *count = usize::MAX; std::ptr::null() },
    }
}
/// Existing fd bridge's Native I/O diagnostic callback type.
pub type ReportIo=unsafe extern "C" fn(*mut c_void,*const c_char,*const c_char)->bool;
/// The same callback is used by full AMS and ordinary no-latency collection.
pub fn native_io_callback()->ReportIo {report_native_io}
// ABI-INTEROP: dump_backtrace_to_file_timeout
unsafe extern "C" fn report_native_io(_: *mut c_void,message:*const c_char,detail:*const c_char)->bool{
    // Existing Native fd bridge has errno text, not an IOException carrier.
    // Preserve its partial file and warning; do not synthesize a Throwable class.
    let message=CStr::from_ptr(message).to_string_lossy();
    let detail=CStr::from_ptr(detail).to_string_lossy();
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
        "ActivityManager",&format!("{message} Native file backend: {detail}"));
    true
}
/// Original ordinary dumpStackTraces call with no CPU tracker/lastPids,
/// completed native-PID input and null latency/first-pid predump future.
pub fn dump_stack_traces(first_pids:&[i32],native_pids:Option<&[i32]>,
    subject:Option<&str>,critical_events:Option<&str>)->Result<StackTraceDump,CallbackFailure>{
    dump_stack_traces_inner(first_pids, native_pids, subject, critical_events, None)
}
/// Same helper with the original extra-PID future evaluated at its native dump-group seam.
/// The borrowed synchronous source owns its future/catch policy; this helper retains the
/// returned array until the bridge returns and forwards any real callback error afterward.
pub fn dump_stack_traces_with_extra_pids<'a>(first_pids: &[i32], native_pids: Option<&'a [i32]>,
    subject: Option<&str>, critical_events: Option<&str>,
    extra: &'a mut dyn FnMut() -> Result<Option<Arc<Vec<i32>>>, CallbackFailure>)
    -> Result<StackTraceDump, CallbackFailure> {
    dump_stack_traces_inner(first_pids, native_pids, subject, critical_events, Some(extra))
}
fn dump_stack_traces_inner<'a>(first_pids: &[i32], native_pids: Option<&'a [i32]>,
    subject: Option<&str>, critical_events: Option<&str>,
    extra: Option<&'a mut dyn FnMut() -> Result<Option<Arc<Vec<i32>>>, CallbackFailure>>)
    -> Result<StackTraceDump, CallbackFailure> {
    let formatter=anr_file_date_format()?;
    let has_headers=subject.is_some()||critical_events.is_some();
    let mut headers=Vec::new();
    if let Some(subject)=subject { headers.extend(format!("Subject: {subject}\n").encode_utf16()); }
    if let Some(events)=critical_events { headers.extend(events.encode_utf16()); }
    let mut header=HeaderCall::new(&headers);
    let mut date=DateFormatCall::new(formatter)?;
    let mut pids = DirectPids { native: native_pids, extra, extra_value: None, error: None };
    let mut path=[0 as c_char;RESULT_CAPACITY];
    let mut error=[0 as c_char;RESULT_CAPACITY];
    let mut first_pid_end=-1;
    let code=unsafe{native_activity_manager_collect_anr_trace(
        first_pids.as_ptr(),first_pids.len(),(&mut header as *mut HeaderCall<'_>).cast(),has_headers.then_some(header_callback()),
        (&mut pids as *mut DirectPids<'_>).cast(),None,direct_pids,native_io_callback(),None,
        &mut first_pid_end,path.as_mut_ptr(),path.len(),error.as_mut_ptr(),error.len(),
        (&mut date as *mut DateFormatCall<'_>).cast(),format_date_callback())};
    if let Some(error)=header.error{return Err(error);}
    if let Some(error)=pids.error{return Err(error);}
    if let Some(error)=date.file_error{return Err(error);}
    if let Some(error)=date.error{return Err(date_failure(error));}
    if code==-2{return Err(trace_failure("ANR filename formatter callback failed without its original error"));}
    if code!=0{
        let detail=unsafe{CStr::from_ptr(error.as_ptr())}.to_string_lossy();
        return Ok(StackTraceDump{trace_file:None,creation_exception:format!(
            "----- Exception creating ANR dump file -----\n{detail}\n")});
    }
    let path=unsafe{CStr::from_ptr(path.as_ptr())}.to_str()
        .map_err(|_|trace_failure("ANR trace bridge returned non-UTF-8 path"))?;
    let file=date.file.ok_or_else(||trace_failure("Successful ANR creation has no original File"))?;
    if file.as_utf16()!=path.to_utf16_vec(){
        return Err(trace_failure("ANR bridge path differs from its original File"));
    }
    Ok(StackTraceDump{trace_file:Some(file),creation_exception:String::new()})
}
