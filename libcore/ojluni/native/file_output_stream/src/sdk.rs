// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure FileOutputStream API transport; all stream/fd/buffer/close state stays in core-oj.
#![deny(unsafe_op_in_unsafe_fn)]
use native_file_path_client::Failure;
pub use native_file_path_client::Failure as Error;
mod sdk_records;
pub use sdk_records::{ConstructorResult, Operations, Reference};
use native_file_path_client::{StreamFailure, StreamFailureReference};

extern "C" {
    fn native_file_output_stream_sdk_new(source: *const native_file_path_client::FileReference) -> ConstructorResult;
}
/// The original retained FileOutputStream, with no consumer-side business state.
pub struct FileOutputStream(Reference);
unsafe impl Send for FileOutputStream {}
unsafe impl Sync for FileOutputStream {}
impl FileOutputStream {
    /// Original constructor on the same retained File.
    pub fn new(source: &native_file_path_client::FilePath) -> Result<Self, Failure> {
        unsafe { Self::from_file_reference(source.as_reference()) }
    }
    /// Original FileOutputStream(File), including null at its actual constructor point.
    /// # Safety
    /// source is null or a borrowed producer-issued File reference valid through the call.
    pub unsafe fn from_file_reference(source: *const native_file_path_client::FileReference)
        -> Result<Self, Failure> {
        let result = unsafe { native_file_output_stream_sdk_new(source) };
        if result.error.status == 0 { Ok(unsafe { Self::from_owned_reference(result.stream) }) }
        else { Err(unsafe { Failure::from_owned(result.error) }) }
    }
    /// Adopts one live original FileOutputStream descriptor and its close/release operations.
    /// # Safety
    /// The Framework SDK issuer transferred this live descriptor to this caller.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        assert!(!reference.data.is_null() && !reference.operations.is_null(), "live FileOutputStream descriptor");
        Self(reference)
    }
    /// Borrows this object's original API descriptor; does not transfer ownership.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    fn table(&self) -> &Operations { unsafe { &*self.0.operations } }
    fn written(error: StreamFailureReference) -> Result<(), StreamFailure> {
        if error.failure.status == 0 { Ok(()) }
        else { Err(unsafe { StreamFailure::from_owned(error, "FileOutputStream") }) }
    }
    fn write_result(&self, bytes: &[u8]) -> Result<(), StreamFailure> {
        let count = i32::try_from(bytes.len()).map_err(|_| StreamFailure::array_length("FileOutputStream"))?;
        Self::written(unsafe { (self.table().write)(self.0.data, bytes.as_ptr(), bytes.len(), count) })
    }
    /// Original bulk write, preserving the producer's flush/bounds ordering.
    pub fn write(&self, bytes: &[u8]) -> Result<(), Failure> {
        self.write_result(bytes).map_err(StreamFailure::into_failure)
    }
    /// Original single-byte write, without substituting a one-byte bulk call.
    pub fn write_byte(&self, byte: u8) -> Result<(), Failure> {
        Self::written(unsafe { (self.table().write_byte)(self.0.data, i32::from(byte)) })
            .map_err(StreamFailure::into_failure)
    }
    /// Original idempotent close.
    pub fn close(&self) -> Result<(), Failure> {
        Self::written(unsafe { (self.table().close)(self.0.data) }).map_err(StreamFailure::into_failure)
    }
    /// Retains the same original descriptor, not a copied fd number.
    pub fn descriptor(&self) -> native_file_descriptor_sdk::FileDescriptor {
        let reference = unsafe { (self.table().descriptor)(self.0.data) };
        native_file_descriptor_sdk::FileDescriptor::from_owned(reference)
    }
    /// Original FileDescriptor.sync through the actual getFD result.
    pub fn sync(&self) -> Result<(), Failure> { self.descriptor().sync() }
}
impl Clone for FileOutputStream { fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) } }
impl Drop for FileOutputStream { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; } }
impl std::io::Write for FileOutputStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.write_result(bytes).map(|()| bytes.len()).map_err(StreamFailure::into_io)
    }

    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

/// Retains the original caller's close duty on early return from a write scope.
pub struct ScopedOutput(pub FileOutputStream);
impl std::io::Write for ScopedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut self.0, bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
impl Drop for ScopedOutput { fn drop(&mut self) { let _ = self.0.close(); } }
