// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached error construction with the actual retained Native capture.
//! Actual derived declaration and Throwable fields stay in the original CoreOj owner.
use native_throwable_reference_sdk::{ConstructorResult, ThrowableReference};
use native_throwable_print_abi::{BorrowedException, Cause};
use native_throwable_text_abi::{CatchMembership, Description};
use std::ffi::c_void;

extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
    fn native_stack_trace_release(trace: *mut c_void);
}
fn result(data: *mut c_void) -> ConstructorResult {
    ConstructorResult { reference: ThrowableReference { data,
        retain: super::leaf::native_throwable_leaf_retain,
        release: super::leaf::native_throwable_leaf_release,
        readout: if data.is_null() { BorrowedException::UNAVAILABLE } else { super::leaf::readout(data) } },
        failure: std::ptr::null_mut() }
}
unsafe fn allocation_failure() -> ConstructorResult {
    // A failure completion must own the original OOME through the resident guard
    // capsule. It is not a successful Exception/void result with failure=null.
    crate::native_throwable_sdk_owner::adopted_failure(
        crate::native_throwable_sdk_owner::native_out_of_memory_error_sdk_new())
}
/// Original Exception(String) superclass construction, including the calling
/// derived class's immutable declaration fact. No hierarchy registry is created.
/// # Safety
/// Class is the caller's actual UTF-8 checked-Exception declaration, not a catch
/// classification request. Message is nullable and otherwise spans all UTF-16 units.
/// The result transfers one original Throwable reference or owned failure capsule.
// API: C:java.lang.Exception#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_exception_sdk_new_message(message: *const u16, length: usize,
    declared_class: *const u8, declared_class_length: usize) -> ConstructorResult {
    let class = if declared_class.is_null() { "java.lang.Exception" }
        else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(declared_class, declared_class_length)) };
    new_message(message, length, class, true)
}

/// Original base Throwable(String), including its same CoreOj capture/fields.
/// # Safety
/// Non-null message spans length UTF-16 units through this synchronous call.
/// The result transfers its original object or construction failure exactly once.
// API: C:java.lang.Throwable#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_throwable_sdk_new_message(message: *const u16, length: usize)
    -> ConstructorResult {
    new_message(message, length, "java.lang.Throwable", false)
}

unsafe fn new_message(message: *const u16, length: usize, class: &str, exception: bool) -> ConstructorResult {
    new_message_capture(message, length, class, true, exception)
}
unsafe fn new_message_capture(message: *const u16, length: usize, class: &str,
    capture: bool, exception: bool) -> ConstructorResult {
    let mut owned = String::new();
    if owned.try_reserve_exact(class.len()).is_err() { return allocation_failure(); }
    owned.push_str(class);
    let owned = owned.into_boxed_str();
    let trace = if capture { native_stack_trace_capture() } else { std::ptr::null_mut() };
    if capture && trace.is_null() { return allocation_failure(); }
    let message = if message.is_null() { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(message, length)) };
    // Throwable(String) captures before assigning its detail message. A failed
    // message copy releases this constructor's capture before returning failure.
    let membership = match class {
        // The actual derived constructor supplies this immutable declaration. Catch
        // readers never classify an arbitrary error message or opaque Native failure.
        "java.security.NoSuchAlgorithmException" => CatchMembership::NoSuchAlgorithm,
        "org.xmlpull.v1.XmlPullParserException" => CatchMembership::XmlPullParser,
        _ if exception => CatchMembership::Exception,
        _ => CatchMembership::Other,
    };
    let description = Description::declared_utf16(&owned, message)
        .with_catch_membership(membership).with_parcel_exception_code(0);
    if description.code() != 0 {
        drop(description);
        if !trace.is_null() { native_stack_trace_release(trace); }
        return allocation_failure();
    }
    result(super::leaf::create_declared_fields(owned, description, trace))
}

/// Original checked derived Exception whose fillInStackTrace override returns this without
/// capturing (sun.nio.fs.UnixException). No Java reflection or new C boundary is introduced.
/// # Safety
/// declared_class is the caller's actual checked declaration; message borrows its UTF-16.
pub unsafe fn exception_no_capture(message: Option<&[u16]>, declared_class: &str) -> ConstructorResult {
    new_message_capture(message.map_or(std::ptr::null(), <[u16]>::as_ptr),
        message.map_or(0, <[u16]>::len), declared_class, false, true)
}

/// Original Exception(String,Throwable), including the actual checked derived
/// declaration. Message assignment precedes storing the SAME nullable cause;
/// unlike Exception(Throwable), this does not evaluate cause.toString().
/// Direct Rust owner call only; the existing SDK/C constructor is unchanged.
/// # Safety
/// declared_class is the producer's actual checked Exception declaration, not
/// inferred membership; None selects java.lang.Exception. Cause transfers one
/// original owned lease, with resident non-unwinding immutable operations through
/// final release. The caller adopts exactly one ConstructorResult, on either outcome.
pub unsafe fn exception_message_cause(message: Option<&[u16]>,
    declared_class: Option<&str>, cause: Cause) -> ConstructorResult {
    let completion = new_message(message.map_or(std::ptr::null(), <[u16]>::as_ptr),
        message.map_or(0, <[u16]>::len), declared_class.unwrap_or("java.lang.Exception"), true);
    if !completion.failure.is_null() {
        if !cause.context.is_null() {
            cause.release.expect("original checked Exception cause")(cause.context);
        }
        return completion;
    }
    // Transfer this constructor's fresh leaf, not a copy or a second capture.
    let data = super::caused::append_owned_leaf_cause(completion.reference.data, cause);
    let mut operations = completion.reference.readout.operations;
    operations.print_stack = Some(super::caused::native_throwable_caused_print);
    operations.leaf_view = None;
    operations.root_view = Some(super::caused::native_throwable_caused_root_view);
    operations.get_cause = Some(super::caused::native_throwable_caused_get_cause);
    ConstructorResult { reference: ThrowableReference { data,
        retain: super::caused::native_throwable_caused_retain,
        release: super::caused::native_throwable_caused_release,
        readout: BorrowedException { context: data, operations } },
        failure: std::ptr::null_mut() }
}

/// Same original checked constructor, passed as its actual checked Rust function item.
// API: C:java.lang.Exception#<init>(String)
#[cfg(target_os="android")]
pub fn source_exception(message:Option<&[u16]>,class:&str)
    ->Result<native_throwable_reference_sdk::Throwable,native_throwable_reference_sdk::Failure>{
    let (text,length)=message.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    unsafe{native_throwable_reference_sdk::constructor_result(native_exception_sdk_new_message(text,length,class.as_ptr(),class.len()))}
}

/// XmlPullParserException keeps the original inherited construction and print targets.
#[cfg(native_framework_libcore)]
pub(crate) fn xml_exception(message: Option<&[u16]>,
    fields: impl FnOnce() -> Option<super::leaf::XmlParserFields>)
    -> Result<native_throwable_sdk::Throwable, native_handler_runtime::CallbackFailure> {
    let mut result = unsafe { new_message(message.map_or(std::ptr::null(), <[u16]>::as_ptr),
        message.map_or(0, <[u16]>::len), "org.xmlpull.v1.XmlPullParserException", true) };
    if result.failure.is_null() {
        result.reference.readout.operations.print_no_args = Some(super::leaf::native_throwable_leaf_print);
    }
    let base = unsafe { native_throwable_sdk::from_constructor(result) }?;
    if let Some(fields) = fields() {
        // The constructor's new, unpublished leaf owns these derived fields.
        unsafe { super::leaf::set_xml_fields(base.readout().context, fields) };
    }
    Ok(base)
}
