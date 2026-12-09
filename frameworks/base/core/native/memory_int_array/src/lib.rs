// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.util.MemoryIntArray over its original shared ashmem/atomic owner.
//! A cloned handle references the same object; passing its FD creates a distinct,
//! read-only object, including when that FD returns to the creating process.

#![allow(missing_docs)]

use std::ffi::{c_char, c_void};
use std::fmt;
use std::os::unix::io::{FromRawFd, IntoRawFd, OwnedFd};
use std::ptr::NonNull;

pub const MAX_SIZE: i32 = 1024;

#[derive(Debug)]
pub enum Error {
    Io { message: &'static str, errno: Option<i32> },
    IllegalArgument(&'static str),
    IllegalState(&'static str),
    UnsupportedOperation(&'static str),
    IndexOutOfBounds { index: i32, last: i32 },
    Random(native_uuid_client::RandomUuidError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { message, errno: Some(errno) } =>
                write!(f, "{message}: {}", std::io::Error::from_raw_os_error(*errno)),
            Self::Io { message, errno: None } | Self::IllegalArgument(message)
            | Self::IllegalState(message) | Self::UnsupportedOperation(message) => f.write_str(message),
            Self::IndexOutOfBounds { index, last } => write!(f, "{index} not between 0 and {last}"),
            Self::Random(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for Error {}

extern "C" {
    fn native_memory_int_array_create(name: *const c_char, size: i32,
        output: *mut *mut c_void, errno: *mut i32) -> i32;
    fn native_memory_int_array_import(fd: i32, output: *mut *mut c_void, errno: *mut i32) -> i32;
    fn native_memory_int_array_retain(handle: *mut c_void);
    fn native_memory_int_array_release(handle: *mut c_void);
    fn native_memory_int_array_close(handle: *mut c_void, errno: *mut i32) -> i32;
    fn native_memory_int_array_size(handle: *mut c_void, size: *mut i32, errno: *mut i32) -> i32;
    fn native_memory_int_array_access(handle: *mut c_void, index: i32, write: i32,
        value: *mut i32, errno: *mut i32) -> i32;
    fn native_memory_int_array_fd(handle: *mut c_void, fd: *mut i32, errno: *mut i32) -> i32;
    fn native_memory_int_array_state(handle: *mut c_void, fd: *mut i32, writable: *mut i32) -> i32;
}

pub struct MemoryIntArray(NonNull<c_void>);
// The one C++ object serializes operations and explicit close. No Rust-owned
// allocation/state is passed across an image ABI.
unsafe impl Send for MemoryIntArray {}
unsafe impl Sync for MemoryIntArray {}

impl MemoryIntArray {
    pub fn new(size: i32) -> Result<Self, Error> {
        if size > MAX_SIZE { return Err(Error::IllegalArgument("Max size is 1024")); }
        let uuid = native_uuid_client::random_uuid_v4_string_bytes().map_err(Error::Random)?;
        let mut name = [0u8; 37];
        name[..36].copy_from_slice(&uuid);
        let mut output = std::ptr::null_mut();
        let mut errno = 0;
        let code = unsafe { native_memory_int_array_create(name.as_ptr().cast(), size,
            &mut output, &mut errno) };
        check(code, errno, 0, 0)?;
        Ok(Self(NonNull::new(output).expect("MemoryIntArray create result")))
    }

    /// Consumes the received descriptor even when opening the mapping fails.
    /// A Parcel creator maps an IOException from this function to the original
    /// IllegalArgumentException("Error unparceling MemoryIntArray").
    pub fn from_owned_fd(fd: OwnedFd) -> Result<Self, Error> {
        let mut output = std::ptr::null_mut();
        let mut errno = 0;
        let code = unsafe { native_memory_int_array_import(fd.into_raw_fd(), &mut output, &mut errno) };
        check(code, errno, 0, 0)?;
        Ok(Self(NonNull::new(output).expect("MemoryIntArray import result")))
    }

    /// Retains the same local object, without Parcel's read-only remapping.
    /// # Safety
    /// `handle` must be a live handle from this shared owner's borrowed_handle.
    pub unsafe fn from_borrowed_handle(handle: NonNull<c_void>) -> Self {
        native_memory_int_array_retain(handle.as_ptr());
        Self(handle)
    }

    pub fn borrowed_handle(&self) -> NonNull<c_void> { self.0 }

    /// Original writeToParcel duplicates the descriptor before transporting it.
    pub fn duplicate_fd(&self) -> Result<OwnedFd, Error> {
        let mut fd = -1;
        let mut errno = 0;
        let code = unsafe { native_memory_int_array_fd(self.0.as_ptr(), &mut fd, &mut errno) };
        check(code, errno, 0, 0)?;
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    pub fn size(&self) -> Result<i32, Error> {
        let mut size = 0;
        let mut errno = 0;
        let code = unsafe { native_memory_int_array_size(self.0.as_ptr(), &mut size, &mut errno) };
        check(code, errno, 0, 0)?;
        Ok(size)
    }

    pub fn get(&self, index: i32) -> Result<i32, Error> { self.access(index, None) }
    pub fn set(&self, index: i32, value: i32) -> Result<(), Error> {
        self.access(index, Some(value)).map(|_| ())
    }
    fn access(&self, index: i32, write: Option<i32>) -> Result<i32, Error> {
        let mut value = write.unwrap_or(0);
        let mut errno = 0;
        let code = unsafe { native_memory_int_array_access(self.0.as_ptr(), index,
            i32::from(write.is_some()), &mut value, &mut errno) };
        check(code, errno, index, value)?;
        Ok(value)
    }

    pub fn close(&self) -> Result<(), Error> {
        let mut errno = 0;
        let code = unsafe { native_memory_int_array_close(self.0.as_ptr(), &mut errno) };
        check(code, errno, 0, 0)
    }
    fn state(&self) -> (i32, bool) {
        let (mut fd, mut writable) = (-1, 0);
        unsafe { native_memory_int_array_state(self.0.as_ptr(), &mut fd, &mut writable); }
        (fd, writable != 0)
    }
    pub fn is_closed(&self) -> bool { self.state().0 == -1 }
    pub fn is_writable(&self) -> Result<bool, Error> {
        let (fd, writable) = self.state();
        if fd == -1 { return Err(Error::IllegalState("cannot interact with a closed instance")); }
        Ok(writable)
    }
}

impl Clone for MemoryIntArray {
    fn clone(&self) -> Self { unsafe { Self::from_borrowed_handle(self.0) } }
}
impl Drop for MemoryIntArray {
    fn drop(&mut self) { unsafe { native_memory_int_array_release(self.0.as_ptr()); } }
}
impl PartialEq for MemoryIntArray {
    fn eq(&self, other: &Self) -> bool { self.0 == other.0 || self.state().0 == other.state().0 }
}
impl Eq for MemoryIntArray {}
impl fmt::Debug for MemoryIntArray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (fd, writable) = self.state();
        f.debug_struct("MemoryIntArray").field("fd", &fd).field("owner", &writable).finish()
    }
}

fn check(code: i32, errno: i32, index: i32, last: i32) -> Result<(), Error> {
    let message = match code {
        0 => return Ok(()),
        1 => "bad name", 2 => "bad size", 3 => "ashmem creation failed",
        4 => "cannot set ashmem prot mode", 5 => "bad file descriptor",
        6 => return Err(Error::Io { message: "ashmem operation failed", errno: Some(errno) }),
        7 => "bad ashmem size", 8 => "cannot mmap ashmem", 9 => "munmap failed",
        10 => "ashmem unpinning failed", 11 => "ashmem region was purged",
        12 => return Err(Error::IllegalArgument("Max size is 1024")),
        13 => return Err(Error::IllegalState("cannot interact with a closed instance")),
        14 => return Err(Error::UnsupportedOperation("array is not writable")),
        15 => return Err(Error::IndexOutOfBounds { index, last }),
        _ => unreachable!("shared MemoryIntArray owner error code"),
    };
    Err(Error::Io { message, errno: None })
}
