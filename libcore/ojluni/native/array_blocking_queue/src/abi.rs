// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected original ArrayBlockingQueue's reference-only Android API carrier.
use native_application_abi::SharedReference;
use std::ffi::c_void;
/// Same queued object, plus its independent allocating-code lease. The foreign
/// value's last release returns before the resident code lease is retired.
#[repr(C)]
pub struct Element {
    /// The original element allocation, not copied message fields or a peer.
    pub value: SharedReference,
    /// Independent code lease; never a substitute for a running task's root.
    pub source: SharedReference,
}
/// Original selected operation result. Code 1 is the actual interruptible
/// primitive's consumed InterruptedException, caught without reading its object
/// by LogBuffer. Code 2 transfers an original owned failure exactly once.
#[repr(C)]
pub struct Outcome {
    /// Zero succeeds; one is interruption; two carries failure.
    pub code: i32,
    /// Null except for one producer-owned failure at code two.
    pub failure: *mut c_void,
}
