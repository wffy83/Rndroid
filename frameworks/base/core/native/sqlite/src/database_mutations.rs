// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteDatabase's currently consumed INSERT / INSERT OR IGNORE / UPDATE / DELETE builders.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{database::{Database, flags}, error::Error, statements::Value};
use std::sync::Arc;

// ContentValues' String-keyed ArrayMap order: signed String hash, then insertion order for
// collisions; replacing a key retains its slot. This is a value carrier, not a new authority.
fn values<'a>(input: Vec<(&'a [u16], Value<'a>)>) -> Vec<(&'a [u16], Value<'a>)> {
    let mut values: Vec<(&[u16], Value<'_>)> = Vec::new();
    for (name, value) in input {
        if let Some(entry) = values.iter_mut().find(|entry| entry.0 == name) { entry.1 = value; }
        else { values.push((name, value)); }
    }
    values.sort_by_key(|entry| entry.0.iter().fold(0i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))));
    values
}
impl Database {
    pub(super) fn delete(self: &Arc<Self>, table: &[u16], selection: Option<&[u16]>,
        args: &[Value<'_>]) -> Result<i32, Error> {
        self.with_reference(|| {
            let mut sql: Vec<u16> = "DELETE FROM ".to_utf16_vec();
            sql.extend_from_slice(table);
            if let Some(selection) = selection.filter(|value| !value.is_empty()) {
                sql.extend(" WHERE ".encode_utf16());
                sql.extend_from_slice(selection);
            }
            // SQLiteStatement/SQLiteProgram normalize the SQL before prepare and execution.
            while sql.last().map_or(false, |unit| *unit <= 0x20) { sql.pop(); }
            let info = self.session()?.prepare(&sql, flags(false))?;
            self.session()?.changed_rows(&sql, args, flags(info.readonly))
        })
    }
    pub(super) fn insert_ignore<'a>(self: &Arc<Self>, table: &[u16],
        input: Vec<(&'a [u16], Value<'a>)>) -> Result<i64, Error> {
        self.insert_with_conflict(table, input, true)
    }
    // Current insert() consumer supplies ContentValues containing String, Integer and null.
    // Keep the SQLException catch here in SQLiteDatabase, not in LockSettingsStorage.
    pub(super) fn insert_text_integer<'a>(self: &Arc<Self>, table: &[u16],
        input: Vec<(&'a [u16], Value<'a>)>) -> Result<i64, Error> {
        let input = values(input);
        let result = self.insert_with_conflict(table,
            input.iter().map(|(name, value)| (*name, *value)).collect(), false);
        match result {
            Err(error) if error.is_sqlite() => {
                let mut message: Vec<u16> = "Error inserting ".to_utf16_vec();
                for (index, (name, value)) in input.iter().enumerate() {
                    if index != 0 { message.push(32); }
                    message.extend_from_slice(name);
                    message.push(61);
                    match value {
                        Value::Null => message.extend("null".encode_utf16()),
                        Value::Integer(value) => message.extend(value.to_string().encode_utf16()),
                        Value::Text(value) => message.extend_from_slice(value),
                        // Not reachable through the typed client for this admitted API.
                        Value::Float(_) | Value::Blob(_) => unreachable!("text/integer insert ABI"),
                    }
                }
                // The original exception is caught here. Full shared Throwable formatting is
                // still unfinished; retain its current diagnostic instead of inventing a stack.
                message.push(10);
                message.extend(error.to_string().encode_utf16());
                native_log_println::println(6, &"SQLiteDatabase".to_utf16_vec(), &message);
                Ok(-1)
            }
            other => other,
        }
    }
    fn insert_with_conflict<'a>(self: &Arc<Self>, table: &[u16],
        input: Vec<(&'a [u16], Value<'a>)>, ignore: bool) -> Result<i64, Error> {
        self.with_reference(|| {
            let values = values(input);
            let mut sql: Vec<u16> = if ignore { "INSERT OR IGNORE  INTO " }
                else { "INSERT INTO " }.to_utf16_vec();
            sql.extend_from_slice(table);
            sql.push(40);
            let mut args = Vec::new();
            for (index, (name, value)) in values.into_iter().enumerate() {
                if index != 0 { sql.push(44); }
                sql.extend_from_slice(name);
                args.push(value);
            }
            if args.is_empty() { sql.extend("null) VALUES (NULL".encode_utf16()); }
            else {
                sql.extend(") VALUES (".encode_utf16());
                for index in 0..args.len() {
                    if index != 0 { sql.push(44); }
                    sql.push(63);
                }
            }
            sql.push(41);
            let info = self.session()?.prepare(&sql, flags(false))?;
            self.session()?.inserted_id(&sql, &args, flags(info.readonly))
        })
    }
    pub(super) fn update<'a>(self: &Arc<Self>, table: &[u16],
        input: Vec<(&'a [u16], Value<'a>)>, selection: Option<&[u16]>,
        where_args: Vec<Value<'a>>) -> Result<i32, Error> {
        let values = values(input);
        if values.is_empty() { return Err(Error::Invalid("Empty values".to_owned())); }
        self.with_reference(|| {
            let mut sql: Vec<u16> = "UPDATE ".to_utf16_vec();
            sql.extend_from_slice(table);
            sql.extend(" SET ".encode_utf16());
            let mut args = Vec::new();
            for (index, (name, value)) in values.into_iter().enumerate() {
                if index != 0 { sql.push(44); }
                sql.extend_from_slice(name);
                sql.extend("=?".encode_utf16());
                args.push(value);
            }
            args.extend(where_args);
            if let Some(selection) = selection.filter(|value| !value.is_empty()) {
                sql.extend(" WHERE ".encode_utf16());
                sql.extend_from_slice(selection);
            }
            // SQLiteProgram.sql.trim(), including a caller's trailing selection whitespace.
            while sql.last().map_or(false, |unit| *unit <= 0x20) { sql.pop(); }
            let info = self.session()?.prepare(&sql, flags(false))?;
            self.session()?.changed_rows(&sql, &args, flags(info.readonly))
        })
    }
}
