// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Calendar MetaData cache, synchronized by the same SQLite transactions as its row.
use crate::database::CalendarDatabaseHelper;
use crate::error::{finally, text, Result};
use native_content_values_client::ContentValues;
use native_sqlite_runtime_client::Database;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(crate) struct Fields {
    pub(crate) timezone: Option<Vec<u16>>,
    pub(crate) min_instance: i64,
    pub(crate) max_instance: i64,
}
#[derive(Default)]
struct State { fields: Fields, initialized: bool }
pub(crate) struct MetaData {
    helper: Arc<CalendarDatabaseHelper>,
    state: Mutex<State>,
}
impl MetaData {
    pub(crate) fn new(helper: Arc<CalendarDatabaseHelper>) -> Self {
        Self { helper, state: Mutex::new(State::default()) }
    }
    fn initialized(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).initialized
    }
    fn fields(&self) -> Fields {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields.clone()
    }
    /// Caller holds the original database transaction, not an additional MetaData monitor.
    pub(crate) fn get_fields_locked(&self) -> Result<Fields> {
        if !self.initialized() {
            let db = self.helper.readable()?;
            self.read_locked(&db)?;
        }
        Ok(self.fields())
    }
    fn read_locked(&self, db: &Database) -> Result<()> {
        let columns = [text("localTimezone"), text("minInstance"), text("maxInstance")];
        let projection: Vec<_> = columns.iter().map(|value| Some(value.as_slice())).collect();
        let cursor = db.query_cursor(&text("CalendarMetaData"), &projection, None, &[], None)?;
        let result = (|| {
            let mut fields = Fields::default();
            if cursor.move_to_next()? {
                fields.timezone = cursor.string(0)?;
                fields.min_instance = cursor.long(1)?;
                fields.max_instance = cursor.long(2)?;
            }
            Ok(fields)
        })();
        let fields = finally(result, || cursor.close().map_err(Into::into))?;
        // Original publication is after the cursor's finally. No storage loan spans a
        // SQLite/BlockGuard call, a close callback or the source's final release.
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.fields = fields;
        state.initialized = true;
        Ok(())
    }
    pub(crate) fn write_locked(&self, timezone: Option<&[u16]>, begin: i64, end: i64) -> Result<()> {
        let values = ContentValues::new()?;
        values.put_integer(Some(&text("_id")), Some(1))?;
        values.put_string(Some(&text("localTimezone")), timezone)?;
        values.put_long(Some(&text("minInstance")), Some(begin))?;
        values.put_long(Some(&text("maxInstance")), Some(end))?;
        // In the original only getWritableDatabase/replace are inside catch(RuntimeException).
        let result: Result<()> = (|| {
            let db = self.helper.writable()?;
            db.replace(&text("CalendarMetaData"), None, &values)?;
            Ok(())
        })();
        if let Err(error) = result {
            if error.is_runtime_exception() {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields = Fields::default();
            }
            return Err(error);
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fields = Fields {
            timezone: timezone.map(<[u16]>::to_vec), min_instance: begin, max_instance: end,
        };
        Ok(())
    }
    pub(crate) fn clear_instance_range(&self) -> Result<()> {
        let db = self.helper.readable()?;
        db.begin_transaction()?;
        let result = (|| {
            if !self.initialized() { self.read_locked(&db)?; }
            let timezone = self.fields().timezone;
            self.write_locked(timezone.as_deref(), 0, 0)?;
            db.set_transaction_successful()?;
            Ok(())
        })();
        finally(result, || db.end_transaction().map_err(Into::into))
    }
}
