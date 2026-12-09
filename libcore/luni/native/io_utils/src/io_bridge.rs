// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! IoBridge.closeAndSignalBlockedThreads, including its original IOException production.
//! FileInputStream propagates the owned result; IoUtils.closeQuietly discards IOException.
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor_abi;
use native_file_descriptor_abi as descriptor;
#[cfg(native_framework_libcore)]
use native_block_guard_os_abi as os;
use super::os_close_file;
#[cfg(native_framework_libcore)]
use super::super::native_block_guard_os::close_socket as os_close_socket;
#[cfg(not(native_framework_libcore))]
use native_thread_abi::Failure;
use super::exception::Captured;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;

extern "C" { fn async_close_monitor_signal_blocked_threads(fd: i32); }

/// # Safety
/// object is null or a borrowed live FileDescriptor. Atomic release precedes signal and close;
/// only its winning caller acts on the old fd/tag. No lock spans callbacks, no close retry.
#[cfg(not(native_framework_libcore))]
pub(super) unsafe fn close_and_signal_raw(object: *const c_void) -> Result<(), Captured> {
    if object.is_null() { return Ok(()); }
    let mut old = descriptor::Released { descriptor: -1, owner: 0 };
    descriptor::native_file_descriptor_take(object, &mut old);
    close_released_file(old)
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_close_and_signal(object: *const c_void) -> Failure {
    close_and_signal_raw(object).map_or_else(Captured::into_close_failure, |()| Failure::success())
}

#[cfg(native_framework_libcore)]
pub(crate) fn close_file(descriptor: &crate::native_file_descriptor::FileDescriptor)
    -> native_block_guard_abi::Failure {
    close_released_file(descriptor.release())
        .map_or_else(Captured::into_failure, |()| native_block_guard_abi::Failure::success())
}

pub(super) fn close_released_file(old: descriptor::Released) -> Result<(), Captured> {
    if old.descriptor == -1 { return Ok(()); }
    // release$ completed above; no Java field lock spans the signal or Os.close.
    unsafe { async_close_monitor_signal_blocked_threads(old.descriptor) };
    match unsafe { os_close_file(old.descriptor, old.owner) } {
        0 => Ok(()),
        // IoBridge constructs the IOException and retains its original errno cause here.
        errno => Err(Captured::errno("close", errno)),
    }
}
#[cfg(native_framework_libcore)]
pub(crate) fn close_socket(descriptor: &crate::native_file_descriptor::FileDescriptor)
    -> os::Error
{
    close_released_socket(descriptor.release())
}

#[cfg(native_framework_libcore)]
pub(super) fn close_released_socket(old: descriptor::Released) -> os::Error {
    if old.descriptor == -1 { return os::Error::new(0, 0); }
    unsafe {
        async_close_monitor_signal_blocked_threads(old.descriptor);
        os_close_socket(old.descriptor, old.owner)
    }
}

/// # Safety
/// The original owner holds this released fd and its fdsan tag.
#[cfg(native_framework_libcore)]
pub(super) unsafe fn retire_released_file(old: descriptor::Released) {
    if old.descriptor != -1 {
        unsafe { async_close_monitor_signal_blocked_threads(old.descriptor) };
        unsafe { os_close_file(old.descriptor, old.owner) };
    }
}
