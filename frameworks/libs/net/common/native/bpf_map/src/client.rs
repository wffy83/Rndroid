// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client of the one original BpfMap FD cache and mature BPF syscall owner.
//! K/V encoding remains with each actual Java Struct value owner, never in this cache.

use std::ffi::c_void;
use std::fmt;
use native_framework::ErrnoException;

const ENOENT: i32 = 2;

extern "C" {
    fn native_bpf_map_cached_fd_get(
        path: *const u8,
        length: usize,
        mode: i32,
        key_size: i32,
        value_size: i32,
        output: *mut i32,
        failed_operation: *mut i32,
    ) -> i32;
    fn native_bpf_map_write(fd: i32, key: *const c_void, value: *const c_void, flags: i32) -> i32;
    fn native_bpf_map_delete(fd: i32, key: *const c_void) -> i32;
    fn native_bpf_map_find(fd: i32, key: *const c_void, value: *mut c_void) -> i32;
    fn native_bpf_map_next(fd: i32, key: *const c_void, next_key: *mut c_void) -> i32;
}

/// Original ErrnoException operation and positive errno; not a missing-map boolean.
#[derive(Debug)]
pub struct BpfMapError {
    original: ErrnoException,
}
impl BpfMapError {
    /// Positive Linux errno carried by the original ErrnoException.
    pub fn errno(&self) -> i32 { self.original.errno() }
    /// Original native operation that failed.
    pub fn operation(&self) -> &'static str { self.original.operation() }
    /// Transfers the same caught ErrnoException, including its original captured stack.
    pub fn into_exception(self) -> ErrnoException { self.original }
}
impl fmt::Display for BpfMapError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.original, out)
    }
}
impl std::error::Error for BpfMapError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.original) }
}

fn failed(operation: &'static str, errno: i32) -> BpfMapError {
    BpfMapError { original: ErrnoException::new(operation, errno) }
}

/// A Java BpfMap object: this wrapper never owns or closes the process-cached FD.
pub struct BpfMap {
    fd: i32,
    key_size: usize,
    value_size: usize,
}
impl BpfMap {
    /// Original constructor's Struct.getSize evaluation precedes the shared cached FD lookup.
    /// `mode` is BPF_F_RDWR=0, BPF_F_RDONLY=8 or BPF_F_WRONLY=16.
    pub fn open(path: &str, mode: i32, key_size: usize, value_size: usize)
        -> Result<Self, BpfMapError> {
        let key = i32::try_from(key_size).map_err(|_| failed("nativeBpfFdGet KeySize", 77))?;
        let value = i32::try_from(value_size).map_err(|_| failed("nativeBpfFdGet ValueSize", 77))?;
        let mut fd = -1;
        let mut failed_operation = 0;
        let errno = unsafe { native_bpf_map_cached_fd_get(path.as_ptr(), path.len(), mode,
            key, value, &mut fd, &mut failed_operation) };
        if errno != 0 {
            let operation = match failed_operation {
                1 => "nativeBpfFdGet KeySize",
                2 => "nativeBpfFdGet ValueSize",
                _ => "nativeBpfFdGet",
            };
            return Err(failed(operation, errno));
        }
        Ok(Self { fd, key_size, value_size })
    }

    /// Borrowed cached FD for an original mature native stats reader; never close it.
    pub fn raw_fd(&self) -> i32 { self.fd }

    fn check_key(&self, key: &[u8]) { assert_eq!(key.len(), self.key_size, "BpfMap key Struct size"); }
    fn check_value(&self, value: &[u8]) { assert_eq!(value.len(), self.value_size, "BpfMap value Struct size"); }

    /// Original updateEntry uses BPF_ANY and lets ErrnoException escape unchanged.
    pub fn update_entry(&self, key: &[u8], value: &[u8]) -> Result<(), BpfMapError> {
        self.check_key(key); self.check_value(value);
        let errno = unsafe { native_bpf_map_write(self.fd, key.as_ptr().cast(),
            value.as_ptr().cast(), 0) };
        if errno == 0 { Ok(()) } else { Err(failed("nativeWriteToMapEntry", errno)) }
    }

    /// Original deleteEntry returns false on ENOENT, propagating every other errno.
    pub fn delete_entry(&self, key: &[u8]) -> Result<bool, BpfMapError> {
        self.check_key(key);
        let errno = unsafe { native_bpf_map_delete(self.fd, key.as_ptr().cast()) };
        match errno { 0 => Ok(true), ENOENT => Ok(false), value => Err(failed("nativeDeleteMapEntry", value)) }
    }

    /// Original getValue returns null on ENOENT, never a zero-filled value.
    pub fn get_raw_value(&self, key: &[u8]) -> Result<Option<Vec<u8>>, BpfMapError> {
        self.check_key(key);
        let mut value = vec![0; self.value_size];
        let errno = unsafe { native_bpf_map_find(self.fd, key.as_ptr().cast(), value.as_mut_ptr().cast()) };
        match errno { 0 => Ok(Some(value)), ENOENT => Ok(None), value => Err(failed("nativeFindMapEntry", value)) }
    }

    /// Original getNextKey: null input asks for first; ENOENT returns null.
    pub fn next_raw_key(&self, key: Option<&[u8]>) -> Result<Option<Vec<u8>>, BpfMapError> {
        if let Some(key) = key { self.check_key(key); }
        let mut next = vec![0; self.key_size];
        let errno = unsafe { native_bpf_map_next(self.fd,
            key.map_or(std::ptr::null(), |value| value.as_ptr().cast()), next.as_mut_ptr().cast()) };
        match errno { 0 => Ok(Some(next)), ENOENT => Ok(None), value => Err(failed("nativeGetNextMapKey", value)) }
    }

    /// Original forEach computes next key before invoking the consumer, permitting deletion of
    /// the current entry without changing the traversal's next position.
    pub fn for_each_raw<E>(&self, mut action: impl FnMut(&[u8], Option<&[u8]>) -> Result<(), E>)
        -> Result<(), E>
    where
        E: From<BpfMapError>,
    {
        let mut key = self.next_raw_key(None).map_err(E::from)?;
        while let Some(current) = key {
            // A concurrent removal can make Java getValue return null after getFirstKey.
            // Preserve that nullable callback payload instead of turning the race into a panic.
            let value = self.get_raw_value(&current).map_err(E::from)?;
            key = self.next_raw_key(Some(&current)).map_err(E::from)?;
            action(&current, value.as_deref())?;
        }
        Ok(())
    }

    /// Original clear gets and deletes the first key repeatedly, ignoring raced ENOENT.
    pub fn clear(&self) -> Result<(), BpfMapError> {
        while let Some(first) = self.next_raw_key(None)? { self.delete_entry(&first)?; }
        Ok(())
    }

    /// Original `BpfMap.close()` does not close the process-cached FD.
    pub fn close(&self) {}
}
