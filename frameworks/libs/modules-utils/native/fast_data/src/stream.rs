// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! FastData's original bulk stream calls. Android receivers receive the real
//! byte[] allocation and original offset/count; no value copy or element loan
//! surrounds dispatch. Rust Read/Write are only existing native value consumers.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::*;
/// Original InputStream.read(byte[],off,len), including -1 EOF and zero reads.
pub trait Input {
    /// Caller retains the same fixed array through this synchronous operation.
    fn read_array(&mut self, bytes: Option<&ByteArray>, offset: i32, count: i32)
        -> io::Result<i32>;
    /// Original virtual close, before release detaches this receiver.
    fn close(&mut self) -> io::Result<()>;
}
/// Original OutputStream.write(byte[],off,len) and flush.
pub trait Output {
    /// One original bulk invocation, with success/error prefixes owned by the sink.
    fn write_array(&mut self, bytes: Option<&ByteArray>, offset: i32, count: i32)
        -> io::Result<()>;
    /// Original virtual flush after drain.
    fn flush(&mut self) -> io::Result<()>;
    /// Original virtual close; FastData itself does not flush first.
    fn close(&mut self) -> io::Result<()>;
}
impl<R: Read + ?Sized> Input for R {
    fn read_array(
        &mut self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> io::Result<i32> {
        let bytes = bytes.ok_or_else(|| error(Failure::NullPointer))?;
        let range = input::checked_range(bytes.len() as usize, offset, count)?;
        // Only a Rust Read consumer enters here: its argument is an exclusive
        // value slice, never an Android InputStream array/override boundary.
        let mut value = copy_value(bytes, range.clone())?;
        let result = self.read(&mut value);
        // Rust Read can modify its value argument even on failure; preserve that
        // value prefix without holding an array loan across its implementation.
        bytes.with_bytes_mut(|bytes| bytes[range].copy_from_slice(&value));
        let read = result?;
        Ok(if read == 0 && count > 0 {
            -1
        } else {
            read as i32
        })
    }
    fn close(&mut self) -> io::Result<()> {
        // std Read has no virtual close. This independent native value facet
        // keeps the caller's resource duty; release drops only its actual R.
        Ok(())
    }
}
impl<W: Write + ?Sized> Output for W {
    fn write_array(
        &mut self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> io::Result<()> {
        let bytes = bytes.ok_or_else(|| error(Failure::NullPointer))?;
        let range = input::checked_range(bytes.len() as usize, offset, count)?;
        // Existing native value sinks retain std::io partial-write handling.
        // Actual Core OutputStreams take the separate direct array call below.
        let value = copy_value(bytes, range)?;
        self.write_all(&value)
    }
    fn flush(&mut self) -> io::Result<()> {
        Write::flush(self)
    }
    fn close(&mut self) -> io::Result<()> {
        // Native std value sinks have no virtual close; the actual owner keeps
        // its resource duty. Android receivers use CoreOutput below instead.
        Ok(())
    }
}
/// input / original Core receiver / bulk virtual calls / last FastData holder;
/// detaching/releasing never closes the receiver. No std::io value facade.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct CoreInput(Arc<dyn native_core_oj::native_buffered_input_stream::InputStream>);
#[cfg(target_os = "android")]
impl CoreInput {
    /// Retains the original receiver without changing its close duty.
    /// # Safety
    /// Preserve the actual receiver's Native mapping/access and alias conditions
    /// through every use of this handle and all its clones until their final
    /// release, including the actual receiver's close operation.
    pub unsafe fn new(
        input: Arc<dyn native_core_oj::native_buffered_input_stream::InputStream>,
    ) -> Self {
        Self(input)
    }
}
#[cfg(target_os = "android")]
impl Input for CoreInput {
    fn read_array(
        &mut self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> io::Result<i32> {
        unsafe { self.0.read_array(bytes, offset, count) }
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
    fn close(&mut self) -> io::Result<()> {
        self.0
            .close()
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
}
/// output / original Core receiver / bulk virtual calls and flush / last holder;
/// release never closes or flushes the receiver. No array/element borrow escapes.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct CoreOutput(Arc<dyn native_core_oj::native_buffered_output_stream::OutputStream>);
#[cfg(target_os = "android")]
impl CoreOutput {
    /// Retains the same original output; release never closes or flushes it.
    /// # Safety
    /// Preserve this receiver's Native mapping/access and alias conditions through
    /// every write, flush and close while this handle or any clone can be used,
    /// until their final release.
    pub unsafe fn new(
        output: Arc<dyn native_core_oj::native_buffered_output_stream::OutputStream>,
    ) -> Self {
        Self(output)
    }
}
#[cfg(target_os = "android")]
impl Output for CoreOutput {
    fn write_array(
        &mut self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> io::Result<()> {
        unsafe { self.0.write_array(bytes, offset, count) }
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
    fn flush(&mut self) -> io::Result<()> {
        unsafe { self.0.flush() }.map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
    fn close(&mut self) -> io::Result<()> {
        unsafe { self.0.close() }.map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
}

// Only the existing Rust value-IO facet needs an owned value while it calls out.
// Its fallible copy is never used for actual Android stream dispatch.
fn copy_value(bytes: &ByteArray, range: std::ops::Range<usize>) -> io::Result<Vec<u8>> {
    bytes
        .with_bytes(|bytes| {
            let mut value = Vec::new();
            value.try_reserve_exact(range.len())?;
            value.extend_from_slice(&bytes[range]);
            Ok::<_, std::collections::TryReserveError>(value)
        })
        .map_err(|_| error(Failure::OutOfMemory))
}
