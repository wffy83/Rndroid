// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shared JNIHelp GetStackTraceOrSummary, without JNI/VM state.
//! Caller retains the same original error and concrete supplying code through
//! printing, readout, every secondary failure release, and the return boundary.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_jni_help;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_char;

struct OriginalExceptionLease(native_thread_abi::UncaughtFailure);
impl Drop for OriginalExceptionLease {
    fn drop(&mut self) { unsafe {
        self.0.error.destroy.expect("original exception lease")(self.0.error.payload);
    } }
}
// Original JNIHelp PrintWriter(Writer) with the same concrete StringWriter target. Shared printers own stack/cause/suppression;
// no local frame formatter, new Throwable, exception class guess, or UnknownHost suppression.
fn printed_stack(source: &native_thread_abi::UncaughtFailure) -> Option<Vec<u16>> {
    use native_throwable_print_abi::CallResult;
    let print = source.print_stack?;
    use native_core_oj::native_print_writer::StringWriter;
    let string = StringWriter::new()?;
    let writer = native_core_oj::native_print_writer::PrintWriter::new(&string);
    let result = unsafe { print(source.error.payload, &writer.target()) };
    if !matches!(result, CallResult::Complete) { clear_print_failure(result); return None; }
    string.snapshot()
}
fn clear_print_failure(result: native_throwable_print_abi::CallResult) {
    // Original GetStackTraceOrSummary clears the secondary printing error, never the original.
    // Shared CallResult transfers these actual formatter/output payloads exactly once.
    use native_throwable_print_abi::CallResult;
    unsafe { match result {
        CallResult::Format(error) => {
            if !error.payload.is_null() { error.destroy.expect("formatter error owner")(error.payload); }
        }
        CallResult::Print(result) => {
            for error in [result.primary.output.failure, result.suppressed.output.failure] {
                if !error.payload.is_null() { error.destroy.expect("output error owner")(error.payload); }
            }
        }
        _ => {}
    } }
}
fn encode_utf8(text: &[u16]) -> Option<Vec<u8>> {
    let length = unsafe { native_platform_string_encoded_length(text.as_ptr(), text.len()) };
    let mut encoded = Vec::new();
    encoded.try_reserve_exact(length.checked_add(1)?).ok()?;
    encoded.resize(length + 1, 0);
    unsafe { native_platform_string_encode(text.as_ptr(), text.len(), encoded.as_mut_ptr().cast()); }
    Some(encoded)
}
fn append_bytes(output: &mut Vec<u8>, text: &[u8]) -> bool {
    if output.try_reserve(text.len()).is_err() { return false; }
    output.extend_from_slice(text);
    true
}
/// Same original stack-or-summary, NUL-terminated for its existing native log boundary.
pub fn get_stack_trace_or_summary_utf8(error: &CallbackFailure) -> Vec<u8> {
    let original = error.uncaught().map(OriginalExceptionLease);
    if let Some(stack) = original.as_ref().and_then(|source| printed_stack(&source.0)) {
        if let Some(encoded) = encode_utf8(&stack) { return encoded; }
        // Original GetStackTraceOrSummary clears a failed stack UTF conversion/append before
        // asking for the same original exception summary; it does not reconstruct Throwable.
    }
    if let Some(description) = original.as_ref().and_then(|source| unsafe {
        source.0.readout.root().and_then(|root| root.description.as_ref())
    }) {
        let class = match description.resolved_class_name() {
            Some(class) => class,
            None => return b"<error getting class name>\0".to_vec(),
        };
        let mut output = Vec::new();
        if !append_bytes(&mut output, class.as_bytes()) {
            return b"<error getting class name UTF-8>\0".to_vec();
        }
        match description.nullable_message() {
            Ok(Some(message)) => {
                // The placeholder belongs only to this actual append/UTF-conversion failure.
                // The producer message's code is not evidence of either stage.
                let success = append_bytes(&mut output, b": ") &&
                    encode_utf8(message).map_or(false, |encoded| {
                        append_bytes(&mut output, &encoded[..encoded.len() - 1])
                    });
                if !success { let _ = append_bytes(&mut output, b"<error getting message>"); }
            }
            Ok(None) => {} // Actual legitimate null getMessage: the class alone.
            Err(_) => {
                // A failed producer readout leaves no message String to append. As original
                // GetExceptionSummary's failed/null getMessage return, preserve class-only;
                // do not mislabel it class failure or invent an append-stage placeholder.
            }
        }
        output.push(0);
        return output;
    }
    // Opaque Native producers retain their real diagnostic, with no invented class or stack.
    encode_utf8(&error.to_string().to_utf16_vec())
        .unwrap_or_else(|| b"<error getting class name>\0".to_vec())
}

extern "C" {
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
}
