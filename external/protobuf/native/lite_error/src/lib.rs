// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original protobuf-lite InvalidProtocolBufferException constructors for
//! the reached byte-array parser catch. No parser/state/engine is duplicated.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use protobuf::{ProtobufError, error::WireError};
use native_handler_runtime::CallbackFailure;
use native_throwable_reference_sdk::{Throwable, ThrowableReference};
use native_throwable_text_abi::{CatchMembership, Description};
use native_throwable_print_abi::{caused, BorrowedException, Cause, LocalExceptionReadout};
use std::ffi::c_void;

extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
    fn native_stack_trace_release(trace: *mut c_void);
}

/// Translate the actual byte-array parser's failure kind at its throw boundary.
/// The original checked class, superclass allocation, trace/cause/printing and
/// failed construction remain in their original Throwable producer. No class
/// name is inspected to classify an error; these are concrete throw producers.
/// The unfinished message is not exposed by the selected catch: it is released
/// with the parser's same partial generated result before this error returns.
pub fn invalid_protocol_buffer(error: &ProtobufError) -> Result<Throwable, CallbackFailure> {
    let mut class = "com.google.protobuf.InvalidProtocolBufferException";
    let message = match error {
        ProtobufError::WireError(WireError::UnexpectedEof | WireError::TruncatedMessage) =>
            "While parsing a protocol message, the input ended unexpectedly in the middle of a field.  This could mean either that the input has been truncated or that an embedded message misreported its own length.",
        ProtobufError::IoError(error) if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            "While parsing a protocol message, the input ended unexpectedly in the middle of a field.  This could mean either that the input has been truncated or that an embedded message misreported its own length.",
        ProtobufError::WireError(WireError::IncorrectVarint) =>
            "CodedInputStream encountered a malformed varint.",
        ProtobufError::WireError(WireError::IncorrectTag(tag)) if tag >> 3 == 0 =>
            "Protocol message contained an invalid tag (zero).",
        ProtobufError::WireError(WireError::UnexpectedWireType(_) | WireError::IncorrectTag(_)) => {
            class = "com.google.protobuf.InvalidProtocolBufferException$InvalidWireTypeException";
            "Protocol message tag had invalid wire type."
        },
        ProtobufError::Utf8(_) | ProtobufError::WireError(WireError::Utf8Error) =>
            "Protocol message had invalid UTF-8.",
        ProtobufError::WireError(WireError::OverRecursionLimit) =>
            "Protocol message had too many levels of nesting.  May be malicious.  Use CodedInputStream.setRecursionLimit() to increase the depth limit.",
        ProtobufError::MessageNotInitialized { .. } =>
            "Message was missing required fields.  (Lite runtime could not determine which fields were missing).",
        // Icing results have no map fields and enum reads retain unknown values.
        // A remaining byte-array-only parser failure uses the original generic
        // protobuf parseFailure constructor, not a NativeBoundary escape.
        _ => "Failed to parse the message.",
    };
    construct(class, Some(&message.to_utf16_vec()),
        Cause { context: std::ptr::null_mut(), release: None, describe: None,
            print_stack: None, readout: BorrowedException::UNAVAILABLE })
}

/// Original InvalidProtocolBufferException(IOException) at GeneratedMessageLite's
/// InputStream parse boundary. Reads actual e.getMessage BEFORE superclass trace
/// capture, retaining the same IO cause/root/print/suppression operations.
/// The reached FileInputStream failure producer has no getMessage override.
pub fn from_input_io(error: &CallbackFailure) -> Result<Throwable, CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    let root = unsafe { readout.root() }.ok_or_else(|| error.clone())?;
    let description = unsafe { root.description.as_ref() }.ok_or_else(|| error.clone())?;
    let message = description.nullable_message().map_err(|_| error.clone())?;
    let cause = native_throwable_sdk::retained_cause(error).ok_or_else(|| error.clone())?;
    construct("com.google.protobuf.InvalidProtocolBufferException", message, cause)
}
fn construct(class: &'static str, message: Option<&[u16]>, cause: Cause) -> Result<Throwable, CallbackFailure> {
    // InvalidProtocolBufferException(String[,Throwable]) -> IOException ->
    // Exception(String). The selected constructor's IOException parent fact
    // is issued here by its real owner, not inferred from resolved class text.
    let trace = unsafe { native_stack_trace_capture() };
    if trace.is_null() {
        if let Some(release) = cause.release { unsafe { release(cause.context); } }
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    let description = Description::utf16(class, message)
        .with_catch_membership(CatchMembership::IOException);
    if description.code() != 0 {
        drop(description);
        unsafe { native_stack_trace_release(trace); }
        if let Some(release) = cause.release { unsafe { release(cause.context); } }
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    let data = unsafe { caused::native_throwable_caused_create(description, trace, cause) };
    // The same shared superclass owns all root/message/capture/suppression
    // fields and retained-reference operations; no local Throwable copy.
    let operations = LocalExceptionReadout { print_no_args: None, describe: None,
        print_stack: Some(caused::native_throwable_caused_print), leaf_view: None,
        root_view: Some(caused::native_throwable_caused_root_view),
        get_cause: Some(caused::native_throwable_caused_get_cause),
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: false };
    Ok(unsafe { Throwable::from_reference(ThrowableReference {
        data, retain: caused::native_throwable_caused_retain,
        release: caused::native_throwable_caused_release,
        readout: BorrowedException { context: data, operations } }) })
}
