// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow java.util.Random instance boundary for Sync's seeded bounded draws.

#[cfg(not(native_framework_libcore))]
extern crate self as native_java_random_abi;

use std::ffi::c_void;

/// Completion of the original bounded draw. Failure transfers one Runtime-owned lease;
/// the seed has not advanced for a non-positive bound.
#[repr(C)]
pub struct DrawResult {
    /// Original bounded draw, meaningful only on successful completion.
    pub value: i32,
    /// Original owned failure handle, null on success.
    pub failure: *mut c_void,
}

/// One original Random instance and its resident nextInt/Drop operations.
#[repr(C)]
pub struct RandomReference {
    /// Original independently seeded instance, owned by this reference.
    pub data: *mut c_void,
    /// Draws from that same instance, preserving the invalid-bound failure point.
    pub next_int: unsafe extern "C" fn(*const c_void, i32) -> DrawResult,
    /// Original nextFloat on that same instance: next(24) / (1 << 24).
    pub next_float: unsafe extern "C" fn(*const c_void) -> f32,
    /// Releases the instance in its allocating producer.
    pub release: unsafe extern "C" fn(*mut c_void),
}
unsafe impl Send for RandomReference {}
unsafe impl Sync for RandomReference {}

extern "C" {
    /// Creates one independently seeded Random; the caller owns the returned handle.
    pub fn native_java_random_create(seed: i64) -> RandomReference;
}
