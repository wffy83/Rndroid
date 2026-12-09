// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Native owner for Android 14's per-thread StrictMode policy.
//!
//! This is deliberately a thread-local owner.  It does not create a manager, a queue, or a
//! thread: Binder retains the cross-process policy header and Handler/Looper retains dispatch
//! ordering. StrictMode lazily owns a distinct Handler on the current thread's existing Looper;
//! it never wraps Looper dispatch or owns another queue. This owner preserves the policy,
//! penalty and violation state that Java `StrictMode` kept in `BlockGuard`.

#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_strictmode_runtime;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_manager_framework_client;
#[cfg(not(native_framework_libcore))]
extern crate native_application_thread_client;
#[cfg(not(native_framework_libcore))]
extern crate native_hex_dump;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_storage_listener_client;

mod vm;
pub(crate) mod block_guard;
mod close_guard;
mod unsafe_intent_registration;
mod vm_death;
mod storage_query;
mod network_policy;
mod span;
mod penalty_log;
mod service_thread_defaults;
mod exception;
mod sdk_owner;
mod ui_context;
pub use exception::OriginalThrowable;
pub use span::{NativeStrictModeSpan, NativeStrictModeSpanError};
mod ams_reporting;
mod report_stack;
pub use ams_reporting::NativeStrictModeActivityManagerPenaltySink;
pub use report_stack::render_activity_manager_report;
pub use vm_death::VmDeathOutputError;

pub use vm::*;
pub use crate::native_strictmode_vm_abi::StrictModeVmOperations;

use native_handler_runtime::{
    uptime_millis, CallbackToken, HandlerError, Looper, MessageOptions, TypedEventDispatcher,
    TypedHandler,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, ThreadId};

/// API-34 `StrictMode.DETECT_THREAD_DISK_WRITE`.
pub const DETECT_THREAD_DISK_WRITE: i32 = 1 << 0;
/// API-34 `StrictMode.DETECT_THREAD_DISK_READ`.
pub const DETECT_THREAD_DISK_READ: i32 = 1 << 1;
/// API-34 `StrictMode.DETECT_THREAD_NETWORK`.
pub const DETECT_THREAD_NETWORK: i32 = 1 << 2;
/// API-34 `StrictMode.DETECT_THREAD_CUSTOM`.
pub const DETECT_THREAD_CUSTOM: i32 = 1 << 3;
/// API-34 `StrictMode.DETECT_THREAD_RESOURCE_MISMATCH`.
pub const DETECT_THREAD_RESOURCE_MISMATCH: i32 = 1 << 4;
/// API-34 `StrictMode.DETECT_THREAD_UNBUFFERED_IO`.
pub const DETECT_THREAD_UNBUFFERED_IO: i32 = 1 << 5;
/// API-34 `StrictMode.DETECT_THREAD_EXPLICIT_GC`.
pub const DETECT_THREAD_EXPLICIT_GC: i32 = 1 << 6;
/// API-34 mask containing every thread detection bit.
pub const DETECT_THREAD_ALL: i32 = 0x0000_ffff;

/// API-34 `StrictMode.PENALTY_GATHER`.
pub const PENALTY_GATHER: i32 = (1_u32 << 31) as i32;
/// API-34 `StrictMode.PENALTY_LOG`.
pub const PENALTY_LOG: i32 = (1_u32 << 30) as i32;
/// API-34 `StrictMode.PENALTY_DIALOG`.
pub const PENALTY_DIALOG: i32 = (1_u32 << 29) as i32;
/// API-34 `StrictMode.PENALTY_DEATH`.
pub const PENALTY_DEATH: i32 = (1_u32 << 28) as i32;
/// API-34 `StrictMode.PENALTY_FLASH`.
pub const PENALTY_FLASH: i32 = (1_u32 << 27) as i32;
/// API-34 `StrictMode.PENALTY_DROPBOX`.
pub const PENALTY_DROPBOX: i32 = (1_u32 << 26) as i32;
/// API-34 `StrictMode.PENALTY_DEATH_ON_NETWORK`.
pub const PENALTY_DEATH_ON_NETWORK: i32 = (1_u32 << 25) as i32;
/// API-34 `StrictMode.PENALTY_DEATH_ON_CLEARTEXT_NETWORK`.
pub const PENALTY_DEATH_ON_CLEARTEXT_NETWORK: i32 = (1_u32 << 24) as i32;
/// API-34 `StrictMode.PENALTY_DEATH_ON_FILE_URI_EXPOSURE`.
pub const PENALTY_DEATH_ON_FILE_URI_EXPOSURE: i32 = (1_u32 << 23) as i32;
/// API-34 mask containing every thread penalty bit.
pub const PENALTY_ALL: i32 = 0xffff_0000_u32 as i32;

const EXTERNAL_PENALTIES: i32 = PENALTY_DIALOG | PENALTY_FLASH | PENALTY_DROPBOX;
const GENERAL_THREAD_PENALTIES: i32 =
    PENALTY_GATHER | PENALTY_LOG | PENALTY_DIALOG | PENALTY_DEATH | PENALTY_FLASH | PENALTY_DROPBOX;
const API_27_O_MR1: i32 = 27;
const MAX_OFFENSES_PER_LOOP: usize = 10;
const MAX_BINDER_VIOLATIONS: usize = 3;
const MAX_NATIVE_STACK_FRAMES: usize = 512;
const MAX_SPAN_TAGS: usize = 20;
const MIN_LOG_INTERVAL_MS: u64 = 1_000;
const MIN_DIALOG_INTERVAL_MS: u64 = 30_000;
const MIN_DROPBOX_INTERVAL_MS: u64 = 3_000;
const MAX_DROPBOX_CALLS_IN_FLIGHT: usize = 20;
// Native payload v2, in order: magic/version/count; for each record kind/detail, primary typed
// stack, Binder stack deque, penalty/duration/loop count, optional animation count, uptime,
// optional instance count, optional broadcast action, and optional span tags. Integer primitives
// use Parcel's aligned i32/i64 encoding; byte facts are i32 length (-1 for None) plus aligned bytes.
// Each stack frame also carries its original numeric file identity. Receivers deduplicate by
// those same raw facts, without reinterpreting a remote PC against their own process mappings.
const NATIVE_VIOLATION_PAYLOAD_MAGIC: i32 = 0x5354_4d4e;
const NATIVE_VIOLATION_PAYLOAD_VERSION: i32 = 2;
const STATUS_OK: i32 = 0;
const STATUS_BAD_VALUE: i32 = -22;

static DROPBOX_CALLS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
struct NativeOwnedBytes {
    data: *mut u8,
    length: usize,
    present: u8,
}

impl NativeOwnedBytes {
    const fn empty() -> Self {
        Self {
            data: std::ptr::null_mut(),
            length: 0,
            present: 0,
        }
    }
}

#[repr(C)]
struct NativeFrameView {
    relative_pc: u64,
    function_offset: u64,
    map_name: *const u8,
    map_name_length: usize,
    map_name_present: u8,
    function_name: *const u8,
    function_name_length: usize,
    function_name_present: u8,
}

impl NativeFrameView {
    const fn empty() -> Self {
        Self {
            relative_pc: 0,
            function_offset: 0,
            map_name: std::ptr::null(),
            map_name_length: 0,
            map_name_present: 0,
            function_name: std::ptr::null(),
            function_name_length: 0,
            function_name_present: 0,
        }
    }
}

extern "C" {
    fn native_strictmode_register_binder_callbacks() -> i32;
    fn native_strictmode_set_binder_policy(policy: i32);
    fn native_stack_capture(result: *mut *mut c_void) -> i32;
    fn native_stack_frame_count(stack: *const c_void) -> usize;
    fn native_stack_frame(
        stack: *const c_void,
        index: usize,
        result: *mut NativeFrameView,
    ) -> i32;
    fn native_stack_frame_identity(stack: *const c_void, index: usize,
        result: *mut NativeFrameIdentity) -> i32;
    fn native_stack_destroy(stack: *mut c_void);
    fn native_strictmode_free_bytes(data: *mut u8);
    fn native_strictmode_parcel_write_i32(parcel: *mut c_void, value: i32) -> i32;
    fn native_strictmode_parcel_write_i64(parcel: *mut c_void, value: i64) -> i32;
    fn native_strictmode_parcel_write_optional_bytes(
        parcel: *mut c_void,
        data: *const u8,
        length: usize,
        present: u8,
    ) -> i32;
    fn native_strictmode_parcel_data_position(parcel: *const c_void) -> usize;
    fn native_strictmode_parcel_read_i32(
        parcel: *const c_void,
        header_end: usize,
        value: *mut i32,
    ) -> i32;
    fn native_strictmode_parcel_read_i64(
        parcel: *const c_void,
        header_end: usize,
        value: *mut i64,
    ) -> i32;
    fn native_strictmode_parcel_read_optional_bytes(
        parcel: *const c_void,
        header_end: usize,
        result: *mut NativeOwnedBytes,
    ) -> i32;
}

/// Exact thread policy mask retained by this owner and libbinder's current `IPCThreadState`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeStrictModeThreadPolicy {
    mask: i32,
}

impl NativeStrictModeThreadPolicy {
    /// Creates a policy from API-34 `DETECT_THREAD_*` and `PENALTY_*` bits.
    pub const fn new(mask: i32) -> Self {
        Self { mask }
    }

    /// Returns API-34's lax policy.
    pub const fn lax() -> Self {
        Self { mask: 0 }
    }

    /// Returns the complete raw API-34 mask.
    pub const fn mask(self) -> i32 {
        self.mask
    }
}

/// One detected operation covered by the current D01–D03 Native StrictMode boundary.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum NativeStrictModeViolationKind {
    DiskRead,
    DiskWrite,
    Network,
    CustomSlowCall(String),
    ResourceMismatch(String),
    UnbufferedIo,
    ExplicitGc,
}

/// One symbolized native frame captured by AOSP's mature `libunwindstack` owner.
///
/// Map and function names remain exact byte sequences because native image names are not a Java
/// `String` surface and must not be repaired or replaced when symbol bytes are not UTF-8.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct NativeStrictModeStackFrame {
    pub relative_pc: u64,
    pub function_offset: u64,
    pub map_name: Option<Vec<u8>>,
    pub function_name: Option<Vec<u8>>,
}

/// One synchronous native stack. Binder crossings prepend additional stacks without flattening
/// their process boundaries.
#[derive(Clone)]
pub struct NativeStrictModeStackTrace {
    frames: Arc<StackFrames>,
}

enum StackFrames {
    Owned {
        frames: Vec<NativeStrictModeStackFrame>,
        // Only wire frames need these numeric facts; explicit value/empty stacks
        // have zero origins and allocate no second vector.
        origins: Vec<FrameOrigin>,
    },
    Captured {
        capture: CapturedStack,
        // Cache both frames and the original decoder status; clones never recapture or
        // repeat symbol projection, and a failed read never becomes an empty stack.
        frames: std::sync::OnceLock<Result<Vec<NativeStrictModeStackFrame>, i32>>,
    },
}
impl NativeStrictModeStackTrace {
    fn from_frames(frames: Vec<NativeStrictModeStackFrame>) -> Self {
        Self { frames: Arc::new(StackFrames::Owned { frames, origins: Vec::new() }) }
    }
    fn from_capture(capture: CapturedStack) -> Self {
        Self { frames: Arc::new(StackFrames::Captured {
            capture, frames: std::sync::OnceLock::new(),
        }) }
    }
    /// Explicit diagnostic read projects the original immutable capture. Internal
    /// deduplication and throttling use frame_identity, without projecting symbols.
    pub fn frames(&self) -> Result<&[NativeStrictModeStackFrame], NativeStrictModeError> {
        match self.frames.as_ref() {
            StackFrames::Owned { frames, .. } => Ok(frames),
            StackFrames::Captured { capture, frames } => frames.get_or_init(||
                materialize_native_stack(capture.0)).as_ref().map(Vec::as_slice)
                .map_err(|status| NativeStrictModeError::DiagnosticCapture(*status)),
        }
    }

    fn frame_count(&self) -> usize {
        match self.frames.as_ref() {
            StackFrames::Owned { frames, .. } => frames.len(),
            StackFrames::Captured { capture, .. } => unsafe { native_stack_frame_count(capture.0) },
        }
    }

    fn frame_identity(&self, index: usize) -> Result<FrameIdentity<'_>, NativeStrictModeError> {
        match self.frames.as_ref() {
            StackFrames::Owned { frames, origins } => {
                let frame = frames.get(index).ok_or(
                    NativeStrictModeError::DiagnosticCapture(-libc::EOVERFLOW))?;
                let origin = origins.get(index).copied().unwrap_or_default();
                Ok(FrameIdentity { relative_pc: frame.relative_pc, origin,
                    map: frame.map_name.as_deref(),
                    snapshot: (origin.file_identity[1] == 0).then_some(
                        (frame.function_offset, frame.function_name.as_deref())) })
            }
            StackFrames::Captured { capture, .. } => {
                let mut frame = std::mem::MaybeUninit::uninit();
                let status = unsafe { native_stack_frame_identity(capture.0, index, frame.as_mut_ptr()) };
                if status != STATUS_OK { return Err(NativeStrictModeError::DiagnosticCapture(status)); }
                let frame = unsafe { frame.assume_init() };
                // Both views borrow immutable bytes from this same capture. The
                // fallback is an already saved value, never a deferred ELF read.
                unsafe fn bytes<'a>(data: *const u8, length: usize) -> Option<&'a [u8]> {
                    if data.is_null() { None } else { Some(std::slice::from_raw_parts(data, length)) }
                }
                let origin = FrameOrigin { elf_start_offset: frame.elf_start_offset,
                    file_identity: frame.file_identity };
                Ok(FrameIdentity { relative_pc: frame.relative_pc, origin,
                    map: unsafe { bytes(frame.map, frame.map_length) },
                    snapshot: (origin.file_identity[1] == 0).then(|| (
                        frame.snapshot_function_offset,
                        unsafe { bytes(frame.snapshot_function, frame.snapshot_function_length) })) })
            }
        }
    }

    fn hash_identity(&self, hasher: &mut impl Hasher) -> Result<(), NativeStrictModeError> {
        let count = self.frame_count();
        count.hash(hasher);
        for index in 0..count { self.frame_identity(index)?.hash(hasher); }
        Ok(())
    }

    fn same_identity(&self, other: &Self) -> Result<bool, NativeStrictModeError> {
        if Arc::ptr_eq(&self.frames, &other.frames) { return Ok(true); }
        let count = self.frame_count();
        if count != other.frame_count() { return Ok(false); }
        for index in 0..count {
            if self.frame_identity(index)? != other.frame_identity(index)? { return Ok(false); }
        }
        Ok(true)
    }
}

#[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
struct FrameOrigin { elf_start_offset: u64, file_identity: [u64; 5] }

// Exact ordered facts for gather equality, not a hash-only equality shortcut.
// Immutable file identities disambiguate reused names/addresses; unsupported
// backing retains its original capture-time value, without any live lookups.
#[derive(Eq, Hash, PartialEq)]
struct FrameIdentity<'a> {
    relative_pc: u64,
    origin: FrameOrigin,
    map: Option<&'a [u8]>,
    snapshot: Option<(u64, Option<&'a [u8]>)>,
}
impl fmt::Debug for NativeStrictModeStackTrace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let StackFrames::Captured { capture, frames } = self.frames.as_ref() {
            if frames.get().is_none() {
                return f.debug_struct("NativeStrictModeStackTrace")
                    .field("unresolved_frames", &unsafe { native_stack_frame_count(capture.0) })
                    .finish();
            }
        }
        f.debug_struct("NativeStrictModeStackTrace").field("frames", &self.frames()).finish()
    }
}
// Diagnostic carrier equality includes any decoder failure as data. Android's actual
// gather/hash/report paths use the fallible accessor and propagate that failure instead.
impl PartialEq for NativeStrictModeStackTrace {
    fn eq(&self, other: &Self) -> bool { self.frames() == other.frames() }
}
impl Eq for NativeStrictModeStackTrace {}


extern "C" { fn native_value_animator_current_animations_count() -> i32; }

/// Immutable native analogue of API-34 `StrictMode.ViolationInfo`.
#[derive(Clone, Debug)]
pub struct NativeStrictModeViolation {
    pub kind: NativeStrictModeViolationKind,
    pub stack: NativeStrictModeStackTrace,
    pub binder_stack: Vec<NativeStrictModeStackTrace>,
    pub penalty_mask: i32,
    pub violation_uptime_millis: u64,
    pub duration_millis: i32,
    pub violation_num_this_loop: u32,
    pub num_animations_running: Option<u32>,
    pub broadcast_intent_action: Option<String>,
    pub tags: Option<Vec<String>>,
    pub num_instances: Option<u64>,
    // Original local Violation(null). Native wire projections have no local capture owner;
    // they remain explicitly unavailable rather than gaining a capture at deserialization.
    original_throwable: Option<OriginalThrowable>,
}
// Preserve this value projection's existing equality. The retained original object's identity
// is not another ViolationInfo field and must not change gather/dedup or report comparisons.
impl PartialEq for NativeStrictModeViolation {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.stack == other.stack
            && self.binder_stack == other.binder_stack && self.penalty_mask == other.penalty_mask
            && self.violation_uptime_millis == other.violation_uptime_millis
            && self.duration_millis == other.duration_millis
            && self.violation_num_this_loop == other.violation_num_this_loop
            && self.num_animations_running == other.num_animations_running
            && self.broadcast_intent_action == other.broadcast_intent_action
            && self.tags == other.tags && self.num_instances == other.num_instances
    }
}
impl Eq for NativeStrictModeViolation {}

/// Penalties that must be delivered by the real AMS/DropBox/Window owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeStrictModePenaltyReport {
    pub violation: NativeStrictModeViolation,
    pub penalties: i32,
}

/// Real owner-specific route for StrictMode penalties that Native StrictMode cannot own.
///
/// The supplying route must perform the same live AMS/DropBox/Window work selected by `penalties`.
/// A missing route is an error rather than a local no-op.
pub trait NativeStrictModePenaltySink: Send + Sync + 'static {
    /// Shows or hides API-34's thread-violation flash around one timed Looper batch.
    fn set_violation_flash(
        &self,
        enabled: bool,
        violation: &NativeStrictModeViolation,
    ) -> Result<(), NativeStrictModeError> {
        let _ = (enabled, violation);
        Err(NativeStrictModeError::PenaltyDelivery(
            "StrictMode flash penalty has no live Window owner route".to_owned(),
        ))
    }

    /// Delivers the AMS-owned dialog/DropBox penalties for one violation.
    fn report(&self, report: NativeStrictModePenaltyReport) -> Result<(), NativeStrictModeError>;
}

/// API-34 `StrictMode.OnThreadViolationListener` owned by the installed thread policy.
///
/// StrictMode invokes this route on the policy-supplied executor after non-fatal penalties. The
/// callback receives the finalized violation record and executes under a temporarily lax policy;
/// the executor thread's exact previous policy is restored afterward.
pub trait NativeStrictModeThreadViolationListener: Send + Sync + 'static {
    fn on_thread_violation(&self, violation: NativeStrictModeViolation);
}

/// Complete installed state for one thread.  This construction input intentionally has no default
/// `allow` policy: app/system process composition must project API-34 defaults before use.
pub struct NativeStrictModeThreadPolicyConfiguration {
    policy: NativeStrictModeThreadPolicy,
    penalty_sink: Option<Arc<dyn NativeStrictModePenaltySink>>,
    listener: Option<Arc<dyn NativeStrictModeThreadViolationListener>>,
    listener_executor: Option<Arc<dyn native_handler_runtime::Executor>>,
}

impl NativeStrictModeThreadPolicyConfiguration {
    /// Creates a configuration with no external-penalty route.
    ///
    /// It is valid only for lax/log/death/gather-only policies.  Policies requesting DropBox,
    /// dialog or flash fail during installation until a real route is supplied.
    pub fn new(policy: NativeStrictModeThreadPolicy) -> Self {
        Self {
            policy,
            penalty_sink: None,
            listener: None,
            listener_executor: None,
        }
    }

    /// Installs the original AMS/Window route; async DropBox uses shared BackgroundThread.
    pub fn with_penalty_sink(
        policy: NativeStrictModeThreadPolicy,
        penalty_sink: Arc<dyn NativeStrictModePenaltySink>,
    ) -> Self {
        Self {
            policy,
            penalty_sink: Some(penalty_sink),
            listener: None,
            listener_executor: None,
        }
    }


    /// Installs API-34's policy-local listener and its supplied executor.
    pub fn with_penalty_listener(
        mut self,
        executor: Arc<dyn native_handler_runtime::Executor>,
        listener: Arc<dyn NativeStrictModeThreadViolationListener>,
    ) -> Self {
        self.listener = Some(listener);
        self.listener_executor = Some(executor);
        self
    }
}

/// Failure from StrictMode state, policy delivery or a required penalty.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeStrictModeError {
    InvalidPolicy(String),
    ThreadPolicyNotInitialized(&'static str),
    CurrentThreadLooperMissing,
    CrossThreadUse(&'static str),
    ScopeOrder(&'static str),
    BinderCallbackRegistration(i32),
    DiagnosticCapture(i32),
    ViolationScheduling(String),
    NetworkOnMainThread,
    ViolationDeath(Box<NativeStrictModeViolation>, Option<OriginalThrowable>),
    PenaltyDelivery(String),
    ActivityManagerReport(Arc<binder::Status>),
    /// Original exception raised while constructing a VM violation report.
    ReportFailure(native_handler_runtime::CallbackFailure),
}

impl fmt::Display for NativeStrictModeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReportFailure(error) => fmt::Display::fmt(error, formatter),
            Self::ActivityManagerReport(error) => write!(formatter, "StrictMode AMS report failed: {error}"),
            Self::InvalidPolicy(message)
            | Self::ViolationScheduling(message)
            | Self::PenaltyDelivery(message) => formatter.write_str(message),
            Self::ThreadPolicyNotInitialized(operation) => {
                write!(
                    formatter,
                    "{operation} requires an initialized StrictMode thread policy"
                )
            }
            Self::CurrentThreadLooperMissing => formatter.write_str(
                "creating the StrictMode Handler requires a Looper on the current thread",
            ),
            Self::NetworkOnMainThread => formatter.write_str(
                "StrictMode forbids this network operation on the current thread",
            ),
            Self::CrossThreadUse(operation) => {
                write!(formatter, "{operation} was used from a different thread")
            }
            Self::BinderCallbackRegistration(status) => {
                write!(
                    formatter,
                    "registering Binder StrictMode callbacks failed: {status}"
                )
            }
            Self::DiagnosticCapture(status) => {
                write!(
                    formatter,
                    "capturing the native StrictMode stack failed: {status}"
                )
            }
            Self::ScopeOrder(operation) => {
                write!(
                    formatter,
                    "StrictMode scope order is invalid during {operation}"
                )
            }
            Self::ViolationDeath(_, Some(original)) => fmt::Display::fmt(original, formatter),
            Self::ViolationDeath(violation, None) => write!(
                formatter,
                "StrictMode policy requires process death for {:?}",
                violation.kind
            ),
        }
    }
}

impl std::error::Error for NativeStrictModeError {}

#[derive(Clone)]
struct ThreadPolicySnapshot {
    initialized: bool,
    policy: NativeStrictModeThreadPolicy,
    penalty_sink: Option<Arc<dyn NativeStrictModePenaltySink>>,
    listener: Option<Arc<dyn NativeStrictModeThreadViolationListener>>,
    listener_executor: Option<Arc<dyn native_handler_runtime::Executor>>,
}

fn same_penalty_sink(
    left: &Arc<dyn NativeStrictModePenaltySink>,
    right: &Arc<dyn NativeStrictModePenaltySink>,
) -> bool {
    // A trait-object Arc is a fat pointer. Equality here must retain only the allocation/data
    // identity, never its vtable address or a business-value comparison.
    std::ptr::eq(
        Arc::as_ptr(left) as *const (),
        Arc::as_ptr(right) as *const (),
    )
}

fn same_trait_object<T: ?Sized>(left: &Arc<T>, right: &Arc<T>) -> bool {
    std::ptr::eq(
        Arc::as_ptr(left) as *const (),
        Arc::as_ptr(right) as *const (),
    )
}

impl ThreadPolicySnapshot {
    fn lax() -> Self {
        Self {
            initialized: false,
            policy: NativeStrictModeThreadPolicy::lax(),
            penalty_sink: None,
            listener: None,
            listener_executor: None,
        }
    }

    fn equivalent_to(&self, other: &Self) -> bool {
        self.initialized == other.initialized
            && self.policy == other.policy
            && match (&self.penalty_sink, &other.penalty_sink) {
                (None, None) => true,
                (Some(left), Some(right)) => same_penalty_sink(left, right),
                _ => false,
            }

            && match (&self.listener, &other.listener) {
                (None, None) => true,
                (Some(left), Some(right)) => same_trait_object(left, right),
                _ => false,
            }
            && match (&self.listener_executor, &other.listener_executor) {
                (None, None) => true,
                (Some(left), Some(right)) => same_trait_object(left, right),
                _ => false,
            }
    }
}

#[derive(Clone)]
struct PendingViolation {
    violation: NativeStrictModeViolation,
    penalty_sink: Option<Arc<dyn NativeStrictModePenaltySink>>,
    listener: Option<Arc<dyn NativeStrictModeThreadViolationListener>>,
    listener_executor: Option<Arc<dyn native_handler_runtime::Executor>>,
}

struct TimedViolationBatch;

struct TimedViolationBatchDispatcher;

impl TypedEventDispatcher<TimedViolationBatch> for TimedViolationBatchDispatcher {
    fn dispatch(&self, event: TimedViolationBatch) {
        // Actual shared Handler dispatch invokes try_dispatch, retaining the original error.
        if let Err(error) = self.try_dispatch(event) {
            panic!("{error}");
        }
    }
    fn try_dispatch(&self, _event: TimedViolationBatch)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        finish_timed_violations().map_err(NativeStrictModeError::into_callback_failure)
    }
}

struct FlashControl {
    sink: Arc<dyn NativeStrictModePenaltySink>,
    violation: NativeStrictModeViolation,
}

struct BinderTransactionScope {
    previous: ThreadPolicySnapshot,
    gathered: Vec<NativeStrictModeViolation>,
}

struct ThreadViolationTime {
    fingerprint: u64,
    timestamp: u64,
}

struct ThreadState {
    snapshot: ThreadPolicySnapshot,
    root_gathered: Vec<NativeStrictModeViolation>,
    binder_transactions: Vec<BinderTransactionScope>,
    thread_handler: Option<TypedHandler<TimedViolationBatch>>,
    timed_violations: Vec<Option<PendingViolation>>,
    timed_flash: Option<FlashControl>,
    last_violation_time: Vec<ThreadViolationTime>,
}

impl ThreadState {
    fn new() -> Self {
        Self {
            snapshot: ThreadPolicySnapshot::lax(),
            root_gathered: Vec::new(),
            binder_transactions: Vec::new(),
            thread_handler: None,
            timed_violations: Vec::new(),
            timed_flash: None,
            last_violation_time: Vec::new(),
        }
    }
}

thread_local! {
    static THREAD_STATE: RefCell<ThreadState> = RefCell::new(ThreadState::new());
}

fn validate_configuration(
    configuration: &NativeStrictModeThreadPolicyConfiguration,
) -> Result<(), NativeStrictModeError> {
    let mask = configuration.policy.mask();
    let non_network_detections = mask & (DETECT_THREAD_ALL & !DETECT_THREAD_NETWORK);
    if non_network_detections != 0
        && mask & GENERAL_THREAD_PENALTIES == 0
        && configuration.listener.is_none()
    {
        return Err(NativeStrictModeError::InvalidPolicy(
            "StrictMode non-network detection has no enforced penalty".to_owned(),
        ));
    }
    if mask & DETECT_THREAD_NETWORK != 0
        && mask & (GENERAL_THREAD_PENALTIES | PENALTY_DEATH_ON_NETWORK) == 0
        && configuration.listener.is_none()
    {
        return Err(NativeStrictModeError::InvalidPolicy(
            "StrictMode network detection has no enforced penalty".to_owned(),
        ));
    }
    if mask & EXTERNAL_PENALTIES != 0 && configuration.penalty_sink.is_none() {
        return Err(NativeStrictModeError::InvalidPolicy(
            "StrictMode external penalties require a live owner-specific sink".to_owned(),
        ));
    }
    if configuration.listener.is_some() != configuration.listener_executor.is_some() {
        return Err(NativeStrictModeError::InvalidPolicy(
            "StrictMode thread listener and executor must be installed together".to_owned(),
        ));
    }
    Ok(())
}

fn install_snapshot(snapshot: ThreadPolicySnapshot) {
    let displaced = THREAD_STATE
        .with(|state| std::mem::replace(&mut state.borrow_mut().snapshot, snapshot.clone()));
    block_guard::sync_thread(snapshot.policy.mask());
    // libbinder serializes this exact per-thread value in outgoing Parcel headers and restores
    // its previous value around incoming transactions.
    unsafe { native_strictmode_set_binder_policy(snapshot.policy.mask()) };
    // A route destructor may reenter StrictMode. Release it after the RefCell borrow and Binder
    // synchronization have both completed.
    drop(displaced);
}

fn current_snapshot() -> ThreadPolicySnapshot {
    THREAD_STATE.with(|state| state.borrow().snapshot.clone())
}

fn current_gathered(state: &ThreadState) -> &Vec<NativeStrictModeViolation> {
    state
        .binder_transactions
        .last()
        .map(|transaction| &transaction.gathered)
        .unwrap_or(&state.root_gathered)
}

fn current_gathered_mut(state: &mut ThreadState) -> &mut Vec<NativeStrictModeViolation> {
    state
        .binder_transactions
        .last_mut()
        .map(|transaction| &mut transaction.gathered)
        .unwrap_or(&mut state.root_gathered)
}

struct CapturedStack(*mut c_void);

#[repr(C)]
struct NativeFrameIdentity {
    relative_pc: u64,
    elf_start_offset: u64,
    file_identity: [u64; 5],
    map: *const u8,
    map_length: usize,
    snapshot_function_offset: u64,
    snapshot_function: *const u8,
    snapshot_function_length: usize,
}
// NativeTrace owns immutable frame/map/file facts; its original call_once materializer
// and atomic capture leases support concurrent readers and release on the last holder.
unsafe impl Send for CapturedStack {}
unsafe impl Sync for CapturedStack {}

impl Drop for CapturedStack {
    fn drop(&mut self) {
        unsafe { native_stack_destroy(self.0) };
    }
}

fn copy_frame_bytes(pointer: *const u8, length: usize, present: u8) -> Option<Vec<u8>> {
    if present == 0 {
        return None;
    }
    if length == 0 {
        return Some(Vec::new());
    }
    if pointer.is_null() {
        abort_unrestorable_scope(
            "native stack frame decoding",
            NativeStrictModeError::DiagnosticCapture(STATUS_BAD_VALUE),
        );
    }
    Some(unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec())
}

fn capture_native_stack() -> Result<NativeStrictModeStackTrace, NativeStrictModeError> {
    let mut opaque = std::ptr::null_mut();
    let status = unsafe { native_stack_capture(&mut opaque) };
    if status != STATUS_OK {
        return Err(NativeStrictModeError::DiagnosticCapture(status));
    }
    Ok(NativeStrictModeStackTrace::from_capture(CapturedStack(opaque)))
}

// Retain a defensive range of the same capture before its original Throwable can retire.
// This existing NativeTrace operation does not unwind, symbolize, or duplicate file facts.
fn copy_native_stack(stack: *const c_void) -> Result<NativeStrictModeStackTrace, NativeStrictModeError> {
    #[repr(C)]
    struct TraceInfo { count: usize, error: u32, error_address: u64 }
    extern "C" {
        fn native_stack_trace_info(trace: *const c_void) -> TraceInfo;
        fn native_stack_trace_copy_range(trace: *const c_void, begin: usize, length: usize) -> *mut c_void;
    }
    if stack.is_null() { return Err(NativeStrictModeError::DiagnosticCapture(STATUS_BAD_VALUE)); }
    let retained = unsafe { native_stack_trace_copy_range(stack, 0, native_stack_trace_info(stack).count) };
    if retained.is_null() { return Err(NativeStrictModeError::DiagnosticCapture(-libc::ENOMEM)); }
    Ok(NativeStrictModeStackTrace::from_capture(CapturedStack(retained)))
}

fn materialize_native_stack(stack: *const c_void) -> Result<Vec<NativeStrictModeStackFrame>, i32> {
    let frame_count = unsafe { native_stack_frame_count(stack) };
    let mut frames = Vec::with_capacity(frame_count);
    for index in 0..frame_count {
        let mut frame = NativeFrameView::empty();
        let status = unsafe {
            native_stack_frame(stack, index, &mut frame as *mut NativeFrameView)
        };
        if status != STATUS_OK {
            return Err(status);
        }
        frames.push(NativeStrictModeStackFrame {
            relative_pc: frame.relative_pc,
            function_offset: frame.function_offset,
            map_name: copy_frame_bytes(
                frame.map_name,
                frame.map_name_length,
                frame.map_name_present,
            ),
            function_name: copy_frame_bytes(
                frame.function_name,
                frame.function_name_length,
                frame.function_name_present,
            ),
        });
    }
    Ok(frames)
}

fn same_gathered_violation(
    left: &NativeStrictModeViolation,
    right: &NativeStrictModeViolation,
) -> Result<bool, NativeStrictModeError> {
    // Preserve exact ordered capture identity, including every Binder boundary.
    if left.kind != right.kind || !left.stack.same_identity(&right.stack)?
        || left.binder_stack.len() != right.binder_stack.len() { return Ok(false); }
    for (left, right) in left.binder_stack.iter().zip(&right.binder_stack) {
        if !left.same_identity(right)? { return Ok(false); }
    }
    Ok(true)
}

fn current_thread_id() -> ThreadId {
    thread::current().id()
}

fn abort_unrestorable_scope(operation: &str, error: NativeStrictModeError) -> ! {
    penalty_log::error(&format!("FATAL StrictMode {operation}: {error}"));
    std::process::abort()
}

type DropboxTask = Box<dyn FnOnce() -> Result<(), native_handler_runtime::CallbackFailure> + Send>;
struct DropboxDispatcher;
impl native_handler_runtime::TypedEventDispatcher<DropboxTask> for DropboxDispatcher {
    fn dispatch(&self, task: DropboxTask) {
        // Runtime invokes try_dispatch; keep explicit failure if a direct caller uses dispatch.
        if let Err(error) = self.try_dispatch(task) { panic!("{error}"); }
    }
    fn try_dispatch(&self, task: DropboxTask) -> Result<(), native_handler_runtime::CallbackFailure> {
        task()
    }
}

pub(in crate::native_strictmode_runtime) fn post_async_dropbox<E: std::error::Error + Send + Sync + 'static>(
    report: impl FnOnce() -> Result<(), E> + Send + 'static,
) -> Result<(), NativeStrictModeError> {
    let previous = DROPBOX_CALLS_IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
    if previous >= MAX_DROPBOX_CALLS_IN_FLIGHT {
        DROPBOX_CALLS_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
        return Ok(());
    }
    #[cfg(native_framework_libcore)]
    use crate::native_background_thread;
    #[cfg(all(target_os = "android", not(native_framework_libcore)))]
    use native_framework::native_background_thread;

    let background = native_background_thread::BackgroundThread::process_shared()
        .map_err(|error| NativeStrictModeError::PenaltyDelivery(format!("StrictMode BackgroundThread: {error}")))?;
    // AOSP ignores post(false) and decrements only after successful reporting, not in finally.
    // A non-Remote failure is returned to the original Looper's uncaught failure path.
    let _ = background.handler().typed(Arc::new(DropboxDispatcher)).send(Box::new(move || {
        report().map_err(native_handler_runtime::CallbackFailure::new)?;
        DROPBOX_CALLS_IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
        Ok(())
    }), native_handler_runtime::MessageOptions::default());
    Ok(())
}

struct ThreadPolicyRestoreGuard(Option<ThreadPolicySnapshot>);

impl Drop for ThreadPolicyRestoreGuard {
    fn drop(&mut self) {
        if let Some(saved) = self.0.take() {
            install_snapshot(saved);
        }
    }
}

fn with_thread_policy_lax_scope<T>(operation: impl FnOnce() -> T) -> T {
    let saved = current_snapshot();
    let mut lax = saved.clone();
    // API-34 `allowThreadViolations` changes only the BlockGuard/Binder mask; its thread-local
    // listener and executor remain installed. Preserve every owner route for the same reason.
    lax.initialized = true;
    lax.policy = NativeStrictModeThreadPolicy::lax();
    let restore = ThreadPolicyRestoreGuard(Some(saved));
    install_snapshot(lax);
    let result = operation();
    drop(restore);
    result
}

pub(in crate::native_strictmode_runtime) fn with_thread_policy_lax<T, E>(
    operation: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    with_thread_policy_lax_scope(operation)
}

fn violation_fingerprint(violation: &NativeStrictModeViolation) -> Result<u64, NativeStrictModeError> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    violation.kind.hash(&mut hasher);
    violation.stack.hash_identity(&mut hasher)?;
    fingerprint_metadata(violation, &mut hasher);
    Ok(hasher.finish())
}

fn fingerprint_metadata(violation: &NativeStrictModeViolation,
    hasher: &mut std::collections::hash_map::DefaultHasher) {
    (violation.num_animations_running.unwrap_or(0) != 0).hash(hasher);
    violation.broadcast_intent_action.hash(hasher);
    violation.tags.hash(hasher);
}

fn time_since_last_thread_violation(violation: &NativeStrictModeViolation) -> Result<u64, NativeStrictModeError> {
    let fingerprint = violation_fingerprint(violation)?;
    let now = uptime_millis();
    Ok(THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state
            .last_violation_time
            .retain(|entry| now.wrapping_sub(entry.timestamp) <= MIN_DIALOG_INTERVAL_MS);
        let previous = state
            .last_violation_time
            .iter_mut()
            .find(|entry| entry.fingerprint == fingerprint)
            .map(|entry| {
                std::mem::replace(&mut entry.timestamp, now)
            });
        if let Some(previous) = previous {
            now.wrapping_sub(previous)
        } else {
            state.last_violation_time.push(ThreadViolationTime {
                fingerprint, timestamp: now });
            u64::MAX
        }
    }))
}

fn deliver_violation(pending: PendingViolation) -> Result<(), NativeStrictModeError> {
    let mask = pending.violation.penalty_mask;
    if mask & PENALTY_GATHER != 0 {
        return THREAD_STATE.with(|state| {
            let mut state = state.borrow_mut();
            let gathered = current_gathered_mut(&mut state);
            // NativeTrace projection has no callback into StrictMode or this thread state.
            for previous in gathered.iter() {
                if same_gathered_violation(previous, &pending.violation)? { return Ok(()); }
            }
            gathered.push(pending.violation);
            Ok(())
        });
    }

    let time_since_last_violation = time_since_last_thread_violation(&pending.violation)?;
    if mask & PENALTY_LOG != 0 && time_since_last_violation > MIN_LOG_INTERVAL_MS {
        penalty_log::thread_violation(&pending.violation)?;
    }
    let mut delegated = 0;
    if mask & PENALTY_DIALOG != 0 && time_since_last_violation > MIN_DIALOG_INTERVAL_MS {
        delegated |= PENALTY_DIALOG;
    }
    if mask & PENALTY_DROPBOX != 0 && time_since_last_violation > MIN_DROPBOX_INTERVAL_MS {
        delegated |= PENALTY_DROPBOX;
    }
    if delegated != 0 {
        let sink = pending.penalty_sink.ok_or_else(|| {
            NativeStrictModeError::PenaltyDelivery(
                "StrictMode external penalty route disappeared".to_owned(),
            )
        })?;
        let report = NativeStrictModePenaltyReport {
            violation: pending.violation.clone(),
            penalties: delegated,
        };
        if mask & PENALTY_ALL == PENALTY_DROPBOX {
            post_async_dropbox(move || with_thread_policy_lax(|| sink.report(report)))?;
        } else {
            with_thread_policy_lax(|| sink.report(report))?;
        }
    }
    if mask & PENALTY_DEATH != 0 {
        let original = pending.violation.original_throwable.as_ref()
            .map(exception::thread_policy_death);
        return Err(NativeStrictModeError::ViolationDeath(Box::new(
            pending.violation,
        ), original));
    }
    if let (Some(listener), Some(executor)) = (pending.listener, pending.listener_executor) {
        let violation = pending.violation;
        if let Err(error) = executor.execute(Box::new(move || {
            with_thread_policy_lax_scope(|| listener.on_thread_violation(violation));
        })) {
            // API-34 logs RejectedExecutionException and keeps the violation path alive.
            penalty_log::error(&format!("ThreadPolicy penaltyCallback failed: {error}"));
        }
    }
    Ok(())
}

fn clear_timed_batch() -> (Vec<Option<PendingViolation>>, Option<FlashControl>) {
    THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        (
            std::mem::take(&mut state.timed_violations),
            state.timed_flash.take(),
        )
    })
}

fn finish_timed_violations() -> Result<(), NativeStrictModeError> {
    let loop_finish_time = uptime_millis();
    let flash = THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.timed_violations.is_empty() {
            return Err(NativeStrictModeError::ScopeOrder(
                "StrictMode timed violation callback",
            ));
        }
        Ok(state.timed_flash.take())
    })?;

    // AOSP removes the flash before executing any penalty because a later penalty may kill the
    // process. Keep the records installed while calling the external owner so a reentrant
    // violation joins this same batch, as it does with violationsBeingTimed.
    if let Some(flash) = flash {
        flash.sink.set_violation_flash(false, &flash.violation)?;
    }

    let mut index = 0_usize;
    loop {
        let pending = THREAD_STATE.with(|state| {
            let mut state = state.borrow_mut();
            if index == state.timed_violations.len() {
                return Ok(None);
            }
            let slot = state
                .timed_violations
                .get_mut(index)
                .expect("checked StrictMode timed violation index");
            let pending = slot.as_mut().ok_or(NativeStrictModeError::ScopeOrder(
                "StrictMode timed violation record",
            ))?;
            index += 1;
            pending.violation.violation_num_this_loop = index as u32;
            pending.violation.duration_millis =
                loop_finish_time.wrapping_sub(pending.violation.violation_uptime_millis) as i32;
            Ok(Some(pending.clone()))
        })?;
        let Some(pending) = pending else {
            break;
        };
        // Original records.clear() follows the whole loop. An escaping exception retains
        // the visited prefix and remaining records; the callback does not clear in finally.
        deliver_violation(pending)?;
    }

    // Destroy retained slots and sink references outside the RefCell borrow: an owner-specific
    // sink destructor is allowed to reenter StrictMode without causing a borrow panic.
    drop(clear_timed_batch());
    Ok(())
}

enum ViolationHandling {
    Immediate(PendingViolation),
    AlreadyScheduled,
    Schedule {
        flash: Option<FlashControl>,
    },
}

fn handle_pending_violation(pending: PendingViolation) -> Result<(), NativeStrictModeError> {
    let has_looper = Looper::current_queue().is_some();
    let penalty_mask = pending.violation.penalty_mask;
    let handling = THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if has_looper && state.timed_violations.len() >= MAX_OFFENSES_PER_LOOP {
            return Ok(ViolationHandling::AlreadyScheduled);
        }
        // No Looper cannot provide timing. API-34 also shortcuts the exact death-only policy so
        // tests and callers die synchronously rather than waiting for the next message.
        if !has_looper || penalty_mask == PENALTY_DEATH {
            return Ok(ViolationHandling::Immediate(pending));
        }
        state.timed_violations.push(Some(pending));
        if state.timed_violations.len() > 1 {
            return Ok(ViolationHandling::AlreadyScheduled);
        }
        let flash = state.timed_violations[0].as_ref().and_then(|pending| {
            (pending.violation.penalty_mask & PENALTY_FLASH != 0).then(|| FlashControl {
                sink: Arc::clone(
                    pending
                        .penalty_sink
                        .as_ref()
                        .expect("validated StrictMode flash sink"),
                ),
                violation: pending.violation.clone(),
            })
        });
        Ok(ViolationHandling::Schedule { flash })
    })?;
    match handling {
        ViolationHandling::Immediate(pending) => deliver_violation(pending),
        ViolationHandling::AlreadyScheduled => Ok(()),
        ViolationHandling::Schedule { flash } => {
            if let Some(flash) = flash {
                if let Err(error) = flash.sink.set_violation_flash(true, &flash.violation) {
                    drop(clear_timed_batch());
                    return match flash
                        .sink
                        .set_violation_flash(false, &flash.violation)
                    {
                        Ok(()) => Err(error),
                        Err(hide_error) => Err(NativeStrictModeError::PenaltyDelivery(format!(
                            "showing the StrictMode violation flash failed ({error}); hiding it also failed: {hide_error}"
                        ))),
                    };
                }
                THREAD_STATE.with(|state| state.borrow_mut().timed_flash = Some(flash));
            }
            // Original THREAD_HANDLER.get(), after the first record and optional flash. This
            // Handler belongs to StrictMode, not ActivityThread.mH or a service's Handler.
            let handler = current_timing_handler()?;
            let callback_options = MessageOptions {
                callback_token: Some(CallbackToken::new()),
                ..MessageOptions::default()
            };
            if let Err(error) = handler.send_at_front(TimedViolationBatch, callback_options) {
                if error == HandlerError::QueueClosed {
                    // Original postAtFrontOfQueue false is ignored: no Runnable hides the
                    // flash or clears the thread-local records. Release only the rejected
                    // callback's retained flash reference, outside the RefCell borrow.
                    drop(THREAD_STATE.with(|state| state.borrow_mut().timed_flash.take()));
                    return Ok(());
                }
                return Err(NativeStrictModeError::ViolationScheduling(format!(
                    "StrictMode postAtFrontOfQueue was rejected: {error}"
                )));
            }
            Ok(())
        }
    }
}

fn current_timing_handler() -> Result<TypedHandler<TimedViolationBatch>, NativeStrictModeError> {
    if let Some(handler) = THREAD_STATE.with(|state| state.borrow().thread_handler.clone()) {
        return Ok(handler);
    }
    let queue = Looper::current_queue().ok_or(NativeStrictModeError::CurrentThreadLooperMissing)?;
    let handler = queue.create_handler(false, false).typed(Arc::new(TimedViolationBatchDispatcher));
    THREAD_STATE.with(|state| state.borrow_mut().thread_handler = Some(handler.clone()));
    Ok(handler)
}

fn note_violation(
    detection_bit: i32,
    kind: NativeStrictModeViolationKind,
    immediate_network_death: bool,
) -> Result<(), NativeStrictModeError> {
    let mask = block_guard::active_android_mask();
    note_violation_for_mask(mask, detection_bit, kind, immediate_network_death)
}

fn note_violation_for_mask(
    mask: i32,
    detection_bit: i32,
    kind: NativeStrictModeViolationKind,
    immediate_network_death: bool,
) -> Result<(), NativeStrictModeError> {
    let snapshot = THREAD_STATE.with(|state| {
        let state = state.borrow();
        // BlockGuard starts each thread with LAX_POLICY. An unconfigured thread is not
        // an initialization failure when a core-library operation notes a violation.
        if mask & detection_bit == 0 {
            return Ok(None);
        }
        // AndroidBlockGuardPolicy.onNetwork throws before throttling, constructing a
        // ViolationInfo, capturing diagnostics or consulting the Looper. This is distinct
        // from the ordinary PENALTY_DEATH violation-delivery path.
        if immediate_network_death
            && mask & PENALTY_DEATH_ON_NETWORK != 0
        {
            return Err(NativeStrictModeError::NetworkOnMainThread);
        }
        if state.timed_violations.len() >= MAX_OFFENSES_PER_LOOP {
            return Ok(None);
        }
        let mut snapshot = state.snapshot.clone();
        snapshot.policy = NativeStrictModeThreadPolicy::new(mask);
        Ok(Some(snapshot))
    })?;
    let Some(snapshot) = snapshot else {
        return Ok(());
    };

    // The Violation captures its stack before ViolationInfo records uptime and asks live owners.
    let (stack, original_throwable) = exception::disk_violation(&kind)?;
    let violation_uptime_millis = uptime_millis();
    let animations = unsafe { native_value_animator_current_animations_count() };
    let violation = NativeStrictModeViolation {
        kind,
        stack,
        binder_stack: Vec::new(),
        penalty_mask: snapshot.policy.mask() & PENALTY_ALL,
        violation_uptime_millis,
        duration_millis: -1,
        violation_num_this_loop: 0,
        num_animations_running: Some(animations as u32),
        broadcast_intent_action: crate::native_activity_thread_broadcast_context_client::current_action(),
        tags: span::current_tags(),
        num_instances: None,
        original_throwable,
    };
    handle_pending_violation(PendingViolation {
        violation,
        penalty_sink: snapshot.penalty_sink,
        listener: snapshot.listener,
        listener_executor: snapshot.listener_executor,
    })
}

/// Shared Native StrictMode authority.  All methods act on the calling OS thread only.
pub struct NativeStrictMode;

impl NativeStrictMode {
    /// Enters the original critical span; user builds return a no-op before name validation.
    /// The returned reference requires explicit finish, including when moved to another thread.
    pub fn enter_critical_span(name: Option<&str>) -> Result<NativeStrictModeSpan, NativeStrictModeSpanError> {
        NativeStrictModeSpan::enter(name)
    }

    /// Installs the process-wide Binder transaction callbacks exactly once.
    ///
    /// Process composition must call this before starting or joining any Binder thread pool and
    /// must treat an error as fatal. Registration itself only publishes libbinder's static callback
    /// table; it does not create `IPCThreadState`, `ProcessState`, a service, or a thread.
    pub fn register_process_binder_callbacks() -> Result<(), NativeStrictModeError> {
        let status = unsafe { native_strictmode_register_binder_callbacks() };
        if status == STATUS_OK {
            Ok(())
        } else {
            Err(NativeStrictModeError::BinderCallbackRegistration(status))
        }
    }

    /// Installs this thread's authoritative policy and synchronizes libbinder for outgoing IPC.
    pub fn install_current_thread_policy(
        configuration: NativeStrictModeThreadPolicyConfiguration,
    ) -> Result<(), NativeStrictModeError> {
        validate_configuration(&configuration)?;
        install_snapshot(ThreadPolicySnapshot {
            initialized: true,
            policy: configuration.policy,
            penalty_sink: configuration.penalty_sink,
            listener: configuration.listener,
            listener_executor: configuration.listener_executor,
        });
        Ok(())
    }

    /// Returns the explicitly installed policy, not an invented permissive fallback.
    pub fn current_thread_policy() -> Option<NativeStrictModeThreadPolicy> {
        let snapshot = current_snapshot();
        snapshot.initialized.then_some(snapshot.policy)
    }

    /// SliceProvider.onBindSliceStrict: install the original target-SDK detectors and
    /// penaltyDeath while calling the subclass, then restore the exact incoming policy.
    pub fn slice_provider_thread_policy(target_sdk: i32) -> NativeStrictModeThreadPolicyLease {
        let mut saved = current_snapshot();
        saved.initialized = true;
        let mut detectors = DETECT_THREAD_DISK_READ | DETECT_THREAD_DISK_WRITE | DETECT_THREAD_NETWORK;
        if target_sdk >= 11 { detectors |= DETECT_THREAD_CUSTOM; }
        if target_sdk >= 23 { detectors |= DETECT_THREAD_RESOURCE_MISMATCH; }
        if target_sdk >= 26 { detectors |= DETECT_THREAD_UNBUFFERED_IO; }
        // Explicit ART GC has no corresponding operation in the Native process.
        install_snapshot(ThreadPolicySnapshot { initialized: true,
            policy: NativeStrictModeThreadPolicy::new(detectors | PENALTY_DEATH),
            penalty_sink: None, listener: None, listener_executor: None });
        NativeStrictModeThreadPolicyLease { saved: Some(saved),
            owner_thread: current_thread_id(), _thread_affinity: PhantomData }
    }

    /// ShortcutPackage.fromAppSearch's original fresh detectAll/penaltyLog
    /// policy. The caller is services.jar/system_server (CUR_DEVELOPMENT), so
    /// every Android operation detector is enabled. Explicit ART GC is a
    /// removed VM mechanism, not another platform initialization dependency.
    /// The exact old policy object/routes/listener are restored in finally.
    pub fn shortcut_appsearch_thread_policy() -> NativeStrictModeThreadPolicyLease {
        let mut saved = current_snapshot();
        // Original getThreadPolicy() materializes LAX when none was installed.
        saved.initialized = true;
        install_snapshot(ThreadPolicySnapshot { initialized: true,
            policy: NativeStrictModeThreadPolicy::new(DETECT_THREAD_DISK_READ
                | DETECT_THREAD_DISK_WRITE | DETECT_THREAD_NETWORK
                | DETECT_THREAD_CUSTOM | DETECT_THREAD_RESOURCE_MISMATCH
                | DETECT_THREAD_UNBUFFERED_IO | PENALTY_LOG),
            penalty_sink: None, listener: None, listener_executor: None });
        NativeStrictModeThreadPolicyLease { saved: Some(saved),
            owner_thread: current_thread_id(), _thread_affinity: PhantomData }
    }

    /// API-34 `new ThreadPolicy.Builder().permitDiskReads().build()` followed by
    /// `setThreadPolicy`, `runnable.run`, and `setThreadPolicy(old)` as used by WMS's
    /// LetterboxConfigurationPersister. A fresh Builder is lax and clears the previous
    /// listener and penalty routes; the original has no finally, so an escaping error
    /// leaves that fresh policy installed on the caller's thread.
    pub fn with_fresh_lax_thread_policy_no_finally<T, E>(
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let mut saved = current_snapshot();
        // getThreadPolicy() materializes a lax ThreadPolicy even when no policy was
        // previously installed; the final setThreadPolicy(old) installs that snapshot.
        saved.initialized = true;
        install_snapshot(ThreadPolicySnapshot {
            initialized: true,
            policy: NativeStrictModeThreadPolicy::lax(),
            penalty_sink: None,
            listener: None,
            listener_executor: None,
        });
        let value = operation()?;
        install_snapshot(saved);
        Ok(value)
    }

    /// Temporarily permits both disk reads and disk writes on the current thread.
    pub fn allow_thread_disk_writes(
    ) -> Result<NativeStrictModeDiskAccessLease, NativeStrictModeError> {
        Self::allow_disk_access(DETECT_THREAD_DISK_READ | DETECT_THREAD_DISK_WRITE)
    }

    /// Temporarily permits disk reads on the current thread.
    pub fn allow_thread_disk_reads(
    ) -> Result<NativeStrictModeDiskAccessLease, NativeStrictModeError> {
        Self::allow_disk_access(DETECT_THREAD_DISK_READ)
    }

    /// API-34 `allowThreadDiskReadsMask` for Policy's HDMI sysfs probe. Unlike the
    /// object-returning lease above, this hidden mask API also accepts an untouched
    /// LAX thread: `getThreadPolicyMask()` is then zero and the entry does not install
    /// a new policy. Dropping the lease performs the original unconditional
    /// `setThreadPolicyMask(oldMask)` in `finally`, including Binder/BlockGuard sync.
    pub fn allow_thread_disk_reads_mask() -> NativeStrictModeDiskAccessLease {
        Self::allow_disk_access_mask(DETECT_THREAD_DISK_READ)
    }

    /// API-34 allowThreadDiskWritesMask, with the same mask-only finally restoration.
    pub fn allow_thread_disk_writes_mask() -> NativeStrictModeDiskAccessLease {
        Self::allow_disk_access_mask(DETECT_THREAD_DISK_READ | DETECT_THREAD_DISK_WRITE)
    }

    fn allow_disk_access_mask(permitted_detection_bits: i32) -> NativeStrictModeDiskAccessLease {
        let saved = current_snapshot();
        let old_mask = if saved.initialized { saved.policy.mask() } else { 0 };
        let new_mask = old_mask & !permitted_detection_bits;
        let permitted = if new_mask == old_mask {
            saved.clone()
        } else {
            ThreadPolicySnapshot {
                initialized: true,
                policy: NativeStrictModeThreadPolicy::new(new_mask),
                penalty_sink: saved.penalty_sink.clone(),
                listener: saved.listener.clone(),
                listener_executor: saved.listener_executor.clone(),
            }
        };
        if new_mask != old_mask {
            install_snapshot(permitted.clone());
        }
        NativeStrictModeDiskAccessLease {
            owner_thread: current_thread_id(),
            saved: Some(saved),
            mask_only: true,
            writes_allowed: permitted,
            _thread_affinity: PhantomData,
        }
    }

    fn allow_disk_access(
        permitted_detection_bits: i32,
    ) -> Result<NativeStrictModeDiskAccessLease, NativeStrictModeError> {
        let mut saved = current_snapshot();
        let old_mask = if saved.initialized { saved.policy.mask() } else { 0 };
        let new_mask = old_mask & !permitted_detection_bits;
        let mut writes_allowed = ThreadPolicySnapshot {
            initialized: saved.initialized,
            policy: NativeStrictModeThreadPolicy::new(
                new_mask,
            ),
            penalty_sink: saved.penalty_sink.clone(),
            listener: saved.listener.clone(),
            listener_executor: saved.listener_executor.clone(),
        };
        // API-34 allowThreadDisk*Mask leaves an unchanged policy untouched. The returned
        // ThreadPolicy still materializes the old LAX policy, installed by the caller's finally.
        if new_mask != old_mask {
            writes_allowed.initialized = true;
            install_snapshot(writes_allowed.clone());
        }
        saved.initialized = true;
        Ok(NativeStrictModeDiskAccessLease {
            owner_thread: current_thread_id(),
            saved: Some(saved),
            mask_only: false,
            writes_allowed,
            _thread_affinity: PhantomData,
        })
    }

    pub fn note_disk_read() -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_DISK_READ,
            NativeStrictModeViolationKind::DiskRead,
            false,
        )
    }

    pub fn note_disk_write() -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_DISK_WRITE,
            NativeStrictModeViolationKind::DiskWrite,
            false,
        )
    }

    pub fn note_network() -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_NETWORK,
            NativeStrictModeViolationKind::Network,
            true,
        )
    }

    pub fn note_custom_slow_call(name: impl Into<String>) -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_CUSTOM,
            NativeStrictModeViolationKind::CustomSlowCall(name.into()),
            false,
        )
    }

    pub fn note_resource_mismatch(detail: impl Into<String>) -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_RESOURCE_MISMATCH,
            NativeStrictModeViolationKind::ResourceMismatch(detail.into()),
            false,
        )
    }

    pub fn note_unbuffered_io() -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_UNBUFFERED_IO,
            NativeStrictModeViolationKind::UnbufferedIo,
            false,
        )
    }

    pub fn note_explicit_gc() -> Result<(), NativeStrictModeError> {
        note_violation(
            DETECT_THREAD_EXPLICIT_GC,
            NativeStrictModeViolationKind::ExplicitGc,
            false,
        )
    }
}

/// Original setThreadPolicy(oldPolicy) finally scope, including the original
/// listener/executor and penalty routes, not merely a saved detection mask.
#[must_use = "the original thread policy must remain installed until finally"]
pub struct NativeStrictModeThreadPolicyLease {
    saved: Option<ThreadPolicySnapshot>,
    owner_thread: ThreadId,
    _thread_affinity: PhantomData<Rc<()>>,
}
impl Drop for NativeStrictModeThreadPolicyLease {
    fn drop(&mut self) {
        if self.owner_thread != current_thread_id() {
            abort_unrestorable_scope("thread policy finally",
                NativeStrictModeError::CrossThreadUse("thread policy finally"));
        }
        if let Some(saved) = self.saved.take() { install_snapshot(saved); }
    }
}

/// One exact saved thread policy from `allowThreadDiskReads/Writes`.
#[must_use = "the disk-access lease must remain alive across the permitted operation"]
pub struct NativeStrictModeDiskAccessLease {
    owner_thread: ThreadId,
    saved: Option<ThreadPolicySnapshot>,
    mask_only: bool,
    writes_allowed: ThreadPolicySnapshot,
    _thread_affinity: PhantomData<Rc<()>>,
}

impl NativeStrictModeDiskAccessLease {
    fn ensure_owner(&self, operation: &'static str) -> Result<(), NativeStrictModeError> {
        if self.owner_thread == current_thread_id() {
            Ok(())
        } else {
            Err(NativeStrictModeError::CrossThreadUse(operation))
        }
    }

    fn restore_saved(&mut self) -> Result<(), NativeStrictModeError> {
        self.ensure_owner("StrictMode disk-access lease restoration")?;
        let saved = self.saved.take().ok_or(NativeStrictModeError::ScopeOrder(
            "StrictMode disk-access lease restoration",
        ))?;
        if self.mask_only {
            // setThreadPolicyMask restores only the mask. An intervening real callback may
            // have installed a new listener/executor; those ThreadLocals are not rolled back.
            let mut current = current_snapshot();
            current.policy = saved.policy;
            current.initialized |= saved.policy.mask() != 0;
            install_snapshot(current);
        } else { install_snapshot(saved); }
        Ok(())
    }

    /// Leave the permitted policy installed when an original failure occurs before entering
    /// the caller's try/finally (KernelCpuSpeedReader.readAbsolute's array allocation).
    /// This drops only the saved local snapshot, with no policy or identity mutation.
    pub fn abandon_restore(mut self) { self.saved.take(); }

    /// Unconditionally restores the exact preceding policy.
    pub fn finish(mut self) -> Result<(), NativeStrictModeError> {
        self.restore_saved()
    }

    /// Completes API-34's bind-time provider/application disk-I/O policy rule.
    ///
    /// A caller that starts ContentProviders during application binding must use this instead of
    /// unconditional [`Self::finish`]: target SDKs before O MR1 restore the prior policy, while a
    /// modern application's policy change remains installed. The ActivityThread trait adapter
    /// lives in `libnative_strictmode_activitythread_adapter`; this core method carries no
    /// ActivityThread dependency or copied ActivityThread state.
    pub fn finish_content_provider_startup(
        mut self,
        target_sdk_version: i32,
    ) -> Result<(), NativeStrictModeError> {
        self.ensure_owner("ContentProvider StrictMode startup lease")?;
        let current = current_snapshot();
        if target_sdk_version < API_27_O_MR1 || current.equivalent_to(&self.writes_allowed) {
            self.restore_saved()
        } else {
            // API-34 keeps a new policy installed by a modern application's startup code.
            self.saved.take();
            Ok(())
        }
    }
}

impl Drop for NativeStrictModeDiskAccessLease {
    fn drop(&mut self) {
        if self.saved.is_none() {
            return;
        }
        if let Err(error) = self.restore_saved() {
            abort_unrestorable_scope("disk-access lease drop", error);
        }
    }
}

type WireResult<T> = Result<T, i32>;

fn wire_write_i32(parcel: *mut c_void, value: i32) -> WireResult<()> {
    let status = unsafe { native_strictmode_parcel_write_i32(parcel, value) };
    if status == STATUS_OK {
        Ok(())
    } else {
        Err(status)
    }
}

fn wire_write_i64(parcel: *mut c_void, value: i64) -> WireResult<()> {
    let status = unsafe { native_strictmode_parcel_write_i64(parcel, value) };
    if status == STATUS_OK {
        Ok(())
    } else {
        Err(status)
    }
}

fn wire_write_optional_bytes(parcel: *mut c_void, value: Option<&[u8]>) -> WireResult<()> {
    let (data, length, present) = match value {
        Some(value) => (value.as_ptr(), value.len(), 1),
        None => (std::ptr::null(), 0, 0),
    };
    let status =
        unsafe { native_strictmode_parcel_write_optional_bytes(parcel, data, length, present) };
    if status == STATUS_OK {
        Ok(())
    } else {
        Err(status)
    }
}

fn wire_write_string(parcel: *mut c_void, value: Option<&str>) -> WireResult<()> {
    wire_write_optional_bytes(parcel, value.map(str::as_bytes))
}

fn wire_write_count(parcel: *mut c_void, count: usize) -> WireResult<()> {
    let count = i32::try_from(count).map_err(|_| STATUS_BAD_VALUE)?;
    wire_write_i32(parcel, count)
}

fn wire_read_i32(parcel: *const c_void, header_end: usize) -> WireResult<i32> {
    let mut value = 0;
    let status = unsafe { native_strictmode_parcel_read_i32(parcel, header_end, &mut value) };
    if status == STATUS_OK {
        Ok(value)
    } else {
        Err(status)
    }
}

fn wire_read_i64(parcel: *const c_void, header_end: usize) -> WireResult<i64> {
    let mut value = 0;
    let status = unsafe { native_strictmode_parcel_read_i64(parcel, header_end, &mut value) };
    if status == STATUS_OK {
        Ok(value)
    } else {
        Err(status)
    }
}

fn wire_read_optional_bytes(
    parcel: *const c_void,
    header_end: usize,
) -> WireResult<Option<Vec<u8>>> {
    let mut owned = NativeOwnedBytes::empty();
    let status =
        unsafe { native_strictmode_parcel_read_optional_bytes(parcel, header_end, &mut owned) };
    if status != STATUS_OK {
        return Err(status);
    }
    if owned.present == 0 {
        return Ok(None);
    }
    let value = if owned.length == 0 {
        Vec::new()
    } else {
        if owned.data.is_null() {
            return Err(STATUS_BAD_VALUE);
        }
        unsafe { std::slice::from_raw_parts(owned.data, owned.length) }.to_vec()
    };
    unsafe { native_strictmode_free_bytes(owned.data) };
    Ok(Some(value))
}

fn wire_read_optional_string(
    parcel: *const c_void,
    header_end: usize,
) -> WireResult<Option<String>> {
    wire_read_optional_bytes(parcel, header_end)?
        .map(String::from_utf8)
        .transpose()
        .map_err(|_| STATUS_BAD_VALUE)
}

fn wire_read_count(
    parcel: *const c_void,
    header_end: usize,
    minimum_item_bytes: usize,
) -> WireResult<usize> {
    let count = wire_read_i32(parcel, header_end)?;
    let count = usize::try_from(count).map_err(|_| STATUS_BAD_VALUE)?;
    let position = unsafe { native_strictmode_parcel_data_position(parcel) };
    if position > header_end
        || minimum_item_bytes
            .checked_mul(count)
            .filter(|minimum| *minimum <= header_end - position)
            .is_none()
    {
        return Err(STATUS_BAD_VALUE);
    }
    Ok(count)
}

fn wire_write_stack(parcel: *mut c_void, stack: &NativeStrictModeStackTrace) -> WireResult<()> {
    let frames = stack.frames().map_err(|error| match error {
        NativeStrictModeError::DiagnosticCapture(status) => status,
        _ => unreachable!("stack accessor returns only its original decoder status"),
    })?;
    wire_write_count(parcel, frames.len())?;
    for (index, frame) in frames.iter().enumerate() {
        let identity = stack.frame_identity(index).map_err(|error| match error {
            NativeStrictModeError::DiagnosticCapture(status) => status,
            _ => unreachable!("identity accessor returns its original status"),
        })?;
        wire_write_i64(parcel, identity.origin.elf_start_offset as i64)?;
        for value in identity.origin.file_identity { wire_write_i64(parcel, value as i64)?; }
        wire_write_i64(parcel, frame.relative_pc as i64)?;
        wire_write_i64(parcel, frame.function_offset as i64)?;
        wire_write_optional_bytes(parcel, frame.map_name.as_deref())?;
        wire_write_optional_bytes(parcel, frame.function_name.as_deref())?;
    }
    Ok(())
}

fn wire_read_stack(
    parcel: *const c_void,
    header_end: usize,
) -> WireResult<NativeStrictModeStackTrace> {
    // Six original numeric identity facts, two PCs/offsets and two byte lengths.
    let frame_count = wire_read_count(parcel, header_end, 72)?;
    if frame_count > MAX_NATIVE_STACK_FRAMES {
        return Err(STATUS_BAD_VALUE);
    }
    let mut frames = Vec::with_capacity(frame_count);
    let mut origins = Vec::with_capacity(frame_count);
    for _ in 0..frame_count {
        let elf_start_offset = wire_read_i64(parcel, header_end)? as u64;
        let mut file_identity = [0; 5];
        for value in &mut file_identity { *value = wire_read_i64(parcel, header_end)? as u64; }
        origins.push(FrameOrigin { elf_start_offset, file_identity });
        frames.push(NativeStrictModeStackFrame {
            relative_pc: wire_read_i64(parcel, header_end)? as u64,
            function_offset: wire_read_i64(parcel, header_end)? as u64,
            map_name: wire_read_optional_bytes(parcel, header_end)?,
            function_name: wire_read_optional_bytes(parcel, header_end)?,
        });
    }
    Ok(NativeStrictModeStackTrace { frames: Arc::new(StackFrames::Owned { frames, origins }) })
}

fn violation_kind_wire_parts(kind: &NativeStrictModeViolationKind) -> (i32, Option<&str>) {
    match kind {
        NativeStrictModeViolationKind::DiskRead => (1, None),
        NativeStrictModeViolationKind::DiskWrite => (2, None),
        NativeStrictModeViolationKind::Network => (3, None),
        NativeStrictModeViolationKind::CustomSlowCall(detail) => (4, Some(detail)),
        NativeStrictModeViolationKind::ResourceMismatch(detail) => (5, Some(detail)),
        NativeStrictModeViolationKind::UnbufferedIo => (6, None),
        NativeStrictModeViolationKind::ExplicitGc => (7, None),
    }
}

fn violation_kind_from_wire(
    code: i32,
    detail: Option<String>,
) -> WireResult<NativeStrictModeViolationKind> {
    match (code, detail) {
        (1, None) => Ok(NativeStrictModeViolationKind::DiskRead),
        (2, None) => Ok(NativeStrictModeViolationKind::DiskWrite),
        (3, None) => Ok(NativeStrictModeViolationKind::Network),
        (4, Some(detail)) => Ok(NativeStrictModeViolationKind::CustomSlowCall(detail)),
        (5, Some(detail)) => Ok(NativeStrictModeViolationKind::ResourceMismatch(detail)),
        (6, None) => Ok(NativeStrictModeViolationKind::UnbufferedIo),
        (7, None) => Ok(NativeStrictModeViolationKind::ExplicitGc),
        _ => Err(STATUS_BAD_VALUE),
    }
}

fn wire_write_option_u32(parcel: *mut c_void, value: Option<u32>) -> WireResult<()> {
    match value {
        Some(value) => {
            wire_write_i32(parcel, 1)?;
            wire_write_i64(parcel, i64::from(value))
        }
        None => wire_write_i32(parcel, 0),
    }
}

fn wire_read_option_u32(parcel: *const c_void, header_end: usize) -> WireResult<Option<u32>> {
    match wire_read_i32(parcel, header_end)? {
        0 => Ok(None),
        1 => u32::try_from(wire_read_i64(parcel, header_end)?)
            .map(Some)
            .map_err(|_| STATUS_BAD_VALUE),
        _ => Err(STATUS_BAD_VALUE),
    }
}

fn wire_write_option_u64(parcel: *mut c_void, value: Option<u64>) -> WireResult<()> {
    match value {
        Some(value) => {
            wire_write_i32(parcel, 1)?;
            wire_write_i64(parcel, value as i64)
        }
        None => wire_write_i32(parcel, 0),
    }
}

fn wire_read_option_u64(parcel: *const c_void, header_end: usize) -> WireResult<Option<u64>> {
    match wire_read_i32(parcel, header_end)? {
        0 => Ok(None),
        1 => Ok(Some(wire_read_i64(parcel, header_end)? as u64)),
        _ => Err(STATUS_BAD_VALUE),
    }
}

fn wire_write_tags(parcel: *mut c_void, tags: Option<&[String]>) -> WireResult<()> {
    let Some(tags) = tags else {
        return wire_write_i32(parcel, -1);
    };
    wire_write_count(parcel, tags.len())?;
    for tag in tags {
        wire_write_string(parcel, Some(tag))?;
    }
    Ok(())
}

fn wire_read_tags(parcel: *const c_void, header_end: usize) -> WireResult<Option<Vec<String>>> {
    let count = wire_read_i32(parcel, header_end)?;
    if count == -1 {
        return Ok(None);
    }
    let count = usize::try_from(count).map_err(|_| STATUS_BAD_VALUE)?;
    let position = unsafe { native_strictmode_parcel_data_position(parcel) };
    if count > MAX_SPAN_TAGS || position > header_end || count > (header_end - position) / 4 {
        return Err(STATUS_BAD_VALUE);
    }
    let mut tags = Vec::with_capacity(count);
    for _ in 0..count {
        tags.push(wire_read_optional_string(parcel, header_end)?.ok_or(STATUS_BAD_VALUE)?);
    }
    Ok(Some(tags))
}

fn wire_write_violation(
    parcel: *mut c_void,
    violation: &NativeStrictModeViolation,
) -> WireResult<()> {
    let (kind, detail) = violation_kind_wire_parts(&violation.kind);
    wire_write_i32(parcel, kind)?;
    wire_write_string(parcel, detail)?;
    wire_write_stack(parcel, &violation.stack)?;
    wire_write_count(parcel, violation.binder_stack.len())?;
    for stack in &violation.binder_stack {
        wire_write_stack(parcel, stack)?;
    }
    wire_write_i32(parcel, violation.penalty_mask)?;
    wire_write_i32(parcel, violation.duration_millis)?;
    wire_write_i32(
        parcel,
        i32::try_from(violation.violation_num_this_loop).map_err(|_| STATUS_BAD_VALUE)?,
    )?;
    wire_write_option_u32(parcel, violation.num_animations_running)?;
    wire_write_i64(parcel, violation.violation_uptime_millis as i64)?;
    wire_write_option_u64(parcel, violation.num_instances)?;
    wire_write_string(parcel, violation.broadcast_intent_action.as_deref())?;
    wire_write_tags(parcel, violation.tags.as_deref())
}

fn wire_read_violation(
    parcel: *const c_void,
    header_end: usize,
) -> WireResult<NativeStrictModeViolation> {
    let kind_code = wire_read_i32(parcel, header_end)?;
    let detail = wire_read_optional_string(parcel, header_end)?;
    let stack = wire_read_stack(parcel, header_end)?;
    let binder_stack_count = wire_read_count(parcel, header_end, 4)?;
    let mut binder_stack = Vec::with_capacity(binder_stack_count);
    for _ in 0..binder_stack_count {
        binder_stack.push(wire_read_stack(parcel, header_end)?);
    }
    let penalty_mask = wire_read_i32(parcel, header_end)?;
    let duration_millis = wire_read_i32(parcel, header_end)?;
    let violation_num_this_loop =
        u32::try_from(wire_read_i32(parcel, header_end)?).map_err(|_| STATUS_BAD_VALUE)?;
    let num_animations_running = wire_read_option_u32(parcel, header_end)?;
    let violation_uptime_millis = wire_read_i64(parcel, header_end)? as u64;
    let num_instances = wire_read_option_u64(parcel, header_end)?;
    let broadcast_intent_action = wire_read_optional_string(parcel, header_end)?;
    let tags = wire_read_tags(parcel, header_end)?;
    Ok(NativeStrictModeViolation {
        kind: violation_kind_from_wire(kind_code, detail)?,
        stack,
        binder_stack,
        penalty_mask,
        violation_uptime_millis,
        duration_millis,
        violation_num_this_loop,
        num_animations_running,
        broadcast_intent_action,
        tags,
        num_instances,
        original_throwable: None,
    })
}

fn callback_transaction_start() -> Result<(), NativeStrictModeError> {
    THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        let previous = state.snapshot.clone();
        state.binder_transactions.push(BinderTransactionScope {
            previous,
            gathered: Vec::new(),
        });
    });
    Ok(())
}

fn callback_policy_change(policy: i32) -> Result<(), NativeStrictModeError> {
    // StrictMode.onBinderStrictModePolicyChange calls setBlockGuardPolicy directly. Parcel
    // enforcement can also occur in a local Binder transaction, without a driver-dispatch
    // frame. Synchronize only the mask; listeners/executors and transaction restoration are
    // separate state and must not be replaced with a saved frame's values here.
    THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.snapshot.initialized = true;
        state.snapshot.policy = NativeStrictModeThreadPolicy::new(policy);
    });
    block_guard::sync_thread(policy);
    Ok(())
}

fn callback_transaction_end() -> Result<(), NativeStrictModeError> {
    let previous = THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        let transaction =
            state
                .binder_transactions
                .pop()
                .ok_or(NativeStrictModeError::ScopeOrder(
                    "Binder StrictMode transaction completion",
                ))?;
        if !transaction.gathered.is_empty() {
            return Err(NativeStrictModeError::ScopeOrder(
                "Binder StrictMode gathered-violation completion",
            ));
        }
        Ok(transaction.previous)
    })?;
    // libbinder restores its own IPC policy after this callback. Restore only StrictMode's
    // parallel TLS here so nested dispatch and pooled-thread reuse recover their exact predecessor.
    let mask = previous.policy.mask();
    let displaced = THREAD_STATE.with(|state| {
        std::mem::replace(&mut state.borrow_mut().snapshot, previous)
    });
    block_guard::sync_thread(mask);
    drop(displaced);
    Ok(())
}

fn callback_write_gathered_violations(parcel: *mut c_void) -> WireResult<()> {
    if parcel.is_null() {
        return Err(STATUS_BAD_VALUE);
    }
    let violations = THREAD_STATE.with(|state| {
        let mut state = state.borrow_mut();
        std::mem::take(current_gathered_mut(&mut state))
    });
    let count = violations.len().min(MAX_BINDER_VIOLATIONS);
    wire_write_i32(parcel, NATIVE_VIOLATION_PAYLOAD_MAGIC)?;
    wire_write_i32(parcel, NATIVE_VIOLATION_PAYLOAD_VERSION)?;
    wire_write_count(parcel, count)?;
    for violation in violations.iter().take(count) {
        wire_write_violation(parcel, violation)?;
    }
    Ok(())
}

fn callback_read_and_handle_violations(parcel: *const c_void, header_end: usize) -> WireResult<()> {
    if parcel.is_null() || wire_read_i32(parcel, header_end)? != NATIVE_VIOLATION_PAYLOAD_MAGIC {
        return Err(STATUS_BAD_VALUE);
    }
    if wire_read_i32(parcel, header_end)? != NATIVE_VIOLATION_PAYLOAD_VERSION {
        return Err(STATUS_BAD_VALUE);
    }
    let count = wire_read_count(parcel, header_end, 4)?;
    if count > MAX_BINDER_VIOLATIONS {
        return Err(STATUS_BAD_VALUE);
    }
    let local_call_site = capture_native_stack().map_err(|error| match error {
        NativeStrictModeError::DiagnosticCapture(status) => status,
        _ => STATUS_BAD_VALUE,
    })?;
    let currently_gathering = current_snapshot().policy.mask() & PENALTY_GATHER != 0;
    for _ in 0..count {
        let mut violation = wire_read_violation(parcel, header_end)?;
        if violation.penalty_mask & PENALTY_GATHER == 0
            || violation.penalty_mask & !PENALTY_ALL != 0
        {
            return Err(STATUS_BAD_VALUE);
        }
        violation.binder_stack.insert(0, local_call_site.clone());
        if !currently_gathering {
            violation.penalty_mask &= !PENALTY_GATHER;
        }
        let snapshot = current_snapshot();
        let pending = PendingViolation {
            violation,
            penalty_sink: snapshot.penalty_sink,
            listener: snapshot.listener,
            listener_executor: snapshot.listener_executor,
        };
        let result = if currently_gathering {
            // This is an intermediate synchronous Binder caller. Keep the record in the exact
            // current transaction scope so its reply can propagate it outward even if this thread
            // also owns a Looper; timing belongs to the eventual non-gathering root.
            deliver_violation(pending)
        } else {
            handle_pending_violation(pending)
        };
        if let Err(error) = result {
            abort_unrestorable_scope("handling a returned Binder StrictMode violation", error);
        }
    }
    Ok(())
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_transaction_start() {
    if let Err(error) = callback_transaction_start() {
        abort_unrestorable_scope("starting a Binder StrictMode transaction", error);
    }
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_policy_change(policy: i32) {
    if let Err(error) = callback_policy_change(policy) {
        abort_unrestorable_scope("synchronizing a Binder StrictMode caller policy", error);
    }
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_transaction_end() {
    if let Err(error) = callback_transaction_end() {
        abort_unrestorable_scope("ending a Binder StrictMode transaction", error);
    }
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_has_gathered_violations() -> u8 {
    THREAD_STATE.with(|state| u8::from(!current_gathered(&state.borrow()).is_empty()))
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_write_gathered_violations(parcel: *mut c_void) -> i32 {
    callback_write_gathered_violations(parcel).map_or_else(|status| status, |()| STATUS_OK)
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_read_and_handle_violations(
    parcel: *const c_void,
    header_end: usize,
) -> i32 {
    callback_read_and_handle_violations(parcel, header_end)
        .map_or_else(|status| status, |()| STATUS_OK)
}

#[no_mangle]
pub extern "C" fn native_strictmode_callback_clear_gathered_violations() {
    clear_gathered_violations();
}

/// Clears gathered violations on the current Binder dispatch thread.
pub fn clear_gathered_violations() {
    THREAD_STATE.with(|state| current_gathered_mut(&mut state.borrow_mut()).clear());
}
