// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Throwable.printStackTrace() thin reader over the one System.err/Throwable owners.
//! Owns only an escaping print completion, never exception fields, captures or output state.
use native_handler_failure_client::CallbackFailure;
use native_throwable_print_abi::{BorrowedException, CallResult};
use std::ffi::c_void;

/// Transfers a canonical callback failure into the existing owned print completion.
/// The same Throwable and producer facts remain retained; opaque errors stay unclassified.
pub fn print_completion_from_callback_failure(original: CallbackFailure) -> CallResult {
    let readout = super::borrowed_readout(&original);
    let runtime_exception = readout.map_or(0, |r| {
        if r.operations.runtime_exception { 1 }
        else if r.operations.java_error || r.operations.thread_death || r.operations.unknown_host
            || r.operations.dead_system || unsafe { r.root() }
                .and_then(|root| unsafe { root.description.as_ref() })
                .and_then(|description| description.catch_membership()).is_some() { 2 }
        else { 0 }
    });
    let capsule = Box::new(CallbackCompletion { original, readout });
    let readout = capsule.readout.as_ref().map_or(std::ptr::null(), |r| (r as *const BorrowedException).cast());
    CallResult::Format(native_system_output_abi::Failure {
        payload: Box::into_raw(capsule).cast(), destroy: Some(release_callback_completion),
        describe: Some(describe_callback_completion), runtime_exception, readout,
    })
}
/// Holds the original callback lease and borrowed producer metadata until final completion release.
/// original / external owned failure / original Throwable or opaque error / final capsule drop.
/// readout / borrowed producer projection / unchanged catch/printing facts / same capsule drop.
struct CallbackCompletion { original: CallbackFailure, readout: Option<BorrowedException> }
// API: M:java.lang.Throwable#printStackTrace()
unsafe extern "C" fn release_callback_completion(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CallbackCompletion>()));
}
// API: M:java.lang.Throwable#printStackTrace()
unsafe extern "C" fn describe_callback_completion(context: *const c_void, output: *mut c_void,
    emit: native_thread_abi::Text) {
    let original = &(*context.cast::<CallbackCompletion>()).original;
    if let Some(source) = original.uncaught() {
        if let Some(describe) = source.error.describe { describe(source.error.payload, output, emit); }
        if let Some(release) = source.error.destroy { release(source.error.payload); }
    } else {
        // Opaque Native diagnostics remain available without inventing Android membership.
        let text = original.to_string();
        emit(output, text.as_ptr(), text.len());
    }
}

#[cfg(not(target_os = "android"))]
struct Output(*const c_void);
/// Adopt the shared output/formatter completion without recapturing its
/// original Throwable or dropping independently owned suppressed failures.
/// Used by the original PrintWriter's unchecked output path too.
pub fn callback_failure_from_print_completion(completion: CallResult) -> CallbackFailure {
    PrintCompletion::into_failure(completion)
}
#[cfg(not(target_os = "android"))]
impl Drop for Output {
    fn drop(&mut self) { unsafe { native_system_output_abi::native_system_output_release(self.0); } }
}

/// Original no-argument Throwable.printStackTrace at a reached catch. The same caught
/// object stays borrowed through printing; System.err is read once at this call point,
/// retained through its own reentrant monitor, then released on success or failure.
/// Unavailable Native readouts remain unavailable, not an invented Throwable or empty stack.
pub fn print_callback_failure(original: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = super::borrowed_readout(original).ok_or_else(|| original.clone())?;
    if let Some(print)=readout.operations.print_no_args {
        return match unsafe{print(readout.context, std::ptr::null())}{
            CallResult::Complete=>Ok(()),
            CallResult::NullReceiver=>Err(super::null_pointer_failure()),
            completion=>Err(PrintCompletion::into_failure(completion)),
        };
    }
    #[cfg(target_os = "android")]
    let completion = unsafe {
        native_throwable_print_abi::native_throwable_print_exception(readout, std::ptr::null())
    };
    #[cfg(not(target_os = "android"))]
    let output = Output(unsafe { native_system_output_abi::native_system_output_acquire(true) });
    #[cfg(not(target_os = "android"))]
    let target = unsafe { native_throwable_print_abi::native_throwable_print_stream_target(output.0) };
    #[cfg(not(target_os = "android"))]
    let completion = unsafe { native_throwable_print_abi::native_throwable_print_exception(readout, &target) };
    match completion {
        CallResult::Complete => Ok(()),
        // The original synchronized PrintStreamOrWriter dereference throws NPE. It is not
        // a successful println or a reason to initialize a replacement System.err stream.
        CallResult::NullReceiver => Err(super::null_pointer_failure()),
        completion => Err(PrintCompletion::into_failure(completion)),
    }
}

// Keep the original producer's primary and suppressed payloads together until final release.
// The reader's ownership capsule can differ from the Throwable's true readout context.
struct PrintCompletion(CallResult);
unsafe impl Send for PrintCompletion {}
unsafe impl Sync for PrintCompletion {}
impl PrintCompletion {
    fn into_failure(completion: CallResult) -> CallbackFailure {
        let failure = match &completion {
            CallResult::Format(failure) => Some(failure),
            CallResult::Print(result) => Some(&result.primary.output.failure),
            _ => None,
        };
        let readout = failure.and_then(|failure| unsafe {
            failure.readout.cast::<BorrowedException>().as_ref().copied()
        }).filter(|readout| !readout.context.is_null());
        if let Some(readout) = readout.filter(|_| failure.map_or(false, |f| !f.payload.is_null())) {
            let describe = failure.and_then(|f| f.describe).map(|_| describe_completion as _);
            let completion = Box::new(Self(completion));
            unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: Box::into_raw(completion).cast(),
                    destroy: Some(release_completion), describe },
                thread_death: readout.operations.thread_death, print_stack: None, readout,
            }) }
        } else {
            // A formatter capability/protocol completion is not an Android exception class.
            // Preserve its actual payload even when no uncaught readout was provided.
            CallbackFailure::new(Self(completion))
        }
    }
    fn primary(&self) -> &native_system_output_abi::Failure {
        match &self.0 {
            CallResult::Format(failure) => failure,
            CallResult::Print(result) => &result.primary.output.failure,
            _ => unreachable!("installed only for an original formatter/output failure"),
        }
    }
}
// API: M:java.lang.Throwable#printStackTrace()
unsafe extern "C" fn release_completion(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<PrintCompletion>()));
}
// API: M:java.lang.Throwable#printStackTrace()
unsafe extern "C" fn describe_completion(context: *const c_void, output: *mut c_void,
    emit: native_thread_abi::Text) {
    let failure = (*context.cast::<PrintCompletion>()).primary();
    failure.describe.expect("installed only for original describe")(failure.payload, output, emit);
}
impl std::fmt::Display for PrintCompletion {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            CallResult::Print(result) => write!(output, "Native Throwable print output kind {}", result.primary.kind),
            CallResult::Format(_) => output.write_str("Native Throwable original formatter failure"),
            CallResult::FormatCode(code) => write!(output, "Native Throwable print capability {}", *code as u32),
            CallResult::Bounds { start, end, length } => write!(output, "Native Throwable print bounds {start}..{end}/{length}"),
            CallResult::NullReceiver => output.write_str("Native Throwable null output receiver"),
            CallResult::Complete => output.write_str("Native Throwable print completed"),
        }
    }
}
impl std::fmt::Debug for PrintCompletion {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for PrintCompletion {}
impl Drop for PrintCompletion {
    fn drop(&mut self) { unsafe {
        match std::mem::replace(&mut self.0, CallResult::Complete) {
            CallResult::Format(failure) => {
                if !failure.payload.is_null() {
                    failure.destroy.expect("original format completion release")(failure.payload);
                }
            }
            CallResult::Print(result) => {
                for failure in [result.primary.output.failure, result.suppressed.output.failure] {
                    if !failure.payload.is_null() {
                        failure.destroy.expect("original print completion release")(failure.payload);
                    }
                }
            }
            _ => {}
        }
    } }
}
