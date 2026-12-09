// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed SQLite argument carriers; no cache or execution state lives here.
use crate::native_sqlite_runtime_client::bind_abi::BindArg;
/// Already-classified SQLite bind data. Booleans use the original integer 0/1 representation.
#[derive(Clone, Copy)]
pub enum BindValue<'a> {
    /// SQL NULL, distinct from empty text/blob.
    Null,
    /// Signed 64-bit integer.
    Integer(i64),
    /// SQLite double.
    Float(f64),
    /// Original UTF-16 string units, including embedded NUL.
    Text(&'a [u16]),
    /// Byte string.
    Blob(&'a [u8]),
}
pub(in crate::native_sqlite_runtime_client) fn encode(args: &[BindValue<'_>]) -> Vec<BindArg> {
    args.iter().map(|value| {
        let mut arg = BindArg { kind: 0, integer: 0, real: 0., data: std::ptr::null(), length: 0 };
        match value {
            BindValue::Null => {},
            BindValue::Integer(value) => { arg.kind = 1; arg.integer = *value; },
            BindValue::Float(value) => { arg.kind = 2; arg.real = *value; },
            BindValue::Text(value) => { arg.kind = 3; arg.data = value.as_ptr().cast(); arg.length = value.len(); },
            BindValue::Blob(value) => { arg.kind = 4; arg.data = value.as_ptr().cast(); arg.length = value.len(); },
        }
        arg
    }).collect()
}
