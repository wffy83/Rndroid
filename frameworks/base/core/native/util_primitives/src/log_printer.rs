// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LogPrinter.java
//   Copyright (C) 2006 The Android Open Source Project

//! Complete android.util.LogPrinter.java.
//! Holding table: tag / immutable member / same nullable UTF-16 String / final printer drop.
//! No private logger, buffer, thread or GC mechanism; println is synchronous liblog ingress.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
use super::printer::Printer;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original Printer with chosen priority, nullable tag and buffer.
pub struct LogPrinter {
    priority: i32,
    tag: Option<Arc<Vec<u16>>>,
    buffer: i32,
}
impl LogPrinter {
    /// Original constructor selects LOG_ID_MAIN without validating tag or priority.
    pub fn new(priority: i32, tag: Option<Arc<Vec<u16>>>) -> Self {
        Self::with_buffer(priority, tag, 0)
    }
    /// Original constructor stores the requested buffer; validation happens on println.
    pub fn with_buffer(priority: i32, tag: Option<Arc<Vec<u16>>>, buffer: i32) -> Self {
        Self {
            priority,
            tag,
            buffer,
        }
    }
}
impl Printer for LogPrinter {
    fn println(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        native_log_println::println_buffer_nullable(
            self.buffer,
            self.priority,
            self.tag.as_deref().map(Vec::as_slice),
            text,
        )?;
        Ok(())
    }
}
