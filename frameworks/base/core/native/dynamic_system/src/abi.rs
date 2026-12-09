// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IDynamicSystemService's local-interface projection; no service, cache or property state.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_context_abi::StatusRef;
pub const DESCRIPTOR: &str = "android.os.image.IDynamicSystemService";
pub type QueryResult = unsafe extern "C" fn(*mut c_void, bool, StatusRef);
pub type Query = unsafe extern "C" fn(*mut c_void, QueryResult, *mut c_void);
#[repr(C)]
pub struct Table { pub is_in_use: Query, pub is_installed: Query }
