// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless narrow IoUtils ABI and acquired-result lifetime. No filesystem or policy state.
#![allow(missing_docs)]
use std::ffi::c_void;

/// All pointers borrow the result; the policy error remains owned by its original policy owner.
#[repr(C)]
pub struct View {
    pub kind: i32, pub operation: i32, pub errno: i32, pub capacity: i32,
    pub bytes: *const u8, pub length: usize,
    pub path: *const u16, pub path_length: usize,
    pub policy: *const native_block_guard_abi::Failure,
    pub utf16: *const u16, pub utf16_length: usize,
}
extern "C" {
    /// Borrowed original Throwable readout, null when the selected producer has none.
    pub fn native_io_utils_exception_readout(result: *const c_void) -> *const c_void;
    #[cfg(not(target_os = "android"))]
    pub fn native_io_utils_read_file_utf16(path: *const u16, length: usize) -> *mut c_void;
    pub fn native_io_utils_view(result: *const c_void, output: *mut View);
    pub fn native_io_utils_release(result: *mut c_void);
}

/// # Safety
/// The acquired result outlives the view and its borrowed pointers.
#[inline]
pub unsafe fn view_result(result: *const c_void) -> View {
    let mut view = std::mem::MaybeUninit::uninit();
    native_io_utils_view(result, view.as_mut_ptr());
    view.assume_init()
}

/// Retains successful UTF-16 data or the original structured error until dropped by the caller.
#[cfg(not(target_os = "android"))]
pub struct FileString { handle: *mut c_void, view: View }
#[cfg(not(target_os = "android"))]
impl FileString {
    pub fn read(path: &[u16]) -> Self {
        unsafe {
            let handle = native_io_utils_read_file_utf16(path.as_ptr(), path.len());
            Self { handle, view: view_result(handle) }
        }
    }
    pub fn text(&self) -> Option<&[u16]> {
        if self.view.kind != 0 { return None; }
        Some(unsafe { std::slice::from_raw_parts(self.view.utf16, self.view.utf16_length) })
    }
    /// Only these original IOException-compatible errors may trigger TimeZone's GMT fallback.
    pub fn is_io_error(&self) -> bool { (1..=3).contains(&self.view.kind) }
    pub fn error(&self) -> Option<&View> {
        if self.view.kind == 0 { None } else { Some(&self.view) }
    }
}
#[cfg(not(target_os = "android"))]
impl Drop for FileString {
    fn drop(&mut self) { unsafe { native_io_utils_release(self.handle) } }
}
