// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CalendarProvider2 timezone/raw-times recovery and Instances regeneration.
use crate::{calendar_cache::TIMEZONE_TYPE_HOME, error::{finally, text, Result},
    provider::CalendarProvider2, provider_query::InstanceQuery};
use native_content_values_client::ContentValues;
use native_sqlite_runtime_client::QueryBuilder;

fn local_timezone() -> Result<Vec<u16>> {
    Ok(native_time_zone_client::TimeZone::get_default()
        .map_err(|error| error.into_callback_failure())?.id().encode_utf16().collect())
}
fn database_version() -> Result<Vec<u16>> {
    Ok(native_time_utils_client::time_zone_database_version()?.encode_utf16().collect())
}
fn millis(zone: Option<&[u16]>, value: Option<&[u16]>) -> Result<i64> {
    let Some(value) = value else {
        if native_log_output::is_loggable("CalendarProvider2", 2) {
            native_log_output::verbose_nullable(native_log_output::MAIN,
                Some(&text("CalendarProvider2")), Some(&text("Cannot parse null RFC2445 date")))?;
        }
        return Ok(0);
    };
    // Construction is outside the original parse catch.
    let time = match zone { Some(zone) => native_calendar_common::time::Time::new(Some(zone))?,
        None => native_calendar_common::time::Time::new_default()? };
    if let Err(error) = time.parse(Some(value)) {
        if !native_throwable_sdk::has_catch_membership(error.original(),
            native_throwable_sdk::CatchMembership::IllegalArgument) { return Err(error.into()); }
        if native_log_output::is_loggable("CalendarProvider2", 6) {
            let mut message = text("Cannot parse RFC2445 date "); message.extend_from_slice(value);
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&text("CalendarProvider2")), Some(&message))?;
        }
        return Ok(0);
    }
    Ok(time.to_millis())
}
impl CalendarProvider2 {
    pub(crate) fn update_timezone_fields(&self) -> Result<()> {
        let result: Result<()> = (|| {
            let cache = self.cache()?;
            if cache.read_timezone_type()?.as_deref() == Some(text(TIMEZONE_TYPE_HOME).as_slice()) {
                return Ok(());
            }
            let stored = cache.read_timezone_database_version()?;
            if stored.is_none() || stored.as_deref() != Some(database_version()?.as_slice()) {
                let zone = local_timezone()?;
                let version = database_version()?;
                self.process_raw_times(&zone, &version)?;
            }
            // Preserve each original getter evaluation; no APP timezone cache is added.
            let zone = local_timezone()?;
            let instances = cache.read_timezone_instances()?;
            if instances.as_deref() == Some(zone.as_slice()) {
                self.reminder_entry("rescheduleMissedAlarms")?;
            }
            Ok(())
        })();
        match result {
            Err(error) if error.is_sql_exception() => {
                self.log_exception(6, "doUpdateTimezoneDependentFields() failed", &error)?;
                match self.metadata()?.clear_instance_range() {
                    Err(error) if error.is_sql_exception() => {
                        if native_log_output::is_loggable("CalendarProvider2", 6) {
                            let mut message = text("clearInstanceRange() also failed: ");
                            message.extend(native_throwable_sdk::callback_failure_to_string(error.original())?);
                            native_log_output::error_nullable(native_log_output::MAIN,
                                Some(&text("CalendarProvider2")), Some(&message))?;
                        }
                        Ok(())
                    }
                    result => result,
                }
            }
            result => result,
        }
    }
    fn process_raw_times(&self, zone: &[u16], version: &[u16]) -> Result<()> {
        let database = self.database()?;
        database.begin_transaction()?;
        let result = (|| {
            self.update_raw_times()?;
            self.cache()?.write_timezone_database_version(Some(version))?;
            self.cache()?.write_timezone_instances(Some(zone))?;
            self.regenerate_instances()?;
            database.set_transaction_successful()?;
            Ok(())
        })();
        finally(result, || database.end_transaction().map_err(Into::into))
    }
    fn update_raw_times(&self) -> Result<()> {
        let database = self.database()?;
        let cursor = database.raw_query(&text("SELECT event_id, dtstart2445, dtend2445, eventTimezone FROM EventsRawTimes, Events WHERE event_id = Events._id"), None)?;
        let result = (|| {
            while cursor.move_to_next()? {
                let event_id = cursor.long(0)?;
                let start = cursor.string(1)?;
                let end = cursor.string(2)?;
                let zone = cursor.string(3)?;
                if start.is_none() && end.is_none() {
                    if native_log_output::is_loggable("CalendarProvider2", 6) {
                        native_log_output::error_nullable(native_log_output::MAIN,
                            Some(&text("CalendarProvider2")), Some(&text(&format!(
                                "Event {event_id} has dtStart2445 and dtEnd2445 null at the same time in EventsRawTimes!"))))?;
                    }
                    continue;
                }
                let values = ContentValues::new()?;
                values.put_long(Some(&text("dtstart")), Some(millis(zone.as_deref(), start.as_deref())?))?;
                values.put_long(Some(&text("dtend")), Some(millis(zone.as_deref(), end.as_deref())?))?;
                let id = text(&event_id.to_string());
                let changed = database.update_content_values(&text("Events"), &values,
                    Some(&text("_id=?")), &[Some(id.as_slice())])?;
                if changed == 0 && native_log_output::is_loggable("CalendarProvider2", 2) {
                    let mut message = text("Could not update Events table with values ");
                    message.extend(values.spelling()?);
                    native_log_output::verbose_nullable(native_log_output::MAIN,
                        Some(&text("CalendarProvider2")), Some(&message))?;
                }
            }
            Ok(())
        })();
        finally(result, || cursor.close().map_err(Into::into))
    }
    fn regenerate_instances(&self) -> Result<()> {
        let now = native_system_time_client::current_time_millis();
        let zone = self.cache()?.read_timezone_instances()?;
        let time = native_calendar_common::time::Time::new(zone.as_deref())?;
        time.set_millis(now)?;
        time.set_day(1)?; time.set_hour(0)?; time.set_minute(0)?; time.set_second(0)?;
        let begin = time.normalize()?;
        let end = begin.wrapping_add(2 * 31 * 24 * 60 * 60 * 1000);
        let mut cursor = None;
        let result = (|| {
            let mut builder = QueryBuilder::new()?;
            builder.set_strict(true);
            builder.set_strict_columns(true);
            builder.set_strict_grammar(true);
            cursor = self.handle_instance_query(&mut builder, InstanceQuery { begin, end,
                projection: Some(&[Some(text("_id"))]), selection: None, arguments: None,
                order: None, by_day: false, force: true, timezone: zone.as_deref(),
                home: self.is_home_timezone()? })?;
            Ok(())
        })();
        finally(result, || {
            if let Some(cursor) = cursor { cursor.close()?; }
            Ok(())
        })?;
        self.reminder_entry("rescheduleMissedAlarms")
    }
}
