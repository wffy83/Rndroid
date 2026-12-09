// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque C SDK stream adapters for clients outside the Framework artifact.
use super::{abi, Error};
use std::ffi::c_void;

#[derive(Debug)]
pub struct FileInputStream(*const c_void);
// Same canonical Arc<Stream>, whose read/close/channel fields use the original
// monitors/atomics. This opaque handle never grants access to foreign APP state.
unsafe impl Send for FileInputStream {}
unsafe impl Sync for FileInputStream {}
impl Clone for FileInputStream {
    fn clone(&self) -> Self {
        // Retain the same Java FileInputStream equivalent, never dup its descriptor/cursor.
        unsafe { abi::native_file_input_stream_retain(self.0); }
        Self(self.0)
    }
}
impl FileInputStream {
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
    pub fn open(path: &[u16]) -> Result<Self, Error> {
        let result = unsafe { abi::native_file_input_stream_open(path.as_ptr(), path.len()) };
        if result.code == 0 {
            Ok(Self(result.stream))
        } else {
            Err(Error::Open(result))
        }
    }
    /// Original FileInputStream(FileDescriptor), retaining the same descriptor
    /// object with isFdOwner=false, not reopening or duplicating its cursor.
    /// # Safety
    /// descriptor is null or the live original FileDescriptor owner reference.
    pub unsafe fn from_borrowed_descriptor(descriptor: *const c_void) -> Result<Self, Error> {
        let result = abi::native_file_input_stream_borrowed(descriptor);
        if result.code == 0 { Ok(Self(result.stream)) } else { Err(Error::Open(result)) }
    }
    /// Same original virtual bulk read for AutoCloseInputStream's superclass.
    /// # Safety
    /// bytes is writable for length and arguments retain original bounds semantics.
    pub unsafe fn read_region(&self, bytes: *mut u8, length: usize, offset: i32, count: i32)
        -> Result<i32, Error> {
        Self::count(abi::native_file_input_stream_read(self.0, bytes, length, offset, count))
    }
    /// Borrow for the original BufferedInputStream constructor, which retains its own reference.
    pub fn as_raw(&self) -> *const c_void {
        self.0
    }
    /// Original getFD(), borrowing the same FileDescriptor object, not a copied raw fd.
    /// The caller must keep this stream alive throughout descriptor use.
    pub fn borrowed_descriptor(&self) -> *const c_void {
        unsafe { abi::native_file_input_stream_descriptor(self.0) }
    }
    fn count(result: abi::ReadResult) -> Result<i32, Error> {
        if result.kind == 0 {
            Ok(result.count)
        } else {
            Err(Error::Read(result))
        }
    }
    /// One original bulk read, including EOF/short reads; does not substitute read_exact.
    pub fn read(&self, bytes: &mut [u8]) -> Result<i32, Error> {
        let count = i32::try_from(bytes.len()).map_err(|_| Error::ArrayLength)?;
        Self::count(unsafe {
            abi::native_file_input_stream_read(self.0, bytes.as_mut_ptr(), bytes.len(), 0, count)
        })
    }
    /// Original FileInputStream.skip, including skip0's seek-past-EOF behavior. Only first
    /// SEEK_CUR ESPIPE enters InputStream.skip's 2048-byte ordinary read/discard fallback.
    pub fn skip(&self, count: i64) -> Result<i64, Error> {
        let result = unsafe { abi::native_file_input_stream_skip(self.0, count) };
        match result.kind {
            0 => Ok(result.count),
            1 => {
                // InputStream.skip returns zero for nonpositive n, but FIS has already called
                // BlockGuard and attempted its first seek before arriving at this fallback.
                if count <= 0 { return Ok(0); }
                let size = count.min(2048) as usize;
                let mut buffer = Vec::new();
                buffer.try_reserve_exact(size).map_err(|_| Error::Allocation)?;
                buffer.resize(size, 0);
                let mut remaining = count;
                while remaining > 0 {
                    let length = remaining.min(size as i64) as usize;
                    let read = self.read(&mut buffer[..length])?;
                    if read < 0 { break; }
                    remaining -= i64::from(read);
                }
                Ok(count - remaining)
            }
            _ => Err(Error::Skip(result)),
        }
    }
    pub fn available(&self) -> Result<i32, Error> {
        Self::count(unsafe { abi::native_file_input_stream_available(self.0) })
    }
    pub fn close(&self) -> Result<(), Error> {
        let result = unsafe { abi::native_file_input_stream_close(self.0) };
        if result.payload.is_null() {
            Ok(())
        } else {
            Err(Error::Close(result))
        }
    }
}
impl Drop for FileInputStream {
    fn drop(&mut self) {
        unsafe {
            abi::native_file_input_stream_release(self.0);
        }
    }
}
impl std::io::Read for FileInputStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        FileInputStream::read(self, bytes)
            .map(|count| count.max(0) as usize)
            .map_err(Error::into_io)
    }
}

/// A caller's bounded stream lifetime (the native form of closeQuietly/finally). Unlike a
/// borrowed stream reference passed to BufferedInputStream, this scope owns the close duty.
#[derive(Debug)]
pub struct ScopedInput(pub FileInputStream);
impl std::io::Read for ScopedInput {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, bytes)
    }
}
impl ScopedInput {
    /// FileInputStream.skip on this same scoped stream; retains the original error as source.
    pub fn skip(&mut self, count: i64) -> std::io::Result<i64> {
        self.0.skip(count).map_err(Error::into_io)
    }
    pub fn close(&self) -> Result<(), Error> {
        self.0.close()
    }
}
impl Drop for ScopedInput {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}
