// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::Object;
use native_application_abi::Reference;
use std::ffi::c_void;

#[repr(C)]
/// Original checked-change listener and its Looper-local instance loan.
pub struct Listener {
    /// Lifetime operations for the instance on the original Looper.
    pub instance: Reference,
    /// Dispatch on the original CompoundButton owner.
    pub invoke: unsafe extern "C" fn(*const c_void, &Object, bool) -> *mut c_void,
}
