// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Os descriptor operations required by ParcelFileDescriptor.
//! Linux/BlockGuard retain their original authority; provisional raw descriptors
//! use RAII until the actual resource owner acquires them. No global state.
use super::{descriptor_io_result, DescriptorIoFailure, Error, Stat};
use std::{ffi::{c_char, c_void}, os::fd::{FromRawFd, OwnedFd}};

extern "C" {
    fn native_libcore_io_pipe2(flags: i32, fds: *mut i32) -> i32;
    fn native_libcore_io_unix_socketpair(kind: i32, fds: *mut i32) -> i32;
    fn native_libcore_io_lseek(descriptor: *const c_void, offset: i64, whence: i32,
        error: *mut i32) -> i64;
    fn native_libcore_io_readlink(path: *const c_char, error: *mut i32) -> LinuxString;
    fn native_libcore_io_environment_release(units: *mut u16);
}
// Same existing NativeEnvironmentResult layout and codec as Linux's getEnv JNI peer.
#[repr(C)]
struct LinuxString { code: i32, units: *mut u16, length: usize }
fn errno(operation: &'static str, value: i32) -> Result<(), DescriptorIoFailure> {
    descriptor_io_result(operation, Error::new(i32::from(value != 0), value))
}

/// Original open read/path/conditional-write callbacks, UTF-16 path and Linux flags.
pub fn open_descriptor(path: Option<&[u16]>, flags: i32, mode: i32)
    -> Result<OwnedFd, DescriptorIoFailure> {
    let mut raw = -1;
    let error = unsafe { super::open_file_mode(path.map_or(std::ptr::null(), <[u16]>::as_ptr),
        path.map_or(0, <[u16]>::len), flags, mode, &mut raw) };
    descriptor_io_result("open", error)?;
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}
/// Original ForwardingOs.pipe2 has no policy callback.
pub fn pipe2(flags: i32) -> Result<[OwnedFd; 2], DescriptorIoFailure> {
    let mut raw = [-1; 2];
    errno("pipe2", unsafe { native_libcore_io_pipe2(flags, raw.as_mut_ptr()) })?;
    Ok(raw.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) }))
}
/// Original AF_UNIX socketpair; BlockGuard's Inet-domain tagging does not apply.
pub fn unix_socket_pair(kind: i32) -> Result<[OwnedFd; 2], DescriptorIoFailure> {
    let mut raw = [-1; 2];
    errno("socketpair", unsafe { native_libcore_io_unix_socketpair(kind, raw.as_mut_ptr()) })?;
    Ok(raw.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) }))
}
/// Original read-policy-before-Linux.lseek, with its actual off64_t ABI.
/// # Safety
/// descriptor is null or a borrowed canonical Core FD retained through this call.
pub unsafe fn lseek_descriptor(descriptor: *const c_void, offset: i64, whence: i32)
    -> Result<i64, DescriptorIoFailure> {
    if let Err(error) = super::read_policy() { descriptor_io_result("lseek", error)?; }
    let mut error = 0;
    let position = native_libcore_io_lseek(descriptor, offset, whence, &mut error);
    errno("lseek", error)?;
    Ok(position)
}
/// Original stat, preserving both read/path callbacks and one stat snapshot.
pub fn stat_path(path: &[u16]) -> Result<Stat, DescriptorIoFailure> {
    let mut stat = Stat { size: 0, mode: 0, inode: 0, mtime_seconds: 0, mtime_nanoseconds: 0 };
    descriptor_io_result("stat", unsafe {
        super::stat_raw(path.as_ptr(), path.len(), &mut stat) })?;
    Ok(stat)
}
/// Original readlink read/path policies and mature android::base::Readlink;
/// NewStringUTF's exact shared platform decoder still owns the resulting UTF-16.
pub fn read_link(path: &[u16]) -> Result<Vec<u16>, DescriptorIoFailure> {
    let checked = (|| -> Result<Vec<u8>, Error> {
        super::read_policy()?;
        super::policy(super::path_operation(Some(path)))?;
        unsafe { super::platform_path(path.as_ptr(), path.len()) }
    })();
    let path = match checked {
        Ok(path) => path,
        Err(error) => { descriptor_io_result("readlink", error)?; unreachable!() },
    };
    let mut error = 0;
    let string = unsafe { native_libcore_io_readlink(path.as_ptr().cast(), &mut error) };
    errno("readlink", error)?;
    if string.code != 0 {
        descriptor_io_result("readlink", Error::new(3, 0))?;
    }
    let mut result = Vec::new();
    let allocated = result.try_reserve_exact(string.length).is_ok();
    if allocated && string.length != 0 {
        result.extend_from_slice(unsafe { std::slice::from_raw_parts(string.units, string.length) });
    }
    unsafe { native_libcore_io_environment_release(string.units); }
    if !allocated { descriptor_io_result("readlink", Error::new(3, 0))?; }
    Ok(result)
}
