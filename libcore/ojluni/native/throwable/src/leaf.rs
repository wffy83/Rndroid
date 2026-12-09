// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Throwable's retained message/backtrace and the reached setStackTrace(empty) field. Producers
//! choose the actual error type/message and capture at their real throw site; those shared
//! fields and their operations live here, not in a producer-specific imitation of Throwable.
//! The reached TWR close path appends suppression here, not in a business-owner error model.
//! No arbitrary initCause graph or diagnostic source-location mapping is implied.
#![allow(missing_docs)]
use native_throwable_text_abi::{Description, Text};
use native_throwable_print_abi::{leaf::View, BorrowedException, Cause, CallResult,
    LocalExceptionReadout, PrintStreamOrWriter};
use std::{ffi::c_void, sync::{Arc, Mutex}};
extern "C" { fn native_stack_trace_release(trace: *mut c_void); }
extern "C" {
    fn native_stack_trace_format_frame(trace: *const c_void, index: usize, context: *mut c_void,
        emit: Text) -> bool;
}
struct Leaf {
    description: Description,
    // Original Throwable object field monitor, shared by suppression and setStackTrace.
    fields: Mutex<Fields>,
    // The actual derived declaration, copied in CoreOj, not an APP field owner.
    _declared_class: Option<Box<str>>,
}
/// Immutable fields declared by XmlPullParserException, owned by that exception.
#[cfg(native_framework_libcore)]
pub(crate) struct XmlParserFields {
    pub(crate) detail: Option<native_handler_runtime::CallbackFailure>,
    pub(crate) row: i32,
    pub(crate) column: i32,
}

struct Fields {
    // Immutable Native capture from the actual failure site. Reading it never
    // materializes a Java frame array or changes the diagnostic source.
    backtrace: Option<Arc<Trace>>,
    suppressed: Option<Vec<Arc<Suppressed>>>,
    // Intentionally suppressed diagnostic frames, distinct from an unavailable capture.
    stack_trace_empty: bool,
    writable_stack_trace: bool,
    // WindowLeaked selects its recorded allocation-site Native capture. This
    // independently retains the frames, not the source error/cause graph.
    stack_trace_override: Option<Arc<Trace>>,
    stack_trace_override_active: bool,
    #[cfg(native_framework_libcore)]
    xml: Option<Box<XmlParserFields>>,
}
impl Fields {
    fn selected_trace(&self) -> &Option<Arc<Trace>> {
        if self.stack_trace_override_active { &self.stack_trace_override } else { &self.backtrace }
    }
}

pub(super) struct Trace(pub(super) *mut c_void);
unsafe impl Send for Trace {}
unsafe impl Sync for Trace {}
impl Drop for Trace {
    fn drop(&mut self) { unsafe { native_stack_trace_release(self.0); } }
}
pub(super) struct Suppressed(pub(super) Cause);
unsafe impl Send for Suppressed {}
unsafe impl Sync for Suppressed {}
impl Drop for Suppressed {
    fn drop(&mut self) { unsafe {
        self.0.release.expect("retained original close failure")(self.0.context);
    } }
}
// Description and captured backtrace are immutable; Throwable fields share their monitor.
// NativeTrace exposes immutable saved frame text and retains it through the output callback.
unsafe impl Send for Leaf {}
unsafe impl Sync for Leaf {}
/// # Safety
/// Consumes the original description and nullable owned capture; no VM/source-frame mapping.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_create(description: Description, trace: *mut c_void)
    -> *mut c_void {
    create_fields(description,trace,true,true,None)
}
/// The original Throwable(message, null, false, false) field construction used by
/// Parcel's RemoteException stack cause. No fillInStackTrace/capture is performed.
/// # Safety
/// Transfers the concrete constructor's description; the returned reference is owned.
pub unsafe fn create_immutable_fields(description: Description) -> *mut c_void {
    create_fields(description,std::ptr::null_mut(),false,false,None)
}
// Original Exception(String) superclass fields for one actual derived declaration.
pub(super) unsafe fn create_declared_fields(class: Box<str>, description: Description,
    trace: *mut c_void) -> *mut c_void {
    create_fields(description,trace,true,true,Some(class))
}
// Shared original Throwable constructor fields. Suppression and writable-stack
// options are independent, including the two mixed combinations used by Android.
pub(super) unsafe fn create_fields(description:Description,trace:*mut c_void,
    suppression:bool,writable:bool,class:Option<Box<str>>)->*mut c_void{
    let trace = (!trace.is_null()).then(|| Arc::new(Trace(trace)));
    Arc::into_raw(Arc::new(Leaf { description,
        fields: Mutex::new(Fields { backtrace: trace, suppressed: suppression.then(Vec::new),
            stack_trace_empty:!writable,writable_stack_trace:writable,stack_trace_override:None,
            stack_trace_override_active:false,
            #[cfg(native_framework_libcore)]
            xml:None }),
        _declared_class:class })).cast_mut().cast()
}
/// Initializes the declared XML fields after superclass construction.
#[cfg(native_framework_libcore)]
pub(super) unsafe fn set_xml_fields(raw: *const c_void, fields: XmlParserFields) {
    let leaf = &*raw.cast::<Leaf>();
    leaf.fields.lock().unwrap().xml = Some(Box::new(fields));
}

/// Borrows metadata from a retained XmlPullParserException created by the same leaf constructor.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn xml_location(raw: *const c_void) -> (i32, i32) {
    let leaf = &*raw.cast::<Leaf>();
    leaf.fields.lock().unwrap().xml.as_ref().map_or((-1, -1), |fields| (fields.row, fields.column))
}

/// Returns an independent lease of getDetail without making it Throwable.cause.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn xml_detail(raw: *const c_void) -> Option<native_handler_runtime::CallbackFailure> {
    let leaf = &*raw.cast::<Leaf>();
    leaf.fields.lock().unwrap().xml.as_ref().and_then(|fields| fields.detail.clone())
}

/// # Safety
/// raw is an existing live leaf; acquire one independent strong reference.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_retain(raw: *mut c_void) {
    Arc::increment_strong_count(raw.cast::<Leaf>());
}
/// # Safety
/// Consume one owned reference; all borrowed views are protected by another live reference.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_release(raw: *mut c_void) {
    drop(Arc::from_raw(raw.cast::<Leaf>()));
}
/// # Safety
/// Borrow a live leaf. Neither view field transfers ownership or outlives that retained leaf.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_view(raw: *const c_void) -> View {
    let leaf = &*raw.cast::<Leaf>();
    let fields = leaf.fields.lock().unwrap();
    let trace = fields.selected_trace()
        .as_ref().map_or(std::ptr::null(), |trace| trace.0.cast_const());
    View { description: &leaf.description, trace, shared_root: raw,
        format_receiver:raw,to_string:None,
        stack_trace_empty: fields.stack_trace_empty }
}

/// Selects the allocation-site Native capture for a newly-created WindowLeaked.
/// The destination independently retains immutable frames, not the source
/// error's mutable diagnostic fields. Its original failure-site capture stays
/// available to the existing native dump path.
/// # Safety
/// Both roots are actual shared Leaf fields. Destination is fresh/unpublished
/// and writable; no prior print/readout or later nonempty setter can overlap
/// this admitted original construction-to-log operation.
pub(super) unsafe fn copy_stack_trace_fresh(destination: *const c_void, source: *const c_void) {
    let source = &*source.cast::<Leaf>();
    let (trace, empty) = {
        let fields = source.fields.lock().unwrap();
        (fields.selected_trace().clone(), fields.stack_trace_empty)
    };
    let destination = &*destination.cast::<Leaf>();
    let retired = {
        let mut fields = destination.fields.lock().unwrap();
        if !fields.writable_stack_trace { return; }
        fields.stack_trace_empty = empty;
        fields.stack_trace_override_active = true;
        std::mem::replace(&mut fields.stack_trace_override, trace)
    };
    drop(retired);
}
/// # Safety
/// Same admitted TWR ownership contract as the ABI: live shared root, distinct non-null
/// close failure, immutable readout and no ownership cycle. Transfers one reference.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_suppress_close(raw: *const c_void, failure: Cause) {
    let failure = Arc::new(Suppressed(failure));
    {
        let mut fields = (*raw.cast::<Leaf>()).fields.lock().unwrap();
        if let Some(suppressed) = fields.suppressed.as_mut() {
            suppressed.push(Arc::clone(&failure));
        }
    }
    // A suppression-disabled constructor ignores the valid close failure. Its
    // transferred reference is released outside the original Throwable monitor.
    drop(failure);
}
/// Suppresses frames in this fresh error's diagnostic output. No frame array is
/// allocated or copied; the actual capture remains owned for native reporting.
/// # Safety
/// raw is the same live View.shared_root of a fresh writable shared Throwable constructor.
/// Its owning exception remains retained through this synchronous call. Immutable-stack and
/// non-empty/null-array callers are not admitted by this narrow original-consumer operation.
// API: M:java.lang.Throwable#setStackTrace(StackTraceElement[])
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_set_empty_stack_trace(raw: *const c_void) {
    let mut fields = (*raw.cast::<Leaf>()).fields.lock().unwrap();
    if fields.writable_stack_trace { fields.stack_trace_empty = true; }
}
// getSuppressed snapshot: retain while locked, then invoke no callbacks under that lock.
pub(super) unsafe fn suppressed(raw: *const c_void) -> Vec<Arc<Suppressed>> {
    (*raw.cast::<Leaf>()).fields.lock().unwrap().suppressed.clone().unwrap_or_default()
}
// Original public getSuppressed's array allocation is fallible. Only immutable references
// are retained under the same field monitor; no description/CF/drop callback executes there.
pub(super) unsafe fn try_suppressed(raw: *const c_void)
    -> Result<Vec<Arc<Suppressed>>, std::collections::TryReserveError> {
    let fields = (*raw.cast::<Leaf>()).fields.lock().unwrap();
    let mut result = Vec::new();
    if let Some(values) = fields.suppressed.as_ref() {
        result.try_reserve_exact(values.len())?;
        result.extend(values.iter().cloned());
    }
    Ok(result)
}
pub(super) fn readout(raw: *const c_void) -> BorrowedException {
    BorrowedException { context: raw, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(native_throwable_leaf_print),
        leaf_view: Some(native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: false,
    } }
}
/// # Safety
/// Live original leaf and synchronous borrowed print target, following PrintStreamOrWriter.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_print(raw: *const c_void,
    target: *const PrintStreamOrWriter) -> CallResult {
    #[cfg(native_framework_libcore)]
    if target.is_null() {
        let leaf = &*raw.cast::<Leaf>();
        let message = leaf.description.nullable_message().expect("constructed XML exception");
        return crate::native_core_oj::native_core_libart::native_xml_pull_parser_exception::print_on_system_err(
            readout(raw), message, xml_detail(raw).as_ref());
    }
    super::print::graph(readout(raw), target)
}
/// # Safety
/// The original creator guarantees a complete description with a UTF-8-origin message (or
/// null); emit/context accept synchronous borrowed UTF-8 and cannot unwind. General raw
/// UTF-16 producers must use the print capability instead of installing this UTF-8 describer.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_describe_utf8(raw: *const c_void, context: *mut c_void,
    emit: Text) {
    let description = &(*raw.cast::<Leaf>()).description;
    let class = description.class_name().expect("original complete leaf description");
    emit(context, class.as_ptr(), class.len());
    if let Some(message) = description.message() {
        emit(context, b": ".as_ptr(), 2);
        for scalar in char::decode_utf16(message.iter().copied()) {
            let scalar = scalar.expect("original creator's UTF-8 message");
            let mut bytes = [0; 4];
            let text = scalar.encode_utf8(&mut bytes);
            emit(context, text.as_ptr(), text.len());
        }
    }
}

/// # Safety
/// Same live, complete UTF-8-origin leaf contract as describe_utf8. The synchronous sink
/// cannot unwind. Native frame text is original retained capture, not guessed Java locations.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_leaf_dump_native_utf8(raw: *const c_void,
    context: *mut c_void, emit: Text) {
    let leaf = &*raw.cast::<Leaf>();
    native_throwable_leaf_describe_utf8(raw, context, emit);
    // mirror::Throwable::Dump always includes the colon, including a null detailMessage.
    if leaf.description.message().is_none() { emit(context, b": ".as_ptr(), 2); }
    emit(context, b"\n".as_ptr(), 1);
    let (trace, empty) = {
        let fields = leaf.fields.lock().unwrap();
        // ART Throwable::Dump prefers the internal backtrace, then the actual
        // materialized stack array. Keep its lease through formatting/callbacks.
        let trace = if fields.backtrace.is_some() { fields.backtrace.clone() }
            else if fields.stack_trace_empty { None }
            else { fields.stack_trace_override.clone() };
        (trace, fields.stack_trace_empty)
    };
    if trace.is_none() {
        // ART Dump prefers retained internal backtrace. Only its absent-state fallback
        // reads Java stackTrace, where explicit [] differs from unavailable capture.
        let text: &[u8] = if empty { b"(Throwable with empty stack trace)\n" }
            else { b"(Throwable with no stack trace)\n" };
        emit(context, text.as_ptr(), text.len());
        return;
    }
    struct Sink { context: *mut c_void, emit: Text }
    unsafe extern "C" fn frame(raw: *mut c_void, bytes: *const u8, length: usize) {
        let sink = &*raw.cast::<Sink>();
        (sink.emit)(sink.context, b"  at ".as_ptr(), 5);
        (sink.emit)(sink.context, bytes, length);
        (sink.emit)(sink.context, b"\n".as_ptr(), 1);
    }
    let mut sink = Sink { context, emit };
    let mut index = 0;
    while native_stack_trace_format_frame(trace.as_ref().expect("original retained capture").0,
        index, (&mut sink as *mut Sink).cast(), frame) {
        index += 1;
    }
    // Formatter failure/partial capture must not be relabelled as an empty Java stack.
}
