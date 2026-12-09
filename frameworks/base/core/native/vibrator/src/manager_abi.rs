// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IVibratorManagerService local-interface ABI; no authority or process cache.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_context_abi::StatusRef;
pub const DESCRIPTOR: &str = "android.os.IVibratorManagerService";
pub type IdsResult = unsafe extern "C" fn(*mut c_void, *const i32, usize, bool, StatusRef);
pub type InfoResult = unsafe extern "C" fn(*mut c_void, *const crate::native_vibrator_info::InfoLease, StatusRef);
#[repr(C)]
pub struct ManagerTable {
    pub ids: unsafe extern "C" fn(*mut c_void, IdsResult, *mut c_void),
    pub info: unsafe extern "C" fn(*mut c_void, i32, InfoResult, *mut c_void),
}
