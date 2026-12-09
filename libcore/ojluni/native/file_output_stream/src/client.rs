// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original owned stream failure, shared by Rust owners and legacy callers.
use super::{native_file_output_stream_open_description, native_file_output_stream_write_description,
    OpenResult, WriteResult};
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_io_utils::{exception_readout, release_result, view_result};
#[cfg(not(native_framework_libcore))]
use native_io_utils_abi::{native_io_utils_exception_readout as exception_readout,
    native_io_utils_release as release_result, view_result};
use native_throwable_text_abi::Description;
use std::ffi::c_void;

// The owning stream error protects this metadata and its original producer context.
unsafe fn borrowed_policy_readout(pointer: *const c_void)
    -> native_throwable_print_abi::BorrowedException {
    pointer.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE)
}

pub enum Error {
    Open(OpenResult),
    Write(WriteResult),
    ArrayLength,
    NullDescriptor,
    /// Original FileDescriptor.sync failure; no invented errno cause.
    Sync,
}
impl Error {
    /// Original I/O or policy Throwable, borrowed for this same owning error's lifetime.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        let pointer = unsafe { match self {
            Self::Open(error) if !error.original.payload.is_null() => error.original.readout,
            Self::Open(error) if error.code == 4 => exception_readout(error.io_error),
            Self::Write(error) => error.failure.readout,
            _ => std::ptr::null(),
        } };
        if pointer.is_null() { self.policy_readout() }
        else { Some(unsafe { borrowed_policy_readout(pointer) }) }
    }
    /// Borrow the original open/write policy readout, protected by this owned stream error.
    /// Some(UNAVAILABLE) retains an opaque producer, not a fabricated Throwable or empty stack.
    pub fn policy_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        match self {
            Self::Open(error) if error.code == 4 => unsafe {
                let view = view_result(error.io_error);
                if view.kind == 6 {
                    view.policy.as_ref().map(|policy| borrowed_policy_readout(policy.readout))
                }
                else { None }
            },
            Self::Write(error) if error.kind == 3 =>
                Some(unsafe { borrowed_policy_readout(error.failure.readout) }),
            _ => None,
        }
    }
    /// Transfer only an actual policy failure at the caller's original uncaught boundary.
    /// Neither IOException catches nor AtomicFile commit/rollback ordering are chosen here.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        if self.policy_readout().is_none() { return Err(self); }
        self.into_uncaught()
    }
    /// Transfers the same original I/O or unchecked Throwable at the caller's actual
    /// throw/cause boundary. This chooses no catch or AtomicFile recovery policy.
    /// The existing stream failure callbacks retain/release this exact Error once.
    pub fn into_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        use native_throwable_print_abi::{FormatCode, PrintStreamOrWriter};
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Error>()));
        }
        unsafe extern "C" fn describe(context: *const c_void, output: *mut c_void,
            emit: native_throwable_text_abi::Text) {
            let text = (*context.cast::<Error>()).to_string();
            emit(output, text.as_ptr(), text.len());
        }
        unsafe extern "C" fn print(context: *const c_void, target: *const PrintStreamOrWriter)
            -> native_thread_abi::OutputResult {
            let readout = (*context.cast::<Error>()).exception_readout()
                .expect("retained FileOutputStream producer failure");
            match readout.operations.print_stack {
                Some(print) if !readout.context.is_null() => print(readout.context, target),
                _ => native_thread_abi::OutputResult::FormatCode(FormatCode::UnsupportedReadout),
            }
        }
        let Some(readout) = self.exception_readout() else { return Err(self); };
        Ok(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(self)).cast(),
                destroy: Some(release), describe: Some(describe) },
            thread_death: readout.operations.thread_death, print_stack: Some(print), readout,
        })
    }
    /// Original constructor category, before converting to Rust Read/Write transport.
    pub fn is_file_not_found(&self) -> bool {
        match self {
            Self::Open(e) if e.code == 2 => self.is_io(),
            Self::Open(e) if e.code == 4 => unsafe {
                self.is_io() && view_result(e.io_error).kind == 1
            },
            _ => false,
        }
    }
    /// Exact producer RuntimeException membership, even when a policy supplied
    /// no printable Throwable readout. IOException and Error are kept separate.
    pub fn is_runtime_exception(&self) -> bool {
        if let Some(readout) = self.exception_readout() {
            if !readout.context.is_null() { return readout.operations.runtime_exception; }
        }
        match self {
            // A failed NPE/FNF constructor can itself return Error. Its actual
            // producer outranks the original throw-site code, even if opaque.
            Self::Open(error) if !error.original.payload.is_null() => false,
            Self::NullDescriptor => true,
            Self::Open(error) if error.code == 1 => true,
            Self::Open(error) if error.code == 4 => unsafe {
                let view = view_result(error.io_error);
                match view.kind {
                    4 | 7 => true,
                    6 => view.policy.as_ref().is_some_and(|failure| failure.runtime_exception == 1),
                    _ => false,
                }
            },
            Self::Write(error) if matches!(error.kind, 4 | 5) => true,
            Self::Write(error) if error.kind == 3 => error.failure.runtime_exception == 1,
            _ => false,
        }
    }
    /// Rust I/O traits carry this OWNED error as their source; policy is not turned into errno
    /// or message text. Android catch boundaries must inspect the original source/category.
    pub fn into_io(self) -> std::io::Error {
        let errno = match &self {
            Self::Open(e) if e.code == 4 => unsafe {
                let view = view_result(e.io_error);
                if view.kind == 1 {
                    Some(view.errno)
                } else {
                    None
                }
            },
            _ => None,
        };
        let kind = errno
            .map(|e| std::io::Error::from_raw_os_error(e).kind())
            .unwrap_or(std::io::ErrorKind::Other);
        std::io::Error::new(kind, self)
    }
    pub fn is_io(&self) -> bool {
        if let Some(description) = self.exception_readout()
            .and_then(|readout| unsafe { readout.root() })
            .and_then(|root| unsafe { root.description.as_ref() }) {
            return matches!(description.catch_membership(), Some(
                native_throwable_text_abi::CatchMembership::IOException
                | native_throwable_text_abi::CatchMembership::EndOfFile));
        }
        match self {
            Self::Open(e) if e.code == 2 => true,
            Self::Open(e) if e.code == 4 => unsafe {
                (1..=3).contains(&view_result(e.io_error).kind)
            },
            Self::Write(e) => matches!(e.kind, 1 | 2 | 6 | 7),
            Self::Sync => true,
            _ => false,
        }
    }
    pub fn description(&self) -> Description {
        unsafe {
            match self {
                Self::Open(e) => native_file_output_stream_open_description(e),
                Self::Write(e) => native_file_output_stream_write_description(e),
                Self::ArrayLength => Description::utf8("java.lang.OutOfMemoryError", None),
                Self::NullDescriptor => Description::utf8("java.lang.NullPointerException", None),
                Self::Sync => Description::utf8("java.io.SyncFailedException", Some("sync failed")),
            }
        }
    }
    /// Own one result from FOS or its original buffered output wrapper, including policy data.
    pub fn written(result: WriteResult) -> Result<(), Self> {
        if result.kind == 0 {
            Ok(())
        } else {
            Err(Self::Write(result))
        }
    }
}
impl Drop for Error {
    fn drop(&mut self) {
        unsafe {
            match self {
                Self::Open(e) if !e.original.payload.is_null() => {
                    if let Some(destroy) = e.original.destroy { destroy(e.original.payload); }
                },
                Self::Open(e) if e.code == 4 => release_result(e.io_error),
                Self::Write(e) if !e.failure.payload.is_null() => {
                    if let Some(destroy) = e.failure.destroy {
                        destroy(e.failure.payload);
                    }
                }
                _ => (),
            }
        }
    }
}

// Each failed result is immutable and exclusively owned here. The shared BlockGuard/Thread
// failure ABI requires concurrent readout and destruction on the final holder's thread.
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
impl std::fmt::Debug for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("FileOutputStreamError")
            .field("is_io", &self.is_io())
            .finish()
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = self.description().text();
        if text.code != 0 {
            return write!(
                out,
                "FileOutputStream diagnostic unavailable ({})",
                text.code
            );
        }
        let result = (|| {
            for unit in char::decode_utf16(
                unsafe { std::slice::from_raw_parts(text.units, text.length) }
                    .iter()
                    .copied(),
            ) {
                match unit {
                    Ok(c) => write!(out, "{c}")?,
                    Err(e) => write!(out, "\\u{:04x}", e.unpaired_surrogate())?,
                }
            }
            Ok(())
        })();
        unsafe {
            native_throwable_text_abi::native_throwable_text_release(text);
        }
        result
    }
}
impl std::error::Error for Error {}
