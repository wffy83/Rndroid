// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_void;
pub use native_context_abi::StatusRef;
pub const DESCRIPTOR: &str = "com.android.server.compat.nativecompat.INativePlatformCompat";
pub type Complete = unsafe extern "C" fn(*mut c_void, bool, StatusRef);
/// Folded Native query arguments. type/package/user or type/uid define distinct cache keys.
/// Package String units and completion contexts are synchronous borrows. Null and
/// empty are distinct; unpaired UTF-16 units are not converted before key comparison.
#[repr(C)]
pub struct Query {
    pub by_uid: bool, pub change_id: i64,
    pub package: *const u16, pub package_len: usize, pub uid: i32, pub user_id: i32,
}
#[repr(C)]
pub struct LocalCompat {
    pub query: unsafe extern "C" fn(*mut c_void, *const Query, Complete, *mut c_void),
}
