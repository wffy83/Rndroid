// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! API-34 `RuntimeInit` managed-uncaught-crash client authority.
//!
//! This stateless client accesses RuntimeInit's `mApplicationObject` and re-entrancy state
//! in their single shared owner. The public `activity` Binder is retained by Framework ActivityManager's shared
//! Singleton, not duplicated in RuntimeInit. The one C++ transport below exists because
//! `ApplicationErrorReport.ParcelableCrashInfo` is an unstructured Java Parcelable that Rust
//! AIDL cannot represent. It writes transaction 13's original Parcel directly; it does not
//! create a service, callback, daemon, AMS registry, or AppErrors substitute.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::{AIBinder, new_spibinder};
use binder::SpIBinder;
mod crash_state_abi;
use std::fmt;
use std::ptr;
use std::slice;

const EXCEPTION_NONE: i32 = 0;

/// Exact Java `String` contents for the crash Parcelable wire.
///
/// Java's `String` permits unpaired UTF-16 code units. Retaining raw UTF-16 rather than a Rust
/// `String` preserves both those values and the distinction between a null field and an empty
/// field in `ParcelableCrashInfo`.
#[derive(Clone, Debug, Eq, PartialEq)]
struct RuntimeInitParcelString {
    utf16: Vec<u16>,
}

impl RuntimeInitParcelString {
    /// Takes ownership of the exact Java UTF-16 code units, including unpaired surrogates.
    fn from_utf16(utf16: Vec<u16>) -> Self {
        Self { utf16 }
    }

    /// Returns the original UTF-16 code units without normalization.
    fn as_utf16(&self) -> &[u16] {
        &self.utf16
    }
}

/// Validation failure for API-34 `ApplicationErrorReport.ParcelableCrashInfo(Throwable)` input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeInitParcelableCrashInfoError {
    /// A field that the Java Throwable constructor always supplies was null or empty.
    MissingRequiredField(
        /// API-34 ParcelableCrashInfo field name that was absent or empty.
        &'static str,
    ),
    /// `CrashInfo(Throwable)` never supplies a crash tag.
    UnexpectedCrashTag,
}

impl fmt::Display for RuntimeInitParcelableCrashInfoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRequiredField(field) => {
                write!(
                    formatter,
                    "exact ParcelableCrashInfo is missing required {field}"
                )
            }
            Self::UnexpectedCrashTag => write!(
                formatter,
                "RuntimeInit ParcelableCrashInfo(Throwable) must not carry crashTag"
            ),
        }
    }
}

impl std::error::Error for RuntimeInitParcelableCrashInfoError {}

/// The original Throwable printer can fail before CrashInfo finishes construction.
/// Printing transfers the original owned failure unchanged to the caller's catch boundary.
pub enum RuntimeInitCrashConstructionError {
    /// Original printer/formatter/allocation failure, including any suppressed output error.
    Printing(crate::native_application_error_report::CallResult),
    /// An incomplete diagnostic carrier; not a replacement for the printing failure above.
    InvalidReport(RuntimeInitParcelableCrashInfoError),
}

/// Exact API-34 `ApplicationErrorReport.ParcelableCrashInfo` payload.
///
/// RuntimeInit's Java constructor derives these values from a `Throwable`; Native exception
/// capture belongs to the caller's runtime owner. That owner must provide this already-captured
/// projection rather than inventing Java class names, stack frames, or exception messages here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeInitParcelableCrashInfo {
    exception_handler_class_name: Option<RuntimeInitParcelString>,
    exception_class_name: Option<RuntimeInitParcelString>,
    exception_message: Option<RuntimeInitParcelString>,
    throw_file_name: Option<RuntimeInitParcelString>,
    throw_class_name: Option<RuntimeInitParcelString>,
    throw_method_name: Option<RuntimeInitParcelString>,
    throw_line_number: i32,
    stack_trace: Option<RuntimeInitParcelString>,
    crash_tag: Option<RuntimeInitParcelString>,
}

impl RuntimeInitParcelableCrashInfo {
    /// Consume ApplicationErrorReport's original constructor projection from captured
    /// diagnostics. Capture/printing stays with the exception owner; the actual writer and
    /// report construction stay with ApplicationErrorReport, not an already-rendered String.
    /// # Safety
    /// Same retained exception and synchronous printing contract as CrashInfo::from_exception.
    // Preserve the original owned CallResult in ConstructionError without new allocation.
    #[allow(clippy::result_large_err)]
    pub unsafe fn from_exception(
        exception: crate::native_application_error_report::BorrowedException,
    ) -> Result<Self, RuntimeInitCrashConstructionError> {
        let report = crate::native_application_error_report::CrashInfo::from_exception(exception)
            .map_err(RuntimeInitCrashConstructionError::Printing)?;
        Self::from_crash_report(report)
    }

    /// Original managed crash transport for Native Thread failures as well as Throwables.
    /// # Safety
    /// The source owns the diagnostic callbacks until this synchronous call returns.
    #[allow(clippy::result_large_err)]
    pub unsafe fn from_uncaught(failure: &native_thread_client::UncaughtFailure,
        native_message: impl FnOnce() -> Option<Vec<u16>>)
        -> Result<Self, RuntimeInitCrashConstructionError> {
        if !failure.readout.context.is_null() {
            return Self::from_exception(failure.readout);
        }
        let message = native_message();
        let report = crate::native_application_error_report::CrashInfo::from_native_uncaught(failure, message.as_deref())
            .map_err(RuntimeInitCrashConstructionError::Printing)?;
        Self::from_crash_report(report)
    }

    #[allow(clippy::result_large_err)]
    fn from_crash_report(report: crate::native_application_error_report::CrashInfo)
        -> Result<Self, RuntimeInitCrashConstructionError> {
        Self::from_raw_utf16(Some(report.handler), Some(report.class), report.message,
            report.file, Some(report.frame_class), Some(report.method), report.line,
            Some(report.stack), None).map_err(RuntimeInitCrashConstructionError::InvalidReport)
    }

    /// Constructs one complete, validated API-34 `CrashInfo(Throwable)` projection from raw Java
    /// UTF-16 fields.
    ///
    /// All nine Parcel fields are supplied in their exact API-34 order.  This constructor retains
    /// unpaired surrogate code units and null-versus-empty distinctions without a String or
    /// Throwable compatibility layer.  It rejects fields that a real `CrashInfo(Throwable)`
    /// constructor cannot omit, and rejects any non-null `crash_tag` rather than repurposing this
    /// managed-uncaught-crash path for another error class.
    ///
    /// The nine positional inputs intentionally mirror the fixed API-34 Parcel field order; a
    /// wrapper would obscure that wire contract without adding an owner boundary.
    #[allow(clippy::too_many_arguments)]
    pub fn from_raw_utf16(
        exception_handler_class_name: Option<Vec<u16>>,
        exception_class_name: Option<Vec<u16>>,
        exception_message: Option<Vec<u16>>,
        throw_file_name: Option<Vec<u16>>,
        throw_class_name: Option<Vec<u16>>,
        throw_method_name: Option<Vec<u16>>,
        throw_line_number: i32,
        stack_trace: Option<Vec<u16>>,
        crash_tag: Option<Vec<u16>>,
    ) -> Result<Self, RuntimeInitParcelableCrashInfoError> {
        let crash_info = Self {
            exception_handler_class_name: exception_handler_class_name
                .map(RuntimeInitParcelString::from_utf16),
            exception_class_name: exception_class_name.map(RuntimeInitParcelString::from_utf16),
            exception_message: exception_message.map(RuntimeInitParcelString::from_utf16),
            throw_file_name: throw_file_name.map(RuntimeInitParcelString::from_utf16),
            throw_class_name: throw_class_name.map(RuntimeInitParcelString::from_utf16),
            throw_method_name: throw_method_name.map(RuntimeInitParcelString::from_utf16),
            throw_line_number,
            stack_trace: stack_trace.map(RuntimeInitParcelString::from_utf16),
            crash_tag: crash_tag.map(RuntimeInitParcelString::from_utf16),
        };
        crash_info.validate_exact_uncaught_exception()?;
        Ok(crash_info)
    }

    fn validate_exact_uncaught_exception(&self) -> Result<(), RuntimeInitParcelableCrashInfoError> {
        for (field, value) in [
            (
                "exceptionHandlerClassName",
                self.exception_handler_class_name.as_ref(),
            ),
            ("exceptionClassName", self.exception_class_name.as_ref()),
            ("throwClassName", self.throw_class_name.as_ref()),
            ("throwMethodName", self.throw_method_name.as_ref()),
            ("stackTrace", self.stack_trace.as_ref()),
        ] {
            if !nonempty_java_string(value) {
                return Err(RuntimeInitParcelableCrashInfoError::MissingRequiredField(
                    field,
                ));
            }
        }
        if self.crash_tag.is_some() {
            return Err(RuntimeInitParcelableCrashInfoError::UnexpectedCrashTag);
        }
        Ok(())
    }
}

/// Transport or remote-exception result from synchronous transaction 13.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuntimeInitManagedCrashError {
    /// The caller did not supply the complete API-34 `ParcelableCrashInfo(Throwable)` projection.
    /// RuntimeInit must not turn a partial or tagged local error into a managed crash report
    /// because the Java source always constructs this object from the real Throwable.
    InvalidCrashInfo(
        /// Exact CrashInfo validation failure.
        RuntimeInitParcelableCrashInfoError,
    ),
    /// The public `activity` Binder could not be obtained when RuntimeInit reported the crash.
    ActivityServiceUnavailable(
        /// Binder lookup failure detail.
        String,
    ),
    /// libbinder could not marshal or synchronously transact the original wire.
    Transport {
        /// Raw libbinder `status_t` from the transaction.
        status: i32,
        /// Whether libbinder identified the transport failure as a dead Binder object.
        dead_object: bool,
        /// Transport failure detail from the owner-local bridge.
        message: String,
    },
    /// ActivityManager accepted the transaction but returned its original exception reply.
    RemoteException {
        /// Parcel exception code returned by ActivityManager.
        exception_code: i32,
        /// Service-specific error carried by that exception, if any.
        service_specific_error: i32,
        /// Exception message decoded from the reply Parcel.
        message: String,
    },
    /// The local bridge violated its owner-local FFI contract.
    Bridge(
        /// Bridge validation or allocation failure detail.
        String,
    ),
}

impl RuntimeInitManagedCrashError {
    /// Whether this is the source-equivalent dead-system-server reporting failure.
    pub fn is_dead_object(&self) -> bool {
        matches!(
            self,
            Self::Transport {
                dead_object: true,
                ..
            }
        )
    }
}

impl fmt::Display for RuntimeInitManagedCrashError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCrashInfo(error) => {
                write!(formatter, "invalid exact uncaught-crash payload: {error}")
            }
            Self::ActivityServiceUnavailable(message) => {
                write!(formatter, "activity service is unavailable: {message}")
            }
            Self::Transport {
                status,
                dead_object,
                message,
            } => write!(
                formatter,
                "handleApplicationCrash transport failed with status {status} (dead_object={dead_object}): {message}"
            ),
            Self::RemoteException {
                exception_code,
                service_specific_error,
                message,
            } => write!(
                formatter,
                "handleApplicationCrash returned exception {exception_code} service_error={service_specific_error}: {message}"
            ),
            Self::Bridge(message) => write!(formatter, "managed-crash Parcel bridge failed: {message}"),
        }
    }
}

impl std::error::Error for RuntimeInitManagedCrashError {}

/// Result of one source-equivalent RuntimeInit uncaught-crash reporting attempt.
///
/// Every outcome still requires the caller's unconditional `killProcess` followed by exit 10.
/// RuntimeInit catches report failures (including `DeadObjectException`) and reaches that final
/// termination path; this transport deliberately never makes a successful report imply survival.
#[derive(Clone, Debug, Eq, PartialEq)]
#[must_use = "RuntimeInit must unconditionally kill and exit after inspecting this report outcome"]
pub enum RuntimeInitManagedCrashReport {
    /// ActivityManager synchronously accepted the crash report and returned normally.
    Reported,
    /// The reporting call failed and the caller must still enter its final kill/exit path.
    Failed(
        /// Exact synchronous reporting failure.
        RuntimeInitManagedCrashError,
    ),
}

#[repr(C)]
struct NativeRuntimeInitManagedCrashString {
    chars: *const u16,
    length: usize,
    present: u8,
}

#[repr(C)]
struct NativeRuntimeInitManagedCrashInfo {
    exception_handler_class_name: NativeRuntimeInitManagedCrashString,
    exception_class_name: NativeRuntimeInitManagedCrashString,
    exception_message: NativeRuntimeInitManagedCrashString,
    throw_file_name: NativeRuntimeInitManagedCrashString,
    throw_class_name: NativeRuntimeInitManagedCrashString,
    throw_method_name: NativeRuntimeInitManagedCrashString,
    throw_line_number: i32,
    stack_trace: NativeRuntimeInitManagedCrashString,
    crash_tag: NativeRuntimeInitManagedCrashString,
}

#[repr(C)]
struct NativeRuntimeInitManagedCrashResult {
    transport_status: i32,
    exception_code: i32,
    service_specific_error: i32,
    dead_object: u8,
    message: *mut u8,
    message_length: usize,
}

extern "C" {
    fn native_runtimeinit_handle_application_crash(
        activity: *mut AIBinder,
        application_object: *mut AIBinder,
        crash_info: *const NativeRuntimeInitManagedCrashInfo,
    ) -> NativeRuntimeInitManagedCrashResult;
    fn native_runtimeinit_managed_crash_result_message_destroy(message: *mut u8);
}

fn wire_string(value: Option<&RuntimeInitParcelString>) -> NativeRuntimeInitManagedCrashString {
    match value {
        Some(value) => NativeRuntimeInitManagedCrashString {
            // `Vec::as_ptr` remains non-null for a present empty Java String and is valid for the
            // entire synchronous call below. C++ consumes `present` to distinguish it from null.
            chars: value.as_utf16().as_ptr(),
            length: value.as_utf16().len(),
            present: 1,
        },
        None => NativeRuntimeInitManagedCrashString {
            chars: ptr::null(),
            length: 0,
            present: 0,
        },
    }
}

fn wire_crash_info(value: &RuntimeInitParcelableCrashInfo) -> NativeRuntimeInitManagedCrashInfo {
    NativeRuntimeInitManagedCrashInfo {
        exception_handler_class_name: wire_string(value.exception_handler_class_name.as_ref()),
        exception_class_name: wire_string(value.exception_class_name.as_ref()),
        exception_message: wire_string(value.exception_message.as_ref()),
        throw_file_name: wire_string(value.throw_file_name.as_ref()),
        throw_class_name: wire_string(value.throw_class_name.as_ref()),
        throw_method_name: wire_string(value.throw_method_name.as_ref()),
        throw_line_number: value.throw_line_number,
        stack_trace: wire_string(value.stack_trace.as_ref()),
        crash_tag: wire_string(value.crash_tag.as_ref()),
    }
}

fn nonempty_java_string(value: Option<&RuntimeInitParcelString>) -> bool {
    match value {
        Some(value) => !value.as_utf16().is_empty(),
        None => false,
    }
}

/// Validates only the invariants guaranteed by API-34 `CrashInfo(Throwable)`.
///
/// The native RuntimeInit owner has no Throwable, root-cause traversal, handler installation, or
/// stack-frame capture of its own.  It therefore accepts a projection only after a real upstream
/// exception-runtime owner has supplied every field which the Java constructor always produces;
/// it never derives a substitute from a String, opaque error, or local failure.
fn validate_exact_uncaught_crash_info(
    crash_info: &RuntimeInitParcelableCrashInfo,
) -> Result<(), RuntimeInitManagedCrashError> {
    crash_info
        .validate_exact_uncaught_exception()
        .map_err(RuntimeInitManagedCrashError::InvalidCrashInfo)
}

fn take_bridge_message(
    message: *mut u8,
    message_length: usize,
) -> Result<String, RuntimeInitManagedCrashError> {
    if message.is_null() {
        if message_length == 0 {
            return Ok(String::new());
        }
        return Err(RuntimeInitManagedCrashError::Bridge(
            "bridge returned a null error-message pointer with nonzero length".to_owned(),
        ));
    }
    // SAFETY: the C++ bridge allocated exactly `message_length` bytes and transfers their
    // ownership to this Rust call; it does not retain them after this function returns.
    let text = unsafe { String::from_utf8_lossy(slice::from_raw_parts(message, message_length)) }
        .into_owned();
    // SAFETY: this is the exact allocation returned by the C++ bridge and is released once.
    unsafe { native_runtimeinit_managed_crash_result_message_destroy(message) };
    Ok(text)
}

fn decode_transport_result(
    result: NativeRuntimeInitManagedCrashResult,
) -> Result<(), RuntimeInitManagedCrashError> {
    let message = take_bridge_message(result.message, result.message_length)?;
    if result.transport_status != 0 {
        return Err(RuntimeInitManagedCrashError::Transport {
            status: result.transport_status,
            dead_object: result.dead_object != 0,
            message,
        });
    }
    if result.exception_code != EXCEPTION_NONE {
        return Err(RuntimeInitManagedCrashError::RemoteException {
            exception_code: result.exception_code,
            service_specific_error: result.service_specific_error,
            message,
        });
    }
    if result.dead_object != 0 {
        return Err(RuntimeInitManagedCrashError::Bridge(
            "bridge marked a successful handleApplicationCrash reply as dead".to_owned(),
        ));
    }
    Ok(())
}

/// Stateless access to RuntimeInit's unique shared managed-uncaught-crash fields.
///
/// This mirrors RuntimeInit's static `mApplicationObject` and `mCrashing`. It deliberately has no
/// thread, Binder callback, local AMS state, or error-policy state; the only remote endpoint is
/// the pre-existing public `activity` Binder.
pub struct RuntimeInitManagedCrashRuntime;

/// One entered RuntimeInit kill-handler invocation. The ActivityThread consumer
/// performs its original profiling cleanup before consuming this reporting step.
/// Dropping it never clears mCrashing: every exit still requires process termination.
pub struct RuntimeInitUncaughtCrash<'runtime> {
    runtime: &'runtime RuntimeInitManagedCrashRuntime,
}

/// Receiver lookup precedes CrashInfo argument construction; neither failure becomes null.
#[derive(Debug)]
pub enum RuntimeInitCrashReportError<E> {
    /// Original ActivityManager/ServiceManager exception, before argument evaluation.
    Lookup(binder::Status),
    /// Original CrashInfo constructor failure after successful receiver selection.
    Construction(E),
}
impl<E: fmt::Display> fmt::Display for RuntimeInitCrashReportError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Lookup(error) => write!(f, "{error}"), Self::Construction(error) => write!(f, "{error}") }
    }
}

impl RuntimeInitUncaughtCrash<'_> {
    /// Evaluates the original receiver and first argument after profiling, BEFORE
    /// constructing ParcelableCrashInfo. Printing may call back into framework code;
    /// retain these selected Binder references without holding a field lock across it.
    /// A null receiver does not suppress argument evaluation or its construction error.
    pub fn report_with<E>(self,
        construct: impl FnOnce() -> Result<RuntimeInitParcelableCrashInfo, E>,
    ) -> Result<RuntimeInitManagedCrashReport, RuntimeInitCrashReportError<E>> {
        let activity = crate::native_activity_manager_framework_client::get_service()
            .map_err(RuntimeInitCrashReportError::Lookup)?;
        let application_object = self.runtime.application_object();
        let crash_info = construct().map_err(RuntimeInitCrashReportError::Construction)?;
        Ok(RuntimeInitManagedCrashRuntime::report_selected_crash(
            activity, application_object, &crash_info))
    }
}

impl RuntimeInitManagedCrashRuntime {
    /// The original crash-finally kill followed by the native Runtime terminal owner.
    /// Java Thread shutdown-hook registration and fallible hook outcomes are retired.
    /// # Safety
    /// The original process/crash runtime and calling process must remain valid.
    pub unsafe fn finish_uncaught_crash(&self) -> native_thread_client::DispatchResult {
        extern "C" { fn getpid() -> i32; }
        crate::native_process_signal_client::kill_process(getpid());
        crate::native_runtime_shutdown::exit(10)
    }

    /// LoggingHandler's branch/order for the existing exact-image crash ingress. Process name
    /// is read from the original current ActivityThread, not a crash-side copy or Process.argv0.
    ///
    /// The image currently supplies CrashInfo's sanitized trace. This restores buffer/identity/
    /// counter semantics but does not claim complete original Throwable printlns/printing or
    /// installation of Thread's pre/default handlers. No stack/class is fabricated from a string.
    pub fn log_captured_crash(&self, trace: &[u16]) -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.is_crashing() { return Ok(()); }
        extern "C" { fn getuid() -> u32; fn getpid() -> i32; }
        let system = self.application_object().is_none() && unsafe { getuid() } == 1000;
        // getName must read the original constructed Thread. Never invent a name for an
        // unconverted Binder/external attachment or read this rlib's independent std TLS.
        let (_, name) = native_thread_client::Thread::current().identity()
            .ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "uncaught Thread has no constructor metadata")))?;
        let prefix = if system { "*** FATAL EXCEPTION IN SYSTEM PROCESS: " }
            else { "FATAL EXCEPTION: " };
        let mut message: Vec<u16> = prefix.to_utf16_vec();
        message.extend_from_slice(&name);
        if !system {
            message.push(10);
            if let Some(process) = crate::native_activity_thread_current_abi::current_process_name() {
                message.extend("Process: ".encode_utf16());
                message.extend_from_slice(&process);
                message.extend(", ".encode_utf16());
            }
            message.extend(format!("PID: {}", unsafe { getpid() }).encode_utf16());
        }
        message.push(10);
        message.extend_from_slice(trace);
        // Log.LOG_ID_CRASH = 4, ERROR, AndroidRuntime. The shared Log writer adds its newline.
        // Keep the already captured UTF-16 and actual Thread name, including isolated surrogates.
        if message.last() == Some(&10) { message.pop(); }
        unsafe { crate::native_log_output::printlns(4, 6, Some(&"AndroidRuntime".to_utf16_vec()), Some(&message), None) }
            .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
        if system && !unsafe { crash_state_abi::native_runtimeinit_increment_system_crash_count() } {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "RuntimeInit system crash counter property operation failed")));
        }
        Ok(())
    }

    /// KillApplicationHandler's selected null/inactive profiling path. The two original
    /// currentActivityThread reads remain separate; attach can replace, but never clear, it.
    /// Call after mCrashing, before ActivityManager lookup/CrashInfo construction. No image
    /// origin, binding or main-thread prerequisite belongs to this process-current operation.
    pub fn stop_current_profiling(&self) {
        use crate::native_activity_thread_current_abi::Current;
        if Current::get().is_some() {
            Current::get().expect("published ActivityThread cannot be cleared").stop_profiling();
        }
    }

    /// Original KillApplicationHandler catch output for the existing native report failure.
    /// The retained failure is described, not converted into a synthetic secondary Throwable.
    pub fn log_reporting_failure(&self, failure: &dyn fmt::Display) {
        crate::native_log_output::error(4, "AndroidRuntime", &format!("Error reporting crash: {failure}"));
    }

    /// Sets API-34 RuntimeInit's `mApplicationObject`; `None` is the system-server/null case.
    ///
    /// Replacing a value drops only RuntimeInit's prior strong Binder reference, exactly as a
    /// static Java `IBinder` field assignment does. No descriptor or UID check occurs here.
    pub fn set_application_object(&self, application_object: Option<SpIBinder>) {
        // The shared owner retains its own reference; this input is released after the call.
        unsafe {
            crash_state_abi::native_runtimeinit_set_application_object(application_object
                .as_ref().map_or(ptr::null_mut(), |binder| binder.as_raw().cast()));
        }
    }

    /// Returns a new strong reference to RuntimeInit's current application Binder, if any.
    pub fn application_object(&self) -> Option<SpIBinder> {
        // new_spibinder consumes, rather than clones, the returned owned AIBinder reference.
        unsafe { new_spibinder(crash_state_abi::native_runtimeinit_application_object_acquire().cast()) }
    }

    /// Whether an uncaught crash has already crossed RuntimeInit's one-way reporting boundary.
    pub fn is_crashing(&self) -> bool {
        unsafe { crash_state_abi::native_runtimeinit_is_crashing() }
    }

    /// Enters the kill handler after its pre-handler logging and before profiling.
    /// None skips profiling and reporting, but must still reach kill/exit.
    pub fn begin_uncaught_crash(&self) -> Option<RuntimeInitUncaughtCrash<'_>> {
        // Java uses a volatile read followed by a separate volatile write, not
        // a compare-and-set. Keep recursion suppression without inventing an
        // exclusive winner among concurrently failing threads.
        if !unsafe { crash_state_abi::native_runtimeinit_begin_uncaught_crash() } {
            return None;
        }
        Some(RuntimeInitUncaughtCrash { runtime: self })
    }

    fn report_selected_crash(
        activity: Option<SpIBinder>,
        application_object: Option<SpIBinder>,
        crash_info: &RuntimeInitParcelableCrashInfo,
    ) -> RuntimeInitManagedCrashReport {
        // This is invocation time, after argument construction. Never re-query either
        // original field: a constructor/printer may have changed it in the meantime.
        let activity = match activity {
            Some(activity) => activity,
            None => return RuntimeInitManagedCrashReport::Failed(
                RuntimeInitManagedCrashError::ActivityServiceUnavailable(
                    "ActivityManager.getService returned null".to_owned())),
        };
        match validate_exact_uncaught_crash_info(crash_info) {
            Ok(()) => {}
            Err(error) => return RuntimeInitManagedCrashReport::Failed(error),
        }
        let crash_info_wire = wire_crash_info(crash_info);
        // SAFETY: `activity` retains this borrowed raw Binder through the synchronous call.
        let activity_raw = unsafe { activity.as_raw() };
        let application_object_raw = application_object
            .as_ref()
            .map(|application_object| {
                // SAFETY: this local Option retains the Binder through the synchronous call.
                unsafe { application_object.as_raw() }
            })
            .unwrap_or(ptr::null_mut());
        // SAFETY: both raw Binders remain strongly retained by the local Rust values; the wire
        // payload borrows `crash_info`, which remains live; C++ copies into a Parcel and retains
        // none of these pointers after returning.
        let result = unsafe {
            native_runtimeinit_handle_application_crash(
                activity_raw,
                application_object_raw,
                &crash_info_wire,
            )
        };
        match decode_transport_result(result) {
            Ok(()) => RuntimeInitManagedCrashReport::Reported,
            Err(error) => RuntimeInitManagedCrashReport::Failed(error),
        }
    }
}

// Immutable zero-state client token, safe to include in separate consumers. The mutable
// fields are defined only by libnative_runtimeinit_crash_state, never by this rlib.
static RUNTIME_INIT_MANAGED_CRASH: RuntimeInitManagedCrashRuntime = RuntimeInitManagedCrashRuntime;

/// Returns the one process-global native RuntimeInit managed-crash authority.
///
/// app_process/ActivityThread must attach their real Native ApplicationThread Binder through
/// [`RuntimeInitManagedCrashRuntime::set_application_object`] before component execution. They
/// must retain their existing outer `try`/`finally` fatal boundary so report completion/failure
/// happens before the unconditional kill/exit path.
pub fn runtime_init_managed_crash() -> &'static RuntimeInitManagedCrashRuntime {
    &RUNTIME_INIT_MANAGED_CRASH
}
