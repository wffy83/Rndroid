// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Narrow typed receiver of the original java.io.PrintStream.println(String).
//! File output uses this same owner/encoder; System output preserves its concrete override.
use super::{FileOutputStream, Output, Stream};
use crate::native_system_output::OutputLease;
use native_handler_runtime::CallbackFailure;
use native_print_stream_dispatch_abi::CallResult;
use std::sync::Arc;

/// The actual virtual println(String) operation required by Android Printer consumers.
/// It does not model Java OutputStream inheritance or move stream state to a client.
pub trait PrintStreamReceiver {
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure>;
}

/// Ordinary PrintStream over the actual original FileOutputStream.
/// - stream / original owned stream / shared output, encoder, trouble and monitor / final wrapper drop.
/// Final reference release retires the original fields without a synthetic PrintStream.close;
/// explicit close still performs original flushing and closes the supplied stream.
#[derive(Clone)]
pub struct PrintStream(Arc<Stream>);
impl PrintStream {
    /// Original PrintStream(File) after the same FileOutputStream constructor, or
    /// PrintStream(OutputStream,boolean) for this concrete FileOutputStream argument.
    /// Charset remains the original lazy platform default; no buffer/descriptor is added.
    pub fn from_file_output_stream(
        stream: FileOutputStream,
        auto_flush: bool,
    ) -> Self {
        Self(Arc::new(Stream::new(Output::File(stream), auto_flush)))
    }
    pub fn flush(&self) -> Result<(), CallbackFailure> {
        complete(CallResult::print(super::result(
            super::StreamResult::output(unsafe { self.0.flush() }),
        )))
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        complete(CallResult::print(unsafe { self.0.close() }))
    }
}
impl PrintStreamReceiver for PrintStream {
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let (units, length) =
            text.map_or((std::ptr::null(), 0), |text| (text.as_ptr(), text.len()));
        // Android Strings have signed 32-bit lengths. A larger Native slice cannot be
        // represented by the original API, matching failure to allocate that String.
        let length =
            i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        complete(CallResult::print(unsafe {
            self.0.text(units, length, true)
        }))
    }
}

/// One acquisition of the original System.out/err field; replacement of the field
/// leaves this SAME concrete PrintStream alive, including AndroidPrintStream overrides.
/// - output / original externally owned reference / virtual println on captured receiver /
///   final wrapper drop, after every synchronous operation has returned.
pub struct SystemPrintStream(OutputLease);
impl SystemPrintStream {
    /// Acquire at the original caller's receiver-evaluation point. Null stays null.
    pub fn acquire(stderr: bool) -> Option<Self> {
        let output = OutputLease::acquire(stderr);
        (!output.is_null()).then_some(Self(output))
    }
}
impl PrintStreamReceiver for SystemPrintStream {
    fn println_string(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let (units, length) =
            text.map_or((std::ptr::null(), 0), |text| (text.as_ptr(), text.len()));
        i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        complete(unsafe { self.0.text(units, length, true) })
    }
}
fn complete(result: CallResult) -> Result<(), CallbackFailure> {
    match result {
        CallResult::Complete => Ok(()),
        CallResult::NullReceiver => Err(native_throwable_sdk::null_pointer_failure()),
        original => Err(native_throwable_sdk::callback_failure_from_print_completion(original)),
    }
}
