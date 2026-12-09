// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure BufferedOutputStream API transport; all stream/fd/buffer/close state stays in core-oj.
use native_file_path_client::{Failure, FailureReference};
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
pub use native_file_path_client::Failure as Error;
/// Producer-owned original stream reference and its API methods.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reference {
    /// Opaque original stream, never a Rust client object.
    pub data: *const c_void,
    /// Retains the same stream.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one reference; original finalization stays producer-owned.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original stream API table.
    pub operations: *const Operations,
}
/// Original stream constructor result.
#[repr(C)]
pub struct ConstructorResult {
    /// Owned reference on success only.
    pub stream: Reference,
    /// Complete original failure or zero status on success.
    pub error: FailureReference,
}
/// Actual BufferedOutputStream methods on the retained original stream.
#[repr(C)]
pub struct Operations {
    /// Original bulk write.
    pub write: unsafe extern "C" fn(*const c_void, *const u8, usize, i32) -> FailureReference,
    /// Original single-byte write.
    pub write_byte: unsafe extern "C" fn(*const c_void, i32) -> FailureReference,
    /// Original flush.
    pub flush: unsafe extern "C" fn(*const c_void) -> FailureReference,
    /// Original close with both primary and suppressed producer failures.
    pub close: unsafe extern "C" fn(*const c_void) -> CloseResult,
}
/// FilterOutputStream's original close outcome; both original leases remain owned.
#[repr(C)]
pub struct CloseResult {
    /// Original thrown primary.
    pub primary: FailureReference,
    /// Original suppressed close/flush failure, or zero status.
    pub suppressed: FailureReference,
}
/// Retains primary and suppressed original producer leases.
#[derive(Debug)]
pub struct CloseFailure {
    /// Primary determines original IOException catch membership.
    pub primary: Failure,
    /// Same original suppressed graph.
    pub suppressed: Option<Failure>,
}
impl std::fmt::Display for CloseFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.primary.fmt(out) }
}
impl std::error::Error for CloseFailure {}
#[cfg(not(native_framework_libcore))]
extern "C" { fn native_buffered_output_stream_sdk_new(source: *const native_file_output_stream_sdk::Reference) -> ConstructorResult; }
/// The original retained BufferedOutputStream, with no consumer-side business state.
#[cfg(not(native_framework_libcore))]
pub struct BufferedOutputStream(Reference);
#[cfg(not(native_framework_libcore))]
unsafe impl Send for BufferedOutputStream {}
#[cfg(not(native_framework_libcore))]
unsafe impl Sync for BufferedOutputStream {}
#[cfg(not(native_framework_libcore))]
impl BufferedOutputStream {
    /// Original constructor on the same retained unbuffered stream.
    pub fn new(source: &native_file_output_stream_sdk::FileOutputStream) -> Result<Self, Failure> {
        let result = unsafe { native_buffered_output_stream_sdk_new(source.as_reference()) };
        if result.error.status == 0 { Ok(Self(result.stream)) } else {
            Err(unsafe { Failure::from_owned(result.error) })
        }
    }
    /// # Safety
    /// Takes one owned live reference produced by the original stream constructor.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self { Self(reference) }
    /// Borrows this object's original API descriptor; does not transfer ownership.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    fn table(&self) -> &Operations { unsafe { &*self.0.operations } }
    fn written(error: FailureReference) -> Result<(), Failure> {
        if error.status == 0 { Ok(()) } else { Err(unsafe { Failure::from_owned(error) }) }
    }
    /// Original bulk write, preserving the producer's flush/bounds ordering.
    pub fn write(&self, bytes: &[u8]) -> Result<(), Failure> {
        let count = i32::try_from(bytes.len()).map_err(|_| Failure::array_length())?;
        Self::written(unsafe { (self.table().write)(self.0.data, bytes.as_ptr(), bytes.len(), count) })
    }
    /// Original single-byte write, without substituting a one-byte bulk call.
    pub fn write_byte(&self, byte: u8) -> Result<(), Failure> {
        Self::written(unsafe { (self.table().write_byte)(self.0.data, i32::from(byte)) })
    }
    /// Original flush at the existing writer's flush point.
    pub fn flush(&self) -> Result<(), Failure> { Self::written(unsafe { (self.table().flush)(self.0.data) }) }
    /// Original close primary/suppressed ordering; no consumer-side rollback or flush.
    pub fn close(&self) -> Result<(), CloseFailure> {
        let result = unsafe { (self.table().close)(self.0.data) };
        let suppressed = (result.suppressed.status != 0)
            .then(|| unsafe { Failure::from_owned(result.suppressed) });
        if result.primary.status == 0 { drop(suppressed); Ok(()) } else {
            Err(CloseFailure { primary: unsafe { Failure::from_owned(result.primary) }, suppressed })
        }
    }
}
#[cfg(not(native_framework_libcore))]
impl Clone for BufferedOutputStream { fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) } }
#[cfg(not(native_framework_libcore))]
impl Drop for BufferedOutputStream { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; } }
