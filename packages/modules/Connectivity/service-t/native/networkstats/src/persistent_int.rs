// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService's PersistentInt. Values are always read from its AtomicFile;
//! construction verifies get/set/get even when a restored counter already exists.
use native_framework::native_atomic_file::{AtomicFile, exception_readout, is_file_not_found, is_io_error};
use native_file_path_client::{FilePath, OperationError};
use std::{error::Error, fmt, io};

/// Original read/write/close failure, with try-with-resources suppression order retained.
#[derive(Debug)]
pub struct CounterError {
    primary: io::Error,
    // Only opaque primary carriers need this fallback; known Throwable roots own suppression.
    unprojected_suppressed: Vec<io::Error>,
}
impl CounterError {
    /// Original IOException catch membership; policy and other unchecked failures escape.
    pub fn is_io(&self) -> bool {
        // ReadFully supplies its own EOF carrier. Preserve the counter's existing catch boundary.
        self.primary.get_ref().is_some_and(|source| !source.is::<CounterEof>() && is_io_error(&self.primary))
    }
    /// The same producer failure; not a reconstructed description-only error.
    pub fn primary(&self) -> &io::Error { &self.primary }
    /// Complete readout only if all reached closes could attach to the original shared root.
    /// Unknown producer metadata remains an explicit diagnostic gap, not an empty graph.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        if self.unprojected_suppressed.is_empty() { self.primary_readout() } else { None }
    }
    /// Transfers the same IOException graph to original Log.wtf(tag, message, exception).
    /// Missing metadata stays non-null and unsupported; it must not select message-only Log.
    pub fn into_cause(self) -> native_throwable_print_abi::Cause {
        use native_throwable_print_abi::{BorrowedException, Cause};
        unsafe extern "C" fn release(raw: *mut std::ffi::c_void) {
            drop(Box::from_raw(raw.cast::<CounterError>()));
        }
        let error = Box::new(self);
        let readout = error.exception_readout();
        let context = Box::into_raw(error).cast();
        Cause { context, release: Some(release), describe: None, print_stack: None,
            readout: readout.unwrap_or(BorrowedException {
                context, ..BorrowedException::UNAVAILABLE
            }) }
    }
    // Used only to find the original shared root; outward readout checks opaque closes too.
    fn primary_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        if let Some(error) = self.primary.get_ref().and_then(|e| e.downcast_ref::<CounterEof>()) {
            return error.with_readout(Some);
        }
        exception_readout(&self.primary)
    }
    fn suppress_close(&mut self, error: io::Error) {
        use native_throwable_print_abi::{BorrowedException, Cause};
        let primary = self.primary_readout();
        let Some(primary) = primary.filter(|readout| unsafe { readout.root().is_some() })
            else { self.unprojected_suppressed.push(error); return; };
        let error = Box::new(error);
        let readout = exception_readout(&error)
            .unwrap_or(BorrowedException::UNAVAILABLE);
        unsafe extern "C" fn release(raw: *mut std::ffi::c_void) {
            drop(Box::from_raw(raw.cast::<io::Error>()));
        }
        if let Err(failure) = unsafe { native_throwable_sdk::add_suppressed(primary, Cause {
            context: Box::into_raw(error).cast(), release: Some(release),
            describe: None, print_stack: None, readout,
        }) } {
            self.unprojected_suppressed.push(io::Error::new(io::ErrorKind::Other, failure));
        }
    }
}
impl From<io::Error> for CounterError {
    fn from(primary: io::Error) -> Self { Self { primary, unprojected_suppressed: Vec::new() } }
}
impl fmt::Display for CounterError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { self.primary.fmt(output) }
}
impl Error for CounterError {
    fn source(&self) -> Option<&(dyn Error + 'static)> { Some(&self.primary) }
}

/// DataInputStream.readFully's EOF failure, not a missing-file sentinel or a zero counter.
#[derive(Debug)]
pub struct CounterEof(native_handler_runtime::CallbackFailure);
impl CounterEof {
    fn new() -> Self { Self(native_throwable_sdk::eof_failure()) }
    /// Borrows the original empty-message EOFException at readFully's failure.
    pub fn with_readout<R>(&self,
        consume: impl FnOnce(native_throwable_print_abi::BorrowedException) -> R) -> R {
        consume(native_throwable_sdk::borrowed_readout(&self.0)
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE))
    }
}
impl fmt::Display for CounterEof {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("java.io.EOFException")
    }
}
impl Error for CounterEof {}

/// Original per-counter path and AtomicFile. No value cache, lock, or extra persistence owner.
pub struct PersistentInt {
    path: Vec<u16>,
    file: AtomicFile,
}
impl PersistentInt {
    /// NetworkStats Dependencies passes a null commit logger. Only FileNotFoundException
    /// from the first get selects zero; other read/close failures abort before any write.
    pub fn new(path: &[u16]) -> Result<Self, CounterError> {
        let base = FilePath::new(Some(path))
            .map_err(|error| OperationError::from(error).into_io())?;
        let file = AtomicFile::new(base)?;
        let mut counter = Self { path: path.to_vec(), file };
        let value = match counter.get() {
            Ok(value) => value,
            Err(error) if is_file_not_found(error.primary()) => 0,
            Err(error) => return Err(error),
        };
        counter.set(value)?;
        counter.get()?;
        Ok(counter)
    }

    /// Reads exactly four big-endian bytes using the original stream's short-read loop.
    /// Trailing bytes are not rejected. Both original TWR close calls run on every read exit.
    pub fn get(&self) -> Result<i32, CounterError> {
        let stream = self.file.open_read()?.into_stream();
        let read = || -> Result<i32, CounterError> {
            let mut bytes = [0; 4];
            let mut offset = 0;
            while offset < bytes.len() {
                let count = stream.read(&mut bytes[offset..]).map_err(|error| error.into_io())?;
                if count < 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, CounterEof::new()).into());
                }
                offset += count as usize;
            }
            Ok(i32::from_be_bytes(bytes))
        };
        let mut result = read();
        // DataInputStream.close closes its FileInputStream, then the outer resource closes
        // that same (idempotent) stream. Do not replace a failed read with a close failure.
        for _ in 0..2 {
            if let Err(error) = stream.close() {
                let error = error.into_io();
                match &mut result {
                    Err(primary) => primary.suppress_close(error),
                    Ok(_) => result = Err(error.into()),
                }
            }
        }
        result
    }

    /// Original DataOutputStream.writeInt performs four one-byte writes. Only IOException
    /// enters failWrite; an unchecked write failure does not gain an invented rollback.
    pub fn set(&mut self, value: i32) -> Result<(), CounterError> {
        let stream = self.file.start_write_stream(0)?;
        let write = || -> io::Result<()> {
            for byte in value.to_be_bytes() {
                stream.write(&[byte]).map_err(|error| error.into_io())?;
            }
            self.file.finish_write_stream(Some(&stream))
        };
        match write() {
            Ok(()) => Ok(()),
            Err(error) => {
                if is_io_error(&error) { self.file.fail_write_stream(Some(&stream))?; }
                Err(error.into())
            },
        }
    }

    /// Original constructor spelling, without a fresh filesystem query.
    pub fn path(&self) -> &[u16] { &self.path }
}
