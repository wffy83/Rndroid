// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/PrintStreamPrinter.java, all members.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::printer::Printer;
use native_core_oj::native_print_stream::PrintStreamReceiver;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original Printer holding its same nullable PrintStream receiver.
/// - stream / original member / virtual println(String) on the same stream /
///   final printer drop, after each synchronous operation has returned.
/// Retiring the Printer does not explicitly close the caller's PrintStream.
pub struct PrintStreamPrinter<'a> {
    stream: Option<Arc<dyn PrintStreamReceiver + 'a>>,
}
impl<'a> PrintStreamPrinter<'a> {
    /// The original constructor stores null without validating it.
    pub fn new(stream: Option<Arc<dyn PrintStreamReceiver + 'a>>) -> Self {
        Self { stream }
    }
}
impl Printer for PrintStreamPrinter<'_> {
    fn println(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.stream
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .println_string(text)
    }
}
