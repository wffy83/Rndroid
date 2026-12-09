// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_void;
pub const SERVICE: &str = "com.android.server.uri.UriGrantsManagerInternal";
#[repr(C)]
pub struct InternalTable {
    pub system_ready: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub check_uri: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, u32, u32,
        *mut bool) -> *mut c_void,
    /// Nullable UTF-8 package name; invokes the original LocalService mutation in UGM.
    pub remove_for_package: unsafe extern "C" fn(*const c_void, *const u8, usize,
        i32, bool, bool) -> *mut c_void,
    #[cfg(target_os = "android")]
    pub new_owner: unsafe fn(*const c_void, &std::sync::Arc<native_framework::native_local_services::LocalService>,
        &[u16]) -> Result<binder::SpIBinder, native_framework::native_handler_runtime::CallbackFailure>,
    #[cfg(target_os = "android")]
    pub revoke_from_owner: unsafe fn(*const c_void, Option<&binder::SpIBinder>,
        Option<&native_framework::native_content_runtime::ContentUri>, u32, i32,
        Option<&str>, i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>,
}
