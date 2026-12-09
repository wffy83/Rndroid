// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed SQLite bind arguments for synchronous, same-process C calls.
/// One borrowed bind value; payload lifetime is bounded by the synchronous call.
#[repr(C)]
pub struct BindArg {
    /// SQLite null/integer/float/string/blob class, encoded as 0/1/2/3/4.
    pub kind: i32,
    /// Signed integer payload.
    pub integer: i64,
    /// Floating-point payload.
    pub real: f64,
    /// Borrowed UTF-16 units for text, bytes for blob; unused for scalars.
    pub data: *const std::ffi::c_void,
    /// Text code-unit or blob byte count.
    pub length: usize,
}
