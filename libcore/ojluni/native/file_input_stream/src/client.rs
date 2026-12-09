// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original FileInputStream error ownership, readout and Android catch membership.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_input_stream as abi;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_abi as abi;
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

/// The constructor's own original Throwable / owned slot tagged by OpenResult.code /
/// catch, diagnostics and transfer / the last Error or uncaught lease.
/// This reuses UncaughtFailure; code 4 remains the separate IoUtils payload.
/// # Safety
/// error is an unchanged constructor-issued result retained by this caller.
pub unsafe fn constructor_readout(error: &abi::OpenResult)
    -> Option<native_throwable_print_abi::BorrowedException> {
    if !matches!(error.code, 1 | 2 | 3 | 5 | 7) { return None; }
    error.io_error.cast::<native_thread_abi::UncaughtFailure>().as_ref()
        .map(|original| original.readout)
}

/// # Safety
/// Same retained constructor-issued result as constructor_readout.
pub unsafe fn constructor_description(error: &abi::OpenResult) -> Description {
    let Some(root) = constructor_readout(error).and_then(|readout| readout.root())
        else { return Description::failed(1); };
    let Some(description) = root.description.as_ref() else { return Description::failed(1); };
    let Some(class) = description.class_name() else { return Description::failed(description.code()); };
    // Actual declaration/message and selected catch facts come from the original
    // Throwable. Its owning Error keeps declaration data live through this view.
    let mut output = Description::declared_utf16(class, description.message());
    if let Some(membership) = description.catch_membership() {
        output = output.with_catch_membership(membership);
    }
    output
}

pub enum Error {
    Open(abi::OpenResult),
    Read(abi::ReadResult),
    Skip(abi::SkipResult),
    Close(abi::Failure),
    ArrayLength,
    Allocation,
}
impl Error {
    /// Borrow the actual producer's Throwable, including I/O causes and its creation trace.
    /// No readout means unavailable, not permission to recapture or guess a class downstream.
    pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        if let Self::Open(error) = self {
            if let Some(readout) = unsafe { constructor_readout(error) } { return Some(readout); }
        }
        let pointer = unsafe { match self {
            Self::Open(error) if error.code == 4 => exception_readout(error.io_error),
            Self::Read(error) => error.failure.readout,
            Self::Close(error) => abi::native_file_input_stream_close_exception_readout(error),
            _ => std::ptr::null(),
        } };
        if pointer.is_null() { self.policy_readout() }
        else { Some(unsafe { borrowed_policy_readout(pointer) }) }
    }
    /// Borrow only the original open/read/skip BlockGuard failure's Throwable operations.
    /// This error protects their actual producer context; no new capture or reference transfer.
    /// Some(UNAVAILABLE) is an opaque original policy failure, not a null cause/empty stack.
    pub fn policy_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
        match self {
            Self::Open(error) if error.code == 4 => unsafe {
                let view = view_result(error.io_error);
                if view.kind == 6 {
                    view.policy.as_ref().map(|policy| borrowed_policy_readout(policy.readout))
                }
                else { None }
            },
            Self::Read(error) if error.kind == 3 =>
                Some(unsafe { borrowed_policy_readout(error.failure.readout) }),
            Self::Skip(error) if error.kind == 3 =>
                Some(unsafe { borrowed_policy_readout(error.policy.readout) }),
            _ => None,
        }
    }
    /// Transfer the original policy failure at an actual uncaught boundary. Android catch
    /// blocks must keep their own original category/position; this does not turn I/O or
    /// allocation outcomes into policy exceptions, nor make every stream error uncaught.
    pub fn into_policy_uncaught(self) -> Result<native_thread_abi::UncaughtFailure, Self> {
        if self.policy_readout().is_none() { return Err(self); }
        self.into_uncaught()
    }
    /// Transfers any actual producer Throwable at the caller's original throw/cause
    /// boundary. Catch membership remains at that caller; missing readout stays an
    /// owned unpaired error. Reuses the same stream-error release/describe/print operations.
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
                .expect("retained FileInputStream producer failure");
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
    /// Original RuntimeException membership, separate from IOException and allocation Error.
    pub fn is_runtime_exception(&self) -> bool {
        match self {
            Self::Open(error) if matches!(error.code, 1 | 5) => true,
            Self::Open(error) if error.code == 7 => unsafe { constructor_readout(error) }
                .map_or(false, |readout| readout.operations.runtime_exception),
            Self::Open(error) if error.code == 4 => unsafe {
                let view = view_result(error.io_error);
                match view.kind {
                    4 | 7 => true, // NegativeArraySizeException / NullPointerException.
                    6 => view.policy.as_ref().map_or(false, |failure| failure.runtime_exception == 1),
                    _ => false,
                }
            },
            Self::Read(error) if matches!(error.kind, 4 | 5) => true,
            Self::Read(error) if error.kind == 3 => error.failure.runtime_exception == 1,
            Self::Skip(error) if error.kind == 3 => error.policy.runtime_exception == 1,
            _ => false,
        }
    }
    /// Original allocation outcome, including failure of constructing a local
    /// FIS exception. It must not inherit the intended exception's catch class.
    pub fn is_allocation(&self) -> bool {
        match self {
            Self::Allocation | Self::ArrayLength => true,
            Self::Open(error) if error.code == 3 => true,
            Self::Open(error) if error.code == 7 => unsafe {
                constructor_readout(error).and_then(|readout| readout.root())
                    .and_then(|root| root.description.as_ref())
                    .and_then(Description::catch_membership)
                    == Some(native_throwable_text_abi::CatchMembership::OutOfMemory)
            },
            _ => false,
        }
    }
    /// Original constructor category, before converting to Rust Read/Write transport.
    pub fn is_file_not_found(&self) -> bool {
        match self {
            Self::Open(e) if e.code == 2 => true,
            Self::Open(e) if e.code == 4 => unsafe {
                view_result(e.io_error).kind == 1
            },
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
            Self::Skip(e) if e.kind == 4 => Some(e.errno),
            _ => None,
        };
        let kind = errno
            .map(|e| std::io::Error::from_raw_os_error(e).kind())
            .unwrap_or(std::io::ErrorKind::Other);
        std::io::Error::new(kind, self)
    }
    pub fn is_io(&self) -> bool {
        match self {
            Self::Open(e) if e.code == 2 => true,
            Self::Open(e) if e.code == 4 => unsafe {
                (1..=3).contains(&view_result(e.io_error).kind)
            },
            Self::Read(e) => matches!(e.kind, 1 | 2 | 6 | 7),
            Self::Skip(e) => matches!(e.kind, 2 | 4),
            // This pathname client does not expose a FileChannel; close's only failure
            // producer is the original IoBridge IOException, not an arbitrary callback.
            Self::Close(_) => true,
            _ => false,
        }
    }
    pub fn description(&self) -> Description {
        unsafe {
            match self {
                Self::Open(e) => abi::native_file_input_stream_open_description(e),
                Self::Read(e) => abi::native_file_input_stream_read_description(e),
                Self::Skip(e) => abi::native_file_input_stream_skip_description(e),
                Self::Close(e) => match e.describe {
                    Some(describe) => Description::described(
                        "java.io.IOException",
                        e.payload.cast_const(),
                        describe,
                    ),
                    None => Description::failed(1),
                },
                Self::ArrayLength | Self::Allocation => Description::utf8("java.lang.OutOfMemoryError", None),
            }
        }
    }
}
impl Drop for Error {
    fn drop(&mut self) {
        unsafe {
            match self {
                Self::Open(e) if e.code == 4 => release_result(e.io_error),
                Self::Open(e) if matches!(e.code, 1 | 2 | 3 | 5 | 7) && !e.io_error.is_null() => {
                    let original = *Box::from_raw(e.io_error.cast::<native_thread_abi::UncaughtFailure>());
                    original.release();
                }
                Self::Read(e) if !e.failure.payload.is_null() => {
                    if let Some(destroy) = e.failure.destroy {
                        destroy(e.failure.payload);
                    }
                }
                Self::Skip(e) if !e.policy.payload.is_null() => {
                    e.policy.destroy.expect("original BlockGuard error owner")(e.policy.payload);
                }
                Self::Close(e) if !e.payload.is_null() => {
                    if let Some(destroy) = e.destroy {
                        destroy(e.payload);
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
        out.debug_struct("FileInputStreamError")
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
                "FileInputStream diagnostic unavailable ({})",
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

#[cfg(not(native_framework_libcore))]
mod legacy;
#[cfg(not(native_framework_libcore))]
pub use legacy::{FileInputStream, ScopedInput};
