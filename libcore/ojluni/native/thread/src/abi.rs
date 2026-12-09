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

//! Narrow original Thread identity, blocker callback and sleep ABI; no Java exception hierarchy.
#![allow(missing_docs)]
use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
/// Private Thread fields in the same Thread allocation. This declaration carries
/// no Thread state, TLS, identity allocator, or additional runtime instance.
#[repr(C)]
pub struct ThreadLocalRandomFields { seed: AtomicI64, probe: AtomicI32 }
impl ThreadLocalRandomFields {
    pub fn new() -> Self { Self { seed: AtomicI64::new(0), probe: AtomicI32::new(0) } }
    pub fn probe(&self) -> i32 { self.probe.load(Ordering::Relaxed) }
    pub fn seed(&self) -> i64 { self.seed.load(Ordering::Relaxed) }
    pub fn set_seed(&self, seed: i64) { self.seed.store(seed, Ordering::Relaxed); }
    pub fn initialize(&self, seed: i64, probe: i32) {
        self.seed.store(seed, Ordering::Relaxed);
        self.probe.store(probe, Ordering::Relaxed);
    }
}
impl Default for ThreadLocalRandomFields { fn default() -> Self { Self::new() } }
/// # Safety
/// `thread` is a retained same-version original Thread allocation, with these
/// private fields at its repr(C) prefix. Access only on its actual current thread.
pub unsafe fn thread_local_random_fields<'a>(thread: *const c_void) -> &'a ThreadLocalRandomFields {
    &*thread.cast::<ThreadLocalRandomFields>()
}
pub use native_system_output_abi::CallResult as OutputResult;
pub use native_system_output_abi::Failure as OutputFailure;
pub use native_throwable_print_abi::{BorrowedException, PrintStack, PrintStreamOrWriter};

/// Dispatch's secondary outcome, retained until the original ART catch boundary. Output
/// failures keep their typed payloads, including suppressed errors, rather than becoming
/// success or being converted to a synthetic replacement error.
#[repr(C)]
pub enum DispatchResult {
    Handler(Failure),
    Output(OutputResult),
    PrefixAllocation,
}

impl DispatchResult {
    /// Release a secondary dispatch outcome after the original uncaught boundary.
    /// # Safety
    /// All failure payloads are owned and their release operations remain callable.
    pub unsafe fn release(self) {
    match self {
        DispatchResult::Handler(failure) => failure.release(),
        DispatchResult::Output(OutputResult::Format(failure)) => {
            if !failure.payload.is_null() {
                failure.destroy.expect("format failure owner")(failure.payload);
            }
        }
        DispatchResult::Output(OutputResult::Print(result)) => {
            for failure in [result.primary.output.failure, result.suppressed.output.failure] {
                if !failure.payload.is_null() {
                    failure.destroy.expect("output failure owner")(failure.payload);
                }
            }
        }
        DispatchResult::Output(_) | DispatchResult::PrefixAllocation => {}
    }
    }
}

pub type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);
/// Narrow operations on ART's pending failure lease, not another pending field in libcore.
/// Context stays live on the current peer until handled/replaced; callbacks cannot unwind.
#[repr(C)]
pub struct PendingFailure {
    pub context: *mut c_void,
    pub dispatch: unsafe extern "C" fn(*mut c_void, *const c_void),
    pub release: unsafe extern "C" fn(*mut c_void),
    pub describe: Option<unsafe extern "C" fn(*const c_void, *mut c_void, Text)>,
    /// The original producer's immutable readout, borrowed under context's error lease.
    /// Points to a real BorrowedException field, not an erased ownership payload.
    /// C++ only stores/transfers this pointer; platform Rust reads the same typed field.
    /// Even an unavailable readout has a non-null field pointer, valid until release.
    pub readout: *const BorrowedException,
    /// The pend_original_exception producer's owned Box<UncaughtFailure>, or null.
    /// This explicit typed projection aliases context; take transfers the same Box and
    /// disarms the old pending lease. Other/borrowed producers must leave it null.
    pub original_exception: *mut UncaughtFailure,
}
extern "C" {
    pub fn native_thread_peer_set_pending_failure(failure: PendingFailure);
    pub fn native_thread_peer_take_pending_failure(output: *mut PendingFailure) -> bool;
    pub fn native_thread_peer_handle_pending_failure();
    pub fn native_thread_pend_uncaught(failure: UncaughtFailure);
}

/// Original JNIHelp GetExceptionSummary for the original producer-supplied,
/// immutable Throwable fields. The owning pending lease remains held by the
/// caller; no erased ownership adapter is downcast to a Throwable.
/// # Safety
/// readout and its original code remain retained through this synchronous read.
pub unsafe fn pending_exception_summary(readout: BorrowedException) -> Option<Vec<u8>> {
    let root = readout.root()?;
    let description = &*root.description;
    let class = description.class_name()?;
    let mut result = class.as_bytes().to_vec();
    if let Some(message) = description.message() {
        result.extend_from_slice(b": ");
        // Same Android String.GetStringUTFChars encoding: long NUL, four-byte
        // valid pairs, and unchanged unpaired UTF-16 code units.
        let mut index = 0;
        while index < message.len() {
            let mut unit = message[index] as u32;
            if (0xd800..=0xdbff).contains(&unit) && index + 1 < message.len()
                && (0xdc00..=0xdfff).contains(&message[index + 1]) {
                unit = 0x10000 + ((unit - 0xd800) << 10) + message[index + 1] as u32 - 0xdc00;
                index += 1;
            }
            let mut bytes = [0u8; 4];
            let length = if unit != 0 && unit < 0x80 { bytes[0] = unit as u8; 1 }
                else if unit < 0x800 {
                    bytes[0] = (0xc0 | (unit >> 6)) as u8;
                    bytes[1] = (0x80 | (unit & 0x3f)) as u8; 2
                } else if unit < 0x10000 {
                    bytes[0] = (0xe0 | (unit >> 12)) as u8;
                    bytes[1] = (0x80 | ((unit >> 6) & 0x3f)) as u8;
                    bytes[2] = (0x80 | (unit & 0x3f)) as u8; 3
                } else {
                    bytes[0] = (0xf0 | (unit >> 18)) as u8;
                    bytes[1] = (0x80 | ((unit >> 12) & 0x3f)) as u8;
                    bytes[2] = (0x80 | ((unit >> 6) & 0x3f)) as u8;
                    bytes[3] = (0x80 | (unit & 0x3f)) as u8; 4
                };
            result.extend_from_slice(&bytes[..length]);
            index += 1;
        }
    }
    Some(result)
}

/// Null payload is success. Otherwise the original callback owner transfers one failure payload
/// and its release/diagnostic operations to the interrupter, without Thread interpreting it.
/// Payload supports cross-thread ownership and concurrent description; callbacks cannot unwind.
#[repr(C)]
pub struct Failure {
    pub payload: *mut c_void,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub describe: Option<unsafe extern "C" fn(*const c_void, *mut c_void, Text)>,
}
impl Failure {
    pub const fn success() -> Self {
        Self { payload: std::ptr::null_mut(), destroy: None, describe: None }
    }
    /// Release this owned failure without changing its error or description.
    /// # Safety
    /// The payload and its producer release operation remain live through RETURN.
    pub unsafe fn release(self) {
        if !self.payload.is_null() { self.destroy.expect("failure owner")(self.payload); }
    }

}
/// Context ownership passes to blocked_on; release runs once on its allocating owner's code.
/// invoke receives a borrowed target Thread identity and runs under that Thread's blockerLock.
/// Context must support cross-thread invocation/release and reentry; no callback may unwind.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Blocker {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const c_void) -> Failure,
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Original target/overridden run body. One context reference transfers on successful
/// construction only. Calls may be concurrent; callbacks must not unwind. Direct run errors
/// propagate; uncaught dispatch belongs to the pending Thread.start boundary.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Run {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const c_void) -> UncaughtFailure,
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Internal Rust target of the same original Thread object. This is not an SDK C slot.
/// Implementations preserve their producer's escaped source until run and final Drop return.
pub trait RustRun: Send + Sync {
    /// # Safety
    /// thread is the actual retained current Thread identity; implementations do not unwind.
    unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure;
}
/// An original run error and the operations its actual producer retained. This does not
/// retrofit diagnostics onto unrelated opaque I/O/blocker failures or capture at dispatch.
/// A supplied print_stack uses the original captured cause/suppressed/stack data and
/// preserves the output object's whole-print serialization. Opaque native errors may have no
/// stack operation: their actual describe/Display remains available without inventing frames.
/// It borrows the original PrintStreamOrWriter target and error payload; its secondary result owns
/// an independent failure. All referenced code/data remain live until error.destroy completes.
#[repr(C)]
pub struct UncaughtFailure {
    pub error: Failure,
    /// Original error producer's exact ThreadDeath fact, never inferred from message text.
    pub thread_death: bool,
    pub print_stack: Option<PrintStack>,
    /// Original structured readout, borrowed for this error lease's entire lifetime.
    pub readout: BorrowedException,
}
impl UncaughtFailure {
    pub const fn success() -> Self {
        Self { error: Failure::success(), thread_death: false, print_stack: None,
            readout: BorrowedException::UNAVAILABLE }
    }
    /// Release this owned original outcome after synchronous processing.
    /// # Safety
    /// Its payload release and original data owner remain live.
    pub unsafe fn release(self) { self.error.release(); }

}
/// Original UncaughtExceptionHandler capability, not a new dispatch executor. Context is
/// immutable Send+Sync and owned after registration; callbacks execute on the failing thread.
/// invoke borrows the original failure and returns an independently owned secondary outcome.
/// Use the SAME typed result as dispatch so output failures retain both primary/suppressed
/// payloads; a handler must not wrap them as an opaque string or discard them before its catch.
/// Handler callbacks may return only their original unchecked failure (RuntimeException/Error),
/// matching this interface; no callback unwinds across C. release runs once on its owner.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UncaughtHandler {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const c_void, *const UncaughtFailure) -> DispatchResult,
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Identity issued by the original declaring handler class.
    pub class: native_application_abi::ReferenceClass,
    /// Original concrete handler type's immutable nonempty name, not its Thread name or a name
    /// supplied by a crash reporter. This span is valid until the context's final release.
    /// Supplying this metadata does not retain Java Class/class-loader machinery.
    pub class_name: *const u16,
    pub class_name_length: usize,
}
/// One retained read of Thread's original handler field. `original` is BORROWED
/// declaration/identity metadata, not another transferred callback reference.
/// The resident owner lease covers invocation, metadata and the original release
/// returning. Its operations stay in CoreOj, not in an APP image.
#[repr(C)]
pub struct UncaughtHandlerReference {
    pub lease: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub invoke: unsafe extern "C" fn(*const c_void, *const c_void, *const UncaughtFailure) -> DispatchResult,
    pub original: UncaughtHandler,
}
#[repr(C)]
pub struct Construction {
    pub thread: *const c_void,
    /// 0 success; 1 null name; 2 allocation.
    pub code: i32,
    // One original immutable shared Throwable leaf, if captured by this constructor source.
    failure: *mut c_void,
}
unsafe impl Send for Construction {}
unsafe impl Sync for Construction {}
impl Construction {
    pub const fn success(thread: *const c_void) -> Self {
        Self { thread, code: 0, failure: std::ptr::null_mut() }
    }
    /// # Safety
    /// Transfer one original shared Throwable leaf (or null for an unavailable source).
    /// Body ownership remains with the constructor's caller on failure.
    pub unsafe fn from_owned_failure(code: i32, failure: *mut c_void) -> Self {
        Self { thread: std::ptr::null(), code, failure }
    }
    pub fn failure_handle(&self) -> *mut c_void { self.failure }
}
impl Drop for Construction {
    fn drop(&mut self) {
        if !self.failure.is_null() { unsafe { native_thread_start_failure_release(self.failure); } }
    }
}
#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
pub struct StartResult {
    /// 0 success; 1 already started; 4 original Zygote no-thread section;
    /// 5 pthread creation failure.
    pub code: i32,
    /// Valid only for code 5: pthread_create's returned error, not ambient errno.
    pub native_error: i32,
    /// Actual native stack after default selection/allowance/alignment, not requested stackSize.
    /// Present on native pthread creation attempts, including success; zero for pre-native errors.
    pub native_stack_size: u64,
    // One owned shared Throwable leaf from the original Thread creating entry.
    failure: *mut c_void,
}
// Payload description/capture are immutable; retain/release execute only in their shared owner.
unsafe impl Send for StartResult {}
unsafe impl Sync for StartResult {}
impl StartResult {
    pub const fn success(native_stack_size: u64) -> Self {
        Self { code: 0, native_error: 0, native_stack_size, failure: std::ptr::null_mut() }
    }
    /// # Safety
    /// failure transfers one owned shared Throwable leaf from the original creating entry.
    /// No other holder may release that same reference. The scalar fields are its facts.
    pub unsafe fn from_owned_failure(code: i32, native_error: i32, native_stack_size: u64,
        failure: *mut c_void) -> Self {
        Self { code, native_error, native_stack_size, failure }
    }
    /// Borrowed identity only; validity is bounded by this result's retained reference.
    pub fn failure_handle(&self) -> *mut c_void { self.failure }
}
impl Clone for StartResult {
    fn clone(&self) -> Self {
        if !self.failure.is_null() { unsafe { native_thread_start_failure_retain(self.failure); } }
        Self { code: self.code, native_error: self.native_error,
            native_stack_size: self.native_stack_size, failure: self.failure }
    }
}
impl Drop for StartResult {
    fn drop(&mut self) {
        if !self.failure.is_null() { unsafe { native_thread_start_failure_release(self.failure); } }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Identity {
    /// Original logical Thread ID, not the Linux TID.
    pub id: i64,
    pub stack_size: i64,
    pub priority: i32,
}
pub type Name = unsafe extern "C" fn(*mut c_void, *const u16, usize);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TraceInfo {
    pub count: usize,
    pub error: u32,
    pub error_address: u64,
}
#[repr(C)]
pub struct TraceFrame {
    pub pc: u64,
    pub relative_pc: u64,
    pub sp: u64,
    pub function_offset: u64,
    pub function: *const u8,
    pub function_length: usize,
    pub map: *const u8,
    pub map_length: usize,
}
extern "C" {
    pub fn native_thread_set_unstarted_priority(thread: *const c_void, priority: i32);
    // A non-null handler transfers its context once; null clears the original field. Replaced
    // contexts are released outside field locks. Code/data remain loaded through final release.
    pub fn native_thread_set_uncaught_pre_handler(handler: *const UncaughtHandler,
        source: *const native_application_abi::Reference);
    // False is the original null field and leaves output uninitialized. True
    // transfers one retained same-handler lease; no APP retain runs under the lock.
    pub fn native_thread_get_uncaught_pre_handler(output: *mut UncaughtHandlerReference) -> bool;
    pub fn native_thread_set_default_uncaught_handler(handler: *const UncaughtHandler);
    // Acquires the CURRENT default field once and retains that handler across the readout.
    // false means absent, with no callback; true emits its immutable declared type name once.
    pub fn native_thread_default_uncaught_handler_name(context: *mut c_void, report: Name) -> bool;
    pub fn native_thread_set_uncaught_handler(thread: *const c_void, handler: *const UncaughtHandler,
        source: *const native_application_abi::Reference);
    // Borrows Thread and original failure for the call. Secondary failure transfers to caller.
    pub fn native_thread_dispatch_uncaught(thread: *const c_void, failure: *const UncaughtFailure) -> DispatchResult;
    // Immutable Native capture provided by the shared mature unwinder. The caller
    // invokes capture at exception creation; this is not Thread.start's uncaught boundary.
    pub fn native_stack_trace_capture() -> *mut c_void;
    pub fn native_stack_trace_info(trace: *const c_void) -> TraceInfo;
    pub fn native_stack_trace_frame(trace: *const c_void, index: usize, output: *mut TraceFrame) -> bool;
    pub fn native_stack_trace_release(trace: *mut c_void);
    // Native thread construction inherits the current logical scheduling metadata.
    pub fn native_thread_create_named(name: *const u16, length: usize, stack_size: i64,
        run: *const Run, source: *const native_application_abi::Reference) -> Construction;
    pub fn native_thread_create_unnamed(run: *const Run,
        source: *const native_application_abi::Reference) -> Construction;
    pub fn native_thread_construction_description(result: *const Construction)
        -> native_throwable_text_abi::Description;
    pub fn native_thread_construction_uncaught(result: *const Construction,
        output: *mut UncaughtFailure) -> bool;
    pub fn native_thread_run(thread: *const c_void) -> UncaughtFailure;
    pub fn native_thread_start(thread: *const c_void) -> StartResult;
    // Original producer-specific type/message readout only, not an uncaught/stack capability.
    // Success/unavailable original diagnostic allocation returns Description::failed(1).
    pub fn native_thread_start_description(result: *const StartResult)
        -> native_throwable_text_abi::Description;
    // Borrows result. True writes one separately owned uncaught leaf; false leaves output
    // untouched for success/unavailable original metadata. Never converts absence to success.
    pub fn native_thread_start_uncaught(result: *const StartResult, output: *mut UncaughtFailure) -> bool;
    // Retain/release original immutable failure payload, never the result's scalar projection.
    pub fn native_thread_start_failure_retain(failure: *mut c_void);
    pub fn native_thread_start_failure_release(failure: *mut c_void);
    // Borrows the existing capture, never captures at readout. Null means absent/unavailable.
    pub fn native_thread_start_failure_trace(result: *const StartResult) -> *const c_void;
    pub fn native_thread_started(thread: *const c_void) -> bool;
    // Name borrows
    // immutable UTF-16 during the callback only, without holding a field lock.
    pub fn native_thread_identity(thread: *const c_void, output: *mut Identity,
        context: *mut c_void, name: Name) -> bool;
    // Native diagnostic text preserves the actual logical name and priority, without a group.
    pub fn native_thread_to_string_utf16(thread: *const c_void,
        context: *mut c_void, emit: Name) -> bool;
    pub fn native_thread_creation_forbidden() -> bool;
    pub fn native_thread_current_acquire() -> *const c_void;
    // Creating entry only, after binding its constructed Thread and before run.
    pub fn native_thread_prepare_created_current();
    pub fn native_thread_retain(thread: *const c_void);
    pub fn native_thread_release(thread: *const c_void);
    pub fn native_thread_is_alive(thread: *const c_void) -> bool;
    // Original untimed join; borrowed target retained by caller. 0 success, 1 interrupted.
    // Waiting consumes interruption; already-dead targets leave the interrupt flag untouched.
    pub fn native_thread_join(thread: *const c_void) -> i32;
    // Original Thread.join(long): 0 success, 1 consumed interruption, 2 negative timeout.
    pub fn native_thread_join_millis(thread: *const c_void, millis: i64) -> i32;
    pub fn native_thread_is_interrupted(thread: *const c_void) -> bool;
    pub fn native_thread_interrupted() -> bool;
    pub fn native_thread_park(blocker: u64, timed: bool, nanos: i64);
    pub fn native_thread_set_current_park_blocker(blocker: u64);
    pub fn native_thread_park_unmarked();
    pub fn native_thread_unpark(thread: *const c_void);
    pub fn native_thread_park_blocker(thread: *const c_void) -> u64;
    pub fn native_thread_interrupt(thread: *const c_void) -> Failure;
    // Null clears the blocker; otherwise ownership of the pointed-to context transfers.
    pub fn native_thread_blocked_on(thread: *const c_void, blocker: *const Blocker);
    // 0 success, 1 interrupted, 2 negative millis, 3 negative nanos, 4 nanos above 999999.
    pub fn native_thread_sleep(millis: i64, nanos: i32) -> i32;
    pub fn native_thread_yield();
}
