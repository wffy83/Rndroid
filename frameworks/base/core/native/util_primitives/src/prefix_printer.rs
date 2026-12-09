// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/PrefixPrinter.java
//   Copyright (C) 2010 The Android Open Source Project

//! Complete android.util.PrefixPrinter.java.
//! Holding table: printer / member / same destination / final wrapper drop;
//! prefix / immutable member / original UTF-16 value / final drop. No locks/GC/threads.
use super::printer::Printer;
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;
/// Adds the original prefix to each nullable input line.
pub struct PrefixPrinter {
    printer: Option<Rc<dyn Printer>>,
    prefix: Vec<u16>,
}
impl PrefixPrinter {
    /// Null/empty prefix returns the exact original nullable destination. Nonempty prefix
    /// accepts a null destination and fails only when println dereferences it, after concat.
    pub fn create(
        printer: Option<Rc<dyn Printer>>,
        prefix: Option<&[u16]>,
    ) -> Result<Option<Rc<dyn Printer>>, CallbackFailure> {
        let Some(prefix) = prefix.filter(|value| !value.is_empty()) else {
            return Ok(printer);
        };
        let mut text = Vec::new();
        super::append(&mut text, prefix)?;
        Ok(Some(Rc::new(Self {
            printer,
            prefix: text,
        })))
    }
}
impl Printer for PrefixPrinter {
    fn println(&self, line: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let mut text = Vec::new();
        super::append(&mut text, &self.prefix)?;
        super::append(&mut text, line.unwrap_or(&[110, 117, 108, 108]))?;
        self.printer
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .println(Some(&text))
    }
}
