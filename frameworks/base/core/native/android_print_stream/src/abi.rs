// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LoggingPrintStream's actual text/object paths required by RuntimeInit and System.err.
#![allow(missing_docs)]
pub use native_block_guard_abi::Failure;
pub use native_print_stream_dispatch_abi::{Format, FormatCode, Text};
#[repr(C)]
pub struct Result {
    pub kind: i32,
    pub format_code: FormatCode,
    pub start: usize,
    pub end: usize,
    pub length: usize,
    pub failure: Failure,
} // 0 success, 1 substring bounds, 2 formatter failure, 3 format_code failure
impl Result {
    pub fn plain(kind: i32) -> Self {
        Self {
            kind,
            format_code: FormatCode::Complete,
            start: 0,
            end: 0,
            length: 0,
            failure: Failure::success(),
        }
    }
    pub fn bounds(start: usize, end: usize, length: usize) -> Self {
        Self {
            kind: 1,
            format_code: FormatCode::Complete,
            start,
            end,
            length,
            failure: Failure::success(),
        }
    }
}
