// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SQLiteProgram/SQLiteStatement state used by DatabaseUtils' original helpers.
//! Prepared engine entries stay in SQLiteConnection's existing cache, not here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{database::{flags, Database}, error::Error, statements::Value};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(super) enum Argument {
    Null,
    Integer(i64),
    Text(Arc<Vec<u16>>),
    Blob(Arc<Vec<u8>>),
}
impl Argument {
    pub(super) fn borrowed(&self) -> Value<'_> {
        match self { Self::Null => Value::Null, Self::Integer(value) => Value::Integer(*value),
            Self::Text(value) => Value::Text(value), Self::Blob(value) => Value::Blob(value) }
    }
}
struct Fields { references: i32, arguments: Vec<Argument> }
pub(super) struct Statement {
    fields: Mutex<Fields>,
    sql: Vec<u16>,
    readonly: bool,
    database: Arc<Database>,
}
struct Acquired<'a>(&'a Statement);
impl Drop for Acquired<'_> { fn drop(&mut self) { self.0.close(); } }
impl Statement {
    pub(super) fn compile(database: Arc<Database>, sql: &[u16]) -> Result<Arc<Self>, Error> {
        let start = sql.iter().position(|unit| *unit > 32).unwrap_or(sql.len());
        let end = sql.iter().rposition(|unit| *unit > 32).map_or(start, |index| index + 1);
        let sql = sql[start..end].to_vec();
        let readonly = super::statements::prefix(&sql) == Some([83, 69, 76]);
        let info = database.session()?.prepare(&sql, flags(readonly))?;
        Ok(Arc::new(Self { fields: Mutex::new(Fields { references: 1, arguments: vec![Argument::Null; info.parameters] }),
            sql, readonly: info.readonly, database }))
    }
    fn acquired(&self) -> Result<Acquired<'_>, Error> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.references <= 0 {
            drop(fields);
            let mut message: Vec<u16> = "attempt to re-open an already-closed object: SQLiteProgram: ".to_utf16_vec();
            message.extend_from_slice(&self.sql);
            return Err(Error::Original(native_throwable_sdk::illegal_state_message(Some(&message))));
        }
        fields.references = fields.references.wrapping_add(1);
        Ok(Acquired(self))
    }
    pub(super) fn clear(&self) {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let count = fields.arguments.len();
            std::mem::replace(&mut fields.arguments, vec![Argument::Null; count])
        };
        drop(old);
    }
    pub(super) fn bind(&self, index: i32, value: Argument) -> Result<(), Error> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if index < 1 || index as usize > fields.arguments.len() {
            let message: Vec<u16> = format!("Cannot bind argument at index {index} because the index is out of range.  The statement has {} parameters.", fields.arguments.len()).to_utf16_vec();
            drop(fields);
            return Err(Error::Original(native_throwable_sdk::illegal_argument_message(Some(&message))));
        }
        let old = std::mem::replace(&mut fields.arguments[index as usize - 1], value);
        drop(fields);
        drop(old);
        Ok(())
    }
    pub(super) fn bind_strings(&self, arguments: &[Option<&[u16]>]) -> Result<(), Error> {
        for index in (1..=arguments.len()).rev() {
            let value = arguments[index - 1].ok_or_else(|| Error::Original(
                native_throwable_sdk::illegal_argument_message(Some(&format!(
                    "the bind value at index {index} is null").to_utf16_vec()))))?;
            self.bind(index as i32, Argument::Text(Arc::new(value.to_vec())))?;
        }
        Ok(())
    }
    pub(super) fn insert(&self) -> Result<i64, Error> {
        let _reference = self.acquired()?;
        let arguments = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).arguments.clone();
        let arguments: Vec<_> = arguments.iter().map(Argument::borrowed).collect();
        self.database.session()?.inserted_id(&self.sql, &arguments, flags(self.readonly))
    }
    pub(super) fn integer(&self) -> Result<i64, Error> {
        let _reference = self.acquired()?;
        let arguments = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).arguments.clone();
        let arguments: Vec<_> = arguments.iter().map(Argument::borrowed).collect();
        self.database.session()?.integer(&self.sql, &arguments, flags(self.readonly))
    }
    pub(super) fn changed_rows(&self) -> Result<i32, Error> {
        let _reference = self.acquired()?;
        let arguments = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).arguments.clone();
        let arguments: Vec<_> = arguments.iter().map(Argument::borrowed).collect();
        self.database.session()?.changed_rows(&self.sql, &arguments, flags(self.readonly))
    }
    pub(super) fn close(&self) {
        let clear = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.references = fields.references.wrapping_sub(1);
            fields.references == 0
        };
        if clear { self.clear(); }
    }
}
