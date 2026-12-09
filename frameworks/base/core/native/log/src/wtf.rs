// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android/util/Log.java WTF members and Slog.java routing.
//! The single Framework Log owner holds the replaceable handler; RuntimeInit keeps reporting.

#[cfg(not(native_framework_libcore))]
extern crate self as native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_runtimeinit_wtf_client;

pub use crate::native_log_output::{warning, MAIN, SYSTEM};
mod native_diagnostic;
pub use native_diagnostic::{NativeDiagnosticCause, NativePrinter, NativeWtf};
/// Original shared Throwable cause carrier used by this owner's public Rust WTF overload.
pub use native_throwable_print_abi::Cause;
use native_throwable_print_abi::{caused, BorrowedException, CallResult, LocalExceptionReadout};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::backtrace::Backtrace;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

/// Original printlns failure. The entire returned primary/suppressed payload stays owned
/// until the caller's original catch or uncaught boundary; unavailable readout is not guessed.
/// Holding table: result / owned original primary and suppressed completion payloads /
/// preserve printing/handler failure / transfer to canonical callback failure or final Drop.
pub struct LogPrintFailure {
    result: CallResult,
}
impl From<CallResult> for LogPrintFailure {
    fn from(result: CallResult) -> Self {
        Self { result }
    }
}
impl LogPrintFailure {
    /// Borrows the original returned failure, including its owned primary/suppressed state.
    /// Ownership and release remain here; this does not manufacture Throwable readout.
    pub fn result(&self) -> &CallResult {
        &self.result
    }

    /// Transfers the same owned completion through Log's original failure adapter.
    #[cfg(target_os = "android")]
    pub fn into_callback_failure(mut self) -> native_handler_runtime::CallbackFailure {
        let result = std::mem::replace(&mut self.result, CallResult::Complete);
        crate::native_log_output::LogPrintFailure::into_callback_failure(result)
    }
}
// Output failure payloads obey the original immutable, concurrent BlockGuard Failure ABI.
unsafe impl Send for LogPrintFailure {}
unsafe impl Sync for LogPrintFailure {}
impl std::fmt::Display for LogPrintFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.result {
            CallResult::Complete => output.write_str("Log printlns completed"),
            CallResult::Print(result) => write!(
                output,
                "Log printlns output failure (kind {})",
                result.primary.kind
            ),
            CallResult::Format(_) => output.write_str("Log printlns original formatter failure"),
            CallResult::FormatCode(code) => {
                write!(output, "Log printlns format capability {}", *code as u32)
            }
            CallResult::Bounds { start, end, length } => {
                write!(output, "Log printlns bounds {start}..{end}/{length}")
            }
            CallResult::NullReceiver => output.write_str("Log printlns null output receiver"),
        }
    }
}
impl std::fmt::Debug for LogPrintFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for LogPrintFailure {}
impl Drop for LogPrintFailure {
    fn drop(&mut self) {
        unsafe {
            match std::mem::replace(&mut self.result, CallResult::Complete) {
                CallResult::Format(failure) => {
                    if !failure.payload.is_null() {
                        failure.destroy.expect("original format failure owner")(failure.payload);
                    }
                }
                CallResult::Print(result) => {
                    for failure in [
                        result.primary.output.failure,
                        result.suppressed.output.failure,
                    ] {
                        if !failure.payload.is_null() {
                            failure.destroy.expect("original output failure owner")(
                                failure.payload,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Log.TerribleFailure owns the same CoreOj Exception fields and captured trace.
/// root / owned shared Throwable / original message, cause and trace / final holder drop.
pub struct TerribleFailure(FailureFields);
enum FailureFields {
    Canonical(*mut c_void),
    Native(NativeWtf),
}
unsafe impl Send for TerribleFailure {}
unsafe impl Sync for TerribleFailure {}
impl TerribleFailure {
    /// # Safety
    /// Cause transfers its original owned, immutable producer lease with resident callbacks.
    /// Capture/description failure retires that lease before printing or notification.
    pub unsafe fn new(message: Option<&[u16]>, cause: Cause) -> Result<Self,CallResult> {
        extern "C" {
            fn native_stack_trace_capture() -> *mut c_void;
            fn native_stack_trace_release(trace:*mut c_void);
        }
        let trace = native_stack_trace_capture();
        if trace.is_null() {
            if !cause.context.is_null(){if let Some(release)=cause.release{release(cause.context);}}
            return Err(CallResult::FormatCode(native_throwable_print_abi::FormatCode::Allocation));
        }
        let description=native_throwable_text_abi::Description::utf16(
            "android.util.Log$TerribleFailure",message)
            .with_catch_membership(native_throwable_text_abi::CatchMembership::Exception);
        if description.code()!=0{
            drop(description);
            native_stack_trace_release(trace);
            if !cause.context.is_null(){if let Some(release)=cause.release{release(cause.context);}}
            return Err(CallResult::FormatCode(native_throwable_print_abi::FormatCode::Allocation));
        }
        Ok(Self(FailureFields::Canonical(caused::native_throwable_caused_create(description,trace,cause))))
    }
    /// Positive canonical capability; a Native diagnostic is never a fabricated Java root.
    pub fn shared_readout(&self) -> Option<BorrowedException> {
        let FailureFields::Canonical(root) = &self.0 else { return None; };
        Some(BorrowedException {
            context: *root,
            operations: LocalExceptionReadout { print_no_args: None,
                describe: Some(caused::native_throwable_caused_describe_utf8),
                print_stack: Some(caused::native_throwable_caused_print),
                leaf_view: None,
                root_view: Some(caused::native_throwable_caused_root_view),
                get_cause: Some(caused::native_throwable_caused_get_cause),
                unknown_host: false,
                dead_system: false,
                java_error: false,
                thread_death: false,
                runtime_exception: false,
            },
        })
    }
    /// Actual Native diagnostic branch, including the same owned cause and captures.
    pub fn native_diagnostic(&self) -> Option<&NativeWtf> {
        match &self.0 { FailureFields::Native(value) => Some(value), _ => None }
    }
}
impl Drop for TerribleFailure {
    fn drop(&mut self) {
        if let FailureFields::Canonical(root) = &self.0 {
            unsafe { caused::native_throwable_caused_release(*root); }
        }
    }
}
/// Original callback. A handler may retain the same TerribleFailure after this call returns.
pub trait TerribleFailureHandler: Send + Sync + 'static {
    /// Executes on the calling thread and may retain the original failure.
    fn on_terrible_failure(
        &self,
        tag: Option<&[u16]>,
        what: Arc<TerribleFailure>,
        system: bool,
    ) -> CallResult;
}
struct DefaultHandler;
impl TerribleFailureHandler for DefaultHandler {
    /// Executes on the calling thread and may retain the original failure.
    fn on_terrible_failure(
        &self,
        tag: Option<&[u16]>,
        what: Arc<TerribleFailure>,
        system: bool,
    ) -> CallResult {
        if let Some(native) = what.native_diagnostic() {
            let cause = native.cause();
            // The same report/cause leases span the original default reporter's RETURN.
            unsafe { crate::native_runtimeinit_wtf_client::report_native_units(tag,
                native.description(), native.trace(), cause.description(), cause.trace(),
                cause.printer(), system) }
        } else {
            unsafe { crate::native_runtimeinit_wtf_client::report_exception_units(tag,
                what.shared_readout().expect("canonical WTF capability"), system) }
        }
    }
}
fn handler() -> &'static Mutex<Arc<dyn TerribleFailureHandler>> {
    // slot / owned original callback / Log.sWtfHandler / replacement or process termination.
    static HANDLER: OnceLock<Mutex<Arc<dyn TerribleFailureHandler>>> = OnceLock::new();
    HANDLER.get_or_init(|| Mutex::new(Arc::new(DefaultHandler)))
}
/// Original null check then exchange. Both the returned old handler and any selected callback
/// keep their own reference; replacement/final handler destruction runs outside the slot lock.
#[cfg(target_os = "android")]
pub fn set_wtf_handler(
    replacement: Option<Arc<dyn TerribleFailureHandler>>,
) -> Result<Arc<dyn TerribleFailureHandler>, native_handler_runtime::CallbackFailure> {
    let replacement = replacement.ok_or_else(|| {
        native_throwable_sdk::null_pointer_message(Some(&"handler == null".to_utf16_vec()))
    })?;
    let old = {
        let mut slot = handler().lock().unwrap_or_else(|error| error.into_inner());
        std::mem::replace(&mut *slot, replacement)
    };
    Ok(old)
}
fn notify(tag: Option<&[u16]>, what: Arc<TerribleFailure>, system: bool) -> CallResult {
    let selected = handler()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    selected.on_terrible_failure(tag, what, system)
}
fn no_cause() -> Cause {
    Cause {
        context: std::ptr::null_mut(),
        release: None,
        describe: None,
        print_stack: None,
        readout: BorrowedException::UNAVAILABLE,
    }
}

/// Original Log.wtf(tag,msg,tr) overload for an actual retained immutable Throwable cause.
/// Constructs TerribleFailure before printlns, prints the original cause (not that wrapper),
/// then invokes the existing process RuntimeInit owner. A println failure skips RuntimeInit.
/// # Safety
/// Transfers one owned nullable Cause whose complete immutable operations remain resident;
/// its callbacks follow the shared Throwable cause/print ownership and non-unwinding contract.
// Retain the original CallResult in LogPrintFailure; boxing adds error-printing allocation.
#[allow(clippy::result_large_err)]
pub unsafe fn wtf_exception(
    buffer: i32,
    tag: &str,
    message: &str,
    cause: Cause,
) -> Result<i32, LogPrintFailure> {
    wtf_units(buffer, tag, &message.to_utf16_vec(), cause, false)
}

/// Original Slog.wtfStack used by Parcel's length diagnostic. The same TerribleFailure
/// capture is both printed and reported; UTF-16 message fields and thrown completions
/// remain owned by the original shared Log/RuntimeInit owners.
#[allow(clippy::result_large_err)]
pub fn wtf_stack_units(buffer: i32, tag: &str, message: &[u16]) -> Result<i32, LogPrintFailure> {
    unsafe {
        wtf_units(
            buffer,
            tag,
            message,
            Cause {
                context: std::ptr::null_mut(),
                release: None,
                describe: None,
                print_stack: None,
                readout: BorrowedException::UNAVAILABLE,
            },
            true,
        )
    }
}

/// Original Slog/Log WTF message/cause payload for same-platform callers. A null getMessage
/// remains null on TerribleFailure; only PrintWriter.println renders it as the text "null".
/// # Safety
/// Cause transfers its original immutable producer lease, whose callbacks remain resident and
/// non-unwinding through printing/reporting and final release RETURN. Message is borrowed only
/// for this synchronous call; UTF-16 is preserved without a UTF-8 conversion or replacement.
#[allow(clippy::result_large_err)]
pub unsafe fn wtf_exception_units(
    buffer: i32,
    tag: &str,
    message: Option<&[u16]>,
    cause: Cause,
) -> Result<i32, LogPrintFailure> {
    wtf_nullable_units(buffer, tag, message, cause, false)
}

#[allow(clippy::result_large_err)]
unsafe fn wtf_units(
    buffer: i32,
    tag: &str,
    message: &[u16],
    cause: Cause,
    local_stack: bool,
) -> Result<i32, LogPrintFailure> {
    wtf_nullable_units(buffer, tag, Some(message), cause, local_stack)
}

#[allow(clippy::result_large_err)]
unsafe fn wtf_nullable_units(
    buffer: i32,
    tag: &str,
    message: Option<&[u16]>,
    cause: Cause,
    local_stack: bool,
) -> Result<i32, LogPrintFailure> {
    wtf_nullable(
        buffer,
        Some(&tag.to_utf16_vec()),
        message,
        cause,
        local_stack,
        buffer == SYSTEM,
    )
}
/// Original internal Log.wtf body. Construction precedes printlns, followed by the current
/// handler only on successful output. logId and the explicit system argument stay independent.
/// # Safety
/// Cause transfers exactly one live original immutable producer lease and resident callbacks.
#[allow(clippy::result_large_err)]
pub unsafe fn wtf_nullable(
    buffer: i32,
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
    cause: Cause,
    local_stack: bool,
    system: bool,
) -> Result<i32, LogPrintFailure> {
    let original_cause = (!cause.readout.context.is_null()).then_some(cause.readout);
    let what = Arc::new(TerribleFailure::new(message, cause).map_err(LogPrintFailure::from)?);
    let printed = if local_stack {
        Some(what.shared_readout().expect("canonical local-stack WTF"))
    } else {
        original_cause
    };
    let written = crate::native_log_output::printlns(buffer, 6, tag, message, printed)
        .map_err(LogPrintFailure::from)?;
    match notify(tag, what, system) {
        CallResult::Complete => Ok(written),
        failure => Err(failure.into()),
    }
}
/// Reports a true flat Native diagnostic through the SAME current Log WTF handler.
/// The same report-site capture and owned cause can escape in the handler's Arc. Printing
/// failure skips notify; no canonical Throwable root or Class fact is fabricated.
#[allow(clippy::result_large_err)]
pub fn wtf_native(buffer: i32, tag: &str, message: &str, cause: NativeDiagnosticCause)
    -> Result<i32, LogPrintFailure> {
    let message: Vec<u16> = message.to_utf16_vec();
    let native = NativeWtf::new(Some(&message), cause).map_err(LogPrintFailure::from)?;
    let what = Arc::new(TerribleFailure(FailureFields::Native(native)));
    let native = what.native_diagnostic().expect("same Native WTF just constructed");
    let cause = native.cause();
    let written = unsafe { crate::native_log_output::printlns_native(buffer, 6,
        Some(&tag.to_utf16_vec()), Some(&message), cause.description(), cause.trace(),
        cause.printer()) }.map_err(LogPrintFailure::from)?;
    match notify(Some(&tag.to_utf16_vec()), what, buffer == SYSTEM) {
        CallResult::Complete => Ok(written),
        failure => Err(failure.into()),
    }
}

/// Original Log.wtfQuiet: construct/capture and notify; no immediate log output.
#[allow(clippy::result_large_err)]
pub fn wtf_quiet(
    tag: Option<&[u16]>,
    message: Option<&[u16]>,
    system: bool,
) -> Result<(), LogPrintFailure> {
    let what = Arc::new(unsafe { TerribleFailure::new(message, no_cause()) }.map_err(LogPrintFailure::from)?);
    match notify(tag, what, system) {
        CallResult::Complete => Ok(()),
        failure => Err(failure.into()),
    }
}
/// Original Throwable-only overload: getMessage before TerribleFailure construction.
/// # Safety
/// Cause transfers the original retained Throwable; its root/readout remains live through use.
#[cfg(target_os = "android")]
pub unsafe fn wtf_throwable(
    buffer: i32,
    tag: Option<&[u16]>,
    cause: Cause,
    system: bool,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    if cause.context.is_null() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    let Some(root) = cause.readout.root() else {
        if let Some(release) = cause.release {
            release(cause.context);
        }
        return Err(
            native_throwable_sdk::callback_failure_from_print_completion(CallResult::FormatCode(
                native_throwable_print_abi::FormatCode::UnsupportedReadout,
            )),
        );
    };
    let message = (*root.description).message();
    wtf_nullable(buffer, tag, message, cause, false, system)
        .map_err(LogPrintFailure::into_callback_failure)
}

/// Original message-only Log/Slog WTF overload, with a new TerribleFailure capture at
/// this Log call site and a null cause. SYSTEM uses Slog's original system-report flag.
// Forward the same owned LogPrintFailure without allocating a replacement wrapper.
#[allow(clippy::result_large_err)]
pub fn wtf_message(buffer: i32, tag: &str, message: &str) -> Result<i32, LogPrintFailure> {
    unsafe {
        wtf_exception(
            buffer,
            tag,
            message,
            Cause {
                context: std::ptr::null_mut(),
                release: None,
                describe: None,
                print_stack: None,
                readout: BorrowedException::UNAVAILABLE,
            },
        )
    }
}

/// Reports an actual Native failure and optional original cause stack. The report stack is
/// captured here, not reconstructed in AMS. Native frames replace Java-only Throwable shape.
pub fn wtf(buffer: i32, tag: &str, message: &str, cause_stack: Option<&str>) -> i32 {
    write_wtf(buffer, tag, message, cause_stack, false)
}

/// Original Log/Slog.wtfStack: log the captured local stack as well as reporting it to
/// RuntimeInit. Capture remains in the shared Log owner, not in a service-local reporter.
pub fn wtf_stack(buffer: i32, tag: &str, message: &str) -> i32 {
    write_wtf(buffer, tag, message, None, true)
}

fn write_wtf(
    buffer: i32,
    tag: &str,
    message: &str,
    cause_stack: Option<&str>,
    local_stack: bool,
) -> i32 {
    let mut report = format!("{message}\n{}", Backtrace::force_capture());
    if let Some(cause) = cause_stack {
        report.push_str("\nCaused by: ");
        report.push_str(cause);
    }
    let output = if local_stack {
        report.clone()
    } else if let Some(cause) = cause_stack {
        format!("{message}\n{cause}")
    } else {
        message.to_owned()
    };
    let written = crate::native_log_output::error(buffer, tag, &output);
    crate::native_runtimeinit_wtf_client::report(tag, message, &report, buffer == SYSTEM);
    written
}

#[cfg(target_os = "android")]
unsafe fn sdk_wtf(
    buffer: i32,
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    cause: Cause,
    output: *mut i32,
) -> *mut c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    let message = (!message.is_null()).then(|| std::slice::from_raw_parts(message, message_length));
    match wtf_nullable(buffer, tag, message, cause, false, buffer == SYSTEM) {
        Ok(written) => {
            output.write(written);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_callback_failure().into_owned_handle(),
    }
}

/// Original android.util.Log.wtf overload on the same shared RuntimeInit/Throwable owners.
/// # Safety
/// Non-null UTF-16 spans are readable; output is writable. Cause transfers one owned lease.
// API: M:android.util.Log#wtf(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_wtf(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut c_void {
    sdk_wtf(
        0,
        tag,
        tag_length,
        message,
        message_length,
        Cause {
            context: std::ptr::null_mut(),
            release: None,
            describe: None,
            print_stack: None,
            readout: BorrowedException::UNAVAILABLE,
        },
        output,
    )
}

/// Original android.util.Slog.wtf overload on the same shared RuntimeInit/Throwable owners.
/// # Safety
/// Non-null UTF-16 spans are readable; output is writable. Cause transfers one owned lease.
// API: M:android.util.Slog#wtf(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_wtf(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    output: *mut i32,
) -> *mut c_void {
    sdk_wtf(
        3,
        tag,
        tag_length,
        message,
        message_length,
        Cause {
            context: std::ptr::null_mut(),
            release: None,
            describe: None,
            print_stack: None,
            readout: BorrowedException::UNAVAILABLE,
        },
        output,
    )
}

/// Original android.util.Log.wtf overload on the same shared RuntimeInit/Throwable owners.
/// # Safety
/// Non-null UTF-16 spans are readable; output is writable. Cause transfers one owned lease.
// API: M:android.util.Log#wtf(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_wtf_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    cause: Cause,
    output: *mut i32,
) -> *mut c_void {
    sdk_wtf(0, tag, tag_length, message, message_length, cause, output)
}

/// Original android.util.Slog.wtf overload on the same shared RuntimeInit/Throwable owners.
/// # Safety
/// Non-null UTF-16 spans are readable; output is writable. Cause transfers one owned lease.
// API: M:android.util.Slog#wtf(String,String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_wtf_cause(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
    cause: Cause,
    output: *mut i32,
) -> *mut c_void {
    sdk_wtf(3, tag, tag_length, message, message_length, cause, output)
}

/// Original Log.wtf(tag,Throwable): evaluate the same Throwable's getMessage first.
/// # Safety
/// Tag is readable, output writable, and cause transfers one live original Throwable lease.
// API: M:android.util.Log#wtf(String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_wtf_exception(
    tag: *const u16,
    tag_length: usize,
    cause: Cause,
    output: *mut i32,
) -> *mut c_void {
    sdk_wtf_exception(MAIN, tag, tag_length, cause, output)
}
/// Original Slog.wtf(tag,Throwable), preserving the explicit system report flag.
/// # Safety
/// Tag is readable, output writable, and cause transfers one live original Throwable lease.
// API: M:android.util.Slog#wtf(String,Throwable)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_wtf_exception(
    tag: *const u16,
    tag_length: usize,
    cause: Cause,
    output: *mut i32,
) -> *mut c_void {
    sdk_wtf_exception(SYSTEM, tag, tag_length, cause, output)
}
#[cfg(target_os = "android")]
unsafe fn sdk_wtf_exception(
    buffer: i32,
    tag: *const u16,
    tag_length: usize,
    cause: Cause,
    output: *mut i32,
) -> *mut c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    match wtf_throwable(buffer, tag, cause, buffer == SYSTEM) {
        Ok(written) => {
            output.write(written);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Original Slog.wtfQuiet: no immediate log record, same handler and capture.
/// # Safety
/// Non-null UTF-16 spans remain readable through this synchronous call.
// API: M:android.util.Slog#wtfQuiet(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_slog_sdk_wtf_quiet(
    tag: *const u16,
    tag_length: usize,
    message: *const u16,
    message_length: usize,
) -> *mut c_void {
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length));
    let message = (!message.is_null()).then(|| std::slice::from_raw_parts(message, message_length));
    match wtf_quiet(tag, message, true) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_callback_failure().into_owned_handle(),
    }
}
