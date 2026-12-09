// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual public exception constructors; shared Throwable fields and Native captures stay core-oj-owned.

#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(all(not(native_framework_libcore), target_os = "android"))]
use native_system_sdk as native_system;

#[cfg(not(native_framework_libcore))]
extern crate self as native_throwable_sdk_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod assertion_sdk_owner;
use native_throwable_print_abi::{leaf, caused, BorrowedException, Cause, LocalExceptionReadout};
use native_block_guard_abi as guard;
use native_throwable_reference_sdk::{ConstructorResult, ThrowableReference, Throwable};
use native_throwable_text_abi::{CatchMembership, Description};
use std::ffi::c_void;
use std::sync::Arc;
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
extern "C" { fn native_stack_trace_release(trace: *mut c_void); }

unsafe fn message_units<'a>(message: *const u16, length: usize) -> Option<&'a [u16]> {
    if message.is_null() { None } else if length == 0 { Some(&[]) }
    else { Some(std::slice::from_raw_parts(message, length)) }
}

// The actual MissingFormatArgumentException.s field lives with its Throwable,
// not in a formatter error string or a caller-side hierarchy imitation.
struct MissingFormatFields {
    original: ThrowableReference,
    specifier: Vec<u16>,
}
unsafe impl Send for MissingFormatFields {}
unsafe impl Sync for MissingFormatFields {}
impl Drop for MissingFormatFields {
    fn drop(&mut self) { unsafe { (self.original.release)(self.original.data); } }
}
// API: C:java.util.MissingFormatArgumentException#<init>(String)
unsafe extern "C" fn retain_missing_format(data: *mut c_void) {
    Arc::increment_strong_count(data.cast::<MissingFormatFields>());
}
// API: C:java.util.MissingFormatArgumentException#<init>(String)
unsafe extern "C" fn release_missing_format(data: *mut c_void) {
    drop(Arc::from_raw(data.cast::<MissingFormatFields>()));
}
/// Original unmatched specifier field, borrowed from the actual class reference.
/// # Safety
/// Reference is a retained result of the successful constructor below, and
/// stays owned through the borrow. Other Throwable references are not this type.
pub unsafe fn missing_format_specifier(reference: &ThrowableReference) -> &[u16] {
    &(*reference.data.cast::<MissingFormatFields>()).specifier
}
/// Original MissingFormatArgumentException(String) and virtual getMessage.
/// IllegalFormatException is an IllegalArgumentException, not an opaque format
/// error. The same Throwable capture/readout, cause sentinel and suppression
/// fields remain CoreOj-owned. Null is checked after superclass construction.
/// # Safety
/// A non-null specifier spans length readable UTF-16 units synchronously; null
/// is the original null String. The result transfers one constructor reference.
// API: C:java.util.MissingFormatArgumentException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_missing_format_argument_exception_sdk_new(
    specifier: *const u16, length: usize) -> ConstructorResult {
    let trace = native_stack_trace_capture();
    if trace.is_null() { return adopted_failure(native_out_of_memory_error_sdk_new()); }
    let Some(specifier) = message_units(specifier, length) else {
        native_stack_trace_release(trace);
        return adopted_failure(native_null_pointer_exception_sdk_new());
    };
    let mut field = Vec::new();
    if field.try_reserve_exact(specifier.len()).is_err() {
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    field.extend_from_slice(specifier);
    let prefix = "Format specifier '";
    let mut message = Vec::new();
    let Some(message_length) = field.len().checked_add(prefix.len() + 1) else {
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    };
    if message.try_reserve_exact(message_length).is_err() {
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    message.extend(prefix.bytes().map(u16::from));
    message.extend_from_slice(&field);
    message.push(39);
    let description = Description::utf16("java.util.MissingFormatArgumentException", Some(&message))
        .with_catch_membership(CatchMembership::IllegalArgument);
    if description.code() != 0 {
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let leaf = leaf::native_throwable_leaf_create(description, trace);
    let readout = BorrowedException { context: leaf, operations: operations(false, true, false) };
    let original = ThrowableReference { data: leaf, retain: leaf::native_throwable_leaf_retain,
        release: leaf::native_throwable_leaf_release, readout };
    let data = Arc::into_raw(Arc::new(MissingFormatFields { original, specifier: field })).cast_mut().cast();
    ConstructorResult { reference: ThrowableReference { data, retain: retain_missing_format,
        release: release_missing_format, readout }, failure: std::ptr::null_mut() }
}
fn operations(caused: bool, runtime_exception: bool, java_error: bool) -> LocalExceptionReadout {
    LocalExceptionReadout { print_no_args: None, describe: None,
        print_stack: Some(if caused { caused::native_throwable_caused_print } else { leaf::native_throwable_leaf_print }),
        leaf_view: if caused { None } else { Some(leaf::native_throwable_leaf_view) },
        root_view: if caused { Some(caused::native_throwable_caused_root_view) } else { None },
        get_cause: if caused { Some(caused::native_throwable_caused_get_cause) } else { None },
        unknown_host: false, dead_system: false, thread_death: false, runtime_exception, java_error }
}
unsafe fn leaf_result(class: &'static str, message: Option<&[u16]>,
    runtime_exception: bool, java_error: bool, membership: CatchMembership) -> ConstructorResult {
    leaf_result_encoded(class, message, runtime_exception, java_error, membership, None)
}

// The original checked subclass's input/index/reason belong to this same
// CoreOj Throwable object, not to Intent's catch/logging code.
struct UriSyntaxFields {
    original: ThrowableReference,
    input: Vec<u16>,
    reason: Vec<u16>,
    index: i32,
}
unsafe impl Send for UriSyntaxFields {}
unsafe impl Sync for UriSyntaxFields {}
impl Drop for UriSyntaxFields {
    fn drop(&mut self) { unsafe { (self.original.release)(self.original.data); } }
}
// API: C:java.net.URISyntaxException#<init>(String,String,int)
unsafe extern "C" fn retain_uri_syntax(data: *mut c_void) {
    Arc::increment_strong_count(data.cast::<UriSyntaxFields>());
}
// API: C:java.net.URISyntaxException#<init>(String,String,int)
unsafe extern "C" fn release_uri_syntax(data: *mut c_void) {
    drop(Arc::from_raw(data.cast::<UriSyntaxFields>()));
}
/// Same original URISyntaxException fields for its CoreOj subclass methods.
/// # Safety
/// reference is this constructor's live successful object, owned through return.
pub unsafe fn uri_syntax_fields(reference: &ThrowableReference) -> (&[u16], &[u16], i32) {
    let fields = &*reference.data.cast::<UriSyntaxFields>();
    (&fields.input, &fields.reason, fields.index)
}
/// Original checked URISyntaxException(String,String,int), including virtual
/// getMessage used by the original Throwable printer. Input/reason/index are
/// retained separately so reason never becomes the already-formatted message.
/// # Safety
/// Non-null String pointers span their UTF-16 lengths. Null is an original null
/// String. Exactly one constructor object or construction failure is transferred.
// API: C:java.net.URISyntaxException#<init>(String,String,int)
#[no_mangle]
pub unsafe extern "C" fn native_uri_syntax_exception_sdk_new(input: *const u16,
    input_length: usize, reason: *const u16, reason_length: usize, index: i32) -> ConstructorResult {
    // The superclass Throwable capture is before the subclass argument checks.
    let trace = native_stack_trace_capture();
    if trace.is_null() { return adopted_failure(native_out_of_memory_error_sdk_new()); }
    let (Some(input), Some(reason)) = (message_units(input, input_length), message_units(reason, reason_length)) else {
        native_stack_trace_release(trace);
        return adopted_failure(native_null_pointer_exception_sdk_new());
    };
    if index < -1 {
        native_stack_trace_release(trace);
        return adopted_failure(leaf_result("java.lang.IllegalArgumentException", None,
            true, false, CatchMembership::IllegalArgument));
    }
    let mut input_field = Vec::new();
    let mut reason_field = Vec::new();
    let mut message = Vec::new();
    let suffix = if index > -1 { format!(" at index {index}") } else { String::new() };
    let length = reason.len().checked_add(suffix.len()).and_then(|length| length.checked_add(2))
        .and_then(|length| length.checked_add(input.len()));
    if input_field.try_reserve_exact(input.len()).is_err()
        || reason_field.try_reserve_exact(reason.len()).is_err()
        || length.map_or(true, |length| message.try_reserve_exact(length).is_err()) {
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    input_field.extend_from_slice(input);
    reason_field.extend_from_slice(reason);
    message.extend_from_slice(reason);
    message.extend(suffix.encode_utf16());
    message.extend(": ".encode_utf16());
    message.extend_from_slice(input);
    let description = Description::utf16("java.net.URISyntaxException", Some(&message))
        .with_catch_membership(CatchMembership::UriSyntax).with_parcel_exception_code(0);
    if description.code() != 0 {
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let leaf = leaf::native_throwable_leaf_create(description, trace);
    let readout = BorrowedException { context: leaf, operations: operations(false, false, false) };
    let original = ThrowableReference { data: leaf, retain: leaf::native_throwable_leaf_retain,
        release: leaf::native_throwable_leaf_release, readout };
    let data = Arc::into_raw(Arc::new(UriSyntaxFields { original, input: input_field,
        reason: reason_field, index })).cast_mut().cast();
    ConstructorResult { reference: ThrowableReference { data, retain: retain_uri_syntax,
        release: release_uri_syntax, readout }, failure: std::ptr::null_mut() }
}
unsafe fn leaf_result_encoded(class: &'static str, message: Option<&[u16]>,
    runtime_exception: bool, java_error: bool, membership: CatchMembership,
    parcel_code: Option<i8>) -> ConstructorResult {
    let trace = native_stack_trace_capture();
    let mut description = Description::utf16(class, message).with_catch_membership(membership);
    if let Some(code) = parcel_code { description = description.with_parcel_exception_code(code); }
    let data = leaf::native_throwable_leaf_create(description, trace);
    ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data, operations: operations(false, runtime_exception, java_error) } },
        failure: std::ptr::null_mut() }
}

// Selected Future/reportGet no-argument constructors preserve their own capture/message
// failures as real owned constructor completions, not target-class success labels.
unsafe fn checked_get_leaf(class: &'static str, runtime_exception: bool,
    membership: CatchMembership) -> ConstructorResult {
    checked_leaf_result(class,None,runtime_exception,false,membership,None)
}
// A failed capture or message copy is a failed constructor with its original
// OOME, never target-class success. The noarg OOME fallback remains on the raw
// leaf path so reporting a construction failure cannot recursively retry itself.
unsafe fn checked_leaf_result(class:&'static str,message:Option<&[u16]>,
    runtime_exception:bool,java_error:bool,membership:CatchMembership,
    parcel_code:Option<i8>)->ConstructorResult{
    let trace = native_stack_trace_capture();
    if trace.is_null() { return adopted_failure(native_out_of_memory_error_sdk_new()); }
    let mut description = Description::utf16(class, message).with_catch_membership(membership);
    if let Some(code)=parcel_code{description=description.with_parcel_exception_code(code);}
    if description.code() != 0 {
        drop(description);
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data = leaf::native_throwable_leaf_create(description, trace);
    ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data,
            operations: operations(false, runtime_exception, java_error) } },
        failure: std::ptr::null_mut() }
}

/// Original CancellationException() at CompletableFuture.cancel. This class
/// extends IllegalStateException; a generic RuntimeException declaration's
/// Other catch membership would be wrong even though its field layout matches.
/// Same CoreOj Rust owner call only, not a new C/SDK entry.
///
/// # Safety
/// The caller adopts exactly one returned constructor object/failure reference
/// through the existing constructor_result ownership contract.
pub unsafe fn cancellation_exception() -> ConstructorResult {
    checked_get_leaf("java.util.concurrent.CancellationException", true,
        CatchMembership::Cancellation)
}

/// Original CancellationException(String), including its IllegalStateException
/// parent fact. Message nullability and the original Throwable capture are kept.
///
/// # Safety
/// Non-null message spans length readable UTF-16 units for this call. The caller
/// adopts exactly one returned constructor object or construction failure.
// API: C:java.util.concurrent.CancellationException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_cancellation_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.util.concurrent.CancellationException", message_units(message, length),
        true, false, CatchMembership::Cancellation, None)
}

/// Original ThreadPoolExecutor constructor's IllegalArgumentException().
/// Direct same-CoreOj owner call; no new SDK or C entry.
///
/// # Safety
/// The caller adopts exactly one returned constructor object/failure lease.
pub unsafe fn pool_illegal_argument() -> ConstructorResult {
    leaf_result("java.lang.IllegalArgumentException", None, true, false,
        CatchMembership::IllegalArgument)
}

/// Original java.util.FormatterClosedException() (serialVersionUID 18111216L).
/// The implicit IllegalStateException() super call captures the same original
/// Throwable leaf with a null detail message and the real superclass catch fact.
/// The result owns its original object or failed-construction completion; the
/// Formatter throw site adopts it through the existing Throwable SDK adapter.
pub fn formatter_closed() -> ConstructorResult {
    unsafe { checked_leaf_result("java.util.FormatterClosedException", None, true, false,
        CatchMembership::IllegalState,Some(-5)) }
}

/// Original java.time.DateTimeException(String). Its RuntimeException parent
/// captures the same trace and nullable detail message; only this actual
/// constructor declares the DateTime catch fact. No new SDK/C entry is added.
///
/// # Safety
/// The caller adopts exactly one returned constructor object/failure lease.
pub unsafe fn date_time_message(message: Option<&[u16]>) -> ConstructorResult {
    checked_leaf_result("java.time.DateTimeException", message, true, false,
        CatchMembership::DateTime, Some(0))
}

/// Original ReadOnlyBufferException() required by the real DirectByteBuffer put boundary.
/// Its UnsupportedOperationException parent is a RuntimeException; the noarg constructor
/// has a null message, captures the original trace, and is not a selected narrower catch.
pub fn read_only_buffer() -> ConstructorResult {
    unsafe { checked_leaf_result("java.nio.ReadOnlyBufferException", None, true, false,
        CatchMembership::Other, Some(-7)) }
}

/// Original BufferOverflowException() at the actual DirectByteBuffer bulk-put boundary.
pub fn buffer_overflow() -> ConstructorResult {
    unsafe { checked_leaf_result("java.nio.BufferOverflowException", None, true, false,
        CatchMembership::Other, Some(0)) }
}

/// Original AbortPolicy's concrete RejectedExecutionException(String), with
/// the original RuntimeException parent fact and same Throwable fields.
/// The declaration is known at the throw producer, never inferred from text.
///
/// # Safety
/// The caller adopts exactly one returned constructor object/failure lease.
pub unsafe fn rejected_execution_exception(message: &[u16]) -> ConstructorResult {
    checked_leaf_result("java.util.concurrent.RejectedExecutionException", Some(message),
        true, false, CatchMembership::Other, Some(0))
}

/// Original Error(String) at ReentrantReadWriteLock's MAX_COUNT throw point.
/// This is a direct same-CoreOj owner call, not a new SDK/C entry.
///
/// # Safety
/// The caller adopts exactly one original constructor object/failure reference.
pub unsafe fn error_message(message: Option<&[u16]>) -> ConstructorResult {
    checked_leaf_result("java.lang.Error", message, false, true, CatchMembership::Other, None)
}
/// Original InternalError(String) at UNIXProcess.initIDs's sigaction failure.
/// InternalError/VirtualMachineError add no fields or constructor behavior here;
/// the same shared Throwable owner keeps its concrete declaration/message/trace.
/// # Safety
/// Caller adopts exactly one original constructor object/failure reference.
pub unsafe fn internal_error_string(message: &[u16]) -> ConstructorResult {
    internal_error_message(Some(message))
}
/// Original InternalError(String) at ParcelableException's message-only wire constructor.
/// # Safety
/// Caller adopts one constructor object/failure; null remains the original null message.
pub unsafe fn internal_error_message(message: Option<&[u16]>) -> ConstructorResult {
    checked_leaf_result("java.lang.InternalError", message, false, true, CatchMembership::Other, None)
}
/// Original AssertionError(Object) for this throw producer's already-created
/// non-null String. String.valueOf(String) returns the same detail String;
/// this actual argument is not Throwable, so initCause is not evaluated.
/// The Error(String) superclass owns the same message/cause sentinel/trace.
/// Direct same-CoreOj constructor facet, not a new C/SDK operation.
///
/// # Safety
/// The caller adopts exactly one returned original constructor/failure lease
/// via the existing constructor_result or constructor_failure ownership contract.
pub unsafe fn assertion_error_string(message: &[u16]) -> ConstructorResult {
    checked_leaf_result("java.lang.AssertionError", Some(message), false, true,
        CatchMembership::Other, None)
}

/// Original AssertionError(): null message, untouched cause sentinel, real Error trace.
/// This direct Rust constructor shares the original CoreOj error owner and adds no C ABI.
pub fn assertion_error_no_message()->Result<Throwable,native_throwable_reference_sdk::Failure>{
    unsafe{native_throwable_reference_sdk::constructor_result(checked_leaf_result(
        "java.lang.AssertionError",None,false,true,CatchMembership::Other,None))}
}

/// Original WindowManager.InvalidDisplayException(String), selected by WMS's
/// absent-display throw. RuntimeException(String) leaves the original cause
/// self-sentinel and captures this constructor's shared Throwable trace.
///
/// # Safety
/// The supplied String units are borrowed only for this synchronous constructor;
/// the caller owns the returned reference or its constructor failure exactly once.
pub unsafe fn invalid_display_exception_string(message: &[u16]) -> ConstructorResult {
    checked_leaf_result("android.view.WindowManager$InvalidDisplayException", Some(message),
        true, false, CatchMembership::Other, None)
}
/// Original IllegalMonitorStateException's read/write unlock throw points.
///
/// # Safety
/// The caller adopts exactly one original constructor object/failure reference.
pub unsafe fn illegal_monitor_state(message: Option<&[u16]>) -> ConstructorResult {
    checked_leaf_result("java.lang.IllegalMonitorStateException", message, true, false, CatchMembership::Other, None)
}

// MissingResourceException adds only its original immutable nullable String fields.
// The wrapper owns the leaf reference; every readout still borrows the true Throwable leaf.
struct MissingResourceFields {
    original: ThrowableReference,
    _class_name: Option<Vec<u16>>,
    _key: Option<Vec<u16>>,
}
unsafe impl Send for MissingResourceFields {}
unsafe impl Sync for MissingResourceFields {}
impl Drop for MissingResourceFields {
    fn drop(&mut self) { unsafe { (self.original.release)(self.original.data); } }
}
// These resident operations are the constructor's returned reference lifetime, not APIs.
// API: C:java.util.MissingResourceException#<init>(String,String,String)
unsafe extern "C" fn retain_missing_resource(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<MissingResourceFields>());
}
// API: C:java.util.MissingResourceException#<init>(String,String,String)
unsafe extern "C" fn release_missing_resource(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<MissingResourceFields>()));
}
fn copy_nullable_units(value: Option<&[u16]>) -> Result<Option<Vec<u16>>, std::collections::TryReserveError> {
    value.map(|units| {
        let mut owned = Vec::new();
        owned.try_reserve_exact(units.len())?;
        owned.extend_from_slice(units);
        Ok(owned)
    }).transpose()
}

// The int constructors evaluate their original decimal message before entering super(String).
unsafe fn index_result(class: &'static str, prefix: &'static str, index: i32,
    membership: CatchMembership) -> ConstructorResult {
    let mut decimal = [0u16; 11];
    let mut cursor = decimal.len();
    let mut magnitude = index.unsigned_abs();
    loop {
        cursor -= 1;
        decimal[cursor] = u16::from(b'0') + (magnitude % 10) as u16;
        magnitude /= 10;
        if magnitude == 0 { break; }
    }
    if index < 0 { cursor -= 1; decimal[cursor] = u16::from(b'-'); }
    let mut message = Vec::new();
    if message.try_reserve_exact(prefix.len() + decimal.len() - cursor).is_err() {
        return adopted_failure(leaf_result("java.lang.OutOfMemoryError", None, false, true, CatchMembership::OutOfMemory));
    }
    message.extend(prefix.bytes().map(u16::from));
    message.extend_from_slice(&decimal[cursor..]);
    checked_leaf_result(class, Some(&message), true, false, membership, None)
}

pub(crate) unsafe fn caused_result(class: &'static str, message: Option<&[u16]>, cause: Cause,
    runtime_exception: bool, membership: CatchMembership) -> ConstructorResult {
    caused_result_encoded(class, message, cause, runtime_exception, membership, None)
}
unsafe fn caused_result_encoded(class: &'static str, message: Option<&[u16]>, cause: Cause,
    runtime_exception: bool, membership: CatchMembership, parcel_code: Option<i8>) -> ConstructorResult {
    let trace = native_stack_trace_capture();
    if trace.is_null() {
        if let Some(release) = cause.release { release(cause.context); }
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let mut description = Description::utf16(class, message).with_catch_membership(membership);
    if let Some(code) = parcel_code { description = description.with_parcel_exception_code(code); }
    if description.code() != 0 {
        drop(description);
        native_stack_trace_release(trace);
        if let Some(release) = cause.release { release(cause.context); }
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data = caused::native_throwable_caused_create(description, trace, cause);
    ConstructorResult { reference: ThrowableReference { data,
        retain: caused::native_throwable_caused_retain, release: caused::native_throwable_caused_release,
        readout: BorrowedException { context: data, operations: operations(true, runtime_exception, false) } },
        failure: std::ptr::null_mut() }
}
struct FailureCapsule { original: guard::Failure }
/// Original InvocationTargetException(Throwable): null detail message, checked
/// Exception and the exact target exposed by getCause. Its super(null) field
/// initialization is not used as a cause.toString message constructor.
///
/// # Safety
/// Cause transfers one original resident reference. Its producer readout remains
/// loaded through release; null context is the original null target.
// API: C:java.lang.reflect.InvocationTargetException#<init>(Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_invocation_target_exception_sdk_new_cause(cause: Cause)
    -> ConstructorResult {
    caused_result_encoded("java.lang.reflect.InvocationTargetException", None, cause,
        false, CatchMembership::InvocationTarget, Some(0))
}

unsafe impl Send for FailureCapsule {}
unsafe impl Sync for FailureCapsule {}
impl Drop for FailureCapsule {
    fn drop(&mut self) {
        if !self.original.payload.is_null() { unsafe {
            self.original.destroy.expect("original constructor failure release")(self.original.payload);
        } }
    }
}
// Resident lifetime operations for these APIs' owned failure completions, not private APIs.
// API: C:java.lang.IllegalStateException#<init>(Throwable), C:java.lang.RuntimeException#<init>(Throwable), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn retain_failure(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<FailureCapsule>());
}
// API: C:java.lang.IllegalStateException#<init>(Throwable), C:java.lang.RuntimeException#<init>(Throwable), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn release_failure(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<FailureCapsule>()));
}
// API: C:java.lang.IllegalStateException#<init>(Throwable), C:java.lang.RuntimeException#<init>(Throwable), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn release_diagnostic(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<&'static str>()));
}
// API: C:java.lang.IllegalStateException#<init>(Throwable), C:java.lang.RuntimeException#<init>(Throwable), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn describe_diagnostic(context: *const c_void, output: *mut c_void, receive: guard::Text) {
    let message = *context.cast::<&'static str>();
    receive(output, message.as_ptr(), message.len());
}
unsafe fn failure_result(original: guard::Failure) -> ConstructorResult {
    let readout = original.readout.cast::<BorrowedException>().as_ref().copied()
        .unwrap_or(BorrowedException::UNAVAILABLE);
    let data = Arc::into_raw(Arc::new(FailureCapsule { original })).cast_mut();
    ConstructorResult { reference: ThrowableReference { data: data.cast(),
        retain: retain_failure, release: release_failure, readout },
        failure: (&(*data).original as *const guard::Failure).cast_mut().cast() }
}
/// Transfers the same original failure raised by a superclass/virtual call.
/// # Safety
/// Owns the failure payload; its readout stays resident until its final release.
pub unsafe fn constructor_failure(original:guard::Failure)->ConstructorResult{
    failure_result(original)
}
/// Rejects malformed Native producer metadata; this is an ABI contract defect,
/// never an Android constructor's successful result or a fabricated OOME.
/// # Safety
/// No transferred cause remains; message is an immutable Native diagnostic.
pub unsafe fn invalid_constructor_metadata(message:&'static str)->ConstructorResult{
    unsupported(Cause{context:std::ptr::null_mut(),release:None,describe:None,
        print_stack:None,readout:BorrowedException::UNAVAILABLE},message)
}
unsafe fn unsupported(cause: Cause, message: &'static str) -> ConstructorResult {
    if let Some(release) = cause.release { release(cause.context); }
    failure_result(guard::Failure { payload: Box::into_raw(Box::new(message)).cast(),
        destroy: Some(release_diagnostic), describe: Some(describe_diagnostic),
        runtime_exception: 0, readout: std::ptr::null() })
}
unsafe fn cause_only_result(cause: Cause) -> ConstructorResult {
    if cause.context.is_null() { return caused_result_encoded("java.lang.IllegalStateException", None, cause, true, CatchMembership::IllegalState, Some(-5)); }
    let Some(root) = cause.readout.root() else {
        return unsupported(cause, "Native IllegalStateException cause.toString readout unavailable");
    };
    let description = &*root.description;
    // This is the original cause's resolved type/message, never a class inferred from Display.
    let Some(class) = description.class_name() else {
        return unsupported(cause, "Native IllegalStateException cause.toString description unavailable");
    };
    let mut message: Vec<u16> = class.to_utf16_vec();
    if let Some(units) = description.message() {
        message.extend_from_slice(&[58, 32]);
        message.extend_from_slice(units);
    }
    caused_result_encoded("java.lang.IllegalStateException", Some(&message), cause, true, CatchMembership::IllegalState, Some(-5))
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.NullPointerException#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_null_pointer_exception_sdk_new() -> ConstructorResult {
    checked_get_leaf("java.lang.NullPointerException", true, CatchMembership::NullPointer)
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.NullPointerException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_null_pointer_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.NullPointerException", message_units(message, length),
        true, false, CatchMembership::NullPointer, None)
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.IllegalStateException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_illegal_state_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.IllegalStateException", message_units(message, length), true, false, CatchMembership::IllegalState, Some(-5))
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.IllegalStateException#<init>(String,Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_illegal_state_exception_sdk_new_message_cause(message: *const u16, length: usize, cause: Cause) -> ConstructorResult {
    caused_result_encoded("java.lang.IllegalStateException", message_units(message, length), cause, true, CatchMembership::IllegalState, Some(-5))
}

/// Original RuntimeException(String), with the inherited uninitialized cause.
///
/// # Safety
/// A nonnull message span is readable for its length; null is the original null String.
// API: C:java.lang.RuntimeException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_runtime_exception_sdk_new_message(
    message: *const u16, length: usize,
) -> ConstructorResult {
    checked_leaf_result("java.lang.RuntimeException", message_units(message, length), true,
        false, CatchMembership::Other, Some(0))
}

/// Original RuntimeException(String,Throwable), with no cause.toString evaluation.
///
/// # Safety
/// A nonnull message span is readable for its length; Cause transfers one resident reference.
// API: C:java.lang.RuntimeException#<init>(String,Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_runtime_exception_sdk_new_message_cause(
    message: *const u16, length: usize, cause: Cause,
) -> ConstructorResult {
    caused_result_encoded("java.lang.RuntimeException", message_units(message, length), cause,
        true, CatchMembership::Other, Some(0))
}

/// Original UnsupportedOperationException(String), with the inherited uninitialized cause.
///
/// # Safety
/// A nonnull message span is readable for its length; null is the original null String.
// API: C:java.lang.UnsupportedOperationException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_unsupported_operation_exception_sdk_new_message(
    message: *const u16, length: usize,
) -> ConstructorResult {
    checked_leaf_result("java.lang.UnsupportedOperationException", message_units(message, length),
        true, false, CatchMembership::Other, Some(-7))
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.IllegalStateException#<init>(Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_illegal_state_exception_sdk_new_cause(cause: Cause) -> ConstructorResult {
    cause_only_result(cause)
}

/// RuntimeException(Throwable), at JobServiceEngine's original catch(Exception) point.
/// The inherited Throwable constructor captures BEFORE evaluating cause.toString(). Null
/// is an initialized null cause, not the no-argument constructor's uninitialized self-cause.
/// # Safety
/// Cause transfers one original resident reference; its borrowed operations remain live.
// API: C:java.lang.RuntimeException#<init>(Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_runtime_exception_sdk_new_cause(cause: Cause) -> ConstructorResult {
    runtime_exception_cause_for_class(cause, "java.lang.RuntimeException")
}
unsafe fn runtime_exception_cause_for_class(cause: Cause, class: &str) -> ConstructorResult {
    exception_cause_for_class(cause, class, true)
}

// Direct original CoreOj owner calls, not protected/internal C exports.
/// CompletableFuture.reportGet's original checked ExecutionException(Throwable).
/// Transfers one actual cause; capture precedes cause.toString as Throwable does.
/// # Safety
/// Cause transfers one live original reference/readout with resident operations.
pub unsafe fn execution_exception(cause: Cause) -> ConstructorResult {
    exception_cause_for_class(cause, "java.util.concurrent.ExecutionException", false)
}
/// waitingGet's actual InterruptedException(), with a consumed interrupt flag.
/// # Safety
/// This is the original CoreOj owner, linked once with its supplying operations.
pub unsafe fn interrupted_exception() -> ConstructorResult {
    checked_get_leaf("java.lang.InterruptedException", false, CatchMembership::Exception)
}

/// Original FutureTask.get(long, TimeUnit)'s TimeoutException() constructor.
/// # Safety
/// Adopt the original constructor object or failure completion exactly once. Its
/// producer operations remain resident through final object/completion release.
pub unsafe fn timeout_exception() -> ConstructorResult {
    checked_get_leaf("java.util.concurrent.TimeoutException", false, CatchMembership::Exception)
}

/// The original NoSuchMethodException(String) used when a declared public method is absent.
pub(crate) fn no_such_method_exception(message: &[u16]) -> ConstructorResult {
    unsafe {
        checked_leaf_result("java.lang.NoSuchMethodException", Some(message), false, false,
            CatchMembership::Exception, None)
    }
}

/// ClassNotFoundException(String) at a reached finite declaration lookup.
pub(crate) fn class_not_found_exception(message: &[u16]) -> ConstructorResult {
    unsafe {
        caused_result_encoded("java.lang.ClassNotFoundException", Some(message), Cause {
            context: std::ptr::null_mut(), release: None, describe: None, print_stack: None,
            readout: BorrowedException::UNAVAILABLE,
        }, false, CatchMembership::Exception, None)
    }
}

/// Original checked Exception(String,Throwable) superclass for the declaring
/// owner's immutable subclass, including explicit null cause. No cause.toString,
/// RuntimeException membership, class registry or new C entry is introduced.
/// # Safety
/// class is the actual declaring class; cause transfers its nullable owned
/// original reference/readout, resident through its final release RETURN.
pub unsafe fn exception_declared_message_cause(class:&str,message:Option<&[u16]>,
    cause:Cause)->ConstructorResult{
    declared_message_cause(class,message,cause,false)
}
/// Same original RuntimeException(String,Throwable) superclass for a concrete
/// declaring owner. No C entry, recapture or caller-owned Throwable fields.
/// # Safety
/// Class is the actual immutable declaration; cause transfers a matching resident reference.
pub unsafe fn runtime_declared_message_cause(class:&str,message:Option<&[u16]>,
    cause:Cause)->ConstructorResult{
    declared_message_cause(class,message,cause,true)
}
unsafe fn declared_message_cause(class:&str,message:Option<&[u16]>,
    cause:Cause,runtime:bool)->ConstructorResult{
    let class=match copy_runtime_declaration(class.as_ptr(),class.len()){
        Ok(class)=>class,Err(failure)=>{
            if !cause.context.is_null(){cause.release.expect("original checked cause")(cause.context);}
            return failure;
        }
    };
    let trace=native_stack_trace_capture();
    if trace.is_null(){
        if !cause.context.is_null(){cause.release.expect("original checked cause")(cause.context);}
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let description=Description::declared_utf16(&class,message)
        .with_catch_membership(CatchMembership::Exception).with_parcel_exception_code(0);
    if description.code()!=0{
        drop(description);native_stack_trace_release(trace);
        if !cause.context.is_null(){cause.release.expect("original checked cause")(cause.context);}
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data=caused::native_throwable_caused_create(description,trace,cause);
    retain_declared_class(ConstructorResult{reference:ThrowableReference{data,
        retain:caused::native_throwable_caused_retain,release:caused::native_throwable_caused_release,
        readout:BorrowedException{context:data,operations:operations(true,runtime,false)}},
        failure:std::ptr::null_mut()},class)
}

unsafe fn exception_cause_for_class(cause: Cause, class: &str, runtime: bool) -> ConstructorResult {
    // Throwable(Throwable) captures before its most-derived toString invocation.
    let trace = native_stack_trace_capture();
    if trace.is_null() {
        if let Some(release) = cause.release { release(cause.context); }
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let text=if cause.context.is_null(){None}else{
        let result=cause.readout.format_to_string();
        if !result.failure.payload.is_null(){
            if let Some(release)=result.text.release{release(result.text.context)}
            native_stack_trace_release(trace);if let Some(release)=cause.release{release(cause.context)}
            return constructor_failure(result.failure);
        }
        if result.code!=native_throwable_print_abi::FormatCode::Complete{
            let allocation=result.code==native_throwable_print_abi::FormatCode::Allocation;
            if let Some(release)=result.text.release{release(result.text.context)}
            native_stack_trace_release(trace);if let Some(release)=cause.release{release(cause.context)}
            return if allocation{adopted_failure(native_out_of_memory_error_sdk_new())}
                else{invalid_constructor_metadata("Invalid Native Throwable formatter result")};
        }
        Some(result.text)
    };
    let message=text.as_ref().map(|text|if text.length==0{&[][..]}
        else{std::slice::from_raw_parts(text.units,text.length)});
    let description=Description::declared_utf16(class,message)
        .with_catch_membership(if runtime{CatchMembership::Other}else{CatchMembership::Exception})
        .with_parcel_exception_code(0);
    if let Some(text)=text{if let Some(release)=text.release{release(text.context)}}
    if description.code()!=0{
        drop(description);native_stack_trace_release(trace);
        if let Some(release)=cause.release{release(cause.context)}
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data=caused::native_throwable_caused_create(description,trace,cause);
    ConstructorResult{reference:ThrowableReference{data,
        retain:caused::native_throwable_caused_retain,release:caused::native_throwable_caused_release,
        readout:BorrowedException{context:data,operations:operations(true,runtime,false)}},
        failure:std::ptr::null_mut()}
}

// Immutable derived declaration storage belongs to the SAME CoreOj Throwable producer.
// The original leaf/caused object continues to own its fields, capture and cause graph.
struct DeclaredRuntimeClass {
    original: ThrowableReference,
    _class: Box<str>,
}
// The original Throwable operations/readout are immutable thread-safe owner references;
// the copied declaration never changes while any original exception lease retains this holder.
unsafe impl Send for DeclaredRuntimeClass {}
unsafe impl Sync for DeclaredRuntimeClass {}
impl Drop for DeclaredRuntimeClass {
    fn drop(&mut self) { unsafe { (self.original.release)(self.original.data); } }
}
// API: C:java.lang.RuntimeException#<init>(String), C:java.lang.RuntimeException#<init>(Throwable)
unsafe extern "C" fn retain_declared_runtime_class(data: *mut c_void) {
    Arc::increment_strong_count(data.cast::<DeclaredRuntimeClass>());
}
// API: C:java.lang.RuntimeException#<init>(String), C:java.lang.RuntimeException#<init>(Throwable)
unsafe extern "C" fn release_declared_runtime_class(data: *mut c_void) {
    drop(Arc::from_raw(data.cast::<DeclaredRuntimeClass>()));
}
fn retain_declared_class(result: ConstructorResult, class: Box<str>) -> ConstructorResult {
    let readout = result.reference.readout;
    let failure = result.failure;
    let data = Arc::into_raw(Arc::new(DeclaredRuntimeClass {
        original: result.reference, _class: class,
    })).cast_mut().cast();
    ConstructorResult { reference: ThrowableReference { data,
        retain: retain_declared_runtime_class, release: release_declared_runtime_class, readout }, failure }
}
unsafe fn copy_runtime_declaration(class: *const u8, length: usize)
    -> Result<Box<str>, ConstructorResult> {
    let mut owned = String::new();
    if owned.try_reserve_exact(length).is_err() {
        return Err(adopted_failure(native_out_of_memory_error_sdk_new()));
    }
    owned.push_str(std::str::from_utf8_unchecked(std::slice::from_raw_parts(class, length)));
    Ok(owned.into_boxed_str())
}

/// Original RuntimeException(String) superclass construction for the actual derived class.
/// # Safety
/// class is the caller's immutable actual UTF-8 declaration, not inferred catch membership;
/// message is nullable UTF-16. Returned fields/readout retain the copied declaration.
// API: C:java.lang.RuntimeException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_runtime_exception_sdk_new_declared_message(
    class: *const u8, class_length: usize, message: *const u16, length: usize) -> ConstructorResult {
    let class = match copy_runtime_declaration(class, class_length) {
        Ok(class) => class, Err(original) => return original,
    };
    let trace = native_stack_trace_capture();
    if trace.is_null() { return adopted_failure(native_out_of_memory_error_sdk_new()); }
    let description = Description::declared_utf16(&class, message_units(message, length))
        .with_catch_membership(CatchMembership::Other).with_parcel_exception_code(0);
    if description.code() != 0 {
        drop(description);
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data = leaf::native_throwable_leaf_create(description, trace);
    retain_declared_class(ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data, operations: operations(false, true, false) } },
        failure: std::ptr::null_mut() }, class)
}

/// Original RuntimeException(Throwable), preserving the same cause and cause.toString order.
/// # Safety
/// class is the actual immutable UTF-8 derived declaration and cause transfers one owner lease.
// API: C:java.lang.RuntimeException#<init>(Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_runtime_exception_sdk_new_declared_cause(
    class: *const u8, length: usize, cause: Cause) -> ConstructorResult {
    let class = match copy_runtime_declaration(class, length) {
        Ok(class) => class,
        Err(original) => {
            if !cause.context.is_null() { cause.release.expect("original derived cause")(cause.context); }
            return original;
        },
    };
    let result = runtime_exception_cause_for_class(cause, &class);
    retain_declared_class(result, class)
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.NumberFormatException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_number_format_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.NumberFormatException", message_units(message, length),
        true, false, CatchMembership::NumberFormat, None)
}

/// Original EOFException(String), used directly inside the same platform build.
/// Both original constructors retain the same IOException/EOF catch facts.
pub fn eof_exception_message(message: Option<&[u16]>) -> ConstructorResult {
    unsafe { checked_leaf_result("java.io.EOFException", message, false, false, CatchMembership::EndOfFile, None) }
}

/// Original message-less EOFException constructor at the input failure point.
/// # Safety
/// Returned constructor reference/failure transfers to its original caller.
// API: C:java.io.EOFException#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_eof_exception_sdk_new() -> ConstructorResult {
    eof_exception_message(None)
}

/// Original Data stream format exception, with the original shared Throwable capture.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.io.UTFDataFormatException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_utf_data_format_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.io.UTFDataFormatException", message_units(message, length), false, false, CatchMembership::IOException, None)
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.io.IOException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_io_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.io.IOException", message_units(message, length), false, false, CatchMembership::IOException, None)
}

/// Original FileNotFoundException(String), including failure constructing its
/// superclass Throwable; an allocation failure must not gain IOException catch.
/// # Safety
/// Nonnull message is readable UTF-16 for length; null is the original null String.
// API: C:java.io.FileNotFoundException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_file_not_found_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.io.FileNotFoundException", message_units(message, length),
        false, false, CatchMembership::FileNotFound, None)
}

/// Original SyncFailedException(String), including IOException membership and
/// the actual failure of allocating/capturing its superclass Throwable.
/// # Safety
/// Non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.io.SyncFailedException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_sync_failed_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.io.SyncFailedException", message_units(message, length),
        false, false, CatchMembership::IOException, None)
}

/// Original IOException(String) superclass fields for a caller's actual
/// immutable derived declaration. No class registry or new C interface.
/// # Safety
/// class is the actual declaring owner, not inferred from diagnostics.
pub unsafe fn io_subclass_message(class: &str, message: Option<&[u16]>) -> ConstructorResult {
    let class = match copy_runtime_declaration(class.as_ptr(), class.len()) {
        Ok(class) => class, Err(failure) => return failure,
    };
    let trace = native_stack_trace_capture();
    if trace.is_null() {
        drop(class);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let description = Description::declared_utf16(&class, message)
        .with_catch_membership(CatchMembership::IOException);
    if description.code() != 0 {
        drop(description);
        native_stack_trace_release(trace);
        drop(class);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data = leaf::native_throwable_leaf_create(description, trace);
    retain_declared_class(ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data, operations: operations(false, false, false) } },
        failure: std::ptr::null_mut() }, class)
}

/// Original IOException(String,Throwable) superclass, including explicit null
/// cause, for the same selected declaring owner. Message/source fields stay in
/// that original owner; shared trace/suppression/cause fields remain Core.
/// # Safety
/// cause transfers its one original owned reference; class is the actual declaration.
pub unsafe fn io_subclass_message_cause(class: &str, message: Option<&[u16]>,
    cause: Cause) -> ConstructorResult {
    let class = match copy_runtime_declaration(class.as_ptr(), class.len()) {
        Ok(class) => class, Err(failure) => {
            if let Some(release) = cause.release { release(cause.context); }
            return failure;
        },
    };
    let trace = native_stack_trace_capture();
    if trace.is_null() {
        drop(class);
        if let Some(release) = cause.release { release(cause.context); }
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let description = Description::declared_utf16(&class, message)
        .with_catch_membership(CatchMembership::IOException);
    if description.code() != 0 {
        drop(description);
        native_stack_trace_release(trace);
        drop(class);
        if let Some(release) = cause.release { release(cause.context); }
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data = caused::native_throwable_caused_create(description, trace, cause);
    retain_declared_class(ConstructorResult { reference: ThrowableReference { data,
        retain: caused::native_throwable_caused_retain, release: caused::native_throwable_caused_release,
        readout: BorrowedException { context: data, operations: operations(true, false, false) } },
        failure: std::ptr::null_mut() }, class)
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.io.IOException#<init>(String,Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_io_exception_sdk_new_message_cause(message: *const u16, length: usize, cause: Cause) -> ConstructorResult {
    caused_result("java.io.IOException", message_units(message, length), cause, false, CatchMembership::IOException)
}

/// Produces the original constructor result at its original failure/creation point.
///
/// # Safety
/// Non-null message spans are readable for their declared length; null means a null String.
/// Any Cause transfers one resident producer-owned reference and its original readout.
// API: C:java.lang.OutOfMemoryError#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_out_of_memory_error_sdk_new() -> ConstructorResult {
    leaf_result("java.lang.OutOfMemoryError", None, false, true, CatchMembership::OutOfMemory)
}

/// Original explicit OutOfMemoryError(String), including nullable raw UTF-16.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.OutOfMemoryError#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_out_of_memory_error_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.OutOfMemoryError", message_units(message, length),
        false, true, CatchMembership::OutOfMemory, None)
}

/// Original UnsatisfiedLinkError(String) at ClassLoaderFactory's namespace failure.
/// The same Error fields retain its exact concrete class and nullable UTF-16 message;
/// capture/message failure is an owned OOME completion, never a successful target leaf.
/// # Safety
/// Caller adopts exactly one returned constructor object/failure via constructor_failure.
pub unsafe fn unsatisfied_link_error_string(message: Option<&[u16]>) -> ConstructorResult {
    checked_leaf_result("java.lang.UnsatisfiedLinkError", message, false, true,
        CatchMembership::Other, Some(0))
}

/// Original LinkageError(String) at InputMethodService's compatibility override check.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.LinkageError#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_linkage_error_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.LinkageError", message_units(message, length),
        false, true, CatchMembership::Other, None)
}

/// Original reached ProtocolException constructor, with the same owner capture.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.net.ProtocolException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_protocol_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.net.ProtocolException", message_units(message, length), false, false, CatchMembership::IOException, None)
}

/// Original reached IllegalArgumentException constructor, with the same owner capture.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.IllegalArgumentException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_illegal_argument_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.IllegalArgumentException", message_units(message, length),
        true, false, CatchMembership::IllegalArgument, None)
}

/// Original IllegalArgumentException(String) superclass construction of its
/// actual declared subtype. The class is constructor metadata, not a guessed
/// catch hierarchy or a new hidden ICU constructor API. Message/capture/cause
/// fields and the inherited IllegalArgument catch membership stay CoreOj-owned.
/// # Safety
/// Class is the actual immutable UTF8 declaration; message is nullable borrowed
/// UTF16. The caller consumes the returned object or original completion once.
// API: C:java.lang.IllegalArgumentException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_illegal_argument_exception_sdk_new_declared_message(
    class:*const u8,class_length:usize,message:*const u16,length:usize)->ConstructorResult{
    let class=match copy_runtime_declaration(class,class_length){
        Ok(class)=>class,Err(original)=>return original,
    };
    let trace=native_stack_trace_capture();
    if trace.is_null(){return adopted_failure(native_out_of_memory_error_sdk_new());}
    let description=Description::declared_utf16(&class,message_units(message,length))
        .with_catch_membership(CatchMembership::IllegalArgument);
    if description.code()!=0{
        drop(description);native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data=leaf::native_throwable_leaf_create(description,trace);
    retain_declared_class(ConstructorResult{reference:ThrowableReference{data,
        retain:leaf::native_throwable_leaf_retain,release:leaf::native_throwable_leaf_release,
        readout:BorrowedException{context:data,operations:operations(false,true,false)}},
        failure:std::ptr::null_mut()},class)
}

/// The original validateSyncExtrasBundle RuntimeException catch supplies this fixed message
/// and the same cause. Throwable(String,Throwable) never invokes cause.toString().
/// # Safety
/// The nullable message span is readable; Cause transfers one original resident reference.
// API: C:java.lang.IllegalArgumentException#<init>(String,Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_illegal_argument_exception_sdk_new_message_cause(
    message: *const u16, length: usize, cause: Cause) -> ConstructorResult {
    caused_result("java.lang.IllegalArgumentException", message_units(message, length), cause, true, CatchMembership::IllegalArgument)
}

/// Original reached SecurityException(String), with the same owner capture.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.SecurityException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_security_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.SecurityException", message_units(message, length), true, false, CatchMembership::Security, None)
}

/// Original ClassCastException(String) at the consumer's explicit cast.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.ClassCastException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_class_cast_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.ClassCastException", message_units(message, length), true, false,
        CatchMembership::ClassCast,Some(0))
}

/// Original MissingResourceException(String,String,String), including its nullable fields.
/// The super(String) trace/readout remains on the original Throwable leaf, not its field lease.
/// # Safety
/// Every non-null UTF-16 span is readable for its length; null and empty Strings are distinct.
// API: C:java.util.MissingResourceException#<init>(String,String,String)
#[no_mangle]
pub unsafe extern "C" fn native_missing_resource_exception_sdk_new(
    message: *const u16, message_length: usize,
    class_name: *const u16, class_name_length: usize,
    key: *const u16, key_length: usize,
) -> ConstructorResult {
    let result = checked_leaf_result("java.util.MissingResourceException",
        message_units(message, message_length), true, false, CatchMembership::MissingResource, None);
    if !result.failure.is_null() { return result; }
    let fields = copy_nullable_units(message_units(class_name, class_name_length))
        .and_then(|class_name| copy_nullable_units(message_units(key, key_length))
            .map(|key| (class_name, key)));
    let (class_name, key) = match fields {
        Ok(fields) => fields,
        Err(_) => {
            (result.reference.release)(result.reference.data);
            return adopted_failure(leaf_result("java.lang.OutOfMemoryError", None, false, true, CatchMembership::OutOfMemory));
        }
    };
    let readout = result.reference.readout;
    let data = Arc::into_raw(Arc::new(MissingResourceFields {
        original: result.reference, _class_name: class_name, _key: key,
    })).cast_mut().cast();
    ConstructorResult { reference: ThrowableReference { data,
        retain: retain_missing_resource, release: release_missing_resource, readout },
        failure: std::ptr::null_mut() }
}

/// Original ArrayIndexOutOfBoundsException(int) message and superclass capture.
/// # Safety
/// The caller adopts the single original reference or failed-construction completion.
// API: C:java.lang.ArrayIndexOutOfBoundsException#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_index_out_of_bounds_exception_sdk_new_index(index: i32) -> ConstructorResult {
    index_result("java.lang.ArrayIndexOutOfBoundsException", "Array index out of range: ", index,
        CatchMembership::ArrayIndexOutOfBounds)
}

/// Original nullable-message ArrayIndexOutOfBoundsException(String).
/// # Safety
/// A non-null message spans `length` UTF-16 units; the result transfers one owned reference.
// API: C:java.lang.ArrayIndexOutOfBoundsException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_array_index_out_of_bounds_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.ArrayIndexOutOfBoundsException",
        message_units(message, length), true, false, CatchMembership::ArrayIndexOutOfBounds, Some(0))
}

/// Original StringIndexOutOfBoundsException(int) message and superclass capture.
/// # Safety
/// The caller adopts the single original reference or failed-construction completion.
// API: C:java.lang.StringIndexOutOfBoundsException#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_string_index_out_of_bounds_exception_sdk_new_index(index: i32) -> ConstructorResult {
    index_result("java.lang.StringIndexOutOfBoundsException", "String index out of range: ", index,
        CatchMembership::IndexOutOfBounds)
}

/// Original StringIndexOutOfBoundsException(String) at XmlUtils' actual charAt failure.
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.StringIndexOutOfBoundsException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_string_index_out_of_bounds_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.StringIndexOutOfBoundsException",
        message_units(message, length), true, false, CatchMembership::IndexOutOfBounds, Some(0))
}

/// Original reached ArithmeticException constructor, with the same owner capture.
///
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is a null String.
// API: C:java.lang.ArithmeticException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_arithmetic_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.ArithmeticException", message_units(message, length),
        true, false, CatchMembership::Other, None)
}

/// Original NegativeArraySizeException(String), delegating to the same RuntimeException fields.
/// # Safety
/// A non-null message spans `length` readable UTF-16 units; null is the original null String.
// API: C:java.lang.NegativeArraySizeException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_negative_array_size_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.NegativeArraySizeException", message_units(message, length),
        true, false, CatchMembership::Other, None)
}

/// Original reached IndexOutOfBoundsException constructor, with the same owner capture.
///
/// # Safety
/// The caller adopts the one owned reference returned by this synchronous constructor.
// API: C:java.lang.IndexOutOfBoundsException#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_index_out_of_bounds_exception_sdk_new() -> ConstructorResult {
    leaf_result("java.lang.IndexOutOfBoundsException", None, true, false, CatchMembership::IndexOutOfBounds)
}

/// Original IndexOutOfBoundsException(String), used by Objects.checkIndex's live list read.
/// # Safety
/// A non-null message spans `length` UTF-16 units; null is the original null String.
// API: C:java.lang.IndexOutOfBoundsException#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_index_out_of_bounds_exception_sdk_new_message(
    message: *const u16, length: usize) -> ConstructorResult {
    checked_leaf_result("java.lang.IndexOutOfBoundsException", message_units(message, length),
        true, false, CatchMembership::IndexOutOfBounds, None)
}

/// Original reached ConcurrentModificationException constructor, with the same owner capture.
///
/// # Safety
/// The caller adopts the one owned reference returned by this synchronous constructor.
// API: C:java.util.ConcurrentModificationException#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_modification_exception_sdk_new() -> ConstructorResult {
    leaf_result("java.util.ConcurrentModificationException", None, true, false, CatchMembership::Other)
}

/// Original BufferUnderflowException() at a reached relative buffer read. Its actual
/// RuntimeException superclass has a null detailMessage and captures at construction.
/// # Safety
/// The caller adopts the one returned original object or construction-failure reference.
// API: C:java.nio.BufferUnderflowException#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_buffer_underflow_exception_sdk_new() -> ConstructorResult {
    let trace = native_stack_trace_capture();
    if trace.is_null() { return adopted_failure(native_out_of_memory_error_sdk_new()); }
    let description = Description::utf16("java.nio.BufferUnderflowException", None)
        .with_catch_membership(CatchMembership::Other).with_parcel_exception_code(0);
    if description.code() != 0 {
        drop(description);
        native_stack_trace_release(trace);
        return adopted_failure(native_out_of_memory_error_sdk_new());
    }
    let data = leaf::native_throwable_leaf_create(description, trace);
    ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data, operations: operations(false, true, false) } },
        failure: std::ptr::null_mut() }
}

/// Original Throwable.addSuppressed on the same shared primary root, not a replacement error.
///
/// # Safety
/// Primary is a live original Throwable readout for the complete call. The Cause transfers
/// one reference; its producer callbacks remain resident until its original final release.
// API: M:java.lang.Throwable#addSuppressed(Throwable)
#[no_mangle]
pub unsafe extern "C" fn native_throwable_sdk_add_suppressed(primary: BorrowedException,
    suppressed: Cause) -> ConstructorResult {
    let Some(root) = primary.root() else {
        return unsupported(suppressed, "Native addSuppressed primary shared-root readout unavailable");
    };
    if suppressed.readout.root().map_or(false, |other| other.shared_root == root.shared_root) {
        let result = caused_result("java.lang.IllegalArgumentException",
            Some(&"Self-suppression not permitted".to_utf16_vec()), suppressed, true, CatchMembership::IllegalArgument);
        return adopted_failure(result);
    }
    if suppressed.context.is_null() {
        let result = checked_leaf_result("java.lang.NullPointerException",
            Some(&"Cannot suppress a null exception.".to_utf16_vec()), true, false,
            CatchMembership::NullPointer, None);
        return adopted_failure(result);
    }
    leaf::native_throwable_suppress_close(root.shared_root, suppressed);
    ConstructorResult { reference: ThrowableReference { data: std::ptr::null_mut(),
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException::UNAVAILABLE }, failure: std::ptr::null_mut() }
}
/// Reuses the original owned completion capsule for a same-CoreOj operation failure.
/// # Safety
/// Result transfers one original constructor object or its unconsumed failure capsule.
pub unsafe fn adopted_failure(result: ConstructorResult) -> ConstructorResult {
    if !result.failure.is_null() { return result; }
    failure_result(Throwable::from_reference(result.reference).into_original())
}

/// Shared original JNIHelp stack/summary operation over the actual Throwable printer.
/// The real CoreOj function item is passed by the platform caller; no ABI declaration is mirrored.
/// # Safety
/// The original error and its printing operations remain retained throughout this call.
// API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter)
#[cfg(target_os="android")]
#[allow(clippy::result_large_err)]
pub unsafe fn stack_trace_or_summary(error:BorrowedException)
    ->Result<Vec<u16>,native_throwable_print_abi::CallResult>{
    native_system::stack_trace_or_summary(error)
}

// These typed platform operations share their exact constructor body with the
// established APP SDK. Only the original CoreOj product contains these definitions.
/// Original FileNotFoundException(String), as a direct platform Rust operation.
// API: C:java.io.FileNotFoundException#<init>(String)
#[cfg(target_os="android")]
pub fn source_file_not_found(message:Option<&[u16]>)->Result<Throwable,native_throwable_reference_sdk::Failure>{
    let (text,length)=message.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    unsafe{native_throwable_reference_sdk::constructor_result(native_file_not_found_exception_sdk_new_message(text,length))}
}
/// Original IOException(String), as a direct platform Rust operation.
// API: C:java.io.IOException#<init>(String)
#[cfg(target_os="android")]
pub fn source_io_message(message:Option<&[u16]>)->Result<Throwable,native_throwable_reference_sdk::Failure>{
    let (text,length)=message.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    unsafe{native_throwable_reference_sdk::constructor_result(native_io_exception_sdk_new_message(text,length))}
}
/// Original IOException(String,Throwable), retaining the same cause.
/// # Safety
/// cause transfers one real original owner reference and resident operations, not a forged payload.
// API: C:java.io.IOException#<init>(String,Throwable)
#[cfg(target_os="android")]
pub unsafe fn source_io_cause(message:Option<&[u16]>,cause:Cause)->Result<Throwable,native_throwable_reference_sdk::Failure>{
    let (text,length)=message.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    unsafe{native_throwable_reference_sdk::constructor_result(native_io_exception_sdk_new_message_cause(text,length,cause))}
}
/// Original OutOfMemoryError, not a caller-inferred error class.
// API: C:java.lang.OutOfMemoryError#<init>()
#[cfg(target_os="android")]
pub fn source_out_of_memory()->Result<Throwable,native_throwable_reference_sdk::Failure>{
    unsafe{native_throwable_reference_sdk::constructor_result(native_out_of_memory_error_sdk_new())}
}
/// Original IllegalStateException(String).
// API: C:java.lang.IllegalStateException#<init>(String)
#[cfg(target_os="android")]
pub fn source_illegal_state(message:Option<&[u16]>)->Result<Throwable,native_throwable_reference_sdk::Failure>{
    let (text,length)=message.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    unsafe{native_throwable_reference_sdk::constructor_result(native_illegal_state_exception_sdk_new_message(text,length))}
}
/// Original suppression operation and its actual constructor/operation failure.
/// # Safety
/// primary stays retained throughout the call; cause transfers one valid original reference.
// API: M:java.lang.Throwable#addSuppressed(Throwable)
#[cfg(target_os="android")]
pub unsafe fn source_add_suppressed(primary:BorrowedException,cause:Cause)->Result<(),native_throwable_reference_sdk::Failure>{
    unsafe{native_throwable_reference_sdk::completion_result(native_throwable_sdk_add_suppressed(primary,cause))}
}
/// Original NullPointerException(), or the explicit String overload.
// API: C:java.lang.NullPointerException#<init>(), C:java.lang.NullPointerException#<init>(String)
#[cfg(target_os="android")]
pub fn source_null_pointer(message:Option<&[u16]>)->Result<Throwable,native_throwable_reference_sdk::Failure>{
    unsafe{native_throwable_reference_sdk::constructor_result(match message{
        None=>native_null_pointer_exception_sdk_new(),Some(text)=>native_null_pointer_exception_sdk_new_message(text.as_ptr(),text.len())})}
}
/// Original array-bound error, without retaining a retired scratch buffer.
// API: C:java.lang.ArrayIndexOutOfBoundsException#<init>(String)
#[cfg(target_os="android")]
pub fn source_array_bounds()->Result<Throwable,native_throwable_reference_sdk::Failure>{
    unsafe{native_throwable_reference_sdk::constructor_result(native_array_index_out_of_bounds_exception_sdk_new_message(std::ptr::null(),0))}
}
