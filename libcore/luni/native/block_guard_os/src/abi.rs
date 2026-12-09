// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow ABI for BlockGuardOs's currently required private-file operations.
//! No policy state or syscall implementations are linked into consumers.
#![allow(missing_docs)]
use native_block_guard_abi::Failure;
use std::ffi::c_void;

#[repr(C)]
pub struct Stat {
    pub size: i64, pub mode: u32, pub inode: u64,
    pub mtime_seconds: i64, pub mtime_nanoseconds: i64,
}

/// One original Os.statvfs snapshot consumed by StatFs constructor or restat.
#[repr(C)]
pub struct StatVfs {
    /// Native f_frsize, with the original jlong bit pattern.
    pub frsize: u64,
    /// Native f_bavail, excluding reserved blocks.
    pub bavail: u64,
    /// Native f_blocks.
    pub blocks: u64,
    /// Native f_bfree, including reserved blocks, from the same syscall.
    pub bfree: u64,
}

/// kind: 0 success, 1 errno, 2 interrupted I/O, 3 allocation, 4 null path, 5 policy,
/// 6 SocketException("Socket closed") from NET_FAILURE_RETRY.
/// A policy failure transfers its original payload to the caller for exactly one destruction.
/// No other error owns a payload. No error may unwind across this boundary.
#[repr(C)]
pub struct Error { pub kind: i32, pub errno: i32, pub policy: Failure }
impl Error {
    pub fn new(kind: i32, errno: i32) -> Self {
        Self { kind, errno, policy: Failure::success() }
    }
}

extern "C" {
    /// Original BlockGuard statvfs, including the read and path checks.
    pub fn native_block_guard_os_statvfs_snapshot(path: *const u16, length: usize,
        result: *mut StatVfs) -> Error;
    pub fn native_block_guard_os_access(path: *const u16, length: usize, mode: i32) -> Error;
    pub fn native_block_guard_os_chmod(path: *const u16, length: usize, mode: i32) -> Error;
    pub fn native_block_guard_os_mkdir(path: *const u16, length: usize, mode: i32) -> Error;
    pub fn native_block_guard_os_chown(path: *const u16, length: usize, uid: i32, gid: i32) -> Error;
    pub fn native_block_guard_os_setxattr(path: *const u16, length: usize,
        name: *const u16, name_length: usize, value: *const u8, value_length: usize,
        flags: i32) -> Error;
    // FilterOs delegates strerror without disk/network policy callbacks.
    // The UTF-16 spelling is the ONLY path representation. Null is passed to the VM policy
    // before Linux's null-path failure. Neither File.normalize nor File.isInvalid belongs here.
    pub fn native_block_guard_os_open_readonly(path: *const u16, length: usize, fd: *mut i32) -> Error;
    pub fn native_block_guard_os_open_output(path: *const u16, length: usize,
        append: bool, fd: *mut i32) -> Error;
    pub fn native_block_guard_os_fstat(fd: i32, stat: *mut Stat) -> Error;
    pub fn native_block_guard_os_stat(path: *const u16, length: usize, stat: *mut Stat) -> Error;
    pub fn native_block_guard_os_remove(path: *const u16, length: usize) -> Error;
    pub fn native_block_guard_os_rename(source: *const u16, source_length: usize,
        target: *const u16, target_length: usize) -> Error;
    pub fn native_block_guard_os_read(fd: *const c_void, bytes: *mut u8, length: usize, count: *mut i64) -> Error;
    pub fn native_block_guard_os_pread(fd: *const c_void, bytes: *mut u8, length: usize,
        offset: i64, count: *mut i64) -> Error;
    pub fn native_block_guard_os_write(fd: *const c_void, bytes: *const u8, length: usize, count: *mut i64) -> Error;
    // Only privately owned regular file/path descriptors; no sockets. owner is the original
    // released FileDescriptor tag, zero for untagged FileReader/MemoryMappedFile descriptors.
    // Does NOT signal blocked threads: that responsibility belongs to IoBridge, not Os.close.
    pub fn native_block_guard_os_close_file(fd: i32, owner: u64) -> i32;
    pub fn native_block_guard_os_ioctl_mtu_raw(fd: *const c_void,
        name: *const std::os::raw::c_char, mtu: *mut i32) -> Error;
    pub fn native_block_guard_os_close_socket(fd: i32, owner: u64) -> Error;
    pub fn native_block_guard_os_exchange_owner_tag(fd: i32, expected: u64, owner: u64);
}
