// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/PrintWriterPrinter.java, all members.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::printer::Printer;
use native_core_oj::native_print_writer::PrintWriterReceiver;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original Printer holding its same nullable PrintWriter receiver.
/// - writer / original member / virtual println(String) on the same object /
///   final printer drop; any borrowed output remains scoped by that receiver's lifetime.
pub struct PrintWriterPrinter<'a> {
    writer: Option<Arc<dyn PrintWriterReceiver + 'a>>,
}
impl<'a> PrintWriterPrinter<'a> {
    /// The original constructor stores null without validating it.
    pub fn new(writer: Option<Arc<dyn PrintWriterReceiver + 'a>>) -> Self {
        Self { writer }
    }
}
impl Printer for PrintWriterPrinter<'_> {
    fn println(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.writer
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .println_string(text)
    }
}
