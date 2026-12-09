// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Preserve the original parser/FileInputStream Throwable and its catch category.
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{BorrowedException, FormatCode};
use std::{ffi::c_void, io};

/// Original checked parser/I/O category with its same owned Throwable.
pub struct Failure {
    /// Original failure, including the producer's creation stack and causes.
    pub callback: CallbackFailure,
    /// Positive IOException catch membership, never inferred from a message or errno.
    pub caught_io: bool,
    /// Positive XmlPullParserException membership from the shared parser.
    pub caught_xml: bool,
}

impl Failure {
    /// Transports the same stream/parser producer's owned IOException and readout.
    pub fn from_io(error: io::Error) -> Self {
        Self::io(error)
    }
    pub(in crate::native_font_list_parser) fn uncaught(callback: CallbackFailure) -> Self {
        Self {
            callback,
            caught_io: false,
            caught_xml: false,
        }
    }
    pub(in crate::native_font_list_parser) fn io(error: io::Error) -> Self {
        let kind = crate::native_xml::file_exception(&error);
        let file_io = error
            .get_ref()
            .and_then(|source| source.downcast_ref::<native_file_path_client::OperationError>())
            .map_or(false, native_file_path_client::OperationError::is_io);
        let readout = io_readout(&error);
        let callback = match readout {
            Some(readout) => unsafe { owned_io(error, readout) },
            None => CallbackFailure::new(error),
        };
        Self {
            callback,
            caught_io: file_io || matches!(kind, Some(crate::native_xml::FileException::Io)),
            caught_xml: matches!(kind, Some(crate::native_xml::FileException::XmlPullParser)),
        }
    }
}

fn io_readout(error: &io::Error) -> Option<BorrowedException> {
    crate::native_xml::exception_readout(error).or_else(|| {
        error
            .get_ref()
            .and_then(|source| source.downcast_ref::<native_file_path_client::OperationError>())
            .and_then(native_file_path_client::OperationError::exception_readout)
    })
}

unsafe fn owned_io(error: io::Error, readout: BorrowedException) -> CallbackFailure {
    use native_thread_abi::{Failure as ThreadFailure, OutputResult, UncaughtFailure};
    // This finalizer only releases the original Throwable emitted by the shared parser/stream.
    // API: M:org.xmlpull.v1.XmlPullParser#nextToken(), M:java.io.InputStream#read(byte[])
    unsafe extern "C" fn release(source: *mut c_void) {
        drop(Box::from_raw(source.cast::<io::Error>()));
    }
    // API: M:org.xmlpull.v1.XmlPullParser#nextToken(), M:java.io.InputStream#read(byte[])
    unsafe extern "C" fn describe(
        source: *const c_void,
        sink: *mut c_void,
        emit: native_throwable_text_abi::Text,
    ) {
        let message = (*source.cast::<io::Error>()).to_string();
        emit(sink, message.as_ptr(), message.len());
    }
    // API: M:org.xmlpull.v1.XmlPullParser#nextToken(), M:java.io.InputStream#read(byte[])
    unsafe extern "C" fn print(
        source: *const c_void,
        target: *const native_throwable_print_abi::PrintStreamOrWriter,
    ) -> OutputResult {
        match io_readout(&*source.cast::<io::Error>()) {
            Some(readout) => match readout.operations.print_stack {
                Some(print) if !readout.context.is_null() => print(readout.context, target),
                _ => OutputResult::FormatCode(FormatCode::UnsupportedReadout),
            },
            None => OutputResult::FormatCode(FormatCode::UnsupportedReadout),
        }
    }
    CallbackFailure::from_uncaught(UncaughtFailure {
        error: ThreadFailure {
            payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(release),
            describe: Some(describe),
        },
        thread_death: readout.operations.thread_death,
        print_stack: Some(print),
        readout,
    })
}
