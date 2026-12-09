// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/// An owner-produced callback failure. The original error and its captured information remain
/// owned, rather than being reduced to a panic or a string by the scheduling layer. This Rust
/// representation is internal; it must never be passed through the Runtime's C ABI.
#[derive(Clone)]
pub struct CallbackFailure(Arc<dyn std::error::Error + Send + Sync>);

#[cfg(target_os = "android")]
struct NativeFailureWithOrigin {
    error: Arc<dyn std::error::Error + Send + Sync>,
    trace: native_thread_client::StackTrace,
}

#[cfg(target_os = "android")]
impl fmt::Debug for NativeFailureWithOrigin {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_struct("NativeFailureWithOrigin").field("error", &self.error).finish()
    }
}

#[cfg(target_os = "android")]
impl fmt::Display for NativeFailureWithOrigin {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.error, output)
    }
}

#[cfg(target_os = "android")]
impl std::error::Error for NativeFailureWithOrigin {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(self.error.as_ref()) }
}

#[cfg(target_os = "android")]
fn capture_callback_failure_origin() -> Option<native_thread_client::StackTrace> {
    use std::sync::OnceLock;
    static DEBUGGABLE: OnceLock<bool> = OnceLock::new();
    static BOOT_TRACE: OnceLock<bool> = OnceLock::new();
    fn enabled(name: &std::ffi::CStr) -> bool {
        extern "C" { fn __system_property_get(name: *const std::ffi::c_char,
            value: *mut std::ffi::c_char) -> std::ffi::c_int; }
        // PROP_VALUE_MAX, including the terminator.
        let mut value = [0 as std::ffi::c_char; 92];
        let len = unsafe { __system_property_get(name.as_ptr(), value.as_mut_ptr()) };
        len == 1 && value[0] == b'1' as std::ffi::c_char
    }
    if !*DEBUGGABLE.get_or_init(|| enabled(c"ro.debuggable")) ||
        !(*BOOT_TRACE.get_or_init(|| enabled(c"ro.boot.native_callback_failure_trace"))
            || enabled(c"debug.native.callback_failure_trace")) {
        return None;
    }
    native_thread_client::StackTrace::capture()
}
// The known original CF carried by Thread construction/start IO adapters is not recaptured.
// This is also the owner-only cfg(test) include of HandlerThread; production internal threads
// use the SDK's identical narrow adapter over their own canonical SDK CF representation.
#[cfg(test)]
fn callback_failure_from_io(error: io::Error) -> CallbackFailure {
    error.get_ref().and_then(|value| value.downcast_ref::<CallbackFailure>()).cloned()
        .unwrap_or_else(|| CallbackFailure::new(error))
}
impl fmt::Debug for CallbackFailure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.debug_tuple("CallbackFailure").field(&self.0).finish()
    }
}

impl CallbackFailure {
    /// Adopt the actual Core constructor object or its failed-construction completion.
    /// The same cause/readout lease crosses the existing Runtime boundary once.
    pub(crate) fn from_throwable_result(result: Result<native_throwable_reference_sdk::Throwable,
        native_throwable_reference_sdk::Failure>) -> Self {
        let (readout, cause) = match result {
            Ok(value) => (value.readout(), value.into_cause()),
            Err(error) => {
                let readout = error.readout();
                if readout.context.is_null() { return Self::new(error); }
                (readout, error.into_cause())
            },
        };
        unsafe { Self::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload: cause.context,
                destroy: cause.release, describe: cause.describe },
            thread_death: readout.operations.thread_death,
            print_stack: cause.print_stack, readout,
        }) }
    }
    /// Transfers the same canonical Runtime failure out of an SDK ownership handle.
    /// This is an internal same-platform Rust call; it neither copies the failure nor adds
    /// a C callback or a second Runtime owner.
    /// # Safety
    /// `handle` is non-null and transfers exactly one failure handle allocated by this
    /// resident owner (for example SDK CallbackFailure::into_owned_handle()).
    pub unsafe fn from_owned_runtime_handle(handle: *mut std::ffi::c_void) -> Self {
        *Box::from_raw(handle.cast::<Self>())
    }

    /// Transfers this original owner failure to the existing SDK handle contract.
    pub fn into_owned_runtime_handle(self) -> *mut std::ffi::c_void {
        Box::into_raw(Box::new(self)).cast()
    }

    /// Retains the failing owner's error without copying or reclassifying it.
    pub fn new(error: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::with_native_error(Arc::new(error))
    }

    /// Retains an already-erased owner failure, preserving the original cause and lifetime.
    pub fn from_boxed(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        Self::with_native_error(Arc::from(error))
    }

    fn with_native_error(error: Arc<dyn std::error::Error + Send + Sync>) -> Self {
        #[cfg(target_os = "android")]
        if let Some(trace) = capture_callback_failure_origin() {
            return Self(Arc::new(NativeFailureWithOrigin { error, trace }));
        }
        Self(error)
    }

    fn original(&self) -> &Arc<dyn std::error::Error + Send + Sync> {
        #[cfg(target_os = "android")]
        if let Some(origin) = self.0.downcast_ref::<NativeFailureWithOrigin>() {
            return &origin.error;
        }
        &self.0
    }

    /// Retains the original producer's exception and its existing captured printing capability.
    /// # Safety
    /// Transfers one non-null error satisfying Thread's UncaughtFailure ownership contract.
    /// Its payload/operations support concurrent readout and remain live until final release.
    pub unsafe fn from_uncaught(error: native_thread_client::UncaughtFailure) -> Self {
        Self(Arc::new(OriginalUncaught(error)))
    }

    /// Retains the original Thread pending lease without casting its erased context,
    /// invoking dispatch, or constructing a replacement Throwable. Rust callers use
    /// this resident owner directly and transfer its existing SDK handle afterward.
    /// # Safety
    /// The pending lease has transferred from the current original JNI return boundary.
    /// Its error ownership and readout operations satisfy Thread's concurrent failure
    /// lease contract and remain loaded through the final callback failure release.
    pub unsafe fn from_pending_exception(error: native_thread_client::PendingException) -> Self {
        Self(Arc::new(OriginalPending(error)))
    }

    fn has_original_uncaught(&self) -> bool {
        self.original().is::<OriginalUncaught>() || self.original()
            .downcast_ref::<OriginalPending>()
            .is_some_and(|pending| !pending.0.borrowed_exception_readout().context.is_null())
    }

    /// Queries an existing producer's structured diagnostics without inventing
    /// them for an opaque error. The independent lease retains the same payload.
    pub fn uncaught(&self) -> Option<native_thread_client::UncaughtFailure> {
        self.has_original_uncaught().then(|| self.clone().into_uncaught())
    }

    /// Borrowed original Throwable readout; this failure must remain retained during use.
    pub fn borrowed_exception_readout(&self) -> native_throwable_print_abi::BorrowedException {
        if let Some(original) = self.original().downcast_ref::<OriginalUncaught>() {
            original.0.readout
        } else if let Some(pending) = self.original().downcast_ref::<OriginalPending>() {
            pending.0.borrowed_exception_readout()
        } else { native_throwable_print_abi::BorrowedException::UNAVAILABLE }
    }

    fn into_log_cause(self) -> native_throwable_print_abi::Cause {
        match self.uncaught() {
            Some(original) => native_throwable_print_abi::Cause {
                context: original.error.payload,
                release: original.error.destroy,
                describe: original.error.describe,
                print_stack: original.print_stack,
                readout: original.readout,
            },
            None => native_throwable_print_abi::Cause {
                context: Box::into_raw(Box::new(self)).cast(),
                release: Some(release_uncaught_lease),
                describe: None, print_stack: None,
                readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            },
        }
    }

    /// Transfers this error to its actual run/task failure boundary. Every
    /// payload remains the original error. Optional native diagnostics stay separate
    /// from the producer's structured Throwable and its catch membership.
    pub fn into_uncaught(self) -> native_thread_client::UncaughtFailure {
        let original = self.original().downcast_ref::<OriginalUncaught>().map(|original| &original.0);
        let readout = self.borrowed_exception_readout();
        let thread_death = original.map_or(readout.operations.thread_death,
            |original| original.thread_death);
        let print_stack = self.has_native_origin().then_some(print_failure_lease as _)
            .or_else(|| original_printer(&self).map(|_| print_failure_lease as _));
        let describe = if let Some(original) = original {
            original.error.describe
                .map(|_| describe_uncaught_lease as native_throwable_text_abi::Describe)
        } else if let Some(pending) = self.original().downcast_ref::<OriginalPending>() {
            // Forward an explicitly supplied operation on the same pending lease.
            // An absent describer stays absent, never the adapter's placeholder Display.
            pending.0.has_description().then_some(describe_uncaught_lease as _)
        } else {
            Some(describe_uncaught_lease as native_throwable_text_abi::Describe)
        };
        let payload = Arc::into_raw(Arc::new(self)).cast_mut().cast();
        native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload,
                destroy: Some(release_failure_lease), describe },
            thread_death, print_stack, readout,
        }
    }

    /// Same owned projection for FutureTask's exceptional outcome. Its printer
    /// keeps the existing explicit unsupported-readout result when no producer
    /// printer exists; it never turns an opaque error into successful completion.
    pub fn into_future_completion(self) -> native_future_task_abi::Completion {
        let mut failure = self.into_uncaught();
        failure.print_stack = Some(print_failure_lease);
        unsafe { native_future_task_abi::Completion::exceptional(failure, retain_failure_lease) }
    }

    fn has_native_origin(&self) -> bool {
        #[cfg(target_os = "android")]
        { self.0.is::<NativeFailureWithOrigin>() }
        #[cfg(not(target_os = "android"))]
        { false }
    }
}


// API: M:java.util.concurrent.FutureTask#run()
unsafe extern "C" fn retain_failure_lease(context: *mut std::ffi::c_void) {
    Arc::increment_strong_count(context.cast::<CallbackFailure>());
}
// API: M:java.lang.Thread.UncaughtExceptionHandler#uncaughtException(Thread,Throwable), M:java.util.concurrent.FutureTask#run()
unsafe extern "C" fn release_failure_lease(context: *mut std::ffi::c_void) {
    drop(Arc::from_raw(context.cast::<CallbackFailure>()));
}
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintStream), M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
unsafe extern "C" fn print_failure_lease(context: *const std::ffi::c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    let failure = &*context.cast::<CallbackFailure>();
    #[cfg(target_os = "android")]
    if let Some(origin) = failure.0.downcast_ref::<NativeFailureWithOrigin>() {
        return print_native_origin(origin, &*target);
    }
    match original_printer(failure) {
        Some((print, payload)) => print(payload, target),
        None => native_throwable_print_abi::CallResult::FormatCode(
            native_throwable_print_abi::FormatCode::UnsupportedReadout),
    }
}

#[cfg(target_os = "android")]
unsafe fn print_native_origin(failure: &NativeFailureWithOrigin,
    target: &native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    use native_throwable_print_abi::CallResult;
    let info = failure.trace.info();
    let header = format!("Native CallbackFailure origin (frames={}, unwind_error={})\n",
        info.count, info.error);
    let write = |text: &str| {
        let units: Vec<u16> = text.encode_utf16().collect();
        (target.text)(target.receiver, units.as_ptr(), units.len())
    };
    let result = write(&header);
    if !matches!(result, CallResult::Complete) { return result; }
    for index in 0..info.count {
        if let Some(frame) = failure.trace.format_frame(index) {
            let line = format!("  {}\n", String::from_utf8_lossy(&frame));
            let result = write(&line);
            if !matches!(result, CallResult::Complete) { return result; }
        }
    }
    CallResult::Complete
}

// The ownership payload can wrap the original exception. Readout operations instead borrow
// the actual exception object; using the wrapper as their context would violate that contract.
fn original_printer(failure: &CallbackFailure)
    -> Option<(native_throwable_print_abi::PrintStack, *const std::ffi::c_void)> {
    if let Some(pending) = failure.original().downcast_ref::<OriginalPending>() {
        let readout = pending.0.borrowed_exception_readout();
        return if readout.context.is_null() { None } else {
            readout.operations.print_stack.map(|print| (print, readout.context))
        };
    }
    let original = &failure.original().downcast_ref::<OriginalUncaught>()?.0;
    if let Some(print) = original.print_stack {
        Some((print, original.error.payload.cast_const()))
    } else if !original.readout.context.is_null() {
        original.readout.operations.print_stack.map(|print| (print, original.readout.context))
    } else {
        None
    }
}

// This is an ownership adapter, not a new exception class or another captured stack.
struct OriginalUncaught(native_thread_client::UncaughtFailure);
unsafe impl Send for OriginalUncaught {}
unsafe impl Sync for OriginalUncaught {}
impl Drop for OriginalUncaught {
    fn drop(&mut self) { unsafe {
        (self.0.error.destroy.expect("original exception release"))(self.0.error.payload);
    } }
}
/// Writes the original exception description when the producer supplies one.
///
/// # Safety
/// The source owns its producer's error and description callback through return.
pub unsafe fn write_uncaught_description(
    failure: &native_thread_client::UncaughtFailure,
    output: &mut fmt::Formatter<'_>,
) -> Option<fmt::Result> {
    let describe = failure.error.describe?;
    unsafe extern "C" fn append(context: *mut std::ffi::c_void, text: *const u8, length: usize) {
        if length != 0 {
            (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text, length));
        }
    }
    let mut bytes = Vec::<u8>::new();
    unsafe { describe(failure.error.payload, (&mut bytes as *mut Vec<u8>).cast(), append); }
    Some(output.write_str(std::str::from_utf8(&bytes).expect("producer's UTF-8 description")))
}

impl fmt::Display for OriginalUncaught {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        unsafe { write_uncaught_description(&self.0, output) }
            .unwrap_or_else(|| output.write_str("original callback exception: description unavailable"))
    }
}
impl fmt::Debug for OriginalUncaught {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}
impl std::error::Error for OriginalUncaught {}

// Only a known Rust ownership wrapper is downcast. The PendingException's erased
// foreign context remains opaque; its existing Drop releases the actual lease once.
struct OriginalPending(native_thread_client::PendingException);
unsafe impl Send for OriginalPending {}
unsafe impl Sync for OriginalPending {}
impl fmt::Display for OriginalPending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("original pending exception (producer readout retained)")
    }
}
impl fmt::Debug for OriginalPending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, f) }
}
impl std::error::Error for OriginalPending {}

unsafe extern "C" fn release_uncaught_lease(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}
unsafe extern "C" fn describe_uncaught_lease(context: *const std::ffi::c_void,
    output: *mut std::ffi::c_void,
    emit: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
    let failure = &*context.cast::<CallbackFailure>();
    if let Some(pending) = failure.original().downcast_ref::<OriginalPending>() {
        pending.0.describe_to(output, emit);
    } else if let Some(original) = failure.original().downcast_ref::<OriginalUncaught>() {
        let original = &original.0;
        (original.error.describe.expect("retained original describer"))(original.error.payload, output, emit);
    } else {
        // The same opaque error/source guards stay retained by Completion's Arc.
        // Only emit its existing Display for RuntimeInit's labelled diagnostic;
        // this is not a Throwable class, stack, readout or replacement cause.
        let description = failure.to_string();
        emit(output, description.as_ptr(), description.len());
    }
}
impl PartialEq for CallbackFailure {
    fn eq(&self, other: &Self) -> bool {
        // Java Throwable identity is the original allocation, not a trait-object vtable.
        // Keep sourced wrappers transparent without removing their external code lease.
        std::ptr::eq(Arc::as_ptr(self.original()).cast::<()>(),
            Arc::as_ptr(other.original()).cast::<()>())
    }
}
impl Eq for CallbackFailure {}
impl fmt::Display for CallbackFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}
impl std::error::Error for CallbackFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(self.original().as_ref()) }
}
