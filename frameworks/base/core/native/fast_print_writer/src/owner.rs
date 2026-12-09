// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original com/android/internal/util/FastPrintWriter.java.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate native_system_property_object_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_properties_abi;
#[cfg(not(native_framework_libcore))]
extern crate self as native_fast_print_writer;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_log_lines;

#[cfg(target_os = "android")]
mod writer;
#[cfg(target_os = "android")]
pub use writer::{FastPrintWriter, OutputFastPrintWriter, Printer};
#[cfg(not(target_os = "android"))]
mod host;
#[cfg(not(target_os = "android"))]
pub use host::FastPrintWriter;
#[cfg(native_framework_libcore)]
pub use crate::native_string_writer::StringWriter;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub use native_framework::native_string_writer::StringWriter;
#[cfg(not(target_os = "android"))]
pub use native_string_writer::StringWriter;
pub type StringWriterSnapshot = Vec<u16>;
pub use native_throwable_print_abi::{CallResult, FormatCode, PrintStack, PrintStreamOrWriter};
/// Prints text to this writer, conserving the original print completion.
#[cfg(target_os = "android")]
pub fn write_units(writer: &FastPrintWriter<'_>, units: &[u16]) -> CallResult {
    writer::completion(writer.print(Some(units)))
}

/// Prints a line to this writer, conserving the original print completion.
#[cfg(target_os = "android")]
pub fn write_line(writer: &FastPrintWriter<'_>, units: &[u16]) -> CallResult {
    writer::completion(writer.println(Some(units)))
}
