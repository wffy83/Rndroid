// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteConnection's owner-local prepared statements; engine handles remain in shared libsqlite.
use rusqlite::ffi as sql;
use std::{cell::{Cell, RefCell}, ffi::CStr, rc::Rc};

pub(super) use super::error::Error as Failure;
/// Already classified bind values, not Java Object/class or a generic IPC value container.
#[derive(Clone, Copy)]
pub(super) enum Value<'a> {
    Null,
    Integer(i64),
    Float(f64),
    Text(&'a [u16]),
    Blob(&'a [u8]),
}
pub(super) struct StatementInfo {
    pub parameters: usize,
    pub readonly: bool,
    pub columns: Vec<Option<Vec<u16>>>,
}
/// Caller keeps all ABI records and payloads alive through synchronous execution.
pub(super) unsafe fn decode<'a>(raw: *const super::bind_abi::BindArg, count: usize) -> Result<Vec<Value<'a>>, Failure> {
    let args = if count == 0 { &[] } else {
        if raw.is_null() { return Err(Failure::Invalid("null SQLite bind array".to_owned())); }
        std::slice::from_raw_parts(raw, count)
    };
    args.iter().map(|arg| Ok(match arg.kind {
        0 => Value::Null,
        1 => Value::Integer(arg.integer),
        2 => Value::Float(arg.real),
        3 | 4 => {
            if arg.data.is_null() { return Err(Failure::Invalid("null text/blob bind payload".to_owned())); }
            if arg.kind == 3 { Value::Text(std::slice::from_raw_parts(arg.data.cast(), arg.length)) }
            else { Value::Blob(std::slice::from_raw_parts(arg.data.cast(), arg.length)) }
        }
        _ => return Err(Failure::Invalid("unknown SQLite bind kind".to_owned())),
    })).collect()
}

struct Prepared {
    key: Vec<u16>,
    raw: *mut sql::sqlite3_stmt,
    parameters: i32,
    readonly: bool,
    pragma: bool,
    cached: Cell<bool>,
    in_use: Cell<bool>,
}
impl Drop for Prepared {
    fn drop(&mut self) {
        // nativeFinalizeStatement ignores the prior execution error returned by finalize.
        unsafe { sql::sqlite3_finalize(self.raw); }
    }
}
/// Exact SQL keys, least-recently-used first. Only an exclusive connection lease accesses this.
pub(super) struct Cache { entries: RefCell<Vec<Rc<Prepared>>> }
struct Release<'a> { cache: &'a Cache, entry: Rc<Prepared> }
impl Drop for Release<'_> { fn drop(&mut self) { self.cache.release(&self.entry); } }
impl Cache {
    pub(super) fn new() -> Self { Self { entries: RefCell::new(Vec::new()) } }
    fn get(&self, key: &[u16]) -> Option<Rc<Prepared>> {
        let mut entries = self.entries.borrow_mut();
        let index = entries.iter().position(|entry| entry.key == key)?;
        let entry = entries.remove(index);
        entries.push(entry.clone());
        Some(entry)
    }
    pub(super) fn contains(&self, key: &[u16]) -> bool { self.get(key).is_some() }
    pub(super) fn clear(&self) {
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        for entry in entries { entry.cached.set(false); }
    }
    fn remove(&self, key: &[u16]) {
        let entry = {
            let mut entries = self.entries.borrow_mut();
            entries.iter().position(|entry| entry.key == key).map(|index| entries.remove(index))
        };
        if let Some(entry) = entry { entry.cached.set(false); }
    }
    fn acquire(&self, db: *mut sql::sqlite3, key: &[u16]) -> Result<Rc<Prepared>, Failure> {
        let mut skip_cache = false;
        if let Some(entry) = self.get(key) {
            // Preserve this tree's early cache-hit return. The Rc also keeps a live
            // native statement valid if reentrant cache eviction removes its entry.
            if !entry.in_use.get() { return Ok(entry); }
            skip_cache = true;
        }
        let bytes = key.len().checked_mul(2).and_then(|size| i32::try_from(size).ok())
            .ok_or_else(|| Failure::Invalid("SQL exceeds SQLite UTF-16 length limit".to_owned()))?;
        let mut raw = std::ptr::null_mut();
        let code = unsafe { sql::sqlite3_prepare16_v2(db, key.as_ptr().cast(), bytes,
            &mut raw, std::ptr::null_mut()) };
        if code != sql::SQLITE_OK {
            if !raw.is_null() { unsafe { sql::sqlite3_finalize(raw); } }
            let code = unsafe { sql::sqlite3_extended_errcode(db) };
            return Err(Failure::Sqlite { code,
                message: format!("{}, while compiling: {}", error(db), String::from_utf16_lossy(key)) });
        }
        let entry = Rc::new(Prepared { key: key.to_vec(), raw,
            parameters: unsafe { sql::sqlite3_bind_parameter_count(raw) },
            readonly: unsafe { sql::sqlite3_stmt_readonly(raw) != 0 },
            pragma: prefix(key) == Some([80, 82, 65]),
            cached: Cell::new(false), in_use: Cell::new(false) });
        if !skip_cache && cacheable(key) {
            let removed = {
                let mut entries = self.entries.borrow_mut();
                entries.push(entry.clone());
                if entries.len() > 25 { Some(entries.remove(0)) } else { None }
            };
            if let Some(old) = removed { old.cached.set(false); }
            entry.cached.set(true);
        }
        entry.in_use.set(true);
        Ok(entry)
    }
    fn release(&self, entry: &Prepared) {
        entry.in_use.set(false);
        if entry.cached.get() {
            let mut code = unsafe { sql::sqlite3_reset(entry.raw) };
            if code == sql::SQLITE_OK { code = unsafe { sql::sqlite3_clear_bindings(entry.raw) }; }
            if code != sql::SQLITE_OK { self.remove(&entry.key); }
        }
    }
    fn with_statement<T>(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>,
        run: impl FnOnce(&Prepared) -> Result<T, Failure>) -> Result<T, Failure> {
        let entry = self.acquire(db, key)?;
        let lease = Release { cache: self, entry };
        let statement = &lease.entry;
        if only_readonly && !statement.readonly {
            return Err(Failure::Sqlite { code: sql::SQLITE_ERROR,
                message: "Cannot execute this statement because it might modify the database but the connection is read-only.".to_owned() });
        }
        if statement.parameters as usize != args.len() {
            return Err(Failure::Sqlite { code: sql::SQLITE_RANGE,
                message: format!("Expected {} bind arguments but {} were provided.", statement.parameters, args.len()) });
        }
        for (index, value) in args.iter().enumerate() {
            let index = index as i32 + 1;
            let raw = statement.raw;
            let length = |size: usize| i32::try_from(size).map_err(|_| Failure::Invalid("bind value exceeds SQLite length limit".to_owned()));
            let code = unsafe { match value {
                Value::Null => sql::sqlite3_bind_null(raw, index),
                Value::Integer(value) => sql::sqlite3_bind_int64(raw, index, *value),
                Value::Float(value) => sql::sqlite3_bind_double(raw, index, *value),
                Value::Text(value) => sql::sqlite3_bind_text16(raw, index, value.as_ptr().cast(),
                    length(value.len().checked_mul(2).ok_or_else(|| Failure::Invalid("UTF-16 bind length overflow".to_owned()))?)?,
                    sql::SQLITE_TRANSIENT()),
                Value::Blob(value) => sql::sqlite3_bind_blob(raw, index, value.as_ptr().cast(),
                    length(value.len())?, sql::SQLITE_TRANSIENT()),
            } };
            if code != sql::SQLITE_OK { return Err(error(db)); }
        }
        policy(statement.readonly).map_err(Failure::Policy)?;
        run(statement)
    }
    pub(super) fn prepare(&self, db: *mut sql::sqlite3, key: &[u16]) -> Result<StatementInfo, Failure> {
        let lease = Release { cache: self, entry: self.acquire(db, key)? };
        let raw = lease.entry.raw;
        let count = unsafe { sql::sqlite3_column_count(raw) };
        let columns = (0..count).map(|column| unsafe {
            let name = sql::sqlite3_column_name16(raw, column).cast::<u16>();
            if name.is_null() { return None; }
            let mut length = 0;
            while *name.add(length) != 0 { length += 1; }
            Some(std::slice::from_raw_parts(name, length).to_vec())
        }).collect();
        // prepare deliberately has neither readonly rejection nor bind/disk policy.
        Ok(StatementInfo { parameters: lease.entry.parameters as usize,
            readonly: lease.entry.readonly, columns })
    }
    pub(super) fn integer(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>) -> Result<i64, Failure> {
        self.with_statement(db, key, args, only_readonly, policy, |statement| {
            let result = unsafe { sql::sqlite3_step(statement.raw) };
            if result == sql::SQLITE_DONE {
                #[cfg(target_os = "android")]
                return Err(Failure::Original(super::cursor_exceptions::construct(
                    native_sqlite_error_class::DatabaseExceptionClass::SqliteDone, None, None).original));
                #[cfg(not(target_os = "android"))]
                return Err(Failure::Sqlite { code: sql::SQLITE_DONE, message: String::new() });
            }
            if result != sql::SQLITE_ROW { return Err(error(db)); }
            Ok(if unsafe { sql::sqlite3_column_count(statement.raw) } >= 1 {
                unsafe { sql::sqlite3_column_int64(statement.raw, 0) }
            } else { -1 })
        })
    }
    pub(super) fn fill_window(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>,
        fill: super::window::Fill<'_>) -> Result<i32, Failure> {
        self.with_statement(db, key, args, only_readonly, policy,
            |statement| fill.execute(db, statement.raw))
    }
    pub(super) fn text(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>) -> Result<Option<Vec<u16>>, Failure> {
        self.with_statement(db, key, args, only_readonly, policy, |statement| {
            if unsafe { sql::sqlite3_step(statement.raw) } != sql::SQLITE_ROW { return Err(error(db)); }
            if unsafe { sql::sqlite3_column_count(statement.raw) } < 1 { return Ok(None); }
            let text = unsafe { sql::sqlite3_column_text16(statement.raw, 0) }.cast::<u16>();
            if text.is_null() { return Ok(None); }
            let length = unsafe { sql::sqlite3_column_bytes16(statement.raw, 0) } as usize / 2;
            Ok(Some(unsafe { std::slice::from_raw_parts(text, length) }.to_vec()))
        })
    }
    pub(super) fn execute(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>) -> Result<(), Failure> {
        self.non_query(db, key, args, only_readonly, policy, true).map(|_| ())
    }
    pub(super) fn changed_rows(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>) -> Result<i32, Failure> {
        self.non_query(db, key, args, only_readonly, policy, false).map(|result| result.0)
    }
    pub(super) fn inserted_id(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>) -> Result<i64, Failure> {
        self.non_query(db, key, args, only_readonly, policy, false).map(|(changed, rowid)|
            if changed == 0 { -1 } else { rowid })
    }
    fn non_query(&self, db: *mut sql::sqlite3, key: &[u16], args: &[Value<'_>],
        only_readonly: bool, policy: impl FnOnce(bool) -> Result<(), String>,
        consume_pragma: bool) -> Result<(i32, i64), Failure> {
        self.with_statement(db, key, args, only_readonly, policy, |statement| {
            let mut code = unsafe { sql::sqlite3_step(statement.raw) };
            if consume_pragma && statement.pragma {
                while code == sql::SQLITE_ROW { code = unsafe { sql::sqlite3_step(statement.raw) }; }
            }
            if code == sql::SQLITE_ROW {
                return Err(Failure::Sqlite { code: sql::SQLITE_ERROR,
                    message: "Queries can be performed using SQLiteDatabase query or rawQuery methods only.".to_owned() });
            }
            // Read execution results before statement reset/release, as in the native methods.
            if code == sql::SQLITE_DONE {
                Ok(unsafe { (sql::sqlite3_changes(db), sql::sqlite3_last_insert_rowid(db)) })
            } else { Err(error(db)) }
        })
    }
}
pub(super) fn error(db: *mut sql::sqlite3) -> Failure {
    let code = unsafe { sql::sqlite3_extended_errcode(db) };
    Failure::Sqlite { code, message: unsafe {
        format!("{} (code {code})", CStr::from_ptr(sql::sqlite3_errmsg(db)).to_string_lossy()) } }
}
pub(super) fn prefix(key: &[u16]) -> Option<[u16; 3]> {
    // DatabaseUtils: trim <= U+0020, classify only the first three code units.
    // Valid SELECT/UPDATE-family keywords are ASCII; WITH/comments/PRAGMA are not cacheable.
    let start = key.iter().position(|unit| *unit > 0x20).unwrap_or(key.len());
    let prefix = key.get(start..start + 3)?;
    let upper = |unit: u16| if (97..=122).contains(&unit) { unit - 32 } else { unit };
    Some([upper(prefix[0]), upper(prefix[1]), upper(prefix[2])])
}
fn cacheable(key: &[u16]) -> bool {
    matches!(prefix(key), Some(
        [83, 69, 76] | [73, 78, 83] | [85, 80, 68] | [82, 69, 80] | [68, 69, 76]))
}
