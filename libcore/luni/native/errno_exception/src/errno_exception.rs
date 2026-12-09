// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.system.ErrnoException.getMessage and its original OsConstants/Libcore.os calls.
mod os_constants;
mod lease;
pub use lease::ErrnoException;
use std::ffi::c_void;

extern "C" {
    fn native_libcore_io_error_message(errno: i32, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
}
unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, length: usize) {
    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, length));
}
/// Called at the original getMessage point, not when the underlying errno is first captured.
pub fn message(function_name: &str, errno: i32) -> String {
    let name = os_constants::errno_name(errno)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("errno {errno}"));
    let mut bytes = Vec::new();
    unsafe {
        native_libcore_io_error_message(
            errno,
            (&mut bytes as *mut Vec<u8>).cast(),
            append,
        );
    }
    // Bionic's error descriptions are ASCII; host descriptions are UTF-8. No Java text or
    // pathname is decoded here (IoBridge retains path UTF-16 separately).
    let description = String::from_utf8(bytes).expect("platform error message encoding");
    format!("{function_name} failed: {name} ({description})")
}
