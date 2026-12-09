// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous output for IPackageManager.getHomeActivities.

use native_application_abi::Reference;
use std::ffi::c_void;

/// Output list stays exclusively borrowed by the SDK until the call returns.
#[repr(C)]
pub struct CandidateOutput {
    pub(crate) context: *mut c_void,
    pub(crate) assign: unsafe extern "C" fn(*mut c_void, usize, *const Reference) -> bool,
    pub(crate) finish: unsafe extern "C" fn(*mut c_void, usize),
}
