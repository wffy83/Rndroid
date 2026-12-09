// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
use std::ffi::c_void;
use super::result_types::{Completion, UncaughtFailure};
pub use super::context_types::StatusRef;

// kind: 0 success, 1 unchanged failure, 2 register RemoteException with cause,
// 3 unregister RemoteException WITHOUT cause. Never pass Rust errors/allocations across ABI.
#[repr(C)]
pub struct Outcome {
    pub kind: u32,
    pub exception: i32,
    pub transport: i32,
    pub service_specific: i32,
    pub request_size: i32, // -1 means no captured proxy request size.
    pub message: *const u8,
    pub message_length: usize,
    // Transfers the original canonical Runtime failure handle to the SDK.
    // No Rust representation crosses the existing Android API completion.
    pub original_failure: *mut c_void,
}
pub type Complete = unsafe extern "C" fn(*mut c_void, *const Outcome);
// Synchronous capture AFTER service lookup. Transfers one callback context; the shared owner
// constructs PullAtomCallbackInternal and owns its Binder. No host-supplied wrapper policy.
pub type MakeCallback = unsafe extern "C" fn(*mut c_void) -> PullCallback;

#[repr(C)]
pub struct EventView { pub bytes: *const u8, pub length: usize }
// Borrow the actual callback Status, including its original local exception lease. The shared
// owner copies/retains it synchronously before the producing image releases that Status.
pub type PullResult = unsafe extern "C" fn(*mut c_void, StatusRef,
    i32, *const EventView, usize);
#[repr(C)]
pub struct PullCallback {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, i32, PullResult, *mut c_void),
    pub release: unsafe extern "C" fn(*mut c_void),
    pub executor: PullExecutor,
    // Synchronous MakeCallback loan only; resident Provider takes an independent
    // complete source lease before publication and any foreign release.
    pub source:*const native_application_abi::Reference,
}

/// One Binder pull invocation; its callback and resultReceiver stay retained through the
/// executor's queue. `invoke` returns the FutureTask completion, not a synchronous Binder reply.
#[repr(C)]
pub struct PullWork {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void) -> Completion,
    pub release: unsafe extern "C" fn(*mut c_void),
}

/// The original `Executor.execute` rejection/failure boundary, without calling the work.
#[repr(C)]
pub enum ScheduleOutcome {
    Accepted,
    Rejected,
    Thrown(UncaughtFailure),
}

/// Caller-supplied executor reference; only the StatsManager owner constructs pull work.
#[repr(C)]
pub struct PullExecutor {
    pub context: *mut c_void,
    pub execute: Option<unsafe extern "C" fn(*mut c_void, PullWork) -> ScheduleOutcome>,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
}
