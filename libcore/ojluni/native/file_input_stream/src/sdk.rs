// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure FileInputStream API transport; all stream/fd/buffer/close state stays in core-oj.
#![deny(unsafe_op_in_unsafe_fn)]
use native_file_path_client::Failure;
use std::ffi::c_void;
pub use native_file_path_client::Failure as Error;
mod sdk_records;
pub use sdk_records::{ConstructorResult, Operations, ReadResult, Reference};
pub use native_file_path_client::StreamFailure;

/// Converts an original read/close error at the consumer's callback boundary.
pub fn callback_failure(error: StreamFailure) -> native_handler_runtime::CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(original) => native_handler_runtime::CallbackFailure::new(original),
    }
}

extern "C" {
    fn native_file_input_stream_sdk_new(source: *const native_file_path_client::FileReference) -> ConstructorResult;
}
/// The original retained FileInputStream, with no consumer-side business state.
pub struct FileInputStream(Reference);
unsafe impl Send for FileInputStream {}
unsafe impl Sync for FileInputStream {}
impl FileInputStream {
    /// Original constructor on the same retained File.
    pub fn new(source: &native_file_path_client::FilePath) -> Result<Self, Failure> {
        unsafe { Self::from_file_reference(source.as_reference()) }
    }
    /// Original FileInputStream(File), including a null argument at its actual constructor.
    /// # Safety
    /// source is null or a borrowed producer-issued File reference valid through the call.
    pub unsafe fn from_file_reference(source: *const native_file_path_client::FileReference)
        -> Result<Self, Failure> {
        let result = unsafe { native_file_input_stream_sdk_new(source) };
        if result.error.status == 0 { Ok(unsafe { Self::from_owned_reference(result.stream) }) } else {
            Err(unsafe { Failure::from_owned(result.error) })
        }
    }
    /// Adopts the original SDK stream and its existing close and release operations.
    /// # Safety
    /// The Framework SDK issuer transferred one live FileInputStream descriptor to this caller.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        assert!(!reference.data.is_null() && !reference.operations.is_null(), "live FileInputStream descriptor");
        Self(reference)
    }
    /// Borrows this object's original API descriptor; does not transfer ownership.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// Original getFD on this same stream, borrowing its original descriptor object.
    /// The stream must remain retained throughout every use; no fd is duplicated.
    pub fn borrowed_descriptor(&self) -> *const c_void {
        unsafe { (self.table().descriptor)(self.0.data) }
    }
    fn table(&self) -> &Operations { unsafe { &*self.0.operations } }
    fn count(result: ReadResult) -> Result<i32, StreamFailure> {
        if result.error.failure.status == 0 { Ok(result.count) }
        else { Err(unsafe { StreamFailure::from_owned(result.error, "FileInputStream") }) }
    }
    /// Original bulk read on the same stream and current producer buffer.
    pub fn read(&self, bytes: &mut [u8]) -> Result<i32, StreamFailure> {
        let count = i32::try_from(bytes.len()).map_err(|_| StreamFailure::array_length("FileInputStream"))?;
        Self::count(unsafe { (self.table().read)(self.0.data, bytes.as_mut_ptr(), bytes.len(), count) })
    }
    /// Original available query, preserving its syscall/policy boundary.
    pub fn available(&self) -> Result<i32, StreamFailure> { Self::count(unsafe { (self.table().available)(self.0.data) }) }
    /// Original idempotent close at the caller's existing finally point.
    pub fn close(&self) -> Result<(), StreamFailure> {
        let error = unsafe { (self.table().close)(self.0.data) };
        if error.failure.status == 0 { Ok(()) } else { Err(unsafe { StreamFailure::from_owned(error, "FileInputStream") }) }
    }
}
impl Clone for FileInputStream { fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) } }
impl Drop for FileInputStream { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; } }
impl std::io::Read for FileInputStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        FileInputStream::read(self, bytes).map(|count| count.max(0) as usize).map_err(StreamFailure::into_io)
    }
}

/// Admits the original caller's scope-exit close duty, distinct from releasing a reference.
pub struct ScopedInput(pub FileInputStream);
impl std::io::Read for ScopedInput {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, bytes)
    }
}
impl Drop for ScopedInput { fn drop(&mut self) { let _ = self.0.close(); } }
