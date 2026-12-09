// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Account's selected Stub local-interface operation. No state or Rust ABI crosses images.
use std::ffi::c_void;
pub(in crate::native_account_client) use native_context_abi::StatusRef;
pub(in crate::native_account_client) const DESCRIPTOR: &str = "com.android.server.accounts.nativeaccount.INativeAccount";
pub(in crate::native_account_client) type Complete = unsafe extern "C" fn(*mut c_void, StatusRef);
#[repr(C)]
pub(in crate::native_account_client) struct AccessTable {
    pub on_access: unsafe extern "C" fn(*mut c_void, *const u8, usize, Complete, *mut c_void),
}
