// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK constructors and operations for actual reached Throwable paths, including Window.
//! All fields, captures, causes and suppression remain in the original core-oj producer.
use native_handler_failure_client::CallbackFailure;
use native_throwable_print_abi::{BorrowedException, Cause};
use native_throwable_reference_sdk as reference;
mod print_sdk;
pub use print_sdk::print_callback_failure;
/// Preserves a shared formatter/output failure and its suppressed payloads.
pub use print_sdk::{callback_failure_from_print_completion, print_completion_from_callback_failure};
/// The same original constructor reference and completion, shared with pure reference clients.
pub use reference::{ConstructorResult, ThrowableReference};
/// Original producer facts for the selected Java catch classes; absent means unknown.
pub use native_throwable_text_abi::CatchMembership;

/// Positive original concrete producer facts for Java catch(Exception).
/// Error, ThreadDeath and unknown/opaque failures never acquire membership
/// merely because they do not match an Error name. Reused by AT and Surface.
pub fn is_exception(original: &CallbackFailure) -> bool {
    borrowed_readout(original).map_or(false, |readout| unsafe { readout.is_exception() })
}

/// Original URISyntaxException constructor at the selected Intent parser's
/// actual throw site. Its subclass fields, message and capture remain CoreOj.
pub fn uri_syntax_exception(input: Option<&[u16]>, reason: Option<&[u16]>, index: i32)
    -> CallbackFailure {
    extern "C" {
        fn native_uri_syntax_exception_sdk_new(input: *const u16, input_length: usize,
            reason: *const u16, reason_length: usize, index: i32) -> ConstructorResult;
    }
    unsafe { constructor_failure(native_uri_syntax_exception_sdk_new(
        input.map_or(std::ptr::null(), <[u16]>::as_ptr), input.map_or(0, <[u16]>::len),
        reason.map_or(std::ptr::null(), <[u16]>::as_ptr), reason.map_or(0, <[u16]>::len), index)) }
}

/// Opaque original Throwable lifetime, never a class hierarchy or copied exception owner.
#[derive(Clone)]
pub struct Throwable(reference::Throwable);
impl Throwable {
    /// Borrows the exact original fields while this object remains retained.
    pub fn readout(&self) -> BorrowedException { self.0.readout() }
    /// Transfers this original object as a cause, without recapture or string reconstruction.
    pub fn into_cause(self) -> Cause { self.0.into_cause() }
    /// Transfers the original object to the existing typed uncaught/Status transport.
    pub fn into_callback_failure(self) -> CallbackFailure {
        let readout = self.readout();
        let cause = self.into_cause();
        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: cause.context,
                destroy: cause.release, describe: cause.describe },
            thread_death: readout.operations.thread_death,
            // Ownership payload is this SDK adapter, not the original Throwable context.
            // The existing Runtime delegates through readout.operations at that context.
            print_stack: None, readout,
        }) }
    }
}
impl std::fmt::Display for Throwable {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, output)
    }
}
impl std::fmt::Debug for Throwable {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for Throwable {}
/// Adopts a completed actual constructor's owned object or original construction failure.
///
/// # Safety
/// The result is producer-issued and unconsumed. Success transfers one original reference;
/// failure transfers the producer completion capsule's reference. All producer callbacks remain
/// loaded through release; its borrowed guard view is never destroyed separately.
pub unsafe fn constructor_failure(result: ConstructorResult) -> CallbackFailure {
    callback_result(reference::constructor_result(result))
}
/// Adopts the same owner's constructor result without throwing a successful
/// object or allocating another Throwable/capture.
/// # Safety
/// Transfers exactly one valid, unconsumed original constructor reference.
pub unsafe fn from_constructor(result:ConstructorResult)->Result<Throwable,CallbackFailure>{
    reference::constructor_result(result).map(Throwable).map_err(completion_failure)
}
/// Adopts the original owner's typed Rust constructor result into the same canonical
/// callback failure. The original object/completion is transferred, never recaptured.
pub fn from_typed_constructor(result:Result<reference::Throwable,reference::Failure>)->CallbackFailure{
    callback_result(result)
}
fn callback_result(result: Result<reference::Throwable, reference::Failure>) -> CallbackFailure {
    match result {
        Ok(throwable) => Throwable(throwable).into_callback_failure(),
        Err(failure) => completion_failure(failure),
    }
}
fn completion_failure(failure: reference::Failure) -> CallbackFailure {
    let readout = failure.readout();
    if readout.context.is_null() { return CallbackFailure::new(failure); }
    let cause = failure.into_cause();
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: cause.context,
            destroy: cause.release, describe: cause.describe },
        thread_death: readout.operations.thread_death,
        print_stack: None, readout,
    }) }
}
fn units(message: Option<&[u16]>) -> (*const u16, usize) {
    message.map_or((std::ptr::null(), 0), |message| (message.as_ptr(), message.len()))
}
extern "C" {
    fn native_cancellation_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_missing_format_argument_exception_sdk_new(specifier: *const u16, length: usize) -> ConstructorResult;
    fn native_throwable_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_exception_sdk_new_message(message: *const u16, length: usize,
        declared_class: *const u8, declared_class_length: usize) -> ConstructorResult;
    fn native_null_pointer_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_illegal_state_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_illegal_state_exception_sdk_new_message_cause(message: *const u16, length: usize, cause: Cause) -> ConstructorResult;
    fn native_illegal_state_exception_sdk_new_cause(cause: Cause) -> ConstructorResult;
    fn native_runtime_exception_sdk_new_cause(cause: Cause) -> ConstructorResult;
    fn native_runtime_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_runtime_exception_sdk_new_declared_message(class: *const u8, class_length: usize,
        message: *const u16, length: usize) -> ConstructorResult;
    fn native_runtime_exception_sdk_new_declared_cause(class: *const u8, class_length: usize,
        cause: Cause) -> ConstructorResult;
    fn native_runtime_exception_sdk_new_message_cause(message: *const u16, length: usize, cause: Cause) -> ConstructorResult;
    fn native_unsupported_operation_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_number_format_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_string_index_out_of_bounds_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_array_index_out_of_bounds_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_eof_exception_sdk_new() -> ConstructorResult;
    fn native_utf_data_format_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_io_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_io_exception_sdk_new_message_cause(message: *const u16, length: usize, cause: Cause) -> ConstructorResult;
    fn native_protocol_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_illegal_argument_exception_sdk_new_message_cause(message: *const u16, length: usize, cause: Cause) -> ConstructorResult;
    fn native_security_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_class_cast_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_arithmetic_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_negative_array_size_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_index_out_of_bounds_exception_sdk_new() -> ConstructorResult;
    fn native_index_out_of_bounds_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_out_of_memory_error_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_linkage_error_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_concurrent_modification_exception_sdk_new() -> ConstructorResult;
    fn native_buffer_underflow_exception_sdk_new() -> ConstructorResult;
    fn native_invocation_target_exception_sdk_new_cause(cause: Cause) -> ConstructorResult;
}
/// Original base Throwable(String), not an Exception subclass or a copied cause.
pub fn throwable_message(message: Option<&[u16]>) -> Result<Throwable, CallbackFailure> {
    let (message, length) = units(message);
    unsafe { reference::constructor_result(native_throwable_sdk_new_message(message, length)) }
        .map(Throwable).map_err(completion_failure)
}

/// Original nullable-message Exception(String) superclass constructor. A checked
/// subclass supplies only its actual immutable declaration, not catch classification
/// or a custom Throwable owner. No RuntimeException/Error parent is inferred from text.
pub fn exception_message(message: Option<&[u16]>, declared_class: Option<&str>)
    -> Result<Throwable, CallbackFailure> {
    let (message, length) = units(message);
    let (class, class_length) = declared_class.map_or((std::ptr::null(), 0),
        |class| (class.as_ptr(), class.len()));
    unsafe { reference::constructor_result(native_exception_sdk_new_message(
        message, length, class, class_length)) }.map(Throwable).map_err(completion_failure)
}
/// Original RuntimeException(Throwable) with the constructor-success fact kept
/// separate from a constructor's own Error. Internal platform code may only
/// mutate the returned original when this result is Ok.
pub fn runtime_exception_cause_checked(cause:Cause)->Result<Throwable,CallbackFailure>{
    unsafe{reference::constructor_result(native_runtime_exception_sdk_new_cause(cause))}
        .map(Throwable).map_err(completion_failure)
}
/// Original message-less NullPointerException at its actual dereference.
pub fn null_pointer_failure() -> CallbackFailure { callback_result(reference::null_pointer()) }
/// Original nullable-message NullPointerException(String).
pub fn null_pointer_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_null_pointer_exception_sdk_new_message(message, length)) }
}
/// Original nullable-message IllegalStateException(String).
pub fn illegal_state_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_illegal_state_exception_sdk_new_message(message, length)) }
}
/// Original AssertionError(Object) at a producer whose actual argument is an
/// already constructed non-null String. Not an Exception/IllegalState subtype.
pub fn assertion_error_message(message:&[u16])->CallbackFailure{
    extern "C"{fn native_assertion_error_sdk_new_string(message:*const u16,length:usize)->ConstructorResult;}
    unsafe{constructor_failure(native_assertion_error_sdk_new_string(message.as_ptr(),message.len()))}
}
/// Original CancellationException(String), preserving its actual parent catch
/// membership instead of declaring a generic RuntimeException subtype.
pub fn cancellation_exception_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_cancellation_exception_sdk_new_message(message, length)) }
}
/// Original IllegalStateException(String,Throwable), consuming the same nullable cause.
pub fn illegal_state_message_cause(message: Option<&[u16]>, cause: Cause) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_illegal_state_exception_sdk_new_message_cause(message, length, cause)) }
}
/// Original IllegalStateException(Throwable), including the original cause.toString message.
pub fn illegal_state_cause(cause: Cause) -> CallbackFailure {
    unsafe { constructor_failure(native_illegal_state_exception_sdk_new_cause(cause)) }
}
/// Original RuntimeException(Throwable), retaining the same nullable cause and producer capture.
pub fn runtime_exception_cause(cause: Cause) -> CallbackFailure {
    unsafe { constructor_failure(native_runtime_exception_sdk_new_cause(cause)) }
}
/// Original RuntimeException(Throwable) superclass constructor, consuming the
/// owned original cause for the actual caller-declared subtype.
/// # Safety
/// Cause transfers one original resident reference and valid Throwable readout.
pub unsafe fn runtime_exception_declared_cause_owned(class:&str,cause:Cause)->Result<Throwable,CallbackFailure>{
    from_constructor(native_runtime_exception_sdk_new_declared_cause(class.as_ptr(),class.len(),cause))
}
/// Original nullable-message RuntimeException(String), preserving the producer capture.
pub fn runtime_exception_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_runtime_exception_sdk_new_message(message, length)) }
}
/// Original RuntimeException(String) superclass constructor of the caller's actual subtype.
pub fn runtime_exception_declared_message(class: &str, message: Option<&[u16]>) -> CallbackFailure {
    match runtime_exception_declared(class, message) {
        Ok(original) => original.into_callback_failure(),
        Err(construction) => construction,
    }
}
/// Constructs the actual caller-declared RuntimeException subtype, keeping a failed
/// superclass construction distinct from the completed subtype. This uses the same
/// existing producer entry, capture and declaration lease as the throwing wrapper.
pub fn runtime_exception_declared(class: &str, message: Option<&[u16]>)
    -> Result<Throwable, CallbackFailure> {
    let (message, length) = units(message);
    unsafe { reference::constructor_result(native_runtime_exception_sdk_new_declared_message(
        class.as_ptr(), class.len(), message, length)) }.map(Throwable).map_err(completion_failure)
}
/// Original RuntimeException(Throwable) superclass constructor of the actual subtype.
/// An opaque cause cannot be reconstructed from its diagnostic string.
pub fn runtime_exception_declared_cause(class: &str, original: &CallbackFailure) -> CallbackFailure {
    let Some(cause) = retained_cause(original) else { return original.clone(); };
    if cause.readout.context.is_null() {
        if let Some(release) = cause.release { unsafe { release(cause.context); } }
        return original.clone();
    }
    unsafe { constructor_failure(native_runtime_exception_sdk_new_declared_cause(
        class.as_ptr(), class.len(), cause)) }
}
/// Original RuntimeException(String,Throwable), adopting the supplied cause without recapture.
pub fn runtime_exception_message_cause(message: Option<&[u16]>, cause: Cause) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_runtime_exception_sdk_new_message_cause(message, length, cause)) }
}
/// Original nullable-message UnsupportedOperationException(String) at getColor's bad type.
pub fn unsupported_operation_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_unsupported_operation_exception_sdk_new_message(message, length)) }
}
/// Original NumberFormatException(String) for the actual parser failure.
pub fn number_format_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_number_format_exception_sdk_new_message(message, length)) }
}
/// Original StringIndexOutOfBoundsException(String), retaining its producer capture and lease.
pub fn string_index_out_of_bounds_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_string_index_out_of_bounds_exception_sdk_new_message(message, length)) }
}
/// Original EOFException at readFully's failure point.
pub fn eof_failure() -> CallbackFailure { unsafe { constructor_failure(native_eof_exception_sdk_new()) } }
/// Original UTFDataFormatException(String) at the Data stream's reached failure point.
pub fn utf_data_format_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_utf_data_format_exception_sdk_new_message(message, length)) }
}
/// Original IOException(String), without reconstructing a class from errno or Display.
pub fn io_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_io_exception_sdk_new_message(message, length)) }
}
/// Original IOException(String,Throwable), retaining its original whole cause graph.
pub fn io_message_cause(message: Option<&[u16]>, cause: Cause) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_io_exception_sdk_new_message_cause(message, length, cause)) }
}
/// Original OutOfMemoryError for the existing explicit allocation-failure branch.
pub fn out_of_memory_failure() -> CallbackFailure { callback_result(reference::out_of_memory()) }
/// Original nullable-message OutOfMemoryError(String) at an explicit Android failure.
pub fn out_of_memory_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_out_of_memory_error_sdk_new_message(message, length)) }
}
/// Original nullable-message LinkageError(String), retaining Error (not Exception) facts.
pub fn linkage_error_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_linkage_error_sdk_new_message(message, length)) }
}
/// Original ProtocolException(String) at the reached Collection parse failure.
pub fn protocol_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_protocol_exception_sdk_new_message(message, length)) }
}
/// Original IllegalArgumentException(String), without changing the owner's validation point.
pub fn illegal_argument_message(message: Option<&[u16]>) -> CallbackFailure {
    callback_result(reference::illegal_argument_message(message))
}
/// Actual IAE(String) superclass construction, with the original subtype's
/// declaration rather than RuntimeException's unrelated catch classification.
pub fn illegal_argument_declared_message(class:&str,message:Option<&[u16]>)->CallbackFailure{
    callback_result(reference::illegal_argument_declared_message(class,message))
}
/// Original MissingFormatArgumentException(String), retaining the actual
/// unmatched specifier field and IllegalArgumentException membership.
pub fn missing_format_argument(specifier: Option<&[u16]>) -> CallbackFailure {
    let (specifier, length) = units(specifier);
    unsafe { constructor_failure(native_missing_format_argument_exception_sdk_new(specifier, length)) }
}
/// Original IllegalArgumentException(String,Throwable), without evaluating cause.toString.
pub fn illegal_argument_message_cause(message: Option<&[u16]>, cause: Cause) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_illegal_argument_exception_sdk_new_message_cause(message, length, cause)) }
}
/// Original nullable-message SecurityException(String) at the reached permission failure.
pub fn security_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_security_exception_sdk_new_message(message, length)) }
}
/// Original ClassCastException(String), without moving the explicit cast into a getter.
pub fn class_cast_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_class_cast_exception_sdk_new_message(message, length)) }
}
/// Original ArithmeticException(String) from the reached arithmetic failure.
pub fn arithmetic_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_arithmetic_exception_sdk_new_message(message, length)) }
}
/// Original NegativeArraySizeException(String) at the reached signed array-length check.
pub fn negative_array_size_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_negative_array_size_exception_sdk_new_message(message, length)) }
}
/// Original message-less IndexOutOfBoundsException at the owner's bounds check.
pub fn index_out_of_bounds_failure() -> CallbackFailure {
    unsafe { constructor_failure(native_index_out_of_bounds_exception_sdk_new()) }
}
/// Original nullable-message IndexOutOfBoundsException(String) at a live collection read.
pub fn index_out_of_bounds_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_index_out_of_bounds_exception_sdk_new_message(message, length)) }
}
/// Original explicit ArrayIndexOutOfBoundsException(int), not an array-read diagnostic.
pub fn array_index_out_of_bounds(index: i32) -> CallbackFailure {
    callback_result(reference::array_index_out_of_bounds(index))
}
/// Original ArrayIndexOutOfBoundsException(String), retaining exact array-check text.
pub fn array_index_out_of_bounds_message(message: Option<&[u16]>) -> CallbackFailure {
    let (message, length) = units(message);
    unsafe { constructor_failure(native_array_index_out_of_bounds_exception_sdk_new_message(message, length)) }
}
/// Original message-less ConcurrentModificationException at the original iterator check.
pub fn concurrent_modification_failure() -> CallbackFailure {
    unsafe { constructor_failure(native_concurrent_modification_exception_sdk_new()) }
}
/// Original message-less BufferUnderflowException from a relative buffer get.
pub fn buffer_underflow_failure() -> CallbackFailure {
    unsafe { constructor_failure(native_buffer_underflow_exception_sdk_new()) }
}
/// Original InvocationTargetException(Throwable) for the selected factory-call
/// receiver. It retains the exact target and has a null detail message. An
/// opaque Native failure is returned unchanged, never wrapped as a fake Throwable.
pub fn invocation_target_exception_cause(original: Option<&CallbackFailure>) -> CallbackFailure {
    let cause = if let Some(original) = original {
        let Some(cause) = retained_cause(original) else { return original.clone(); };
        if cause.readout.context.is_null() {
            if let Some(release) = cause.release { unsafe { release(cause.context); } }
            return original.clone();
        }
        cause
    } else { Cause { context: std::ptr::null_mut(), release: None,
        describe: None, print_stack: None, readout: BorrowedException::UNAVAILABLE } };
    unsafe { constructor_failure(native_invocation_target_exception_sdk_new_cause(cause)) }
}

/// Takes one independent original cause reference while its CallbackFailure remains live.
/// An unavailable readout remains unavailable; no Throwable class is inferred.
pub fn retained_cause(original: &CallbackFailure) -> Option<Cause> {
    original.uncaught().map(|source| Cause { context: source.error.payload,
        release: source.error.destroy, describe: source.error.describe,
        print_stack: source.print_stack, readout: source.readout })
}
/// Borrows an original readout without leaking the Runtime's temporary retained lease.
/// The caller's CallbackFailure continues to own the original object through use of the view.
pub fn borrowed_readout(original: &CallbackFailure) -> Option<BorrowedException> {
    let source = original.uncaught()?;
    let readout = source.readout;
    if let Some(release) = source.error.destroy { unsafe { release(source.error.payload) }; }
    Some(readout)
}

/// The original Throwable readout borrowed for the lifetime of its failure.
pub struct FailureThrowable<'a> {
    readout: BorrowedException,
    _owner: std::marker::PhantomData<&'a ()>,
}

/// Failure to read the original nullable Throwable message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThrowableMessageError {
    /// The producer supplied no readable original description.
    Unavailable,
    /// The original description failed with this producer code.
    ReadFailed(i32),
}

/// Borrows the original Throwable and ties its readout to the owning failure.
pub fn failure_throwable(original: &CallbackFailure) -> Option<FailureThrowable<'_>> {
    borrowed_readout(original).map(|readout| FailureThrowable { readout, _owner: std::marker::PhantomData })
}

impl FailureThrowable<'_> {
    /// Reports whether the original producer supplied a Throwable context.
    pub fn has_context(&self) -> bool { !self.readout.context.is_null() }

    /// Lends the original nullable message for one synchronous operation.
    pub fn with_message<T>(&self, use_message: impl FnOnce(Option<&[u16]>) -> T)
        -> Result<T, ThrowableMessageError> {
        let root = unsafe { self.readout.root() }.ok_or(ThrowableMessageError::Unavailable)?;
        let description = unsafe { root.description.as_ref() }.ok_or(ThrowableMessageError::Unavailable)?;
        description.nullable_message().map(use_message).map_err(ThrowableMessageError::ReadFailed)
    }

    /// # Safety
    /// The SDK ABI call must finish using this readout before this borrow ends.
    pub unsafe fn abi_readout(&self) -> BorrowedException { self.readout }
}

impl<'a> FailureThrowable<'a> {
    /// Borrows the exact Throwable lent to the original Thread handler.
    ///
    /// # Safety
    /// The original failure and its callback code remain resident through this borrow.
    pub unsafe fn from_uncaught(original: &'a native_thread_abi::UncaughtFailure) -> Self {
        Self { readout: original.readout, _owner: std::marker::PhantomData }
    }
}

// getCause returns a borrowed member, not an owned Cause transfer. The admitted
// Core constructor path has an immutable cause field: retaining the same parent
// failure keeps the complete cause object and its supplying code alive. Retaining
// just cause.readout.root().shared_root would lose subclass/ownership adapters.
struct CauseFailureLease {
    _parent: CallbackFailure,
    context: *const std::ffi::c_void,
    describe: Option<native_throwable_text_abi::Describe>,
    print_stack: Option<native_throwable_print_abi::PrintStack>,
}
// API: M:java.lang.Throwable#getCause()
unsafe extern "C" fn release_cause_failure(context: *mut std::ffi::c_void) {
    // Only the parent lease is owned here. Never release the borrowed child.
    drop(Box::from_raw(context.cast::<CauseFailureLease>()));
}
// API: M:java.lang.Throwable#getCause()
unsafe extern "C" fn describe_cause_failure(context: *const std::ffi::c_void,
    output: *mut std::ffi::c_void, receive: native_throwable_text_abi::Text) {
    let lease = &*context.cast::<CauseFailureLease>();
    (lease.describe.expect("original cause describer"))(lease.context, output, receive);
}
// API: M:java.lang.Throwable#getCause()
unsafe extern "C" fn print_cause_failure(context: *const std::ffi::c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_system_output_abi::CallResult {
    let lease = &*context.cast::<CauseFailureLease>();
    (lease.print_stack.expect("original cause printer"))(lease.context, target)
}
/// Original getCause on the admitted immutable Core Throwable constructor path.
/// Returns an independently owned failure view of the SAME nullable cause, with
/// its original capture/description/readout. No Throwable or stack is rebuilt.
/// The parent's one retained failure lease covers the complete child and code
/// until this result's final release; borrowed Cause.release is never consumed.
///
/// This uses the existing nonthrowing base-getter capability. It does not add
/// arbitrary getCause overrides or mutable initCause. Missing/opaque readout is
/// returned as the original exceptional completion, never treated as null.
pub fn get_cause_failure(original: &CallbackFailure)
    -> Result<Option<CallbackFailure>, CallbackFailure> {
    let readout = borrowed_readout(original).ok_or_else(|| original.clone())?;
    if readout.context.is_null() { return Err(original.clone()); }
    let Some(get_cause) = readout.operations.get_cause else {
        return if readout.operations.leaf_view.is_some() { Ok(None) }
            else { Err(original.clone()) };
    };
    // The original CF owns this immutable getter and whole source through RETURN.
    let cause = unsafe { get_cause(readout.context) };
    if cause.context.is_null() { return Ok(None); }
    if cause.readout.context.is_null() { return Err(original.clone()); }
    let payload = Box::into_raw(Box::new(CauseFailureLease {
        _parent: original.clone(), context: cause.context,
        describe: cause.describe, print_stack: cause.print_stack,
    })).cast();
    Ok(Some(unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload, destroy: Some(release_cause_failure),
            describe: cause.describe.map(|_| describe_cause_failure as _) },
        thread_death: cause.readout.operations.thread_death,
        print_stack: cause.print_stack.map(|_| print_cause_failure as _),
        // Ownership payload and the child's actual readout context are distinct.
        readout: cause.readout,
    }) }))
}
/// Original Throwable.toString at a string-concatenation consumer. Invoke the
/// same producer's virtual formatter, retaining the original failure throughout;
/// unavailable operations are not replaced with CallbackFailure's Rust Display.
pub fn callback_failure_to_string(original: &CallbackFailure) -> Result<Vec<u16>, CallbackFailure> {
    let readout = borrowed_readout(original).ok_or_else(|| original.clone())?;
    let formatted=unsafe{readout.format_to_string()};
    let text=formatted.text;
    let result=if !formatted.failure.payload.is_null(){
        Err(callback_failure_from_print_completion(native_system_output_abi::CallResult::Format(formatted.failure)))
    }else if formatted.code==native_system_output_abi::FormatCode::Complete{
        let mut value=Vec::new();
        match value.try_reserve_exact(text.length){
            Ok(())=>{if text.length!=0{value.extend_from_slice(unsafe{
                std::slice::from_raw_parts(text.units,text.length)});}Ok(value)},
            Err(_)=>Err(out_of_memory_failure()),
        }
    }else if formatted.code==native_system_output_abi::FormatCode::Allocation{Err(out_of_memory_failure())}
    else{Err(original.clone())};
    if let Some(release)=text.release{unsafe{release(text.context)}}
    result
}
/// Reads the same retained root's producer declaration, without a class-name inference.
/// The failure owns the borrowed root through this synchronous read; no lease is transferred.
pub fn catch_membership(original: &CallbackFailure) -> Option<CatchMembership> {
    let readout = borrowed_readout(original)?;
    let root = unsafe { readout.root() }?;
    unsafe { root.description.as_ref() }?.catch_membership().map(|membership|
        match membership{
            CatchMembership::NumberFormat=>CatchMembership::IllegalArgument,
            CatchMembership::Cancellation=>CatchMembership::IllegalState,
            CatchMembership::EndOfFile|CatchMembership::FileNotFound=>CatchMembership::IOException,
            CatchMembership::ArrayIndexOutOfBounds=>CatchMembership::IndexOutOfBounds,
            other=>other,
        })
}
/// Tests only the same retained root's concrete producer fact, including declared
/// ClassCast subclasses without consulting their resolved class names. NumberFormat's
/// declared IllegalArgument parent and Cancellation's IllegalState parent remain
/// matches; absent readouts never match and other IllegalState is NOT Cancellation.
/// DateTime matches the real DateTimeException superclass fact, including a
/// subclass declaration from its actual constructor, never its class-name text.
pub fn has_catch_membership(original: &CallbackFailure, expected: CatchMembership) -> bool {
    if expected == CatchMembership::Exception { return is_exception(original); }
    let Some(readout) = borrowed_readout(original) else { return false; };
    let Some(root) = (unsafe { readout.root() }) else { return false; };
    let Some(description) = (unsafe { root.description.as_ref() }) else { return false; };
    let Some(actual) = description.catch_membership() else { return false; };
    actual == expected || (actual == CatchMembership::NumberFormat
        && expected == CatchMembership::IllegalArgument)
        || (actual == CatchMembership::Cancellation && expected == CatchMembership::IllegalState)
        || (matches!(actual, CatchMembership::EndOfFile | CatchMembership::FileNotFound)
            && expected == CatchMembership::IOException)
        || (actual == CatchMembership::ArrayIndexOutOfBounds && expected == CatchMembership::IndexOutOfBounds)
}
/// Appends the same owned close failure to an existing primary's shared suppression state.
///
/// # Safety
/// Primary's original owner remains retained during this call; Cause transfers one resident
/// original failure, not a Rust error layout or a separately reconstructed exception.
pub unsafe fn add_suppressed(primary: BorrowedException, suppressed: Cause)
    -> Result<(), CallbackFailure> {
    reference::add_suppressed(primary, suppressed).map_err(completion_failure)
}

/// Original try-with-resources primary.addSuppressed(close), retaining both real producer
/// payloads when a Native callback has no Throwable field capability. Unknown readout is
/// never converted into a nullable message, a known IOException or a successful close.
pub fn suppress_close(primary: CallbackFailure, close: CallbackFailure) -> CallbackFailure {
    if let Some(view) = borrowed_readout(&primary).filter(|view| unsafe { view.root() }.is_some()) {
        if let Some(cause) = retained_cause(&close) {
            return match unsafe { add_suppressed(view, cause) } {
                Ok(()) => primary,
                Err(failure) => failure,
            };
        }
    }
    CallbackFailure::new(UnavailableSuppression { primary, close })
}
/// primary / member / the original operation failure / final native failure release.
/// close / member / the original suppressed close payload / final native failure release.
#[derive(Debug)]
struct UnavailableSuppression { primary: CallbackFailure, close: CallbackFailure }
impl std::fmt::Display for UnavailableSuppression {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "{}; close failure: {}", self.primary, self.close)
    }
}
impl std::error::Error for UnavailableSuppression {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.primary) }
}

/// android.util.ExceptionUtils.propagate folded into the existing error owner.
/// The caller returns Err at the original throw point. Checked exceptions acquire the
/// original RuntimeException(cause); RuntimeException/Error and opaque failures keep
/// the same owned primary. Unknown producers are never relabelled as checked errors.
pub fn propagate(original: Option<CallbackFailure>) -> CallbackFailure {
    let Some(original) = original else { return null_pointer_failure(); };
    let Some(readout) = borrowed_readout(&original) else { return original; };
    if readout.operations.java_error || readout.operations.runtime_exception { return original; }
    // A positive canonical root also covers a base Throwable, which is neither
    // Exception nor Error. A merely present opaque Native readout is insufficient.
    if unsafe { readout.root() }.is_none() && !unsafe { readout.is_exception() } { return original; }
    match retained_cause(&original) {
        Some(cause) => runtime_exception_cause(cause),
        None => original,
    }
}

/// ExceptionUtils.propagateIfInstanceOf: the concrete caller supplies its real typed
/// producer predicate. None is the original no-op; there is no Native Class lookup.
/// Passing this result through ? preserves the original checked-catch throw point.
pub fn propagate_if(original: Option<&CallbackFailure>,
    matches: impl FnOnce(&CallbackFailure) -> bool) -> Result<(), CallbackFailure> {
    if let Some(original) = original {
        if matches(original) { return Err(original.clone()); }
    }
    Ok(())
}

/// ExceptionUtils.propagate(t, checkedType), after its checked-type test, folded
/// into typed Result propagation. The predicate runs before the null check.
pub fn propagate_except(original: Option<CallbackFailure>,
    matches: impl FnOnce(&CallbackFailure) -> bool) -> CallbackFailure {
    if let Err(original) = propagate_if(original.as_ref(), matches) { return original; }
    propagate(original)
}

/// ExceptionUtils.getRootCause over the actual immutable owner chain. The returned
/// lease retains that same cause and its supplying owner. No cause graph is copied;
/// an unavailable getter remains a failure, never a successful null cause.
pub fn root_cause(original: &CallbackFailure) -> Result<CallbackFailure, CallbackFailure> {
    let mut current = original.clone();
    while let Some(cause) = get_cause_failure(&current)? { current = cause; }
    Ok(current)
}

/// ExceptionUtils.getCompleteMessage, including null-message StringBuilder text,
/// empty prefixes and isolated UTF-16 surrogates. Each original getter is visited
/// at its original point, before advancing to getCause; no diagnostic toString
/// substitutes for getMessage, and no permanent cache or Throwable is allocated.
pub fn complete_message(prefix: Option<&[u16]>, original: &CallbackFailure)
    -> Result<Vec<u16>, CallbackFailure> {
    fn append(out: &mut Vec<u16>, units: &[u16]) -> Result<(), CallbackFailure> {
        let length = out.len().checked_add(units.len())
            .filter(|length| *length <= i32::MAX as usize).ok_or_else(out_of_memory_failure)?;
        out.try_reserve_exact(length - out.len()).map_err(|_| out_of_memory_failure())?;
        out.extend_from_slice(units);
        Ok(())
    }
    let mut text = Vec::new();
    if let Some(prefix) = prefix { append(&mut text, prefix)?; append(&mut text, &[58, 32])?; }
    let mut current = original.clone();
    loop {
        let readout = borrowed_readout(&current).ok_or_else(|| current.clone())?;
        let root = unsafe { readout.root() }.ok_or_else(|| current.clone())?;
        let description = unsafe { root.description.as_ref() }.ok_or_else(|| current.clone())?;
        let message = description.nullable_message().map_err(|code| {
            if code == 2 { out_of_memory_failure() } else { current.clone() }
        })?;
        append(&mut text, message.unwrap_or(&[110, 117, 108, 108]))?;
        match get_cause_failure(&current)? {
            None => return Ok(text),
            Some(cause) => { append(&mut text, &[58, 32])?; current = cause; }
        }
    }
}
