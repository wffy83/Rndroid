// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure references and completions from the original core-oj Throwable producer.
//! No Handler, Framework failure representation or exception state lives in this SDK.
use native_block_guard_abi as guard;
use native_throwable_print_abi::{BorrowedException, Cause};
use std::{ffi::c_void, fmt};

/// One producer-owned original Throwable or failed-construction completion reference.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ThrowableReference {
    /// Opaque producer object; on failure this owns the resident completion capsule.
    pub data: *mut c_void,
    /// Retains that same object or completion.
    pub retain: unsafe extern "C" fn(*mut c_void),
    /// Releases one reference in its allocating producer.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Original borrowed class, message, cause and printing capabilities.
    pub readout: BorrowedException,
}
/// The existing constructor layout, also used by the void addSuppressed completion.
#[repr(C)]
pub struct ConstructorResult {
    /// Success owns the constructed Throwable; failure owns the completion capsule.
    /// A successful void operation has no object and its data is null.
    pub reference: ThrowableReference,
    /// Null is success. Otherwise this borrows a producer-resident repr(C) guard::Failure
    /// view protected by reference. It is not a Runtime handle. Never destroy the borrowed
    /// view's payload separately: releasing reference releases that payload exactly once.
    pub failure: *mut c_void,
}
/// An owned original Throwable reference, without a Framework CallbackFailure conversion.
pub struct Throwable(ThrowableReference);
unsafe impl Send for Throwable {}
unsafe impl Sync for Throwable {}
impl Throwable {
    /// Adopts one original constructor-issued object reference.
    /// # Safety
    /// The non-null object and all resident operations are valid until final release.
    pub unsafe fn from_reference(reference: ThrowableReference) -> Self { Self(reference) }
    /// Borrows the same original object while this reference remains retained.
    pub fn readout(&self) -> BorrowedException { self.0.readout }
    /// Transfers one original cause reference, retaining its actual readout context.
    pub fn into_cause(self) -> Cause {
        let readout = self.readout();
        Cause { context: Box::into_raw(Box::new(self)).cast(), release: Some(release_throwable),
            describe: Some(describe_throwable), print_stack: None, readout }
    }
    /// Transfers the same object through the existing policy/failure reference contract.
    pub fn into_original(self) -> guard::Failure {
        let cause = self.into_cause();
        let runtime_exception = if cause.readout.context.is_null() { 0 }
            else if cause.readout.operations.runtime_exception { 1 } else { 2 };
        guard::Failure { payload: cause.context, destroy: cause.release, describe: cause.describe,
            runtime_exception, readout: unsafe { (&(*cause.context.cast::<Self>()).0.readout
                as *const BorrowedException).cast() } }
    }
}
impl Clone for Throwable {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) }
}
impl Drop for Throwable {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
}
impl fmt::Display for Throwable {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(view) = (unsafe { self.0.readout.root() }) else {
            return output.write_str("Native Throwable readout unavailable");
        };
        let description = unsafe { &*view.description };
        let Some(class) = description.class_name() else {
            return write!(output, "Native Throwable description failed: {}", description.code());
        };
        output.write_str(class)?;
        if let Some(message) = description.message() {
            output.write_str(": ")?;
            output.write_str(&String::from_utf16_lossy(message))?;
        }
        Ok(())
    }
}
impl fmt::Debug for Throwable {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, output) }
}
impl std::error::Error for Throwable {}

/// An owned producer completion, protecting its borrowed guard view and original context.
/// An unavailable readout stays unknown; this SDK never guesses a class from diagnostics.
pub struct Failure { reference: ThrowableReference, original: *const guard::Failure }
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}
impl Failure {
    fn original(&self) -> &guard::Failure { unsafe { &*self.original } }
    /// Borrows the actual failure object's producer-issued metadata.
    pub fn readout(&self) -> BorrowedException { self.reference.readout }
    /// Retains the producer's actual failure object and readout, not a new
    /// Throwable or a class inferred from its diagnostic. This is used when
    /// a CoreOj completion stores a failed constructor's original exception.
    pub fn retained_throwable(&self) -> Throwable {
        unsafe { (self.reference.retain)(self.reference.data); }
        unsafe { Throwable::from_reference(self.reference) }
    }
    /// Transfers this capsule lease through the same guard failure contract.
    pub fn into_original(self) -> guard::Failure {
        let runtime_exception = self.original().runtime_exception;
        let describe = self.original().describe.map(|_| describe_failure as _);
        let payload = Box::into_raw(Box::new(self));
        guard::Failure { payload: payload.cast(), destroy: Some(release_failure), describe,
            runtime_exception, readout: unsafe { (&(*payload).reference.readout
                as *const BorrowedException).cast() } }
    }
    /// Transfers one failure lease as a cause without replacing its original object.
    pub fn into_cause(self) -> Cause {
        let readout = self.readout();
        let original = self.into_original();
        Cause { context: original.payload, release: original.destroy, describe: original.describe,
            print_stack: None, readout }
    }
}
impl Drop for Failure {
    fn drop(&mut self) { unsafe { (self.reference.release)(self.reference.data) }; }
}
impl fmt::Display for Failure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(describe) = self.original().describe else {
            return output.write_str("Original Throwable completion diagnostic unavailable");
        };
        let mut bytes = Vec::<u8>::new();
        unsafe { describe(self.original().payload, (&mut bytes as *mut Vec<u8>).cast(), receive_text) };
        output.write_str(std::str::from_utf8(&bytes).expect("producer completion diagnostic is UTF-8"))
    }
}
impl fmt::Debug for Failure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, output) }
}
impl std::error::Error for Failure {}

// These resident operations release/read the selected APIs' returned references, not new APIs.
// API: C:java.lang.IllegalArgumentException#<init>(String), C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn release_throwable(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Throwable>()));
}
// API: C:java.lang.IllegalArgumentException#<init>(String), C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn describe_throwable(context: *const c_void, output: *mut c_void, receive: guard::Text) {
    let text = (*context.cast::<Throwable>()).to_string();
    receive(output, text.as_ptr(), text.len());
}
// API: C:java.lang.IllegalArgumentException#<init>(String), C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn release_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Failure>()));
}
// API: C:java.lang.IllegalArgumentException#<init>(String), C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn describe_failure(context: *const c_void, output: *mut c_void, receive: guard::Text) {
    let failure = (*context.cast::<Failure>()).original();
    failure.describe.expect("original completion describer")(failure.payload, output, receive);
}
// API: C:java.lang.IllegalArgumentException#<init>(String), C:java.lang.NullPointerException#<init>(), C:java.lang.OutOfMemoryError#<init>(), M:java.lang.Throwable#addSuppressed(Throwable)
unsafe extern "C" fn receive_text(context: *mut c_void, text: *const u8, length: usize) {
    if length != 0 {
        (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text, length));
    }
}

/// Adopts a constructor's actual object or independently owned construction failure.
/// # Safety
/// Result is producer-issued and unconsumed; failure borrows the resident guard view, protected
/// by reference. This is a constructor completion, not a successful void operation.
pub unsafe fn constructor_result(result: ConstructorResult) -> Result<Throwable, Failure> {
    if result.failure.is_null() { Ok(Throwable::from_reference(result.reference)) }
    else { Err(Failure { reference: result.reference, original: result.failure.cast() }) }
}
/// Adopts a void API completion without inventing an object for null success data.
/// # Safety
/// Result is producer-issued and unconsumed; failure borrows the resident guard view,
/// protected by its owned reference. A success has no owned object.
pub unsafe fn completion_result(result: ConstructorResult) -> Result<(), Failure> {
    if result.failure.is_null() { Ok(()) }
    else { Err(Failure { reference: result.reference, original: result.failure.cast() }) }
}
extern "C" {
    fn native_file_not_found_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_null_pointer_exception_sdk_new() -> ConstructorResult;
    fn native_null_pointer_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_class_cast_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_missing_resource_exception_sdk_new(message: *const u16, message_length: usize,
        class_name: *const u16, class_name_length: usize, key: *const u16, key_length: usize) -> ConstructorResult;
    fn native_array_index_out_of_bounds_exception_sdk_new_index(index: i32) -> ConstructorResult;
    fn native_string_index_out_of_bounds_exception_sdk_new_index(index: i32) -> ConstructorResult;
    fn native_out_of_memory_error_sdk_new() -> ConstructorResult;
    fn native_illegal_argument_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_io_exception_sdk_new_message_cause(message: *const u16, length: usize,
        cause: Cause) -> ConstructorResult;
    fn native_sync_failed_exception_sdk_new_message(message: *const u16, length: usize) -> ConstructorResult;
    fn native_throwable_sdk_add_suppressed(primary: BorrowedException, suppressed: Cause) -> ConstructorResult;
}
/// Original FileNotFoundException(String), with the actual constructor completion.
pub fn file_not_found_message(message: Option<&[u16]>) -> Result<Throwable, Failure> {
    let (message, length) = message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    unsafe { constructor_result(native_file_not_found_exception_sdk_new_message(message, length)) }
}
/// Original IOException(String,Throwable), retaining the supplied original cause.
pub fn io_message_cause(message: Option<&[u16]>, cause: Cause) -> Result<Throwable, Failure> {
    let (message, length) = message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    unsafe { constructor_result(native_io_exception_sdk_new_message_cause(message, length, cause)) }
}
/// Original SyncFailedException(String), retaining the actual constructor completion.
pub fn sync_failed_message(message: Option<&[u16]>) -> Result<Throwable, Failure> {
    let (message, length) = message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    unsafe { constructor_result(native_sync_failed_exception_sdk_new_message(message, length)) }
}
/// Original NullPointerException at the caller's actual dereference point.
pub fn null_pointer() -> Result<Throwable, Failure> {
    unsafe { constructor_result(native_null_pointer_exception_sdk_new()) }
}
/// Original NullPointerException(String), retaining nullable and exact UTF-16 message units.
pub fn null_pointer_message(message: Option<&[u16]>) -> Result<Throwable, Failure> {
    let (message, length) = message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    unsafe { constructor_result(native_null_pointer_exception_sdk_new_message(message, length)) }
}
/// Original ClassCastException(String) at the caller's actual failed cast.
pub fn class_cast_message(message: Option<&[u16]>) -> Result<Throwable, Failure> {
    let (message, length) = message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    unsafe { constructor_result(native_class_cast_exception_sdk_new_message(message, length)) }
}
/// Original MissingResourceException fields, preserving null, empty and all UTF-16 units.
pub fn missing_resource(message: Option<&[u16]>, class_name: Option<&[u16]>, key: Option<&[u16]>)
    -> Result<Throwable, Failure> {
    let span = |value: Option<&[u16]>| value.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    let (message, message_length) = span(message);
    let (class_name, class_name_length) = span(class_name);
    let (key, key_length) = span(key);
    unsafe { constructor_result(native_missing_resource_exception_sdk_new(message, message_length,
        class_name, class_name_length, key, key_length)) }
}
/// Original ArrayIndexOutOfBoundsException(int), including the unlocalized signed index.
pub fn array_index_out_of_bounds(index: i32) -> Result<Throwable, Failure> {
    unsafe { constructor_result(native_array_index_out_of_bounds_exception_sdk_new_index(index)) }
}
/// Original StringIndexOutOfBoundsException(int), including the unlocalized signed index.
pub fn string_index_out_of_bounds(index: i32) -> Result<Throwable, Failure> {
    unsafe { constructor_result(native_string_index_out_of_bounds_exception_sdk_new_index(index)) }
}
/// Original OutOfMemoryError at the caller's explicit allocation failure point.
pub fn out_of_memory() -> Result<Throwable, Failure> {
    unsafe { constructor_result(native_out_of_memory_error_sdk_new()) }
}
/// Original IllegalArgumentException(String), preserving null, empty and all UTF-16 units.
pub fn illegal_argument_message(message: Option<&[u16]>) -> Result<Throwable, Failure> {
    let (message, length) = message.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    unsafe { constructor_result(native_illegal_argument_exception_sdk_new_message(message, length)) }
}

/// Original IAE(String) superclass of this actual declaration. It preserves
/// the same Throwable reference and inherited IllegalArgument catch fact.
pub fn illegal_argument_declared_message(class:&str,message:Option<&[u16]>)->Result<Throwable,Failure>{
    extern "C"{fn native_illegal_argument_exception_sdk_new_declared_message(class:*const u8,
        class_length:usize,message:*const u16,length:usize)->ConstructorResult;}
    let (message,length)=message.map_or((std::ptr::null(),0),|value|(value.as_ptr(),value.len()));
    unsafe{constructor_result(native_illegal_argument_exception_sdk_new_declared_message(
        class.as_ptr(),class.len(),message,length))}
}
/// Mutates the same primary's original suppression state and preserves operation failure.
/// # Safety
/// Primary remains retained through the synchronous call; suppressed transfers one resident
/// cause lease. Its actual context/operations stay protected until original final release.
pub unsafe fn add_suppressed(primary: BorrowedException, suppressed: Cause) -> Result<(), Failure> {
    let result = native_throwable_sdk_add_suppressed(primary, suppressed);
    if result.failure.is_null() { Ok(()) }
    else { Err(Failure { reference: result.reference, original: result.failure.cast() }) }
}
