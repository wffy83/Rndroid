// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! FileRotator's original buffered stream order, through producer-owned libcore API objects.
#[cfg(target_os = "android")]
use super::native_core_oj::native_buffered_input_stream::BufferedFileInput as BufferedInputStream;
#[cfg(not(target_os = "android"))]
use native_buffered_input_stream_sdk::BufferedInputStream;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_buffered_output_stream::{BufferedOutputStream, CloseFailure};
#[cfg(not(native_framework_libcore))]
use native_buffered_output_stream_sdk::{BufferedOutputStream, CloseFailure};
#[cfg(target_os = "android")]
use super::native_core_oj::native_file_input_stream as file_stream;
#[cfg(target_os = "android")]
pub(super) use file_stream::FileInputStream;
#[cfg(not(target_os = "android"))]
pub(super) use native_file_input_stream_sdk::FileInputStream;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_output_stream::FileOutputStream;
#[cfg(not(native_framework_libcore))]
use native_file_output_stream_sdk::FileOutputStream;
use native_file_path_client::{Failure, FilePath};
use native_throwable_text_abi::Description;
use native_throwable_print_abi::BorrowedException;

pub(super) fn open_file(path: &FilePath) -> Result<FileInputStream, Failure> {
    #[cfg(target_os = "android")]
    return FileInputStream::open_file(path);
    #[cfg(not(target_os = "android"))]
    FileInputStream::new(path)
}

pub(super) fn read_file(input: &FileInputStream, bytes: &mut [u8]) -> Result<i32, Failure> {
    let result = input.read(bytes);
    #[cfg(target_os = "android")]
    return result.map_err(file_stream::file_failure);
    #[cfg(not(target_os = "android"))]
    result.map_err(native_file_input_stream_sdk::StreamFailure::into_failure)
}

pub(super) fn close_file(input: &FileInputStream) -> Result<(), Failure> {
    let result = input.close();
    #[cfg(target_os = "android")]
    return result.map_err(file_stream::file_failure);
    #[cfg(not(target_os = "android"))]
    result.map_err(native_file_input_stream_sdk::StreamFailure::into_failure)
}

/// Original input failure, retaining the entire original stream producer lease.
pub enum InputFailure {
    /// Constructor/read/available failure from its actual libcore producer.
    File(Failure),
    /// Native array-size allocation boundary.
    Allocation,
}
impl InputFailure {
    /// Original OOME catch membership.
    pub fn is_oom(&self) -> bool { match self { Self::Allocation => true, Self::File(error) => error.is_oom() } }
    /// Borrows the actual producer's Throwable for this failure's lifetime.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self { Self::File(error) => error.exception_readout(), Self::Allocation => None }
    }
    /// Original message/class projection, never recaptured or parsed from Display.
    pub fn description(&self) -> Description {
        match self { Self::File(error) => error.description(),
            Self::Allocation => Description::owned_utf16("java.lang.OutOfMemoryError", None) }
    }
    /// Original IOException catch membership.
    pub fn is_io(&self) -> bool { matches!(self, Self::File(error) if error.is_io()) }
}
/// Original output failure; both primary and suppressed close outcomes remain retained.
pub enum OutputFailure {
    /// Original constructor/write/flush/sync failure.
    File(Failure),
    /// Original FilterOutputStream primary/suppressed close failure.
    Close(CloseFailure),
    /// Native array-size allocation boundary.
    Allocation,
}
impl OutputFailure {
    /// Original OOME catch membership, determined by the close primary only.
    pub fn is_oom(&self) -> bool {
        match self { Self::Allocation => true, Self::File(error) => error.is_oom(),
            Self::Close(error) => error.primary.is_oom() }
    }
    /// Borrows the original thrown primary, without discarding its suppressed lease.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self { Self::File(error) => error.exception_readout(),
            Self::Close(error) => error.primary.exception_readout(), Self::Allocation => None }
    }
    /// Original primary message, retaining both original close outcomes.
    pub fn description(&self) -> Description {
        match self { Self::File(error) => error.description(), Self::Close(error) => error.primary.description(),
            Self::Allocation => Description::owned_utf16("java.lang.OutOfMemoryError", None) }
    }
    /// Original IOException catch membership; suppressed alone never changes it.
    pub fn is_io(&self) -> bool {
        match self { Self::File(error) => error.is_io(), Self::Close(error) => error.primary.is_io(),
            Self::Allocation => false }
    }
}
/// Original buffered input passed to the unchanged Reader callback.
/// - buffered / member / same original input, buffer and descriptor / explicit finally close then drop.
pub struct Input { buffered: BufferedInputStream }
impl Input {
    pub(crate) fn open(path: &FilePath) -> Result<Self, InputFailure> {
        let input = open_file(path).map_err(InputFailure::File)?;
        let buffered = BufferedInputStream::new(&input).map_err(InputFailure::File)?;
        // Producer retained FIS before this temporary reference drops.
        Ok(Self { buffered })
    }
    /// Original available at its existing call point.
    pub fn available(&self) -> Result<i32, InputFailure> { self.buffered.available().map_err(InputFailure::File) }
    /// Original bulk read, preserving the existing Native array-size gate.
    pub fn read(&self, bytes: &mut [u8]) -> Result<i32, InputFailure> {
        i32::try_from(bytes.len()).map_err(|_| InputFailure::Allocation)?;
        self.buffered.read(bytes).map_err(InputFailure::File)
    }
    /// Original DataInputStream primitive single-byte read.
    pub fn read_byte(&self) -> Result<i32, InputFailure> { self.buffered.read_byte().map_err(InputFailure::File) }
    pub(crate) fn close_quietly(&self) -> Result<(), InputFailure> {
        // Selected stream has no getChannel capability. Its original close IOException is
        // ignored/released here; the producer still performs the original channel branch.
        match self.buffered.close() {
            Err(error) if !error.is_io() => Err(InputFailure::File(error)),
            _ => Ok(()),
        }
    }
}
/// Original output retaining FOS separately from BOS until after buffered release.
/// - buffered / member / rewrite buffer and same output receiver / explicit finally close then drop.
/// - file / member / same descriptor used for sync before buffered close / drop after buffered.
pub struct Output { buffered: BufferedOutputStream, file: FileOutputStream }
impl Output {
    pub(crate) fn open(path: &FilePath) -> Result<Self, OutputFailure> {
        #[cfg(native_framework_libcore)]
        let (file, buffered) = {
            let file = FileOutputStream::open_file(path).map_err(OutputFailure::File)?;
            let buffered = BufferedOutputStream::from_file(&file);
            (file, buffered)
        };
        #[cfg(not(native_framework_libcore))]
        let (file, buffered) = {
            let file = FileOutputStream::new(path).map_err(OutputFailure::File)?;
            let buffered = BufferedOutputStream::new(&file).map_err(OutputFailure::File)?;
            (file, buffered)
        };
        Ok(Self { file, buffered })
    }
    /// Original bulk write at the existing writer call point.
    pub fn write(&self, bytes: &[u8]) -> Result<(), OutputFailure> {
        i32::try_from(bytes.len()).map_err(|_| OutputFailure::Allocation)?;
        self.buffered.write(bytes).map_err(OutputFailure::File)
    }
    /// Original BufferedOutputStream single-byte operation, not a substituted bulk call.
    pub fn write_byte(&self, byte: u8) -> Result<(), OutputFailure> {
        self.buffered.write_byte(byte).map_err(OutputFailure::File)
    }
    /// Original flush; producer retains count until its write succeeds.
    pub fn flush(&self) -> Result<(), OutputFailure> { self.buffered.flush().map_err(OutputFailure::File) }
    pub(crate) fn sync_and_close_quietly(&self) -> Result<(), OutputFailure> {
        // Original sync occurs BEFORE close/its second flush; sync IOException is ignored.
        #[cfg(native_framework_libcore)]
        let sync = self.file.sync_result();
        #[cfg(not(native_framework_libcore))]
        let sync = self.file.sync();
        if let Err(error) = sync {
            if !error.is_io() { return Err(OutputFailure::File(error)); }
        }
        match self.buffered.close() {
            Ok(()) => Ok(()),
            Err(error) if error.primary.is_io() => { drop(error); Ok(()) },
            Err(error) => Err(OutputFailure::Close(error)),
        }
    }
}
