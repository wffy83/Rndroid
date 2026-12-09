/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2019, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

//! Stateless lifetime client for original Thread identity, interruptible sleep and join.
#![allow(missing_docs)]
use native_thread_abi as abi;
pub use abi::RustRun;
use std::{ffi::c_void, ptr::NonNull};
pub use abi::{Blocker, Failure};
pub use abi::{Identity, Run};
/// One owned Thread target. A successful constructor adopts it, and a failed
/// constructor releases it once before returning to the factory.
#[repr(transparent)]
pub struct ThreadTarget(Run);
// Run requires one transferable, concurrency-safe target and final release.
unsafe impl Send for ThreadTarget {}
unsafe impl Sync for ThreadTarget {}

impl ThreadTarget {
    /// # Safety
    /// Adopts one original target. Its callbacks meet Run's lifetime, thread
    /// and no-unwind contract through the final call or release.
    pub unsafe fn from_raw(run: Run) -> Self { Self(run) }

    /// Borrows the ABI callbacks while this target is retained.
    pub fn as_raw(&self) -> &Run { &self.0 }

    /// Transfers this target to the original Thread owner after adoption.
    pub fn into_raw(self) -> Run {
        let target = std::mem::ManuallyDrop::new(self);
        target.0
    }
}

impl Drop for ThreadTarget {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) }; }
}
pub use abi::StartResult;
/// Reads only the original Thread.start producer's known type/message. Unknown allocation
/// details return a failed Description; this does not certify a complete uncaught Throwable.
pub fn start_failure_description(result: &StartResult) -> native_throwable_text_abi::Description {
    unsafe { abi::native_thread_start_description(result) }
}
pub use abi::UncaughtHandler;
pub use abi::UncaughtFailure;
/// A retained SAME Thread.UncaughtExceptionHandler, not a copied callback whose
/// context can retire when the static field is replaced. CoreOj owns the lease.
pub struct UncaughtHandlerHandle(abi::UncaughtHandlerReference);
unsafe impl Send for UncaughtHandlerHandle {}
unsafe impl Sync for UncaughtHandlerHandle {}
impl Clone for UncaughtHandlerHandle {
    fn clone(&self) -> Self {
        unsafe { (self.0.retain)(self.0.lease) };
        Self(abi::UncaughtHandlerReference { lease: self.0.lease, retain: self.0.retain,
            release: self.0.release, invoke: self.0.invoke, original: self.0.original })
    }
}
impl Drop for UncaughtHandlerHandle {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.lease) }; }
}
impl UncaughtHandlerHandle {
    /// Original concrete class metadata, borrowed within this retained object.
    pub fn class_name(&self) -> &[u16] {
        unsafe { std::slice::from_raw_parts(self.0.original.class_name,
            self.0.original.class_name_length) }
    }
    /// Both descriptors must use their complete original handler allocation as
    /// context. No transient wrapper/lease address participates in object identity.
    pub fn same_instance(&self, original: &UncaughtHandler) -> bool {
        self.0.original.context == original.context
    }
    /// Same original handler allocation retained by these two owner-issued
    /// handles, independent of either temporary lease/wrapper allocation.
    pub fn same_handler(&self, other: &Self) -> bool {
        self.same_instance(&other.0.original)
    }
    /// Same original handler identity used by same_handler, retained by this
    /// handle. It is not either lease/envelope address or a Message ObjectToken;
    /// compare it only while the original handler remains strongly retained.
    pub fn original_identity(&self) -> usize {
        self.0.original.context as usize
    }
    /// Compares the original handler's declaration identity.
    pub fn is_declared_class(&self, expected: &'static native_application_abi::DeclaredReferenceClass) -> bool {
        self.0.original.class == expected.identity()
    }
    /// # Safety
    /// The original failure is borrowed for this synchronous call and a nullable
    /// Thread is the actual failing Thread, not a native peer or queue wrapper.
    /// The independently owned result follows the original DispatchResult ABI.
    pub unsafe fn invoke(&self, thread: Option<&Thread>, failure: &UncaughtFailure)
        -> abi::DispatchResult {
        (self.0.invoke)(self.0.lease, thread.map_or(std::ptr::null(), Thread::as_ptr), failure)
    }
}
/// Transfer one original output failure through its real uncaught completion boundary.
/// This keeps the complete result (including independently owned suppressed print errors),
/// not a Display string or a fabricated Throwable/readout. The original output result has
/// no Throwable readout, so a later diagnostic must report that limitation explicitly.
pub fn output_failure_to_uncaught(result: abi::OutputResult) -> UncaughtFailure {
    use native_throwable_print_abi::{BorrowedException, FormatCode, PrintStreamOrWriter};

    struct OutputFailure(abi::OutputResult);
    impl Drop for OutputFailure {
        fn drop(&mut self) {
            unsafe {
                match &self.0 {
                    abi::OutputResult::Format(failure) => {
                        if !failure.payload.is_null() {
                            failure.destroy.expect("format failure owner")(failure.payload);
                        }
                    }
                    abi::OutputResult::Print(result) => {
                        for failure in [&result.primary.output.failure, &result.suppressed.output.failure] {
                            if !failure.payload.is_null() {
                                failure.destroy.expect("output failure owner")(failure.payload);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Box::from_raw(context.cast::<OutputFailure>()));
    }
    unsafe extern "C" fn print(_: *const c_void, _: *const PrintStreamOrWriter) -> abi::OutputResult {
        abi::OutputResult::FormatCode(FormatCode::UnsupportedReadout)
    }
    unsafe extern "C" fn describe(context: *const c_void, sink: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let failure = match &(*context.cast::<OutputFailure>()).0 {
            abi::OutputResult::Format(failure) => failure,
            abi::OutputResult::Print(result) => &result.primary.output.failure,
            _ => unreachable!("only installed for the original output error description"),
        };
        failure.describe.expect("original output description")(failure.payload, sink, emit);
    }
    let has_description = match &result {
        abi::OutputResult::Format(failure) => failure.describe.is_some(),
        abi::OutputResult::Print(result) => result.primary.output.failure.describe.is_some(),
        _ => false,
    };
    UncaughtFailure {
        error: abi::Failure { payload: Box::into_raw(Box::new(OutputFailure(result))).cast(),
            destroy: Some(release), describe: if has_description { Some(describe) } else { None } },
        thread_death: false, print_stack: Some(print), readout: BorrowedException::UNAVAILABLE,
    }
}
/// Handle a failure escaping this real native thread's run or callback terminal.
/// This is synchronous: the caller has completed its original finally/loan cleanup.
/// It creates no pending field and releases both the original and secondary outcomes.
/// # Safety
/// The failure is owned and non-null. Its actual data owner remains live; all outer
/// engine/storage locks that must not span uncaught dispatch have already ended.
pub unsafe fn report_uncaught(failure: UncaughtFailure) {
    let current = Thread::current();
    current.dispatch_uncaught(&failure).release();
    failure.release();
}
/// Original getDefaultUncaughtExceptionHandler().getClass().getName() readout. None is only
/// an absent default handler; the selected handler stays retained while its UTF-16 is copied.
pub fn default_uncaught_handler_name() -> Option<Vec<u16>> {
    unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) {
        *context.cast::<Vec<u16>>() = if length == 0 { Vec::new() }
            else { std::slice::from_raw_parts(units, length).to_vec() };
    }
    let mut name = Vec::new();
    if unsafe { abi::native_thread_default_uncaught_handler_name(
        (&mut name as *mut Vec<u16>).cast(), receive) } { Some(name) } else { None }
}
pub use abi::{DispatchResult, OutputResult};
/// Transfer one original entry failure into the current peer's existing pending slot.
/// # Safety
/// The failure is owned/non-null and its real data owners remain live.
/// The caller must return to its existing failure/cleanup boundary.
pub unsafe fn pend_uncaught(failure: UncaughtFailure) {
    abi::native_thread_pend_uncaught(failure);
}

/// Retains one original exception in the current Thread's existing pending
/// field. Unlike an exception escaping Thread.run, a native JNI Throw caller
/// may continue its ORIGINAL C++ work; this does not dispatch uncaught now.
/// Dispatch and secondary disposal remain the original Thread/ExitPeer catch.
/// # Safety
/// Failure is owned/non-null and its real data owners remain live until handled/replaced/exit.
/// The existing caller must still observe its pending-error checks and cleanup boundary.
pub unsafe fn pend_original_exception(failure: UncaughtFailure) {
    // Group/attachment management is gone. Bind the same actual OS-thread metadata before
    // the still-existing legacy pending lease refers to its current Thread identity.
    let _current = Thread::current();
    // ABI-INTEROP: Thread::HandleUncaughtExceptions
    unsafe extern "C" fn dispatch(context: *mut c_void, thread: *const c_void) {
        // The pending slot has already been cleared by the original peer.
        // The actual Thread authority dispatches this very original lease.
        match abi::native_thread_dispatch_uncaught(thread, context.cast()) {
            abi::DispatchResult::Handler(failure) => release_failure(failure),
            abi::DispatchResult::Output(abi::OutputResult::Format(failure)) => {
                if !failure.payload.is_null() {
                    failure.destroy.expect("format failure owner")(failure.payload);
                }
            }
            abi::DispatchResult::Output(abi::OutputResult::Print(result)) => {
                for failure in [result.primary.output.failure, result.suppressed.output.failure] {
                    if !failure.payload.is_null() {
                        failure.destroy.expect("output failure owner")(failure.payload);
                    }
                }
            }
            abi::DispatchResult::Output(_) | abi::DispatchResult::PrefixAllocation => {}
        }
    }
    // ABI-INTEROP: Thread::HandleUncaughtExceptions
    unsafe extern "C" fn release(context: *mut c_void) {
        let failure = Box::from_raw(context.cast::<UncaughtFailure>());
        release_failure(failure.error);
    }
    // ABI-INTEROP: Thread::GetException
    unsafe extern "C" fn describe(context: *const c_void, output: *mut c_void, receive: abi::Text) {
        let failure = &*context.cast::<UncaughtFailure>();
        if let Some(describe) = failure.error.describe {
            describe(failure.error.payload, output, receive);
        }
    }
    let has_description = failure.error.describe.is_some();
    let failure = Box::into_raw(Box::new(failure));
    abi::native_thread_peer_set_pending_failure(abi::PendingFailure {
        context: failure.cast(), dispatch, release,
        describe: has_description.then_some(describe as _),
        readout: std::ptr::addr_of!((*failure).readout),
        original_exception: failure,
    });
}

unsafe fn release_failure(failure: Failure) {
    if !failure.payload.is_null() {
        failure.destroy.expect("original Thread failure owner")(failure.payload);
    }
}

/// A transferred reference to the previous original pending exception. The
/// current Thread field is already empty while summary getters/logging run.
pub struct PendingException(abi::PendingFailure);
impl PendingException {
    /// Borrows the producer's explicit Throwable readout under this same lease.
    /// This never treats context as a Throwable or guesses its erased allocation.
    pub fn borrowed_exception_readout(&self) -> abi::BorrowedException {
        unsafe { *self.0.readout }
    }

    /// Whether the retained producer supplies its original diagnostic operation.
    pub fn has_description(&self) -> bool { self.0.describe.is_some() }

    /// Invokes only the retained producer's original descriptor operation.
    /// # Safety
    /// The output/emitter satisfy the Thread failure text contract, and the original
    /// producer remains loaded through this synchronous diagnostic call.
    pub unsafe fn describe_to(&self, output: *mut c_void, receive: abi::Text) {
        if let Some(describe) = self.0.describe { describe(self.0.context, output, receive); }
    }

    /// Transfers the actual owned exception from pend_original_exception, without
    /// invoking dispatch/release or manufacturing a Throwable from its readout.
    /// Unknown/borrowed producers remain the same pending lease in Err.
    /// # Safety
    /// The original producer and all failure operations remain loaded; this is
    /// the current attached thread's original JNI return/catch boundary.
    pub unsafe fn into_original_failure(self) -> Result<UncaughtFailure, Self> {
        let original = self.0.original_exception;
        if original.is_null() || original.cast::<c_void>() != self.0.context { return Err(self); }
        let _pending = std::mem::ManuallyDrop::new(self);
        Ok(*Box::from_raw(original))
    }

    /// Reads original class/message only. None means the producer did not carry
    /// the original readout; it is not a new class or an inferred opaque layout.
    pub fn summary(&self) -> Option<Vec<u8>> {
        // Every original producer carries this explicit field projection under
        // the same error lease. It is not derived from the erased context, and
        // the C++ peer never invokes a Rust-to-Rust summary callback.
        unsafe { abi::pending_exception_summary(*self.0.readout) }
    }
}
impl Drop for PendingException {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
/// Original current Thread.GetException/ClearException, without dispatch. A
/// later throw can install another exception while this previous lease is held.
/// # Safety
/// Called on the current original attached thread; all old operations remain loaded.
pub unsafe fn take_pending_exception() -> Option<PendingException> {
    let mut pending = std::mem::MaybeUninit::<abi::PendingFailure>::uninit();
    if abi::native_thread_peer_take_pending_failure(pending.as_mut_ptr()) {
        Some(PendingException(pending.assume_init()))
    } else { None }
}
/// GetException/ClearException followed by transfer of its known original owned
/// exception. The same peer slot is cleared before the Rust caller handles it.
/// Unknown producers are retained as PendingException, never downcast by context.
/// # Safety
/// Called at the current attached Thread's original JNI return/catch boundary;
/// the pending producer and its original failure operations remain loaded.
pub unsafe fn take_pending_original_failure() -> Result<Option<UncaughtFailure>, PendingException> {
    match take_pending_exception() {
        Some(pending) => pending.into_original_failure().map(Some),
        None => Ok(None),
    }
}

pub fn start_failure_uncaught(result: &StartResult) -> Option<UncaughtFailure> {
    let mut output = std::mem::MaybeUninit::uninit();
    if unsafe { abi::native_thread_start_uncaught(result, output.as_mut_ptr()) } {
        Some(unsafe { output.assume_init() })
    } else { None }
}
pub use abi::TraceInfo;

/// Borrowed original error-site capture, kept alive by the owning start result.
/// Absence includes unavailable capture; this never captures at readout or dispatch.
pub struct StartFailureTrace<'a> {
    raw: NonNull<c_void>,
    owner: std::marker::PhantomData<&'a StartResult>,
}
pub fn start_failure_trace(result: &StartResult) -> Option<StartFailureTrace<'_>> {
    NonNull::new(unsafe { abi::native_thread_start_failure_trace(result) }.cast_mut())
        .map(|raw| StartFailureTrace { raw, owner: std::marker::PhantomData })
}
impl StartFailureTrace<'_> {
    pub fn info(&self) -> TraceInfo { unsafe { abi::native_stack_trace_info(self.raw.as_ptr()) } }
    pub fn frame(&self, index: usize) -> Option<StackFrame<'_>> {
        unsafe { read_frame(self.raw.as_ptr(), index) }
    }
}

/// Original creating-thread capture's owned Native data. This does not interpret an opaque
/// error as a Throwable, filter constructors, or promise that an incomplete unwind succeeded.
pub struct StackTrace(NonNull<c_void>);
unsafe impl Send for StackTrace {}
unsafe impl Sync for StackTrace {}
pub struct StackFrame<'a> {
    pub pc: u64,
    pub relative_pc: u64,
    pub sp: u64,
    pub function_offset: u64,
    pub function: &'a [u8],
    pub map: Option<&'a [u8]>,
}
impl StackTrace {
    /// None means the initial trace allocation failed. Otherwise inspect info().error even
    /// when frames exist: partial Native results are not a complete semantic stack trace.
    pub fn capture() -> Option<Self> {
        NonNull::new(unsafe { abi::native_stack_trace_capture() }).map(Self)
    }
    /// Another lease of these original immutable frames, without recapturing,
    /// symbolizing or copying frame values. None is a real allocation failure.
    pub fn try_clone(&self) -> Option<Self> {
        extern "C" {
            fn native_stack_trace_copy_range(trace: *const c_void, begin: usize,
                length: usize) -> *mut c_void;
        }
        NonNull::new(unsafe { native_stack_trace_copy_range(self.0.as_ptr(), 0,
            self.info().count) }).map(Self)
    }
    /// Transfer this existing NativeTrace lease to the shared Throwable owner.
    pub fn into_raw(self) -> *mut c_void {
        let raw = self.0.as_ptr();
        std::mem::forget(self);
        raw
    }
    pub fn info(&self) -> TraceInfo { unsafe { abi::native_stack_trace_info(self.0.as_ptr()) } }
    pub fn frame(&self, index: usize) -> Option<StackFrame<'_>> {
        unsafe { read_frame(self.0.as_ptr(), index) }
    }
    /// Formats a live immutable Native frame with the original shared unwinder.
    /// DSO/map names are Native mapping facts, not invented Java source files or
    /// source line numbers. A partial capture remains a partial capture.
    pub fn format_frame(&self, index: usize) -> Option<Vec<u8>> {
        unsafe { Self::format_borrowed_frame(self.0.as_ptr(), index) }
    }

    /// Formats a frame from the same retained Throwable capture.
    /// # Safety
    /// The original immutable capture must remain live through the call.
    pub unsafe fn format_borrowed_frame(raw: *const c_void, index: usize) -> Option<Vec<u8>> {
        if raw.is_null() { return None; }
        extern "C" {
            fn native_stack_trace_format_frame(trace: *const c_void, index: usize,
                output: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> bool;
        }
        // ABI-INTEROP: Throwable_nativeGetStackTrace
        unsafe extern "C" fn emit(output: *mut c_void, text: *const u8, length: usize) {
            if length != 0 { (*output.cast::<Vec<u8>>()).extend_from_slice(
                std::slice::from_raw_parts(text, length)); }
        }
        let mut output = Vec::new();
        unsafe { native_stack_trace_format_frame(raw, index,
            (&mut output as *mut Vec<u8>).cast(), emit) }.then_some(output)
    }
}
// The caller binds the returned views to a live immutable trace owner.
unsafe fn read_frame<'a>(raw: *const c_void, index: usize) -> Option<StackFrame<'a>> {
    let mut output = std::mem::MaybeUninit::uninit();
    if !abi::native_stack_trace_frame(raw, index, output.as_mut_ptr()) { return None; }
    let frame = output.assume_init();
    unsafe fn bytes<'a>(pointer: *const u8, length: usize) -> &'a [u8] {
        if length == 0 { &[] } else { std::slice::from_raw_parts(pointer, length) }
    }
    Some(StackFrame {
        pc: frame.pc, relative_pc: frame.relative_pc, sp: frame.sp,
        function_offset: frame.function_offset,
        function: bytes(frame.function, frame.function_length),
        map: if frame.map.is_null() { None } else { Some(bytes(frame.map, frame.map_length)) },
    })
}
impl Drop for StackTrace {
    fn drop(&mut self) { unsafe { abi::native_stack_trace_release(self.0.as_ptr()); } }
}
/// Original constructor failure, including its source-owned description/capture when present.
pub struct ConstructionError(abi::Construction);
impl ConstructionError {
    pub fn code(&self) -> i32 { self.0.code }
    /// Transfer the original result through the DefaultThreadFactory C boundary, not a code copy.
    pub fn into_outcome(self) -> abi::Construction { self.0 }
    pub fn description(&self) -> native_throwable_text_abi::Description {
        unsafe { abi::native_thread_construction_description(&self.0) }
    }
    /// Acquire an independent original uncaught-error lease; unavailable source data is not
    /// replaced by a factory/worker-exit capture. Caller releases a returned error at its catch.
    pub fn uncaught(&self) -> Option<UncaughtFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        if unsafe { abi::native_thread_construction_uncaught(&self.0, output.as_mut_ptr()) } {
            Some(unsafe { output.assume_init() })
        } else { None }
    }
    /// Transfers the original constructor outcome, never a guessed Throwable from its code.
    /// A captured Throwable remains unchanged. Absent source metadata stays an owned opaque
    /// failure with unavailable readout/printer; the actual caller retains its full source
    /// outside this failure until the SDK callbacks and final release have returned.
    pub fn into_uncaught(self)->UncaughtFailure {
        if let Some(original)=self.uncaught(){return original;}
        struct OpaqueConstruction {
            _outcome:abi::Construction,
            _description:native_throwable_text_abi::Description,
        }
        // Same existing owned opaque-outcome transport as output_failure_to_uncaught.
        // The owner returns None only for a null constructor failure handle. Its
        // Description is then the actual immutable failed(1), not a text/type guess.
        // Keep both objects through release; no foreign MAIN payload or new Send rule.
        // API: C:java.lang.Thread#<init>(Runnable,String)
        unsafe extern "C" fn release(context:*mut c_void){
            drop(Box::from_raw(context.cast::<OpaqueConstruction>()));
        }
        // API: C:java.lang.Thread#<init>(Runnable,String)
        unsafe extern "C" fn print(_: *const c_void,
            _: *const native_throwable_print_abi::PrintStreamOrWriter)->abi::OutputResult {
            abi::OutputResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout)
        }
        let description=self.description();
        UncaughtFailure {
            error:abi::Failure{payload:Box::into_raw(Box::new(OpaqueConstruction{
                _outcome:self.into_outcome(),_description:description})).cast(),
                destroy:Some(release),describe:None},
            thread_death:false,print_stack:Some(print),
            readout:native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        }
    }
}
impl std::fmt::Debug for ConstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.code() { 1 => "NullName", 2 => "Allocation",
            _ => unreachable!("constructor error") })
    }
}
impl PartialEq for ConstructionError {
    fn eq(&self, other: &Self) -> bool { self.code() == other.code() }
}
impl Eq for ConstructionError {}

/// Original Thread.nativeCreate rejection in Zygote's no-thread section. This is not an
/// IOException or an OS pthread_create failure; internal wrappers must retain this cause.
#[derive(Debug)]
pub struct ZygoteThreadCreationForbidden;
impl std::fmt::Display for ZygoteThreadCreationForbidden {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Cannot create threads in zygote")
    }
}
impl std::error::Error for ZygoteThreadCreationForbidden {}
/// Selected native creation guard. Construction and failed-start cleanup
/// belong to the pending complete Thread.start implementation, not this stateless adapter.
pub fn check_creation() -> Result<(), ZygoteThreadCreationForbidden> {
    if unsafe { abi::native_thread_creation_forbidden() } {
        Err(ZygoteThreadCreationForbidden)
    } else {
        Ok(())
    }
}

pub struct Thread(NonNull<c_void>);
unsafe impl Send for Thread {}
unsafe impl Sync for Thread {}
impl Thread {
    /// # Safety
    /// Adopt one owned original Thread ABI reference, without a second retain.
    pub unsafe fn from_owned(thread: *const c_void) -> Self {
        Self(NonNull::new(thread.cast_mut()).expect("owned Thread"))
    }
    /// Transfer this handle's reference to another original ABI consumer.
    pub fn into_raw(self) -> *const c_void {
        let thread = self.as_ptr();
        std::mem::forget(self);
        thread
    }
    /// Read the original identity fields without allocating a copy of the name.
    pub fn identity_fields(&self) -> Option<Identity> {
        unsafe extern "C" fn ignore_name(_: *mut c_void, _: *const u16, _: usize) {}
        let mut identity = std::mem::MaybeUninit::uninit();
        if unsafe { abi::native_thread_identity(self.as_ptr(), identity.as_mut_ptr(),
            std::ptr::null_mut(), ignore_name) } {
            Some(unsafe { identity.assume_init() })
        } else { None }
    }
    /// Original private probe field on this retained current Thread.
    /// # Safety
    /// `self` is the actual current Thread; no cross-thread private-field access.
    pub unsafe fn thread_local_random_probe(&self) -> i32 {
        abi::thread_local_random_fields(self.as_ptr()).probe()
    }
    /// Original localInit seed-before-probe assignment, without another TLS/state copy.
    /// # Safety
    /// `self` is the actual current Thread retained through this call.
    pub unsafe fn initialize_thread_local_random(&self, seed: i64, probe: i32) {
        abi::thread_local_random_fields(self.as_ptr()).initialize(seed, probe);
    }
    /// Original nextSeed reads the old field before the same Thread's getId.
    /// # Safety
    /// `self` is the actual current Thread and uses the same-version owner allocation.
    pub unsafe fn next_thread_local_random_seed(&self) -> i64 {
        let fields = abi::thread_local_random_fields(self.as_ptr());
        let old = fields.seed();
        let id = self.identity_fields().expect("current Thread identity").id;
        let seed = old.wrapping_add(id.wrapping_shl(1)).wrapping_add(0x9e3779b97f4a7c15_u64 as i64);
        fields.set_seed(seed);
        seed
    }
    /// # Safety
    /// Same exclusive construction contract; priority must be in 1..=10.
    pub unsafe fn set_unstarted_priority(&self, priority: i32) {
        abi::native_thread_set_unstarted_priority(self.as_ptr(), priority);
    }
    /// # Safety
    /// Consume a genuine result from the original Thread/default-factory creating boundary;
    /// success transfers the original Thread reference, failure keeps the constructor payload.
    pub unsafe fn from_construction(result: abi::Construction) -> Result<Self, ConstructionError> {
        match result.code {
            0 => Ok(Self(NonNull::new(result.thread.cast_mut()).expect("constructed Thread"))),
            1..=2 => Err(ConstructionError(result)),
            _ => unreachable!("Thread constructor result"),
        }
    }
    /// Named native-thread constructor; no thread is started.
    /// # Safety
    /// Current parent's original constructor is complete; the admitted path has no active
    /// inherited provider context. Body callbacks obey Run's contract. Body reference ownership
    /// transfers only on success; caller must retain/release its context on error.
    pub unsafe fn create_named(name: &[u16], stack_size: i64, body: Option<Run>)
        -> Result<Self, ConstructionError> {
        Self::from_construction(abi::native_thread_create_named(name.as_ptr(), name.len(), stack_size,
            body.as_ref().map_or(std::ptr::null(), |body| body), std::ptr::null()))
    }
    /// Creates the original named Thread without starting it. The same owner
    /// reads the current parent's inherited scheduling metadata.
    pub fn with_target(name: &[u16], stack_size: i64, target: ThreadTarget,
        source: Option<&native_application_abi::SharedReference>) -> Result<Self, ConstructionError> {
        let result = unsafe { abi::native_thread_create_named(name.as_ptr(), name.len(), stack_size,
            target.as_raw(), source.map_or(std::ptr::null(), |lease| lease.as_reference())) };
        let thread = unsafe { Self::from_construction(result) }?;
        let _transferred = target.into_raw();
        Ok(thread)
    }
    /// Same named Thread constructor, retaining the actual Runnable/enclosing data root in the
    /// resident Thread owner until target release returns. Failure does not transfer body.
    /// # Safety
    /// Same constructor preconditions as create_named; source is the supplying Runnable/enclosing data owner, not a pure image lease.
    #[cfg(target_os = "android")]
    pub unsafe fn create_named_with_source(name: &[u16], stack_size: i64, body: Option<Run>,
        source: Option<&native_application_abi::Reference>) -> Result<Self, ConstructionError> {
        Self::from_construction(abi::native_thread_create_named(name.as_ptr(), name.len(), stack_size,
            body.as_ref().map_or(std::ptr::null(), |body| body),
            source.map_or(std::ptr::null(), |source| source)))
    }
    /// Construct an unnamed native thread without manufacturing a Java Thread-N name.
    /// # Safety
    /// Same constructor and body ownership preconditions as create_named.
    pub unsafe fn create_unnamed(body: Option<Run>) -> Result<Self, ConstructionError> {
        Self::from_construction(abi::native_thread_create_unnamed(
            body.as_ref().map_or(std::ptr::null(), |body| body), std::ptr::null()))
    }
    /// Unnamed native thread with its actual data source and inherited OS name at start.
    /// The shared Thread releases the foreign target before its source, including CF.
    /// # Safety
    /// Same current-parent/body preconditions as create_unnamed. source is the actual
    /// supplying Application root with resident operations; body transfers only on success.
    #[cfg(target_os = "android")]
    pub unsafe fn create_unnamed_with_source(body: Option<Run>,
        source: Option<&native_application_abi::Reference>) -> Result<Self, ConstructionError> {
        Self::from_construction(abi::native_thread_create_unnamed(
            body.as_ref().map_or(std::ptr::null(), |body| body),
            source.map_or(std::ptr::null(), |source| source)))
    }
    /// Direct run executes on the CALLER and returns its original failure, without starting.
    pub fn run(&self) -> UncaughtFailure { unsafe { abi::native_thread_run(self.as_ptr()) } }
    /// # Safety
    /// Thread is constructed; failure is a live original non-null producer error. Any
    /// secondary result transfers to this caller. Dispatch does not terminate the Thread.
    pub unsafe fn dispatch_uncaught(&self, failure: &UncaughtFailure) -> DispatchResult {
        abi::native_thread_dispatch_uncaught(self.as_ptr(), failure)
    }
    /// # Safety
    /// Construction and original process uncaught-handler initialization are complete.
    /// This is synchronous run/error processing, not a readiness gate.
    pub unsafe fn start(&self) -> StartResult { abi::native_thread_start(self.as_ptr()) }
    /// # Safety
    /// Some transfers an independent context reference under the UncaughtHandler contract.
    pub unsafe fn set_uncaught_handler(&self, handler: Option<UncaughtHandler>) {
        abi::native_thread_set_uncaught_handler(self.as_ptr(),
            handler.as_ref().map_or(std::ptr::null(), |handler| handler), std::ptr::null());
    }
    /// Same per-thread handler field and replacement order, with a resident APP source lease.
    /// # Safety
    /// Same transferred handler contract; source is its actual resident Application reference.
    #[cfg(target_os = "android")]
    pub unsafe fn set_uncaught_handler_with_source(&self, handler: Option<UncaughtHandler>,
        source: Option<&native_application_abi::Reference>) {
        abi::native_thread_set_uncaught_handler(self.as_ptr(),
            handler.as_ref().map_or(std::ptr::null(), |handler| handler),
            source.map_or(std::ptr::null(), |source| source));
    }
    /// # Safety
    /// Same context transfer contract; this mutates Thread's original process-wide field.
    pub unsafe fn set_uncaught_pre_handler(handler: Option<UncaughtHandler>) {
        abi::native_thread_set_uncaught_pre_handler(
            handler.as_ref().map_or(std::ptr::null(), |handler| handler), std::ptr::null());
    }
    /// # Safety
    /// Same original handler transfer; source is the actual independent data-owner
    /// root, retained by CoreOj until invoke and final callback release RETURN.
    pub unsafe fn set_uncaught_pre_handler_with_source(handler: Option<UncaughtHandler>,
        source: &native_application_abi::Reference) {
        abi::native_thread_set_uncaught_pre_handler(
            handler.as_ref().map_or(std::ptr::null(), |handler| handler), source);
    }
    /// Original nullable static field read, retained atomically with that field.
    pub fn get_uncaught_pre_handler() -> Option<UncaughtHandlerHandle> {
        let mut output = std::mem::MaybeUninit::uninit();
        if unsafe { abi::native_thread_get_uncaught_pre_handler(output.as_mut_ptr()) } {
            Some(UncaughtHandlerHandle(unsafe { output.assume_init() }))
        } else { None }
    }
    /// # Safety
    /// Same context transfer contract; this mutates Thread's original default-handler field.
    pub unsafe fn set_default_uncaught_handler(handler: Option<UncaughtHandler>) {
        abi::native_thread_set_default_uncaught_handler(
            handler.as_ref().map_or(std::ptr::null(), |handler| handler));
    }
    pub fn started(&self) -> bool { unsafe { abi::native_thread_started(self.as_ptr()) } }
    /// Read metadata from the retained native control block, without a field loan during copy.
    pub fn identity(&self) -> Option<(Identity, Vec<u16>)> {
        unsafe extern "C" fn copy(context: *mut c_void, units: *const u16, length: usize) {
            (*context.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(units, length));
        }
        let mut name = Vec::new();
        let mut identity = std::mem::MaybeUninit::uninit();
        if unsafe { abi::native_thread_identity(self.as_ptr(), identity.as_mut_ptr(),
            (&mut name as *mut Vec<u16>).cast(), copy) } {
            Some((unsafe { identity.assume_init() }, name))
        } else { None }
    }
    /// Same original getName/getId fields with a synchronous borrowed UTF-16
    /// name. No allocation or APP callback occurs under Thread's field lock;
    /// the logical ID is immutable, unlike the mutable name or Linux TID.
    pub fn with_identity_name<R, F: FnOnce(&[u16]) -> R>(&self, read: F) -> Option<(Identity, R)> {
        struct Capture<F, R> { read: Option<F>, result: Option<R> }
        unsafe extern "C" fn receive<F: FnOnce(&[u16]) -> R, R>(context: *mut c_void,
            units: *const u16, length: usize) {
            let capture = &mut *context.cast::<Capture<F, R>>();
            capture.result = Some(capture.read.take().expect("one original name read")(
                std::slice::from_raw_parts(units, length)));
        }
        let mut capture = Capture { read: Some(read), result: None };
        let mut identity = std::mem::MaybeUninit::uninit();
        if unsafe { abi::native_thread_identity(self.as_ptr(), identity.as_mut_ptr(),
            (&mut capture as *mut Capture<F, R>).cast(), receive::<F, R>) } {
            Some((unsafe { identity.assume_init() }, capture.result.expect("original name emitted")))
        } else { None }
    }
    /// Original Thread.toString, returned as UTF-16 for an enclosing exception message.
    /// Reads the retained Native name and priority without manufacturing group metadata.
    pub fn java_to_string_utf16(&self) -> Option<Vec<u16>> {
        unsafe extern "C" fn copy(context: *mut c_void, units: *const u16, length: usize) {
            if length != 0 {
                (*context.cast::<Vec<u16>>()).extend_from_slice(
                    std::slice::from_raw_parts(units, length));
            }
        }
        let mut text = Vec::new();
        if unsafe { abi::native_thread_to_string_utf16(self.as_ptr(),
            (&mut text as *mut Vec<u16>).cast(), copy) } {
            Some(text)
        } else { None }
    }
    pub fn current() -> Self {
        Self(NonNull::new(unsafe { abi::native_thread_current_acquire() } as *mut c_void)
            .expect("current Thread"))
    }
    /// Borrowed original Thread identity, valid while this handle is retained.
    pub fn as_ptr(&self) -> *const c_void { self.0.as_ptr() }
    /// Acquire a handle from a callback's borrowed original Thread identity.
    /// # Safety
    /// `thread` must be a live borrowed ABI object reference, not a pthread or native peer.
    pub unsafe fn acquire(thread: *const c_void) -> Self {
        abi::native_thread_retain(thread);
        Self(NonNull::new(thread as *mut c_void).expect("Thread reference"))
    }
    pub fn is_alive(&self) -> bool { unsafe { abi::native_thread_is_alive(self.as_ptr()) } }
    /// Original untimed join. Unlike a Rust JoinHandle, this waits for nativePeer invalidation,
    /// is interruptible, and can be called repeatedly while the Thread object is retained.
    pub fn join(&self) -> Result<(), JoinError> {
        match unsafe { abi::native_thread_join(self.as_ptr()) } {
            0 => Ok(()), 1 => Err(JoinError::Interrupted),
            _ => unreachable!("Thread.join result"),
        }
    }
    /// Timed native completion wait; zero waits without a deadline.
    pub fn join_millis(&self, millis: i64) -> Result<(), TimedJoinError> {
        match unsafe { abi::native_thread_join_millis(self.as_ptr(), millis) } {
            0 => Ok(()), 1 => Err(TimedJoinError::Interrupted),
            2 => Err(TimedJoinError::NegativeMillis(millis)),
            _ => unreachable!("Thread.join(long) result"),
        }
    }
    pub fn is_interrupted(&self) -> bool { unsafe { abi::native_thread_is_interrupted(self.as_ptr()) } }
    pub fn unpark(&self) { unsafe { abi::native_thread_unpark(self.as_ptr()); } }
    pub fn park_blocker(&self) -> u64 { unsafe { abi::native_thread_park_blocker(self.as_ptr()) } }
    /// Transfers any callback failure to the caller, who must release its original owner payload.
    pub fn interrupt(&self) -> Failure { unsafe { abi::native_thread_interrupt(self.as_ptr()) } }
    /// Replace the original blocker reference; clearing does not change the interrupt flag.
    /// # Safety
    /// An installed blocker's context/callbacks must obey the ABI ownership and reentry contract.
    pub unsafe fn blocked_on(&self, blocker: Option<Blocker>) {
        abi::native_thread_blocked_on(self.as_ptr(), blocker.as_ref().map_or(std::ptr::null(), |b| b));
    }
}
impl Clone for Thread {
    fn clone(&self) -> Self { unsafe { Self::acquire(self.as_ptr()) } }
}
impl Drop for Thread {
    fn drop(&mut self) { unsafe { abi::native_thread_release(self.as_ptr()); } }
}
pub fn interrupted() -> bool { unsafe { abi::native_thread_interrupted() } }
/// Original java.lang.Thread.yield / ART Thread_yield, without clearing interruption.
pub fn yield_current() { unsafe { abi::native_thread_yield(); } }
/// Original LockSupport.park's current-thread permit operation. Token is diagnostic identity
/// only; the caller keeps its blocker alive through this synchronous call.
pub fn park(blocker: u64) { unsafe { abi::native_thread_park(blocker, false, 0); } }
/// Original LockSupport.setCurrentBlocker; identity only, never dereferenced by Thread.
pub fn set_current_park_blocker(blocker: u64) {
    unsafe { abi::native_thread_set_current_park_blocker(blocker); }
}
/// Original no-argument LockSupport.park: leaves the previously installed blocker unchanged.
pub fn park_unmarked() { unsafe { abi::native_thread_park_unmarked(); } }
/// Nonpositive durations do nothing, including leaving an existing permit untouched.
pub fn park_nanos(blocker: u64, nanos: i64) {
    unsafe { abi::native_thread_park(blocker, true, nanos); }
}
/// Apply the created Thread's original name/priority on its actual execution thread.
/// # Safety
/// Called only from the creating entry, with the constructed object already bound as current,
/// before run. Does not initialize an arbitrary attachment or dispatch uncaught failures.
pub unsafe fn prepare_created_current() { abi::native_thread_prepare_created_current(); }

/// Observable failure of the selected untimed Thread.join path.
#[derive(Debug, PartialEq, Eq)]
pub enum JoinError { Interrupted }
#[derive(Debug, PartialEq, Eq)]
pub enum TimedJoinError { Interrupted, NegativeMillis(i64) }
#[derive(Debug, PartialEq, Eq)]
pub enum SleepError { Interrupted, NegativeMillis(i64), NegativeNanos(i32), ExcessNanos(i32) }
pub fn sleep(millis: i64, nanos: i32) -> Result<(), SleepError> {
    match unsafe { abi::native_thread_sleep(millis, nanos) } {
        0 => Ok(()), 1 => Err(SleepError::Interrupted), 2 => Err(SleepError::NegativeMillis(millis)),
        3 => Err(SleepError::NegativeNanos(nanos)), 4 => Err(SleepError::ExcessNanos(nanos)),
        _ => unreachable!("Thread.sleep result"),
    }
}
