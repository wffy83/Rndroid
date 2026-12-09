// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete scalar/data projections of the original android_util_Process.cpp native entries.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
use native_handler_runtime::CallbackFailure;
use std::os::fd::{FromRawFd, OwnedFd};
extern "C" {
    fn native_process_id_for_name_impl(name: *const u16, length: usize, gid: bool) -> i32;
    fn native_process_set_swappiness_impl(pid: i32, increased: bool) -> bool;
    fn native_process_set_uid_impl(uid: i32) -> i32;
    fn native_process_set_gid_impl(gid: i32) -> i32;
    fn native_process_get_total_memory_impl() -> i64;
    fn native_process_get_elapsed_cpu_time_impl() -> i64;
    fn native_process_create_process_group_impl(uid: i32, pid: i32) -> i32;
    fn native_process_kill_process_group_impl(uid: i32, pid: i32) -> i32;
    fn native_process_signal_process_group_impl(uid: i32, pid: i32, signal: i32) -> i32;
    fn native_process_remove_all_process_groups_impl();
    fn native_process_freeze_cgroup_uid_impl(uid: i32, freeze: bool) -> bool;
    fn native_process_pidfd_open_impl(pid: i32, flags: i32, error: *mut i32) -> i32;
}
#[cfg(all(target_os = "android", native_framework_libcore))]
crate::native_lazy_cpp::bind! {
    crate::native_lazy_cpp::DEBUG_MEMORY;
    fn native_process_get_free_memory_impl(success: *mut bool) -> i64;
    fn native_process_get_pss_impl(pid: i32) -> i64;
}

#[cfg(not(all(target_os = "android", native_framework_libcore)))]
extern "C" {
    fn native_process_get_free_memory_impl(success: *mut bool) -> i64;
    fn native_process_get_pss_impl(pid: i32) -> i64;
}

fn id_for_name(name: Option<&[u16]>, gid: bool) -> Result<i32, CallbackFailure> {
    let name = name.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    // Original String8(UTF-16), not GetStringUTFChars' modified-NUL codec.
    Ok(unsafe { native_process_id_for_name_impl(name.as_ptr(), name.len(), gid) })
}
pub fn get_uid_for_name(name: Option<&[u16]>) -> Result<i32, CallbackFailure> { id_for_name(name, false) }
pub fn get_gid_for_name(name: Option<&[u16]>) -> Result<i32, CallbackFailure> { id_for_name(name, true) }
pub fn set_swappiness(pid: i32, increased: bool) -> bool { unsafe { native_process_set_swappiness_impl(pid, increased) } }
/// Both operations return 0 or errno, as the original JNI does, without throwing.
pub fn set_uid(uid: i32) -> i32 { unsafe { native_process_set_uid_impl(uid) } }
pub fn set_gid(gid: i32) -> i32 { unsafe { native_process_set_gid_impl(gid) } }
pub fn get_free_memory() -> Result<i64, CallbackFailure> {
    let mut success = false;
    let value = unsafe { native_process_get_free_memory_impl(&mut success) };
    if success { Ok(value) } else {
        Err(native_throwable_sdk::runtime_exception_message(Some(
            &super::commands::ascii(b"SysMemInfo read failed to get Free Memory"))))
    }
}
pub fn get_total_memory() -> i64 { unsafe { native_process_get_total_memory_impl() } }
pub fn get_elapsed_cpu_time() -> i64 { unsafe { native_process_get_elapsed_cpu_time_impl() } }
/// PSS bytes, with -1 on the original libmeminfo read failure.
pub fn get_pss(pid: i32) -> i64 { unsafe { native_process_get_pss_impl(pid) } }
pub fn create_process_group(uid: i32, pid: i32) -> i32 { unsafe { native_process_create_process_group_impl(uid, pid) } }
pub fn kill_process_group(uid: i32, pid: i32) -> i32 { unsafe { native_process_kill_process_group_impl(uid, pid) } }
pub fn send_signal_to_process_group(uid: i32, pid: i32, signal: i32) -> i32 {
    unsafe { native_process_signal_process_group_impl(uid, pid, signal) }
}
pub fn remove_all_process_groups() { unsafe { native_process_remove_all_process_groups_impl(); } }
pub fn freeze_cgroup_uid(uid: i32, freeze: bool) -> Result<(), CallbackFailure> {
    if unsafe { native_process_freeze_cgroup_uid_impl(uid, freeze) } { Ok(()) } else {
        Err(native_throwable_sdk::runtime_exception_message(Some(
            &super::commands::ascii(b"Could not apply user profile"))))
    }
}
/// The original raw pidfd transfers into this caller-owned FD, never a Process cache.
/// Holding table: result FD / owned / original pidfd_open / explicit close or last Drop.
/// Failure keeps the real ErrnoException operation name and captured errno.
pub fn pidfd_open(pid: i32, flags: i32) -> Result<OwnedFd, native_errno_exception_message::ErrnoException> {
    let mut error = 0;
    let fd = unsafe { native_process_pidfd_open_impl(pid, flags, &mut error) };
    if fd < 0 { Err(native_errno_exception_message::ErrnoException::new("nativePidFdOpen", error)) }
    else { Ok(unsafe { OwnedFd::from_raw_fd(fd) }) }
}
