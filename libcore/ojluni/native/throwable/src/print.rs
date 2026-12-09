// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Throwable.java printStackTrace's immutable leaf path for original Thread.start errors.
//! No duplicate stream monitor, error hierarchy, recapture, or local Native frame formatter.
use native_system_output_abi as output;
#[cfg(native_framework_libcore)]
use crate::native_system_output as streams;
#[cfg(not(native_framework_libcore))]
use native_system_output_abi as streams;
use native_throwable_text_abi::{Description, TextResult};
use native_throwable_print_abi::{BorrowedException, PrintStreamOrWriter};
use std::ffi::c_void;
extern "C" {
    fn native_stack_trace_format_frame(trace: *const c_void, index: usize, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> bool;
}
struct Printing {
    description: *const Description,
    trace: *const c_void,
    target: *const PrintStreamOrWriter,
    result: output::CallResult,
    indent: usize,
    // Only Parcel's internal getStackTrace projection collects frame text instead of printing.
    frames: Option<Vec<u16>>,
}
unsafe extern "C" fn describe(raw: *const c_void) -> output::Formatted {
    let text = (*raw.cast::<Description>()).text();
    formatted(text)
}
unsafe fn formatted(text: TextResult) -> output::Formatted {
    native_throwable_print_abi::formatted_text(text)
}
struct OriginalObject {
    root: BorrowedException,
}
unsafe extern "C" fn describe_object(raw: *const c_void) -> output::Formatted {
    let original = &*raw.cast::<OriginalObject>();
    original.root.format_to_string()
}
unsafe extern "C" fn frame(context: *mut c_void, bytes: *const u8, length: usize) {
    let printing = &mut *context.cast::<Printing>();
    let text = match std::str::from_utf8(std::slice::from_raw_parts(bytes, length)) {
        Ok(text) => text,
        Err(_) => {
            printing.result = output::CallResult::FormatCode(output::FormatCode::InvalidNativeText);
            return;
        }
    };
    let mut line = Vec::new();
    if line.try_reserve(text.len().saturating_add(4).saturating_add(printing.indent)).is_err() {
        printing.result = output::CallResult::FormatCode(output::FormatCode::Allocation);
        return;
    }
    line.extend(std::iter::repeat(9).take(printing.indent));
    line.extend("\tat ".encode_utf16());
    line.extend(text.encode_utf16());
    if let Some(frames) = printing.frames.as_mut() {
        if frames.try_reserve(line.len().saturating_add(1)).is_err() {
            printing.result = output::CallResult::FormatCode(output::FormatCode::Allocation);
            return;
        }
        frames.extend_from_slice(&line);
        frames.push(u16::from(b'\n'));
    } else {
        let target = &*printing.target;
        printing.result = (target.text)(target.receiver, line.as_ptr(), line.len());
    }
}
unsafe extern "C" fn print_locked(context: *mut c_void) {
    // No Rust &mut spans the frame callback, which writes this same context's result.
    let printing = context.cast::<Printing>();
    let target = &*(*printing).target;
    (*printing).result = (target.object)(target.receiver, (*printing).description.cast(), describe);
    let mut index = 0;
    loop {
        // The synchronous frame callback writes result through this same raw context.
        if !matches!((*printing).result, output::CallResult::Complete) { break; }
        if !native_stack_trace_format_frame((*printing).trace, index, context, frame) { break; }
        index += 1;
    }
}
// Immutable constructor-only cause path. Compare captured native frame identities, not
// their presentation (which includes indices), stack pointers, or invented Java locations.
unsafe fn same_frame(a: *const c_void, ai: usize, b: *const c_void, bi: usize) -> bool {
    use native_thread_abi::{native_stack_trace_frame, TraceFrame};
    let mut af = std::mem::MaybeUninit::<TraceFrame>::uninit();
    let mut bf = std::mem::MaybeUninit::<TraceFrame>::uninit();
    if !native_stack_trace_frame(a, ai, af.as_mut_ptr()) ||
        !native_stack_trace_frame(b, bi, bf.as_mut_ptr()) { return false; }
    let (a, b) = (af.assume_init(), bf.assume_init());
    unsafe fn equal(a: *const u8, al: usize, b: *const u8, bl: usize) -> bool {
        al == bl && (al == 0 || std::slice::from_raw_parts(a, al) == std::slice::from_raw_parts(b, bl))
    }
    a.pc == b.pc && a.relative_pc == b.relative_pc && a.function_offset == b.function_offset &&
        equal(a.function, a.function_length, b.function, b.function_length) &&
        equal(a.map, a.map_length, b.map, b.map_length)
}
unsafe fn caption(original: &OriginalObject,
    target: &PrintStreamOrWriter, caption: &str, indent: usize, circular: bool)
    -> output::CallResult {
    use output::{CallResult, FormatCode};
    let text = describe_object((original as *const OriginalObject).cast());
    if !matches!(text.code, FormatCode::Complete) { return CallResult::FormatCode(text.code); }
    let mut line = Vec::new();
    let capacity = text.text.length.saturating_add(caption.len()).saturating_add(indent)
        .saturating_add(24);
    let result = if line.try_reserve(capacity).is_err() {
        CallResult::FormatCode(FormatCode::Allocation)
    } else {
        line.extend(std::iter::repeat(9).take(indent));
        line.extend(caption.encode_utf16());
        if circular { line.extend("[CIRCULAR REFERENCE: ".encode_utf16()); }
        if text.text.length != 0 {
            line.extend_from_slice(std::slice::from_raw_parts(text.text.units, text.text.length));
        }
        if circular { line.push(u16::from(b']')); }
        (target.text)(target.receiver, line.as_ptr(), line.len())
    };
    if let Some(release) = text.text.release { release(text.text.context); }
    result
}
unsafe fn segment(view: &native_throwable_print_abi::leaf::View, original: &OriginalObject,
    target: *const PrintStreamOrWriter, label: Option<&str>, enclosing: *const c_void,
    indent: usize) -> output::CallResult {
    use output::{CallResult, FormatCode};
    // Enclosed frames are read before the caption in Throwable.printEnclosedStackTrace.
    let enclosed = label.is_some();
    if enclosed && !view.stack_trace_empty && view.trace.is_null() {
        return CallResult::FormatCode(FormatCode::UnsupportedReadout);
    }
    let mut printing = Printing { description: view.description, trace: view.trace,
        target, result: CallResult::Complete, indent, frames: None };
    let target = &*target;
    let result = if let Some(label) = label {
        caption(original, target, label, indent, false)
    } else { (target.object)(target.receiver, (original as *const OriginalObject).cast(), describe_object) };
    if !matches!(result, CallResult::Complete) { return result; }
    if view.stack_trace_empty { return CallResult::Complete; }
    if view.trace.is_null() { return CallResult::FormatCode(FormatCode::UnsupportedReadout); }
    let info = native_thread_abi::native_stack_trace_info(view.trace);
    let mut common = 0;
    if enclosed && !enclosing.is_null() {
        let outer = native_thread_abi::native_stack_trace_info(enclosing);
        while common < info.count && common < outer.count &&
            same_frame(view.trace, info.count - 1 - common, enclosing, outer.count - 1 - common) {
            common += 1;
        }
    }
    for index in 0..info.count - common {
        if !native_stack_trace_format_frame(view.trace, index, (&mut printing as *mut Printing).cast(), frame) {
            return CallResult::FormatCode(FormatCode::UnsupportedReadout);
        }
        if !matches!(printing.result, CallResult::Complete) { return printing.result; }
    }
    if common != 0 {
        let mut line: Vec<u16> = std::iter::repeat(9).take(indent).collect();
        line.extend(format!("\t... {common} more").encode_utf16());
        let result = (target.text)(target.receiver, line.as_ptr(), line.len());
        if !matches!(result, CallResult::Complete) { return result; }
    }
    // Capture status remains owned by the unwinder; a partial capture is not full readout.
    if info.error != 0 { CallResult::FormatCode(FormatCode::UnsupportedReadout) }
    else { CallResult::Complete }
}
// Original printStackTrace / printEnclosedStackTrace traversal, all under the output lock.
// The shared Throwable fields supply suppression snapshots; business owners supply no printer.
unsafe fn enclosed(root: BorrowedException, target: *const PrintStreamOrWriter,
    label: Option<&str>, enclosing: *const c_void, indent: usize,
    seen: &mut std::collections::HashSet<*const c_void>) -> output::CallResult {
    use output::{CallResult, FormatCode};
    let Some(view) = root.root() else { return CallResult::FormatCode(FormatCode::UnsupportedReadout); };
    let original = OriginalObject { root };
    if !seen.insert(view.shared_root) {
        return caption(&original, &*target, label.unwrap_or(""), indent, true);
    }
    let result = segment(&view, &original, target, label, enclosing, indent);
    if !matches!(result, CallResult::Complete) { return result; }
    // Empty Java enclosing trace has zero common frames even if backtrace is retained.
    let enclosing = if view.stack_trace_empty { std::ptr::null() } else { view.trace };
    for failure in super::leaf::suppressed(view.shared_root) {
        let result = enclosed(failure.0.readout, target, Some("Suppressed: "), enclosing,
            indent + 1, seen);
        if !matches!(result, CallResult::Complete) { return result; }
    }
    match root.cause() {
        Ok(Some(cause)) => enclosed(cause, target, Some("Caused by: "), enclosing, indent, seen),
        Ok(None) => CallResult::Complete,
        Err(code) => CallResult::FormatCode(code),
    }
}
pub(super) unsafe fn graph(root: BorrowedException, target: *const PrintStreamOrWriter)
    -> output::CallResult {
    with_locked_target(&*target, || enclosed(root, target, None, std::ptr::null(), 0,
        &mut std::collections::HashSet::new())).unwrap_or_else(|failure| failure)
}

/// Borrows the actual output monitor while running the original synchronous print body.
///
/// # Safety
/// The target is retained, its lock callback invokes the body synchronously without unwind,
/// and the supplied body also never unwinds across the callback boundary.
#[allow(clippy::result_large_err)]
pub(crate) unsafe fn with_locked_target<F, R>(target: &PrintStreamOrWriter, call: F)
    -> Result<R, output::CallResult>
where F: FnOnce() -> R {
    struct Locked<F, R> { body: Option<F>, result: Option<R> }
    unsafe extern "C" fn locked<F: FnOnce() -> R, R>(raw: *mut c_void) {
        let state = &mut *raw.cast::<Locked<F, R>>();
        state.result = Some(state.body.take().expect("one print body invocation")());
    }
    let mut state = Locked { body: Some(call), result: None };
    match (target.with_lock)(target.receiver, (&mut state as *mut Locked<F, R>).cast(), locked::<F, R>) {
        output::CallResult::Complete => Ok(state.result.expect("locked print body ran")),
        failure => Err(failure),
    }
}
/// Parcel.writeStackTrace's first five actual captured frames, without cause/suppressed text.
/// # Safety
/// The caller retains the original exception and its captured trace through this synchronous
/// read. Native frame names come only from the existing capture's mature formatter.
#[allow(clippy::result_large_err)] // Keep the existing owned print failure, not a new carrier.
pub unsafe fn exception_stack_trace_prefix(root: BorrowedException)
    -> Result<Vec<u16>, output::CallResult> {
    use output::{CallResult, FormatCode};
    let view = root.root().ok_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))?;
    if view.stack_trace_empty { return Ok(Vec::new()); }
    if view.trace.is_null() {
        return Err(CallResult::FormatCode(FormatCode::UnsupportedReadout));
    }
    let info = native_thread_abi::native_stack_trace_info(view.trace);
    let mut printing = Printing { description: view.description, trace: view.trace,
        target: std::ptr::null(), result: CallResult::Complete, indent: 0,
        frames: Some(Vec::new()) };
    for index in 0..info.count.min(5) {
        if !native_stack_trace_format_frame(view.trace, index,
            (&mut printing as *mut Printing).cast(), frame) {
            return Err(CallResult::FormatCode(FormatCode::UnsupportedReadout));
        }
        if !matches!(printing.result, CallResult::Complete) { return Err(printing.result); }
    }
    if info.error != 0 {
        return Err(CallResult::FormatCode(FormatCode::UnsupportedReadout));
    }
    Ok(printing.frames.expect("Parcel frame collector remains present"))
}
/// Prints the original receiver's virtual toString, shared capture, suppression and cause.
/// # Safety
/// root and all reached readout operations remain live through this synchronous call; its
/// root view identifies the actual Throwable fields. In Framework, a null target
/// selects the original no-argument overload's System.err field read.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_print_exception(root: BorrowedException,
    target: *const PrintStreamOrWriter) -> output::CallResult {
    #[cfg(native_framework_libcore)]
    if target.is_null() {
        let stream = streams::OutputLease::acquire(true);
        let target = native_throwable_print_stream_target(stream.as_raw());
        return unsafe { graph(root, &target) };
    }
    graph(root, target)
}
/// Prints the actual Native diagnostic and original capture, without a Java
/// Throwable, readout, constructor, class relation or fabricated frame view.
///
/// # Safety
/// Description and any nonnull trace are the same producer's live immutable
/// values through RETURN; target obeys PrintStreamOrWriter's synchronous
/// lifetime/locking contract. The record has no cause/suppressed/custom getter
/// steps. Partial Native unwind status stays at its owner, not labelled complete.
pub unsafe fn print_native(description: &Description, trace: *const c_void,
    target: &PrintStreamOrWriter) -> output::CallResult {
    let mut printing = Printing { description, trace, target, result: output::CallResult::Complete,
        indent: 0, frames: None };
    match (target.with_lock)(target.receiver, (&mut printing as *mut Printing).cast(), print_locked) {
        output::CallResult::Complete => printing.result,
        failure => failure,
    }
}

/// Prints a Native primary record and its same borrowed cause in the original
/// whole-print lock. No Throwable object or root is created for either record.
/// Canonical causes keep the original enclosed-graph formatter. A Native-only
/// printer follows an explicit cause heading; an opaque description instead
/// states that no Native stack was supplied.
///
/// # Safety
/// The actual immutable description, successful Native capture, complete cause
/// lease and target remain live until RETURN. Cause ownership payload and
/// readout context may differ; each operation uses only its paired context.
/// Callbacks are synchronous/non-unwinding and obey the target's original
/// reentrant whole-print locking contract. This does not consume the cause.
pub unsafe fn print_native_with_cause(description: &Description, trace: *const c_void,
    cause: &native_throwable_print_abi::Cause, target: &PrintStreamOrWriter)
    -> output::CallResult {
    struct State {
        primary: Printing,
        cause: *const native_throwable_print_abi::Cause,
    }
    unsafe fn print_cause(cause: &native_throwable_print_abi::Cause,
        trace: *const c_void, target: &PrintStreamOrWriter) -> output::CallResult {
        use output::CallResult;
        if cause.context.is_null() { return CallResult::Complete; }
        if cause.readout.root().is_some() {
            return enclosed(cause.readout, target, Some("Caused by: "), trace, 0,
                &mut std::collections::HashSet::new());
        }
        let printer = cause.print_stack.map(|print| (print, cause.context.cast_const()))
            .or_else(|| if cause.readout.context.is_null() { None } else {
                cause.readout.operations.print_stack.map(|print| (print, cause.readout.context))
            });
        if let Some((print, context)) = printer {
            let heading = (*b"Caused by:").map(u16::from);
            let result = (target.text)(target.receiver, heading.as_ptr(), heading.len());
            return match result {
                CallResult::Complete => print(context, target),
                failure => failure,
            };
        }
        // Only this producer's actual description is projected. UNAVAILABLE
        // supplies no class, capture, catch membership or invented root.
        let original = if !cause.readout.context.is_null()
            && cause.readout.operations.describe.is_some() {
            cause.readout
        } else {
            let mut readout = BorrowedException::UNAVAILABLE;
            readout.context = cause.context.cast_const();
            readout.operations.describe = cause.describe;
            readout
        };
        let result = caption(&OriginalObject { root: original }, target,
            "Caused by: ", 0, false);
        if !matches!(result, CallResult::Complete) { return result; }
        let unavailable = (*b"\t[Native stack unavailable]").map(u16::from);
        (target.text)(target.receiver, unavailable.as_ptr(), unavailable.len())
    }
    unsafe extern "C" fn locked(raw: *mut c_void) {
        let state = raw.cast::<State>();
        print_locked(std::ptr::addr_of_mut!((*state).primary).cast());
        if !matches!((*state).primary.result, output::CallResult::Complete) { return; }
        let trace = (*state).primary.trace;
        if native_thread_abi::native_stack_trace_info(trace).error != 0 {
            (*state).primary.result = output::CallResult::FormatCode(
                output::FormatCode::UnsupportedReadout);
            return;
        }
        (*state).primary.result = print_cause(&*(*state).cause, trace, &*(*state).primary.target);
    }
    if trace.is_null() {
        return output::CallResult::FormatCode(output::FormatCode::Allocation);
    }
    let mut state = State { primary: Printing { description, trace, target,
        result: output::CallResult::Complete, indent: 0, frames: None }, cause };
    match (target.with_lock)(target.receiver, (&mut state as *mut State).cast(), locked) {
        output::CallResult::Complete => state.primary.result,
        failure => failure,
    }
}

/// Existing language-boundary entry over the same Native printing body.
/// # Safety
/// Pointers are valid for print_native's complete synchronous lifetime contract.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_print_native_leaf(description: *const Description,
    trace: *const c_void, target: *const PrintStreamOrWriter) -> output::CallResult {
    print_native(&*description, trace, &*target)
}

unsafe extern "C" fn stream_object(stream: *const c_void, object: *const c_void,
    format: output::Format) -> output::CallResult {
    streams::native_system_output_object(stream, object, format, true)
}
unsafe extern "C" fn stream_text(stream: *const c_void, units: *const u16,
    length: usize) -> output::CallResult {
    streams::native_system_output_text(stream, units, length, true)
}
/// # Safety
/// stream is null or a live System output reference retained through the target's use.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_throwable_print_stream_target(stream: *const c_void)
    -> PrintStreamOrWriter {
    PrintStreamOrWriter { receiver: stream, with_lock: streams::native_system_output_with_lock,
        object: stream_object, text: stream_text }
}
