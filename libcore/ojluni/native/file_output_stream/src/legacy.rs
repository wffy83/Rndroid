// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Legacy C transport for callers outside the Framework owner.
#![allow(missing_docs)]
use native_file_descriptor_abi as descriptor;
use native_file_output_stream_abi as abi;
pub use abi::Error;
use std::ffi::c_void;

#[derive(Debug)]
pub struct FileOutputStream(*const c_void);
impl FileOutputStream {
    /// Adopts exactly one transferred original stream reference, without reopening or dup.
    ///
    /// # Safety
    /// The handle is live and owned; its former wrapper must not release or close it.
    pub unsafe fn from_owned_handle(stream: *const c_void) -> Self { Self(stream) }
    /// Transfers the same original stream reference; this wrapper no longer closes/releases it.
    pub fn into_owned_handle(self) -> *const c_void {
        let stream = self.0;
        std::mem::forget(self);
        stream
    }
    /// Original FileOutputStream(FileDescriptor), retaining identity without taking fd ownership.
    /// # Safety
    /// `descriptor` must be null or a live shared FileDescriptor, borrowed for this call.
    pub unsafe fn borrowed_descriptor(descriptor: *const c_void) -> Result<Self, Error> {
        let stream = abi::native_file_output_stream_borrowed(descriptor);
        if stream.is_null() { Err(Error::NullDescriptor) } else { Ok(Self(stream)) }
    }
    pub fn open(path: &[u16], append: bool) -> Result<Self, Error> {
        let result =
            unsafe { abi::native_file_output_stream_open(path.as_ptr(), path.len(), append) };
        if result.code == 0 {
            Ok(Self(result.stream))
        } else {
            Err(Error::Open(result))
        }
    }
    /// Borrow for BufferedOutputStream, whose constructor retains its own stream reference.
    pub fn as_raw(&self) -> *const c_void {
        self.0
    }
    /// Original getFD: borrows this same FileDescriptor, without dup/open or
    /// changing descriptor ownership. Keep this stream retained during use.
    pub fn file_descriptor(&self) -> *const c_void {
        unsafe { abi::native_file_output_stream_descriptor(self.0) }
    }
    pub fn write(&self, bytes: &[u8]) -> Result<(), Error> {
        let count = i32::try_from(bytes.len()).map_err(|_| Error::ArrayLength)?;
        Error::written(unsafe {
            abi::native_file_output_stream_write(self.0, bytes.as_ptr(), bytes.len(), 0, count)
        })
    }
    /// Shared descriptor's FileUtils.sync outcome: false for SyncFailedException.
    /// No local fsync or copied descriptor; FileRotator ignores this result as AOSP does.
    #[cfg(not(target_os = "android"))]
    pub fn sync(&self) -> bool {
        unsafe {
            descriptor::native_file_descriptor_sync(abi::native_file_output_stream_descriptor(
                self.0,
            ))
        }
    }
    /// Rust form for callers whose original path propagates getFD().sync failure.
    #[cfg(not(target_os = "android"))]
    pub fn sync_all(&self) -> std::io::Result<()> {
        if self.sync() {
            Ok(())
        } else {
            Err(Error::Sync.into_io())
        }
    }
    pub fn close(&self) -> Result<(), Error> {
        Error::written(unsafe { abi::native_file_output_stream_close(self.0) })
    }
}
impl Clone for FileOutputStream {
    fn clone(&self) -> Self {
        unsafe { abi::native_file_output_stream_retain(self.0); }
        Self(self.0)
    }
}
impl Drop for FileOutputStream {
    fn drop(&mut self) {
        unsafe {
            abi::native_file_output_stream_release(self.0);
        }
    }
}

impl std::io::Write for FileOutputStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        FileOutputStream::write(self, bytes)
            .map(|()| bytes.len())
            .map_err(Error::into_io)
    }
    // FileOutputStream inherits the original no-op OutputStream.flush.
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl std::os::unix::io::AsRawFd for FileOutputStream {
    fn as_raw_fd(&self) -> std::os::unix::io::RawFd {
        unsafe {
            descriptor::native_file_descriptor_get(abi::native_file_output_stream_descriptor(
                self.0,
            ))
        }
    }
}

/// A caller's close duty, distinct from an additional reference retained by BufferedOutput.
/// AtomicFile explicitly syncs/closes before rename; early exits still release the real owner.
#[derive(Debug)]
pub struct ScopedOutput(pub FileOutputStream);
impl std::io::Write for ScopedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut self.0, bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl ScopedOutput {
    #[cfg(not(target_os = "android"))]
    pub fn sync_all(&self) -> std::io::Result<()> {
        self.0.sync_all()
    }
    #[cfg(not(target_os = "android"))]
    pub fn sync(&self) -> bool {
        self.0.sync()
    }
    pub fn close(&self) -> Result<(), Error> {
        self.0.close()
    }
}
impl std::os::unix::io::AsRawFd for ScopedOutput {
    fn as_raw_fd(&self) -> std::os::unix::io::RawFd {
        std::os::unix::io::AsRawFd::as_raw_fd(&self.0)
    }
}
impl Drop for ScopedOutput {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}
