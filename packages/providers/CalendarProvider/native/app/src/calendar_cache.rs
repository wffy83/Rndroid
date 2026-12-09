// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarCache's original persistent key/value table, without an APP-side value cache.
use crate::database::CalendarDatabaseHelper;
use crate::error::{finally, text, Result};
use native_content_values_client::ContentValues;
use std::sync::Arc;

pub(crate) const TIMEZONE_TYPE_AUTO: &str = "auto";
pub(crate) const TIMEZONE_TYPE_HOME: &str = "home";
pub(crate) struct CalendarCache { helper: Arc<CalendarDatabaseHelper> }
impl CalendarCache {
    pub(crate) fn new(helper: Arc<CalendarDatabaseHelper>) -> Self { Self { helper } }
    // This private selected caller family supplies nonnull keys and the real nonnull
    // OpenHelper Database. CalendarCache.CacheException's null argument branches have
    // no issuer here; SQL/Runtime/Error are NOT caught as that checked APP exception.
    pub(crate) fn read_data(&self, key: &[u16]) -> Result<Option<Vec<u16>>> {
        let db = self.helper.readable()?;
        let columns = [text("key"), text("value")];
        let projection: Vec<_> = columns.iter().map(|value| Some(value.as_slice())).collect();
        let cursor = db.query_cursor(&text("CalendarCache"), &projection,
            Some(&text("key=?")), &[Some(key)], None)?;
        let result = (|| {
            if cursor.move_to_next()? { Ok(cursor.string(1)?) } else {
                if native_log_output::is_loggable("CalendarCache", 2) {
                    let mut message = text("Could not find key = [ ");
                    message.extend_from_slice(key); message.extend(text(" ]"));
                    native_log_output::info_nullable(native_log_output::MAIN,
                        Some(&text("CalendarCache")), Some(&message))?;
                }
                Ok(None)
            }
        })();
        finally(result, || cursor.close().map_err(Into::into))
    }
    pub(crate) fn write_data(&self, key: &[u16], value: Option<&[u16]>) -> Result<()> {
        let db = self.helper.readable()?;
        db.begin_transaction()?;
        let result = (|| {
            let values = ContentValues::new()?;
            let hash = key.iter().fold(0i32, |hash, unit|
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit)));
            values.put_integer(Some(&text("_id")), Some(hash))?;
            values.put_string(Some(&text("key")), Some(key))?;
            values.put_string(Some(&text("value")), value)?;
            db.replace(&text("CalendarCache"), None, &values)?;
            db.set_transaction_successful()?;
            if native_log_output::is_loggable("CalendarCache", 2) {
                let mut message = text("Wrote (key, value) = [ ");
                message.extend_from_slice(key); message.extend(text(", "));
                match value { Some(value) => message.extend_from_slice(value),
                    None => message.extend(text("null")) }
                message.extend(text("] "));
                native_log_output::info_nullable(native_log_output::MAIN,
                    Some(&text("CalendarCache")), Some(&message))?;
            }
            Ok(())
        })();
        finally(result, || db.end_transaction().map_err(Into::into))
    }
    pub(crate) fn read_timezone_type(&self) -> Result<Option<Vec<u16>>> {
        self.read_data(&text("timezoneType"))
    }
    pub(crate) fn read_timezone_database_version(&self) -> Result<Option<Vec<u16>>> {
        self.read_data(&text("timezoneDatabaseVersion"))
    }
    pub(crate) fn write_timezone_database_version(&self, value: Option<&[u16]>) -> Result<()> {
        self.write_data(&text("timezoneDatabaseVersion"), value)
    }
    pub(crate) fn read_timezone_instances(&self) -> Result<Option<Vec<u16>>> {
        self.read_data(&text("timezoneInstances"))
    }
    pub(crate) fn write_timezone_instances(&self, value: Option<&[u16]>) -> Result<()> {
        self.write_data(&text("timezoneInstances"), value)
    }
    pub(crate) fn read_timezone_instances_previous(&self) -> Result<Option<Vec<u16>>> {
        self.read_data(&text("timezoneInstancesPrevious"))
    }
    pub(crate) fn write_timezone_instances_previous(&self, value: Option<&[u16]>) -> Result<()> {
        self.write_data(&text("timezoneInstancesPrevious"), value)
    }
}
