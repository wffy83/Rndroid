// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous transport for TrafficStats.init; no Context or Binder registry is copied.
use std::ffi::c_void;

/// Result from the shared original class monitor and sStatsService owner.
#[repr(C)]
pub struct Outcome {
    /// 0 completed, 1 owned original IllegalStateException, 2 original callback failure.
    pub code: i32,
    /// Code1 transfers an original Throwable leaf; code2 transfers an owned CallbackFailure.
    pub failure: *mut c_void,
    /// Producer-declared operations borrowing the transferred original exception.
    pub readout: native_throwable_print_abi::BorrowedException,
}

/// Value and original failure from the two public per-UID byte-counter APIs.
#[repr(C)]
pub struct ByteCountOutcome {
    pub value: i64,
    pub outcome: Outcome,
}
