// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/StringBuilderPrinter.java.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::printer::Printer;
/// The original shared Core StringBuilder, including its one actual mutable state.
pub use native_core_oj::native_string_builder::StringBuilder;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Holding table: builder / member / caller's same mutable text / printer drop.
/// No constructor validation: null fails on the first println, as originally.
pub struct StringBuilderPrinter {
    builder: Option<Arc<StringBuilder>>,
}
impl StringBuilderPrinter {
    /// Original nullable constructor; no copy of the builder.
    pub fn new(builder: Option<Arc<StringBuilder>>) -> Self {
        Self { builder }
    }
}
impl Printer for StringBuilderPrinter {
    fn println(&self, text: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let builder = self
            .builder
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        builder.append_utf16(text).map_err(builder_failure)?;
        // Java appends first, THEN dereferences x; null has committed "null".
        let text = text.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if text.last() != Some(&10) {
            builder.append_char(10).map_err(builder_failure)?;
        }
        Ok(())
    }
}
fn builder_failure(error: native_core_oj::native_string_builder::Error) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    match error {
        Error::Allocation(message) => {
            native_throwable_sdk::out_of_memory_message(message.as_deref().map(units).as_deref())
        }
        Error::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&units(&message)))
        }
        Error::Bounds(message) => {
            native_throwable_sdk::index_out_of_bounds_message(Some(&units(&message)))
        }
        Error::NegativeSize(length) => {
            native_throwable_sdk::negative_array_size_message(Some(&units(&length.to_string())))
        }
        Error::ArrayBounds { length, index } => {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&units(&format!(
                "length={length}; index={index}"
            ))))
        }
    }
}
