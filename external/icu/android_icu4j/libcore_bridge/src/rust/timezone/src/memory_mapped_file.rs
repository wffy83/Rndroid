// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original timezone.internal.MemoryMappedFile readonly mapping path, not FileChannel.map.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(target_os = "android"))]
use native_block_guard_os_abi as os;
#[cfg(not(target_os = "android"))]
use std::ptr::NonNull;
use crate::initialization::Failure;

#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_libcore_io_mmap_readonly(fd: i32, size: i64, address: *mut *mut std::ffi::c_void) -> i32;
    fn native_libcore_io_munmap(address: *mut std::ffi::c_void, size: i64) -> i32;
}
#[cfg(not(target_os = "android"))]
pub(super) struct MappedFile { address: NonNull<std::ffi::c_void>, size: usize }
#[cfg(target_os = "android")]
pub(super) struct MappedFile { address: i64, size: i64, closed: bool }
// The mapped module inode is immutable. No mutable slice or iterator escapes this owner.
unsafe impl Send for MappedFile {}
unsafe impl Sync for MappedFile {}

#[cfg(not(target_os = "android"))]
enum Error { Errno, Failure(Failure) }
#[cfg(not(target_os = "android"))]
fn check(error: os::Error) -> Result<(), Error> {
    match error.kind {
        0 => Ok(()),
        1 | 2 => Err(Error::Errno),
        5 => Err(Error::Failure(Failure::policy(error.policy))),
        3 => Err(Error::Failure(Failure::plain(3, "MemoryMappedFile pathname allocation failed"))),
        4 => Err(Error::Failure(Failure::plain(4, "MemoryMappedFile path is null"))),
        _ => unreachable!("BlockGuardOs result"),
    }
}
#[cfg(not(target_os = "android"))]
impl MappedFile {
    pub(super) fn open(path: &str) -> Result<Option<Self>, Failure> {
        let path: Vec<u16> = path.to_utf16_vec();
        let attempt = (|| {
            let mut fd = -1;
            check(unsafe { os::native_block_guard_os_open_readonly(path.as_ptr(), path.len(), &mut fd) })?;
            // Original finally closes even after fstat/mmap/constructor failure. Its close error
            // overrides a pending exception; Os.close does not use IoBridge's signal path.
            let mapped = (|| {
                let mut stat = os::Stat { size: 0, mode: 0, inode: 0,
                    mtime_seconds: 0, mtime_nanoseconds: 0 };
                check(unsafe { os::native_block_guard_os_fstat(fd, &mut stat) })?;
                let mut address = std::ptr::null_mut();
                if unsafe { native_libcore_io_mmap_readonly(fd, stat.size, &mut address) } != 0 {
                    return Err(Error::Errno);
                }
                // Constructor validates the Java int size AFTER mmap, including on 32-bit.
                if !(0..=i32::MAX as i64).contains(&stat.size) {
                    unsafe { native_libcore_io_munmap(address, stat.size); }
                    return Err(Error::Failure(Failure::plain(1,
                        &format!("Unsupported file size={}", stat.size))));
                }
                let Some(address) = NonNull::new(address) else {
                    // A mapping at zero cannot be exposed as a Rust slice. Do not silently turn
                    // this representational failure into corrupt-data / GMT fallback.
                    unsafe { native_libcore_io_munmap(address, stat.size); }
                    return Err(Error::Failure(Failure::plain(5, "Mapped address cannot form a Rust slice")));
                };
                Ok(Self { address, size: stat.size as usize })
            })();
            if unsafe { os::native_block_guard_os_close_file(fd, 0) } != 0 {
                // Dropping mapped also releases a successful mapping whose return was canceled.
                return Err(Error::Errno);
            }
            mapped
        })();
        match attempt {
            Ok(mapped) => Ok(Some(mapped)),
            Err(Error::Errno) => Ok(None), // ZoneInfoDb.loadData catches ONLY ErrnoException here.
            Err(Error::Failure(failure)) => Err(failure),
        }
    }
    pub(super) fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.address.as_ptr().cast(), self.size) }
    }
}
#[cfg(not(target_os = "android"))]
impl Drop for MappedFile {
    fn drop(&mut self) {
        // ZoneInfoDb.close ignores MemoryMappedFile.close's ErrnoException; its closed gate
        // precedes this call. Rust ownership makes release once-only and prevents live iterators.
        unsafe { native_libcore_io_munmap(self.address.as_ptr(), self.size as i64); }
    }
}

#[cfg(target_os = "android")]
impl MappedFile {
    pub(super) fn open(path: &str) -> Result<Option<Self>, Failure> {
        let path: Vec<u16> = path.to_utf16_vec();
        let descriptor = match native_os_sdk::open(Some(&path), 0, 0) {
            Ok(descriptor) => descriptor,
            Err(error) if error.is_errno() => return Ok(None),
            Err(error) => return Err(Failure::original(error.into_original())),
        };
        let mapped = (|| {
            let stat = native_os_sdk::fstat(Some(&descriptor)).map_err(MapError::Os)?;
            let address = native_os_sdk::mmap(0, stat.size, 1, 1, Some(&descriptor), 0)
                .map_err(MapError::Os)?;
            // The original constructor checks int size only AFTER Linux mmap succeeds.
            // A rejected constructor does not add a compensating unmap to the baseline.
            if !(0..=i32::MAX as i64).contains(&stat.size) {
                return Err(MapError::Constructor(Failure::illegal_size(stat.size)));
            }
            Ok(Self { address, size: stat.size, closed: false })
        })();
        // Original finally overrides a pending body exception. Dropping a canceled return
        // does not invent MemoryMappedFile.close: this class has no such finalizer.
        if let Err(error) = native_os_sdk::close(Some(&descriptor)) {
            return if error.is_errno() { Ok(None) }
                else { Err(Failure::original(error.into_original())) };
        }
        match mapped {
            Ok(mapped) => Ok(Some(mapped)),
            Err(MapError::Os(error)) if error.is_errno() => Ok(None),
            Err(MapError::Os(error)) => Err(Failure::original(error.into_original())),
            Err(MapError::Constructor(error)) => Err(error),
        }
    }
    pub(super) fn close(&mut self) -> Result<(), native_os_sdk::Error> {
        if !self.closed {
            self.closed = true;
            native_os_sdk::munmap(self.address, self.size)?;
        }
        Ok(())
    }
    pub(super) fn bytes(&self) -> Bytes<'_> {
        Bytes { address: self.address as usize, length: self.size as usize,
            mapping: std::marker::PhantomData }
    }
}
#[cfg(target_os = "android")]
enum MapError { Os(native_os_sdk::Error), Constructor(Failure) }

// The original Host provider retains its slice representation and original operations.
#[cfg(not(target_os = "android"))]
pub(super) type Bytes<'a> = &'a [u8];

// BufferIterator-style borrowed address/length. A successful address of zero is legal:
// never form a Rust reference or slice to the mapped memory, including an empty span.
#[cfg(target_os = "android")]
#[derive(Clone, Copy)]
pub(super) struct Bytes<'a> {
    address: usize,
    length: usize,
    mapping: std::marker::PhantomData<&'a MappedFile>,
}
#[cfg(target_os = "android")]
extern "C" {
    fn memcpy(destination: *mut std::ffi::c_void, source: *const std::ffi::c_void,
        count: usize) -> *mut std::ffi::c_void;
}
#[cfg(target_os = "android")]
impl<'a> Bytes<'a> {
    pub(super) fn len(self) -> usize { self.length }
    pub(super) fn get(self, range: std::ops::Range<usize>) -> Option<Self> {
        if range.start > range.end || range.end > self.length { return None; }
        Some(Self { address: self.address.wrapping_add(range.start),
            length: range.end - range.start, mapping: std::marker::PhantomData })
    }
    pub(super) fn chunks_exact(self, width: usize) -> Chunks<'a> {
        assert!(width != 0);
        Chunks { remaining: self, width }
    }
    pub(super) fn to_vec(self) -> Vec<u8> {
        // Only the original readByteArray span is materialized, not the mapped file.
        let mut result = vec![0; self.length];
        if self.length != 0 {
            unsafe { memcpy(result.as_mut_ptr().cast(), self.address as *const _, self.length); }
        }
        result
    }
}
#[cfg(target_os = "android")]
impl<const N: usize> TryFrom<Bytes<'_>> for [u8; N] {
    type Error = ();
    fn try_from(bytes: Bytes<'_>) -> Result<Self, Self::Error> {
        if bytes.length != N { return Err(()); }
        let mut result = [0; N];
        if N != 0 {
            unsafe { memcpy(result.as_mut_ptr().cast(), bytes.address as *const _, N); }
        }
        Ok(result)
    }
}
#[cfg(target_os = "android")]
pub(super) struct Chunks<'a> { remaining: Bytes<'a>, width: usize }
#[cfg(target_os = "android")]
impl<'a> Iterator for Chunks<'a> {
    type Item = Bytes<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining.length < self.width { return None; }
        let result = self.remaining.get(0..self.width).expect("complete checked chunk");
        self.remaining = self.remaining.get(self.width..self.remaining.length)
            .expect("remaining checked span");
        Some(result)
    }
}
