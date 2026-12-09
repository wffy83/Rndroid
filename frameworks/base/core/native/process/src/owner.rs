// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Process.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original android.os.Process.sArgV0. AndroidRuntime retains argv memory and OS naming.
#![allow(missing_docs)]
#[cfg(target_os="android")]
mod user_handle_owner;
#[cfg(target_os="android")]
mod commands;
#[cfg(target_os="android")]
mod proc_lines;
#[cfg(target_os="android")]
mod proc_file;
#[cfg(target_os="android")]
pub use proc_file::{ProcOutputs, parse_proc_line, read_proc_file, parse_proc_line_longs, read_proc_file_longs};
#[cfg(target_os="android")]
mod pids;
#[cfg(target_os="android")]
pub use pids::{Pids, get_pids};
#[cfg(target_os="android")]
mod operations;
#[cfg(target_os="android")]
pub use operations::*;
#[cfg(target_os="android")]
pub use commands::get_pids_for_commands;
#[cfg(target_os="android")]
pub use proc_lines::read_proc_lines;
/// Original Process.getUidForPid projection through the unchanged shared readProcLines.
/// The initial -1 survives an open failure; after open the C++ parser owns clearing and
/// partial-prefix behavior. No stat-based UID replacement or process registry is used.
#[cfg(target_os="android")]
pub fn get_uid_for_pid(pid: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
    let path: Vec<u16> = format!("/proc/{pid}/status").encode_utf16().collect();
    let label: Vec<u16> = "Uid:".encode_utf16().collect();
    let mut values = [-1];
    read_proc_lines(Some(&path), Some(&[Some(&label)]), Some(&mut values))?;
    Ok(values[0] as i32)
}
use std::sync::{Arc, Mutex};
// Holding table: ARG_V0 / member / original Process.sArgV0 arbitrary UTF-16 value /
// next assignment or process exit; snapshots / external borrow / same immutable data /
// last snapshot release. AndroidRuntime owns the actual argv block and OS task name.
static ARG_V0: Mutex<Option<Arc<[u16]>>> = Mutex::new(None);
#[cfg(target_os="android")]
extern "C" { fn native_process_set_arg_v0_impl(name: *const u16, length: usize) -> i32; }
#[cfg(not(target_os="android"))]
extern "C" { fn native_android_runtime_set_arg_v0(name: *const std::os::raw::c_char) -> i32; }
/// Original field assignment precedes native effects; no lock crosses C++ or resource release.
/// This setter is private to the shared Process owner and its actual startup consumers.
pub fn set_arg_v0_utf16(name: &[u16]) -> i32 {
    let name: Arc<[u16]> = name.into();
    let previous = ARG_V0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(name.clone());
    drop(previous);
    #[cfg(target_os="android")]
    { unsafe { native_process_set_arg_v0_impl(name.as_ptr(), name.len()) } }
    #[cfg(not(target_os="android"))]
    {
        let text = String::from_utf16_lossy(&name);
        if text.is_empty() { return 0; }
        let mut bytes = text.into_bytes(); bytes.push(0);
        unsafe { native_android_runtime_set_arg_v0(bytes.as_ptr().cast()) }
    }
}
/// Complete nullable native argument check; Java Process's other members remain separate.
#[cfg(target_os="android")]
pub fn set_arg_v0_native(name: Option<&[u16]>) -> Result<(), native_handler_runtime::CallbackFailure> {
    let name = name.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    // A valid Native launcher installs the argument block before Process is callable.
    // The runtime's -3 means that startup contract was not established, not success.
    let code = unsafe { native_process_set_arg_v0_impl(name.as_ptr(), name.len()) };
    if code == 0 { Ok(()) } else {
        Err(native_throwable_sdk::runtime_exception_message(Some(
            &commands::ascii(b"AndroidRuntime argument block is not initialized"))))
    }
}
/// Same immutable Process.sArgV0 field; no consumer-side copy or UTF-16 loss.
pub fn my_process_name_utf16() -> Option<Arc<[u16]>> {
    ARG_V0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}
/// Existing Native startup/application names are UTF-8. The actual clients retain their
/// fallible UTF-8 projection; arbitrary Process UTF-16 snapshots use the method above.
pub fn set_arg_v0(name: &str) -> Result<(), String> {
    match set_arg_v0_utf16(&name.encode_utf16().collect::<Vec<_>>()) {
        0 => Ok(()), code => Err(format!("Process.setArgV0 failed: {code}")),
    }
}
pub fn my_process_name() -> Result<Option<String>, String> {
    my_process_name_utf16().map(|name| String::from_utf16(&name)
        .map_err(|error| format!("Process name is not valid UTF-8: {error}"))).transpose()
}
/// # Safety
/// name borrows length valid UTF-8 bytes for the synchronous C++ launcher call.
// ABI-INTEROP: android_os_Process_setArgV0
#[no_mangle]
pub unsafe extern "C" fn native_process_set_arg_v0(name: *const u8, length: usize) -> i32 {
    if name.is_null() { return -1; }
    let name = match std::str::from_utf8(std::slice::from_raw_parts(name, length)) {
        Ok(value) => value, Err(_) => return -2,
    };
    match set_arg_v0(name) { Ok(()) => 0, Err(_) => -3 }
}
