// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure BufferedInputStream API transport; all stream/fd/buffer/close state stays in core-oj.
use native_file_path_client::Failure;
pub use native_file_path_client::Failure as Error;
mod sdk_records;
pub use sdk_records::{ConstructorResult, Operations, ReadResult, Reference};

extern "C" { fn native_buffered_input_stream_sdk_new(source: *const native_file_input_stream_sdk::Reference) -> ConstructorResult; }
/// The original retained BufferedInputStream, with no consumer-side business state.
pub struct BufferedInputStream(Reference);
unsafe impl Send for BufferedInputStream {}
unsafe impl Sync for BufferedInputStream {}
impl BufferedInputStream {
    /// Original constructor on the same retained unbuffered stream.
    pub fn new(source: &native_file_input_stream_sdk::FileInputStream) -> Result<Self, Failure> {
        let result = unsafe { native_buffered_input_stream_sdk_new(source.as_reference()) };
        if result.error.status == 0 { Ok(Self(result.stream)) } else {
            Err(unsafe { Failure::from_owned(result.error) })
        }
    }
    /// Borrows this object's original API descriptor; does not transfer ownership.
    pub fn as_reference(&self) -> &Reference { &self.0 }
    fn table(&self) -> &Operations { unsafe { &*self.0.operations } }
    fn count(result: ReadResult) -> Result<i32, Failure> {
        if result.error.status == 0 { Ok(result.count) } else { Err(unsafe { Failure::from_owned(result.error) }) }
    }
    /// Original bulk read on the same stream and current producer buffer.
    pub fn read(&self, bytes: &mut [u8]) -> Result<i32, Failure> {
        let count = i32::try_from(bytes.len()).map_err(|_| Failure::array_length())?;
        Self::count(unsafe { (self.table().read)(self.0.data, bytes.as_mut_ptr(), bytes.len(), count) })
    }
    /// Original available query, preserving its syscall/policy boundary.
    pub fn available(&self) -> Result<i32, Failure> { Self::count(unsafe { (self.table().available)(self.0.data) }) }
    /// Original InputStream.read() byte operation, not available followed by bulk read.
    pub fn read_byte(&self) -> Result<i32, Failure> { Self::count(unsafe { (self.table().read_byte)(self.0.data) }) }
    /// Original idempotent close at the caller's existing finally point.
    pub fn close(&self) -> Result<(), Failure> {
        let error = unsafe { (self.table().close)(self.0.data) };
        if error.status == 0 { Ok(()) } else { Err(unsafe { Failure::from_owned(error) }) }
    }
}
impl Clone for BufferedInputStream { fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) } }
impl Drop for BufferedInputStream { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; } }
