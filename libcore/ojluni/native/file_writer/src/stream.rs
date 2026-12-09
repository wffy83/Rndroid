// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FileWriter retaining its owned output stream and encoder.
use crate::native_core_oj::native_file_output_stream::{Error as FileError, FileOutputStream};
use crate::native_core_oj::native_stream_encoder::{EncoderOutput, StreamEncoder};
use native_utf16::EncodeUtf16 as _;
use native_stream_encoder_abi as encoder;
use std::{ffi::c_void, sync::Arc};

/// Failure retains the original file/encoding owner result until the caller drops it.
pub enum Error {
    /// FileOutputStream append constructor or close failure.
    File(FileError),
    /// StreamEncoder write/flush/close result, including an owned sink failure.
    Stream(encoder::StreamResult),
    /// Native input exceeds the original signed-int String length value domain.
    Length(std::num::TryFromIntError),
}
// StreamResult owns the same immutable FileOutputStream failure payload already transported
// by its shared client; final destruction remains with this one Error holder.
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
impl std::fmt::Debug for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(error) => out.debug_tuple("File").field(error).finish(),
            Self::Stream(result) => out
                .debug_struct("Stream")
                .field("kind", &result.kind)
                .field("output_kind", &result.output.kind)
                .finish(),
            Self::Length(error) => out.debug_tuple("Length").field(error).finish(),
        }
    }
}
impl Error {
    /// Only the original checked I/O categories are caught by SyncLogger.
    pub fn is_io(&self) -> bool {
        match self {
            Self::File(error) => error.is_io(),
            Self::Stream(result) => {
                (result.kind == 1 && matches!(result.output.kind, 1 | 2 | 6 | 7))
                    || (result.kind == 2 && matches!(result.coder_kind, 2 | 3))
            }
            Self::Length(_) => false,
        }
    }
    /// Rust I/O transport retains this exact owned error as its source.
    pub fn into_io(self) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::Other, self)
    }
    fn from_stream(result: encoder::StreamResult) -> Result<(), Self> {
        if result.kind == 0 {
            Ok(())
        } else {
            Err(Self::Stream(result))
        }
    }
}
impl Drop for Error {
    fn drop(&mut self) {
        if let Self::Stream(result) = self {
            let failure = &mut result.output.failure;
            if !failure.payload.is_null() {
                if let Some(destroy) = failure.destroy {
                    unsafe {
                        destroy(failure.payload);
                    }
                }
                failure.payload = std::ptr::null_mut();
            }
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(error) => write!(out, "{error}"),
            Self::Stream(result) => write!(
                out,
                "StreamEncoder failure {}/{}",
                result.kind, result.output.kind
            ),
            Self::Length(error) => std::fmt::Display::fmt(error, out),
        }
    }
}
impl std::error::Error for Error {}

unsafe fn write(
    context: *const c_void,
    bytes: *const u8,
    count: i32,
) -> encoder::WriteResult {
    let stream = &*context.cast::<FileOutputStream>();
    stream.write_raw(bytes, count as usize, 0, count)
}
unsafe fn flush(_context: *const c_void) -> encoder::WriteResult {
    // FileOutputStream inherits OutputStream.flush's original no-op.
    encoder::WriteResult::plain(0, 0)
}
unsafe fn close(context: *const c_void) -> encoder::WriteResult {
    let stream = &*context.cast::<FileOutputStream>();
    stream.close_raw()
}

/// One FileWriter retaining its exact FileOutputStream and StreamEncoder objects.
pub struct FileWriter {
    encoder: Arc<StreamEncoder>,
    output: Box<FileOutputStream>,
}
impl FileWriter {
    /// Borrows this same OutputStreamWriter object monitor used by its encoder;
    /// the original PrintWriter(Writer) stores this object as Writer.lock.
    pub fn with_object_lock<T>(&self, body: impl FnOnce() -> T) -> T {
        let _guard = self.encoder.enter();
        body()
    }
    /// FileWriter(file, append=true), with Android's UTF-8 default charset.
    pub fn open_append(path: &[u16]) -> Result<Self, Error> {
        Self::open(path,true)
    }
    /// Same original FileWriter constructor with its actual append argument.
    pub fn open(path:&[u16],append:bool)->Result<Self,Error>{
        let output = Box::new(FileOutputStream::open(path, append).map_err(Error::File)?);
        let sink = EncoderOutput {
            context: (&*output as *const FileOutputStream).cast(),
            write,
            flush,
            close,
        };
        // On failure the original FileOutputStream finalizer owns the cleanup.
        let encoder = unsafe { StreamEncoder::new(sink, std::ptr::null()) }.map_err(Error::Stream)?;
        Ok(Self { encoder, output })
    }
    /// Writer.append(CharSequence), encoded by the original StreamEncoder buffer.
    pub fn append(&self, text: &str) -> Result<(), Error> {
        let units: Vec<u16> = text.to_utf16_vec();
        self.write_units(&units)
    }
    /// Same Writer.write(String) span; no lossy conversion or duplicate encoder.
    pub fn write_units(&self,units:&[u16])->Result<(),Error>{
        let length = i32::try_from(units.len()).map_err(Error::Length)?;
        Error::from_stream(unsafe {
            self.encoder.write_raw(units.as_ptr(), length, 0, length)
        })
    }
    /// OutputStreamWriter.flush then FileOutputStream's no-op flush.
    pub fn flush(&self) -> Result<(), Error> {
        Error::from_stream(self.encoder.flush())
    }
    /// Original Writer.close; a failed close leaves StreamEncoder open for the next call.
    pub fn close(&self) -> Result<(), Error> {
        Error::from_stream(self.encoder.close())
    }
    /// Original unreachable writer retirement: StreamEncoder has no finalizer,
    /// so discard buffered bytes without implicit flush; FOS retains its own finalization.
    pub fn retire_without_flush(self){
        let mut this=std::mem::ManuallyDrop::new(self);
        unsafe{
            std::ptr::drop_in_place(&mut this.encoder);
            std::ptr::drop_in_place(&mut this.output);
        }
    }
}
impl Drop for FileWriter {
    fn drop(&mut self) {
        let _ = self.close();
        // Fields release the encoder before its borrowed FileOutputStream.
    }
}
