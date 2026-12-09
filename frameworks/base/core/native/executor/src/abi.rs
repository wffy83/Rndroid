// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Internal C ABI; handles and callback contexts are owned, report strings are borrowed.
use std::ffi::c_void;

#[repr(C)]
pub(crate) struct ForeignTask {
    pub context: *mut c_void,
    // No unwind may cross either callback. run is called at most once; release exactly once.
    pub run: unsafe extern "C" fn(*mut c_void) -> native_future_task_abi::UncaughtFailure,
    pub release: unsafe extern "C" fn(*mut c_void),
}

// Context must contain a Send task; the receiver serializes run and release.
unsafe impl Send for ForeignTask {}
