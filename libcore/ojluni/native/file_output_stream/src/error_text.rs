// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original FileOutputStream/IoBridge producer descriptions for the real storage catch boundary.
use super::*;
use native_throwable_text_abi::Description;
#[cfg(native_framework_libcore)]
use io::{open_description, write_description};
#[cfg(not(native_framework_libcore))]
use descriptor_io::native_io_bridge_open_description as open_description;
#[cfg(not(native_framework_libcore))]
use io::native_io_bridge_write_description as write_description;
/// # Safety
/// error borrows the original open outcome, including any IoBridge/policy payload.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_open_description(
    error: *const OpenResult,
) -> Description {
    let error = &*error;
    if !error.original.payload.is_null() {
        let readout = error.original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref();
        if let Some(description) = readout.and_then(|readout| readout.root())
            .and_then(|root| root.description.as_ref()) {
            return description.duplicate();
        }
        return Description::failed(1);
    }
    match error.code {
        1 => Description::utf8("java.lang.NullPointerException", None),
        2 => Description::utf8("java.io.FileNotFoundException", Some("Invalid file path")),
        3 => Description::utf8("java.lang.OutOfMemoryError", None),
        4 => open_description(error.io_error),
        _ => Description::failed(1),
    }
}
/// # Safety
/// error and its primary policy/close payload remain borrowed; no suppressed payload is consumed.
#[no_mangle]
pub unsafe extern "C" fn native_file_output_stream_write_description(
    error: *const WriteResult,
) -> Description {
    let error = &*error;
    match error.kind {
        6 => Description::utf8("java.io.IOException", Some("Stream Closed")),
        7 => match error.failure.describe {
            Some(describe) => Description::described(
                "java.io.IOException",
                error.failure.payload.cast_const(),
                describe,
            ),
            None => Description::failed(1),
        },
        _ => write_description(error),
    }
}
