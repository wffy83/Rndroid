// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! libcore.io.BlockGuardOs, for the current private-file read and output-stream write paths.
//! No locks, caches, policies, thread state or descriptor lifetime authority are added here.
#![allow(missing_docs)]

#[cfg(not(native_core_libart_image))]
extern crate self as native_block_guard_os;

#[cfg(target_os = "android")]
mod sdk_owner;
#[cfg(target_os = "android")]
pub use sdk_owner::{copy_fstat, copy_sendfile, copy_splice, read_descriptor, write_descriptor,
    fsync_descriptor,
    DescriptorIoFailure, descriptor_io_result, fchmod_descriptor, fchown_descriptor, fcntl_int_descriptor, close_descriptor,
    mmap_descriptor,native_os_sdk_mmap,native_os_sdk_munmap,native_os_sdk_close,
    source_access,source_stat,source_open,source_read,source_close};
#[cfg(target_os = "android")]
mod descriptor_ops;
#[cfg(target_os = "android")]
pub use descriptor_ops::{open_descriptor, pipe2, unix_socket_pair, lseek_descriptor,
    read_link, stat_path};
use native_block_guard_abi as guard;
#[cfg(native_framework_libcore)]
use crate::native_block_guard::{path_operation, thread_operation};
#[cfg(all(not(native_framework_libcore), target_os = "android"))]
use native_block_guard_abi::path_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::{native_block_guard_on_path_access as raw_path_operation, thread_operation};
use native_block_guard_os_abi::{Error, Stat, StatVfs};
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor::FileDescriptor;
use std::{os::raw::c_char, ffi::c_void};

extern "C" {
    fn native_libcore_io_statvfs_snapshot(path: *const c_char, frsize: *mut u64,
        bavail: *mut u64, blocks: *mut u64, bfree: *mut u64) -> i32;
    fn native_libcore_io_access(path: *const c_char, mode: i32) -> i32;
    fn native_libcore_io_chmod(path: *const c_char, mode: i32) -> i32;
    #[cfg(target_os = "android")]
    fn native_libcore_io_fchmod(descriptor: *const c_void, mode: i32) -> i32;
    #[cfg(target_os = "android")]
    fn native_libcore_io_fchown(descriptor: *const c_void, uid: i32, gid: i32) -> i32;
    #[cfg(target_os = "android")]
    fn native_libcore_io_fcntl_int(descriptor: *const c_void, command: i32, argument: i32,
        error: *mut i32) -> i32;
    fn native_libcore_io_mkdir(path: *const c_char, mode: i32) -> i32;
    fn native_libcore_io_chown(path: *const c_char, uid: i32, gid: i32) -> i32;
    fn native_libcore_io_setxattr(path: *const c_char, name: *const c_char,
        value: *const u8, length: usize, flags: i32) -> i32;
    fn native_libcore_io_open(path: *const c_char, flags: i32, mode: i32) -> i32;
    fn native_libcore_io_fstat(fd: i32, stat: *mut Stat) -> i32;
    #[cfg(target_os = "android")]
    fn native_libcore_io_sendfile(out: *const c_void, input: *const c_void, count: i64,
        error: *mut i32) -> i64;
    #[cfg(target_os = "android")]
    fn native_libcore_io_splice(input: *const c_void, out: *const c_void, count: i64,
        flags: i32, error: *mut i32, interrupted: *mut bool) -> i64;
    fn native_libcore_io_stat(path: *const c_char, stat: *mut Stat) -> i32;
    fn native_libcore_io_remove(path: *const c_char) -> i32;
    fn native_libcore_io_rename(source: *const c_char, target: *const c_char) -> i32;
    fn native_libcore_io_read(fd: *const c_void, bytes: *mut u8, length: usize,
        error: *mut i32, interrupted: *mut bool) -> i64;
    fn native_libcore_io_pread(fd: *const c_void, bytes: *mut u8, length: usize,
        offset: i64, error: *mut i32, interrupted: *mut bool) -> i64;
    fn native_libcore_io_write(fd: *const c_void, bytes: *const u8, length: usize,
        error: *mut i32, interrupted: *mut bool) -> i64;
    fn native_libcore_io_close_file(fd: i32, owner: u64) -> i32;
    #[cfg(native_framework_libcore)]
    fn native_libcore_io_socket(domain: i32, kind: i32, protocol: i32) -> i32;
    #[cfg(native_framework_libcore)]
    fn native_libcore_io_setsockopt_int(fd: *const c_void, level: i32, option: i32, value: i32) -> i32;
    #[cfg(native_framework_libcore)]
    fn native_libcore_io_getsockopt_int(fd: *const c_void, option: i32, value: *mut i32) -> i32;
    fn native_libcore_io_socket_domain_raw(fd: i32) -> i32;
    fn native_libcore_io_socket_linger_raw(fd: i32, enabled: *mut bool) -> i32;
    #[cfg(native_framework_libcore)]
    fn native_libcore_io_bind_netlink(fd: *const c_void, groups: u32, closed: *mut bool) -> i32;
    #[cfg(native_framework_libcore)]
    fn native_libcore_io_connect_netlink(fd: *const c_void, closed: *mut bool) -> i32;
    fn native_libcore_io_ioctl_mtu(fd: *const c_void, name: *const c_char, mtu: *mut i32) -> i32;
    #[cfg(native_framework_libcore)]
    fn native_libcore_io_network_interface_by_name(name: *const u16, length: usize,
        index: *mut i32, hardware: *mut u8, hardware_length: *mut i32) -> i32;
    fn native_libcore_io_close_socket(fd: i32, owner: u64) -> i32;
    fn native_libcore_io_exchange_owner_tag(fd: i32, expected: u64, owner: u64);
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
}

fn policy(failure: guard::Failure) -> Result<(), Error> {
    if failure.payload.is_null() { Ok(()) }
    else { Err(Error { kind: 5, errno: 0, policy: failure }) }
}
/// The caller guarantees that a non-null pointer describes a valid, borrowed UTF-16 path.
#[cfg(native_framework_libcore)]
unsafe fn raw_path_operation(path: *const u16, length: usize) -> guard::Failure {
    let path = (!path.is_null()).then(|| unsafe { std::slice::from_raw_parts(path, length) });
    path_operation(path)
}

fn read_policy() -> Result<(), Error> {
    policy(thread_operation(guard::Operation::Read))
}

/// # Safety
/// The UTF-16 path is readable for `length` units and `result` is writable. The original
/// BlockGuard read/path callbacks execute once before one Linux statvfs syscall.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_statvfs_snapshot(path: *const u16, length: usize,
    result: *mut StatVfs) -> Error {
    statvfs_snapshot_into(path, length, &mut *result)
}

/// Reads the original filesystem fields through the current BlockGuard policy.
#[cfg(native_framework_libcore)]
pub(crate) fn statvfs_snapshot(path: Option<&[u16]>, result: &mut StatVfs) -> Error {
    let (units, length) = path.map_or((std::ptr::null(), 0), |path| (path.as_ptr(), path.len()));
    unsafe { statvfs_snapshot_into(units, length, result) }
}

unsafe fn statvfs_snapshot_into(path: *const u16, length: usize, result: &mut StatVfs) -> Error {
    if let Err(error) = read_policy() { return error; }
    if let Err(error) = policy(raw_path_operation(path, length)) { return error; }
    let path = match platform_path(path, length) { Ok(path) => path, Err(error) => return error };
    let errno = native_libcore_io_statvfs_snapshot(path.as_ptr().cast(), &mut result.frsize,
        &mut result.bavail, &mut result.blocks, &mut result.bfree);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}

/// # Safety
/// Original read/path callbacks precede Linux access; errno is not a policy failure.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_access(path: *const u16, length: usize, mode: i32) -> Error {
    access_raw(path, length, mode)
}

#[cfg(native_framework_libcore)]
pub(crate) fn access_path(path: &[u16], mode: i32) -> Error {
    unsafe { access_raw(path.as_ptr(), path.len(), mode) }
}

unsafe fn access_raw(path: *const u16, length: usize, mode: i32) -> Error {
    if let Err(error) = read_policy() { return error; }
    if let Err(error) = policy(raw_path_operation(path, length)) { return error; }
    let path = match platform_path(path, length) { Ok(path) => path, Err(error) => return error };
    let errno = native_libcore_io_access(path.as_ptr().cast(), mode);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}

unsafe fn metadata_path(path: *const u16, length: usize) -> Result<Vec<u8>, Error> {
    policy(thread_operation(guard::Operation::Write))?;
    policy(raw_path_operation(path, length))?;
    platform_path(path, length)
}
/// # Safety
/// Path/name are nullable UTF-16 spans; value is readable for value_length bytes.
/// Original disk/path policies precede path then name encoding and the single syscall.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_setxattr(path: *const u16, length: usize,
    name: *const u16, name_length: usize, value: *const u8, value_length: usize,
    flags: i32) -> Error {
    setxattr_raw(path, length, name, name_length, value, value_length, flags)
}

#[cfg(native_framework_libcore)]
pub(crate) fn setxattr_path(path: &[u16], name: &[u16], value: &[u8], flags: i32) -> Error {
    unsafe { setxattr_raw(path.as_ptr(), path.len(), name.as_ptr(), name.len(),
        value.as_ptr(), value.len(), flags) }
}

unsafe fn setxattr_raw(path: *const u16, length: usize, name: *const u16, name_length: usize,
    value: *const u8, value_length: usize, flags: i32) -> Error {
    let path = match metadata_path(path, length) { Ok(value) => value, Err(error) => return error };
    let name = match platform_path(name, name_length) { Ok(value) => value, Err(error) => return error };
    if value.is_null() { return Error::new(4, 0); }
    let errno = native_libcore_io_setxattr(path.as_ptr().cast(), name.as_ptr().cast(),
        value, value_length, flags);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// # Safety
/// Borrowed UTF-16 path. Original write/path callbacks precede Linux conversion and chmod.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_chmod(path: *const u16, length: usize, mode: i32) -> Error {
    chmod_raw(path, length, mode)
}

#[cfg(native_framework_libcore)]
pub(crate) fn chmod_path(path: &[u16], mode: i32) -> Error {
    unsafe { chmod_raw(path.as_ptr(), path.len(), mode) }
}

unsafe fn chmod_raw(path: *const u16, length: usize, mode: i32) -> Error {
    let path = match metadata_path(path, length) { Ok(path) => path, Err(error) => return error };
    let errno = native_libcore_io_chmod(path.as_ptr().cast(), mode);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// # Safety
/// Original write/path callbacks precede Linux encoding and EINTR-retrying mkdir.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_mkdir(path: *const u16, length: usize, mode: i32) -> Error {
    mkdir_raw(path, length, mode)
}

#[cfg(native_framework_libcore)]
pub(crate) fn mkdir_path(path: &[u16], mode: i32) -> Error {
    unsafe { mkdir_raw(path.as_ptr(), path.len(), mode) }
}

unsafe fn mkdir_raw(path: *const u16, length: usize, mode: i32) -> Error {
    let path = match metadata_path(path, length) { Ok(path) => path, Err(error) => return error };
    let errno = native_libcore_io_mkdir(path.as_ptr().cast(), mode);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// # Safety
/// Same original callback/encoding contract; uid/gid -1 pass through unchanged to Linux.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_chown(path: *const u16, length: usize, uid: i32, gid: i32) -> Error {
    chown_raw(path, length, uid, gid)
}

#[cfg(native_framework_libcore)]
pub(crate) fn chown_path(path: &[u16], uid: i32, gid: i32) -> Error {
    unsafe { chown_raw(path.as_ptr(), path.len(), uid, gid) }
}

unsafe fn chown_raw(path: *const u16, length: usize, uid: i32, gid: i32) -> Error {
    let path = match metadata_path(path, length) { Ok(path) => path, Err(error) => return error };
    let errno = native_libcore_io_chown(path.as_ptr().cast(), uid, gid);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}

/// # Safety
/// Non-null path is readable for length UTF-16 units; fd is writable on success.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_open_readonly(path: *const u16,
    length: usize, fd: *mut i32) -> Error {
    open_file(path, length, None, fd)
}
/// # Safety
/// Non-null path is readable for length UTF-16 units; fd is writable on success.
/// The original order is onReadFromDisk, onPathAccess, onWriteToDisk, then Linux.open.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_open_output(path: *const u16,
    length: usize, append: bool, fd: *mut i32) -> Error {
    open_file(path, length, Some(append), fd)
}

#[cfg(native_framework_libcore)]
pub(crate) fn open_path(path: Option<&[u16]>, output: Option<bool>, fd: &mut i32) -> Error {
    let (path, length) = path.map_or((std::ptr::null(), 0), |path| (path.as_ptr(), path.len()));
    unsafe { open_file(path, length, output, fd) }
}

unsafe fn open_file(path: *const u16, length: usize, output: Option<bool>, fd: *mut i32) -> Error {
    let flags = match output {
        None => libc::O_RDONLY,
        Some(append) => libc::O_WRONLY | libc::O_CREAT |
            if append { libc::O_APPEND } else { libc::O_TRUNC },
    };
    open_file_mode(path, length, flags, 0o666, fd)
}
unsafe fn open_file_mode(path: *const u16, length: usize, flags: i32, mode: i32,
    fd: *mut i32) -> Error {
    if let Err(error) = read_policy() { return error; }
    if let Err(error) = policy(raw_path_operation(path, length)) { return error; }
    if flags & libc::O_ACCMODE != libc::O_RDONLY {
        if let Err(error) = policy(thread_operation(guard::Operation::Write)) {
            return error;
        }
    }
    // Linux.open's ScopedUtfChars conversion follows the original policy callbacks.
    let platform = match platform_path(path, length) { Ok(value) => value, Err(error) => return error };
    let opened = native_libcore_io_open(platform.as_ptr().cast(), flags, mode);
    if opened < 0 { return Error::new(1, -opened); }
    *fd = opened;
    Error::new(0, 0)
}
unsafe fn platform_path(path: *const u16, length: usize) -> Result<Vec<u8>, Error> {
    if path.is_null() { return Err(Error::new(4, 0)); }
    let mut platform = Vec::<u8>::new();
    match length.checked_mul(3).and_then(|n| n.checked_add(1)) {
        Some(capacity) if platform.try_reserve_exact(capacity).is_ok() => platform.resize(capacity, 0),
        _ => return Err(Error::new(3, 0)),
    }
    native_platform_string_encode(path, length, platform.as_mut_ptr().cast());
    Ok(platform)
}

/// # Safety
/// Path is null or readable UTF-16 for length; stat is writable. Original read/path policies
/// precede Linux.stat, whose errno is distinct from a policy/allocation failure.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_stat(path: *const u16, length: usize,
    stat: *mut Stat) -> Error {
    stat_raw(path, length, stat)
}

#[cfg(native_framework_libcore)]
pub(crate) fn stat_snapshot(path: &[u16]) -> Result<Stat, Error> {
    let mut result = std::mem::MaybeUninit::uninit();
    let error = unsafe { stat_raw(path.as_ptr(), path.len(), result.as_mut_ptr()) };
    if error.kind == 0 { Ok(unsafe { result.assume_init() }) } else { Err(error) }
}

unsafe fn stat_raw(path: *const u16, length: usize, stat: *mut Stat) -> Error {
    if let Err(error) = read_policy() { return error; }
    if let Err(error) = policy(raw_path_operation(path, length)) { return error; }
    let path = match platform_path(path, length) { Ok(value) => value, Err(error) => return error };
    let errno = native_libcore_io_stat(path.as_ptr().cast(), stat);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// # Safety
/// Path is null or readable UTF-16; original remove deletes a file/symlink or empty directory.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_remove(path: *const u16, length: usize) -> Error {
    remove_raw(path, length)
}

#[cfg(native_framework_libcore)]
pub(crate) fn remove_path(path: &[u16]) -> Error {
    unsafe { remove_raw(path.as_ptr(), path.len()) }
}

unsafe fn remove_raw(path: *const u16, length: usize) -> Error {
    if let Err(error) = policy(thread_operation(guard::Operation::Write)) {
        return error;
    }
    if let Err(error) = policy(raw_path_operation(path, length)) { return error; }
    let path = match platform_path(path, length) { Ok(value) => value, Err(error) => return error };
    let errno = native_libcore_io_remove(path.as_ptr().cast());
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// # Safety
/// Both paths are null or readable for their lengths. All three policies precede either
/// Linux ScopedUtfChars conversion; no field lock spans a callback or the rename syscall.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_rename(source: *const u16, source_length: usize,
    target: *const u16, target_length: usize) -> Error {
    rename_raw(source, source_length, target, target_length)
}

#[cfg(native_framework_libcore)]
pub(crate) fn rename_path(source: &[u16], target: &[u16]) -> Error {
    unsafe { rename_raw(source.as_ptr(), source.len(), target.as_ptr(), target.len()) }
}

unsafe fn rename_raw(source: *const u16, source_length: usize,
    target: *const u16, target_length: usize) -> Error {
    if let Err(error) = policy(thread_operation(guard::Operation::Write)) {
        return error;
    }
    if let Err(error) = policy(raw_path_operation(source, source_length)) { return error; }
    if let Err(error) = policy(raw_path_operation(target, target_length)) { return error; }
    let source = match platform_path(source, source_length) { Ok(value) => value, Err(error) => return error };
    let target = match platform_path(target, target_length) { Ok(value) => value, Err(error) => return error };
    let errno = native_libcore_io_rename(source.as_ptr().cast(), target.as_ptr().cast());
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}

/// # Safety
/// fd is a live borrowed descriptor; stat is writable on success.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_fstat(fd: i32, stat: *mut Stat) -> Error {
    fstat_file(fd, stat)
}

/// # Safety
/// fd is a live borrowed descriptor; stat is writable on success.
pub(crate) unsafe fn fstat_file(fd: i32, stat: *mut Stat) -> Error {
    if let Err(error) = read_policy() { return error; }
    let errno = native_libcore_io_fstat(fd, stat);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}

/// # Safety
/// fd borrows the shared FileDescriptor for this call; bytes/count are writable as indicated.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_read(fd: *const c_void, bytes: *mut u8,
    length: usize, count: *mut i64) -> Error {
    let mut read = 0;
    let result = read_raw(fd, bytes, length, &mut read);
    if result.kind == 0 { count.write(read); }
    result
}

/// # Safety
/// fd is the retained original FileDescriptor; bytes is writable for length.
pub(crate) unsafe fn read_raw(fd: *const c_void, bytes: *mut u8, length: usize,
    count: &mut i64) -> Error {
    if let Err(error) = read_policy() { return error; }
    let mut errno = 0;
    let mut interrupted = false;
    let read = native_libcore_io_read(fd, bytes, length, &mut errno, &mut interrupted);
    if read < 0 { return Error::new(if interrupted { 2 } else { 1 }, errno); }
    *count = read;
    Error::new(0, 0)
}

#[cfg(native_framework_libcore)]
pub(crate) fn read_slice(fd: &FileDescriptor, bytes: &mut [u8]) -> Result<usize, Error> {
    let mut count = 0;
    let status = unsafe {
        read_raw(fd.as_raw(), bytes.as_mut_ptr(), bytes.len(), &mut count)
    };
    if status.kind == 0 { Ok(count as usize) } else { Err(status) }
}

/// Same original read policy, then a bounded primitive loan only for Linux.read.
/// # Safety
/// fd is the retained original FileDescriptor; the caller validated this fixed range.
#[cfg(target_os = "android")]
pub unsafe fn read_array(fd:*const c_void,bytes:&crate::native_byte_array_storage::ByteArray,
    offset:i32,length:i32)->Result<i64,Error>{
    read_policy()?;
    let mut errno=0;let mut interrupted=false;
    let read=bytes.with_bytes_mut(|bytes|native_libcore_io_read(fd,
        bytes.as_mut_ptr().add(offset as usize),length as usize,&mut errno,&mut interrupted));
    if read<0{Err(Error::new(if interrupted{2}else{1},errno))}else{Ok(read)}
}
/// Same original write policy on EACH write retry, without an array loan over policy.
/// # Safety
/// fd is retained; the original IoBridge validated the fixed array range.
#[cfg(target_os = "android")]
pub unsafe fn write_array(fd:*const c_void,bytes:&crate::native_byte_array_storage::ByteArray,
    offset:i32,length:i32)->Result<i64,Error>{
    policy(thread_operation(guard::Operation::Write))?;
    let mut errno=0;let mut interrupted=false;
    let written=bytes.with_bytes(|bytes|native_libcore_io_write(fd,
        bytes.as_ptr().add(offset as usize),length as usize,&mut errno,&mut interrupted));
    if written<0{Err(Error::new(if interrupted{2}else{1},errno))}else{Ok(written)}
}

/// Same original pread policy followed by a short canonical byte[] loan only
/// for Linux.pread; neither a raw pointer nor an array loan spans policy code.
/// # Safety
/// fd is the retained original descriptor and the fixed array range is valid.
#[cfg(target_os = "android")]
pub unsafe fn pread_array(fd: *const c_void, bytes: &crate::native_byte_array_storage::ByteArray,
    offset: i32, length: i32, file_offset: i64) -> Result<i64, Error> {
    read_policy()?;
    let mut errno = 0;
    let mut interrupted = false;
    let read = bytes.with_bytes_mut(|bytes| native_libcore_io_pread(fd,
        bytes.as_mut_ptr().add(offset as usize), length as usize, file_offset,
        &mut errno, &mut interrupted));
    if read < 0 { Err(Error::new(if interrupted { 2 } else { 1 }, errno)) } else { Ok(read) }
}

/// # Safety
/// Borrows the original FileDescriptor and output array. Like BlockGuardOs.pread, the read
/// policy runs before Linux's IO_FAILURE_RETRY; the current file position is not changed.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_pread(fd: *const c_void, bytes: *mut u8,
    length: usize, offset: i64, count: *mut i64) -> Error {
    match pread_raw(fd, bytes, length, offset) {
        Ok(read) => {
            count.write(read);
            Error::new(0, 0)
        }
        Err(error) => error,
    }
}

/// The original descriptor remains live across BlockGuard callbacks and Linux retries.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn pread_buffer(fd: *const c_void, bytes: &mut [u8], offset: i64)
    -> Result<i64, Error> {
    pread_raw(fd, bytes.as_mut_ptr(), bytes.len(), offset)
}

unsafe fn pread_raw(fd: *const c_void, bytes: *mut u8, length: usize, offset: i64)
    -> Result<i64, Error> {
    read_policy()?;
    let mut errno = 0;
    let mut interrupted = false;
    let read = native_libcore_io_pread(fd, bytes, length, offset, &mut errno, &mut interrupted);
    if read < 0 { Err(Error::new(if interrupted { 2 } else { 1 }, errno)) } else { Ok(read) }
}

/// # Safety
/// fd borrows the original shared FileDescriptor; bytes is readable for length, count writable.
/// The descriptor reference remains live across all retries and policy callbacks.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_write(fd: *const c_void, bytes: *const u8,
    length: usize, count: *mut i64) -> Error {
    let mut written = 0;
    let result = write_raw(fd, bytes, length, &mut written);
    if result.kind == 0 { count.write(written); }
    result
}

/// # Safety
/// fd is the retained original FileDescriptor; bytes is readable for length.
pub(crate) unsafe fn write_raw(fd: *const c_void, bytes: *const u8, length: usize,
    count: &mut i64) -> Error {
    if let Err(error) = policy(thread_operation(guard::Operation::Write)) {
        return error;
    }
    let mut errno = 0;
    let mut interrupted = false;
    let written = native_libcore_io_write(fd, bytes, length, &mut errno, &mut interrupted);
    if written < 0 { return Error::new(if interrupted { 2 } else { 1 }, errno); }
    *count = written;
    Error::new(0, 0)
}

/// # Safety
/// Consumes a private file descriptor with its original owner tag after reference invalidation.
/// Socket descriptors cannot be obtained from this owner's readonly path open operation.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_close_file(fd: i32, owner: u64) -> i32 {
    close_file(fd, owner)
}

/// # Safety
/// Owns the released raw fd with its original fdsan tag.
pub(crate) unsafe fn close_file(fd: i32, owner: u64) -> i32 {
    native_libcore_io_close_file(fd, owner)
}
/// RawOs.socket has no BlockGuard or TrafficStats tagging callback.
/// BlockGuardOs.socket only tags inet-domain callers, which are not this netlink/rawOs entry.
#[cfg(native_framework_libcore)]
pub(crate) fn socket_raw(domain: i32, kind: i32, protocol: i32) -> Result<i32, Error> {
    let result = unsafe { native_libcore_io_socket(domain, kind, protocol) };
    if result < 0 { Err(Error::new(1, -result)) } else { Ok(result) }
}
/// setsockoptInt has no policy callback.
#[cfg(native_framework_libcore)]
pub(crate) fn setsockopt_int(fd: &FileDescriptor, level: i32, option: i32, value: i32)
    -> Result<(), Error> {
    let errno = unsafe { native_libcore_io_setsockopt_int(fd.as_raw(), level, option, value) };
    if errno == 0 { Ok(()) } else { Err(Error::new(1, errno)) }
}
/// The same borrowed descriptor is read on each NET_FAILURE_RETRY attempt. A signaled close
/// retains SocketException("Socket closed") classification, distinct from ErrnoException.
#[cfg(native_framework_libcore)]
pub(crate) fn bind_netlink(fd: &FileDescriptor, groups: u32) -> Result<(), Error> {
    let mut closed = false;
    let errno = unsafe { native_libcore_io_bind_netlink(fd.as_raw(), groups, &mut closed) };
    netlink_status(errno, closed)
}
/// The SO_PROTOCOL probe's ErrnoException is ignored by BlockGuardOs.connect, not by Linux.
#[cfg(native_framework_libcore)]
pub(crate) fn connect_netlink(fd: &FileDescriptor) -> Result<(), Error> {
    let mut protocol = 0;
    let udp = unsafe { native_libcore_io_getsockopt_int(fd.as_raw(), libc::SO_PROTOCOL, &mut protocol) } == 0
        && protocol == libc::IPPROTO_UDP;
    if !udp {
        policy(thread_operation(guard::Operation::Network))?;
    }
    let mut closed = false;
    let errno = unsafe { native_libcore_io_connect_netlink(fd.as_raw(), &mut closed) };
    netlink_status(errno, closed)
}
#[cfg(native_framework_libcore)]
fn netlink_status(errno: i32, closed: bool) -> Result<(), Error> {
    if closed { Err(Error::new(6, errno)) }
    else if errno != 0 { Err(Error::new(1, errno)) }
    else { Ok(()) }
}
/// # Safety
/// name is a NUL-terminated platform spelling; mtu is writable. This is rawOs.ioctlMTU and
/// deliberately does not add BlockGuardOs policy callbacks.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_ioctl_mtu_raw(fd: *const c_void,
    name: *const c_char, mtu: *mut i32) -> Error {
    let errno = native_libcore_io_ioctl_mtu(fd, name, mtu);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// Linux.ioctlMTU's original ScopedUtfChars spelling. The preceding getifaddrs lookup
/// admits only matching names shorter than IF_NAMESIZE, so the conversion fits on stack.
/// This rawOs operation adds no BlockGuard policy callback.
#[cfg(native_framework_libcore)]
pub(crate) fn ioctl_mtu(fd: &FileDescriptor, name: &[u16]) -> Result<i32, Error> {
    // This branch is unreachable for NetworkInterface's selected getifaddrs name, but
    // bounds the C encoder if a future caller violates that precondition.
    if name.len() >= libc::IFNAMSIZ {
        return Err(Error::new(1, libc::ENAMETOOLONG));
    }
    let mut platform = [0 as c_char; libc::IFNAMSIZ * 3 + 1];
    let mut mtu = 0;
    let errno = unsafe {
        native_platform_string_encode(name.as_ptr(), name.len(), platform.as_mut_ptr());
        native_libcore_io_ioctl_mtu(fd.as_raw(), platform.as_ptr(), &mut mtu)
    };
    if errno == 0 { Ok(mtu) } else { Err(Error::new(1, errno)) }
}
/// Narrow projection of one getifaddrs snapshot. AF_PACKET hardware length is at most eight.
#[cfg(native_framework_libcore)]
pub(crate) struct NetworkInterfaceSnapshot {
    pub(crate) index: i32,
    pub(crate) hardware_length: i32,
    pub(crate) hardware: [u8; 8],
}

/// getifaddrs runs before name comparison and has no BlockGuard callback.
#[cfg(native_framework_libcore)]
pub(crate) fn find_interface(name: &[u16]) -> Result<Option<NetworkInterfaceSnapshot>, Error> {
    let mut result = NetworkInterfaceSnapshot { index: 0, hardware_length: 0, hardware: [0; 8] };
    let queried = unsafe {
        native_libcore_io_network_interface_by_name(name.as_ptr(), name.len(),
            &mut result.index, result.hardware.as_mut_ptr(), &mut result.hardware_length)
    };
    if queried < 0 { Err(Error::new(1, -queried)) }
    else { Ok((queried == 1).then_some(result)) }
}
/// # Safety
/// IoBridge has already invalidated FileDescriptor and signaled blocked threads. This is the
/// original BlockGuardOs.close SO_DOMAIN → optional SO_LINGER → onNetwork → Linux.close order.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_close_socket(fd: i32, owner: u64) -> Error {
    close_socket(fd, owner)
}

/// # Safety
/// Owns the released raw fd after field invalidation and the asynchronous-close signal.
pub(crate) unsafe fn close_socket(fd: i32, owner: u64) -> Error {
    if native_libcore_io_socket_domain_raw(fd) == 0 {
        let mut linger = false;
        if native_libcore_io_socket_linger_raw(fd, &mut linger) == 0 && linger {
            if let Err(error) = policy(thread_operation(
                guard::Operation::Network)) { return error; }
        }
    }
    let errno = native_libcore_io_close_socket(fd, owner);
    Error::new(if errno == 0 { 0 } else { 1 }, errno)
}
/// # Safety
/// fd is borrowed. IoUtils owns the field checks/update; this forwards the original Os exchange
/// without adding a disk policy callback. Bionic enforces the expected tag in its original owner.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_os_exchange_owner_tag(fd: i32, expected: u64, owner: u64) {
    exchange_owner_tag(fd, expected, owner);
}

/// # Safety
/// fd is the original borrowed descriptor with the expected fdsan tag.
pub(crate) unsafe fn exchange_owner_tag(fd: i32, expected: u64, owner: u64) {
    native_libcore_io_exchange_owner_tag(fd, expected, owner);
}
