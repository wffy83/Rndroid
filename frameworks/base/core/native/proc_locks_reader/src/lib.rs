// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ProcLocksReader.java
//   Copyright (C) 2021 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/os/ProcLocksReader.java.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_file_input_stream::{Error as InputError, FileInputStream};
use native_handler_runtime::CallbackFailure;
use crate::native_proc_file_reader::{Error as ReaderError, ProcFileReader};

#[derive(Debug)]
/// Parsing/input failures and the unchanged synchronous callback failure.
pub enum Error {
    /// Failure from the owned proc token reader.
    Reader(ReaderError),
    /// Failure from the current blocking-lock callback.
    Callback(CallbackFailure),
}
impl From<ReaderError> for Error { fn from(error: ReaderError) -> Self { Self::Reader(error) } }
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Reader(error) => error.fmt(out), Self::Callback(error) => error.fmt(out) }
    }
}
impl std::error::Error for Error {}
impl Error {
    /// Original IOException catch excludes numeric and callback failures, and excludes
    /// Runtime/Error from the input's BlockGuard producer even inside Rust io::Error.
    pub fn is_io(&self) -> bool {
        match self {
            Self::Reader(ReaderError::Protocol(_)) => true,
            Self::Reader(ReaderError::Io(error)) => {
                if let Some(input) = error.get_ref().and_then(|source| source.downcast_ref::<InputError>()) {
                    input.is_io()
                } else if let Some(channel) = error.get_ref().and_then(|source| source.downcast_ref::<
                    native_core_oj::native_file_channel::ChannelError>()) { channel.is_io() }
                else { true }
            },
            _ => false,
        }
    }
    /// Transfers the original payload at the existing Handler failure boundary.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Callback(error) => error,
            Self::Reader(ReaderError::Io(error)) => {
                if error.get_ref().map_or(false, |source| source.is::<InputError>()) {
                    // Checked above, and into_inner owns that exact source until transfer.
                    let source = error.into_inner().expect("checked original input error");
                    let input = *source.downcast::<InputError>().expect("checked original input error");
                    match input.into_uncaught() {
                        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                        Err(input) => CallbackFailure::new(input),
                    }
                } else if error.get_ref().map_or(false, |source| source.is::<
                    native_core_oj::native_file_channel::ChannelError>()) {
                    let source = error.into_inner().expect("checked original channel error");
                    let channel = *source.downcast::<native_core_oj::native_file_channel::ChannelError>()
                        .expect("checked original channel error");
                    unsafe { CallbackFailure::from_uncaught(channel.into_uncaught()) }
                } else { CallbackFailure::new(error) }
            },
            Self::Reader(error) => CallbackFailure::new(error),
        }
    }
}

/// - path / member / original proc pathname / reader drop.
/// - reader / member / lazily opened original Core input and parsing window / owner drop.
/// - pids / member / one reusable holder-first lock group / next call, callback clear or drop.
///
/// The reader retains its FD across calls and rewinds before clearing pids. No original
/// explicit close exists here; final Rust ownership closes it synchronously rather than
/// waiting for Java stream finalization. The callback borrows the actual reusable Vec only
/// during synchronous dispatch and must copy to retain values (as the original callback).
/// At a new group it is cleared only after callback success; at EOF it stays populated,
/// matching the implementation rather than the original comment's unconditional-clear claim.
/// Rust exclusive access replaces the original non-thread-safe use contract; no new lock,
/// thread, authority, callback registration or retained callback is introduced.
pub struct ProcLocksReader {
    path: Vec<u16>,
    reader: Option<ProcFileReader<FileInputStream>>,
    pids: Vec<i32>,
}
impl Default for ProcLocksReader { fn default() -> Self { Self::new() } }
impl ProcLocksReader {
    /// Creates the original lazy reader for /proc/locks.
    pub fn new() -> Self { Self::with_path("/proc/locks".encode_utf16().collect()) }
    /// Creates the original lazy reader for an explicitly supplied UTF-16 path.
    pub fn with_path(path: Vec<u16>) -> Self { Self { path, reader: None, pids: Vec::new() } }
    /// Visits blocking groups in file order, preserving holder-first PID order.
    pub fn handle_blocking_file_locks(&mut self,
        callback: &mut dyn FnMut(&mut Vec<i32>) -> Result<(), CallbackFailure>) -> Result<(), Error> {
        let mut last = -1;
        match self.reader.as_mut() {
            Some(reader) => reader.rewind()?,
            None => {
                let input = FileInputStream::open(&self.path).map_err(|error|
                    ReaderError::Io(error.into_io()))?;
                self.reader = Some(ProcFileReader::new(input, Some(|input| input.rewind()),
                    |input| input.close().map_err(InputError::into_io))?);
            },
        }
        self.pids.clear();
        // The reader was installed above, before any callback can run; no external alias
        // can replace it while this exclusive operation is in progress.
        let reader = self.reader.as_mut().expect("initialized proc input");
        while reader.has_more_data() {
            let id = reader.next_long_stopping_at_invalid(true)?;
            if id == last {
                for _ in 0..4 { reader.next_ignored()?; }
                let pid = reader.next_int()?;
                if pid > 0 { self.pids.push(pid); }
                reader.finish_line()?;
            } else {
                if self.pids.len() > 1 {
                    callback(&mut self.pids).map_err(Error::Callback)?;
                    self.pids.clear();
                }
                for _ in 0..3 { reader.next_ignored()?; }
                let pid = reader.next_int()?;
                if pid > 0 {
                    if self.pids.is_empty() { self.pids.push(pid); } else { self.pids[0] = pid; }
                }
                reader.finish_line()?;
                last = id;
            }
        }
        if self.pids.len() > 1 { callback(&mut self.pids).map_err(Error::Callback)?; }
        Ok(())
    }
}
