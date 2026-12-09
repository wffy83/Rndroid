// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarInstancesHelper's selected query/expansion body, in the original APP.
//! HashMap ordering remains in CoreOj; ContentValues and SQLite stay in Framework.
use crate::database::CalendarDatabaseHelper;
use crate::error::{finally, text, Result};
use native_application_abi::Reference;
use native_calendar_common::{duration::Duration, recurrence_processor::RecurrenceProcessor,
    recurrence_set::RecurrenceSet, time::{Time, TIMEZONE_UTC}};
use native_content_values_client::ContentValues;
use native_database_cursor_client::Cursor;
use native_hash_map_sdk::HashMap;
use native_sqlite_runtime_client::QueryBuilder;
use std::{ffi::c_void, sync::{Arc, Mutex}};

const PROVIDER_TAG: &str = "CalendarProvider2";
const TAG: &str = "CalInstances";
const ORIGINAL: &str = "ORIGINAL_EVENT_AND_CALENDAR";
const COLUMNS: [&str; 16] = ["_id", "_sync_id", "eventStatus", "dtstart", "dtend",
    "eventTimezone", "rrule", "rdate", "exrule", "exdate", "duration", "allDay",
    "original_sync_id", "originalInstanceTime", "calendar_id", "deleted"];
const WHERE_ENTRIES: &str = "((dtstart <= ? AND (lastDate IS NULL OR lastDate >= ?)) OR (originalInstanceTime IS NOT NULL AND originalInstanceTime <= ? AND originalInstanceTime >= ?)) AND (sync_events != ?) AND (lastSynced = ?)";

// This is the APP's original InstancesList subclass's actual per-object storage.
// It is never a replacement HashMap. Keep Android ArrayList.Itr's fixed limit
// (not cursor!=current size) and modCount, including self-alias removals below.
#[derive(Default)]
struct ListFields { values: Vec<Arc<ContentValues>>, modifications: i32 }
#[derive(Default)]
struct InstancesList(Mutex<ListFields>);
impl InstancesList {
    fn add(&self, value: ContentValues) -> Result<()> {
        let value = Arc::new(value);
        let incoming = value.clone();
        let allocation = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // ArrayList.add increments modCount before its possible grow failure.
            fields.modifications = fields.modifications.wrapping_add(1);
            fields.values.try_reserve(1).map(|()| fields.values.push(value))
        };
        drop(incoming);
        allocation.map_err(|_| native_throwable_sdk::out_of_memory_failure().into())
    }
    fn size(&self) -> usize {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.len()
    }
    fn get(&self, index: usize) -> Result<Arc<ContentValues>> {
        let (value, size) = {
            let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.values.get(index).cloned(), fields.values.len())
        };
        value.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
            &text(&format!("Index: {index}, Size: {size}")))).into())
    }
    fn remove(&self, index: usize) -> Result<()> {
        let removed = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if index < fields.values.len() {
                fields.modifications = fields.modifications.wrapping_add(1);
                Ok(fields.values.remove(index))
            } else { Err(fields.values.len()) }
        };
        match removed {
            Ok(value) => { drop(value); Ok(()) },
            Err(size) => Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &text(&format!("Index: {index}, Size: {size}")))).into()),
        }
    }
    fn for_each(&self, mut action: impl FnMut(&ContentValues) -> Result<()>) -> Result<()> {
        let (limit, expected) = {
            let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.values.len(), fields.modifications)
        };
        for index in 0..limit {
            let value = {
                let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.modifications != expected { None }
                else { fields.values.get(index).cloned() }
            }.ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
            action(&value)?;
        }
        Ok(())
    }
    fn reference(self: &Arc<Self>) -> Reference {
        // API: M:java.util.Map#put(K,V)
        unsafe extern "C" fn retain(value: *const c_void) {
            Arc::increment_strong_count(value.cast::<InstancesList>());
        }
        // API: M:java.util.Map#put(K,V)
        unsafe extern "C" fn release(value: *const c_void) {
            drop(Arc::from_raw(value.cast::<InstancesList>()));
        }
        // These resident APP callbacks never escape this Provider invocation's image
        // guard: the map and both keySet passes are local to perform_expansion.
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(), retain, release) }
    }
}
struct EventInstancesMap(HashMap);
impl EventInstancesMap {
    fn new() -> Result<Self> { Ok(Self(HashMap::new()?)) }
    fn get(&self, key: &[u16]) -> Result<Option<Arc<InstancesList>>> {
        let value = self.0.get_string(key)?;
        Ok(value.map(|value| {
            // Only this method's original InstancesList allocation is ever put in
            // this map; the retained Reference keeps the same list alive across get.
            unsafe {
                Arc::increment_strong_count(value.as_ptr().cast::<InstancesList>());
                Arc::from_raw(value.as_ptr().cast::<InstancesList>())
            }
        }))
    }
    fn add(&self, key: &[u16], value: ContentValues) -> Result<()> {
        let list = match self.get(key)? {
            Some(list) => list,
            None => {
                let list = Arc::new(InstancesList::default());
                self.0.put_string(key, Some(&list.reference()))?;
                list
            }
        };
        list.add(value)
    }
}

pub(crate) struct CalendarInstancesHelper { helper: Arc<CalendarDatabaseHelper> }
impl CalendarInstancesHelper {
    pub(crate) fn new(helper: Arc<CalendarDatabaseHelper>) -> Self { Self { helper } }
    /// Original getEntries plus finally-close. The caller owns the original DB
    /// transaction; no extra APP monitor spans SQL, timezone, logging or recurrence.
    pub(crate) fn expand_range(&self, begin: i64, end: i64, zone: &[u16],
        events_projection: &[(Option<&[u16]>, Option<&[u16]>)]) -> Result<()> {
        if native_log_output::is_loggable(TAG, 2) {
            native_log_output::verbose_nullable(native_log_output::MAIN,
                Some(&text(TAG)), Some(&text(&format!("Expanding events between {begin} and {end}"))))?;
        }
        let mut qb = QueryBuilder::new()?;
        qb.set_tables(Some(&text("view_events")));
        qb.set_projection_map(Some(events_projection));
        qb.append_where(Some(&text(WHERE_ENTRIES)))?;
        let args = [end.to_string(), begin.to_string(), end.to_string(),
            begin.wrapping_sub(604_800_000).to_string(), "0".into(), "0".into()].map(|s| text(&s));
        let arguments: Vec<_> = args.iter().map(|s| Some(s.as_slice())).collect();
        let columns = COLUMNS.map(text);
        let projection: Vec<_> = columns.iter().map(|s| Some(s.as_slice())).collect();
        let database = self.helper.readable()?;
        let cursor = qb.query(Some(&database), Some(&projection), None, Some(&arguments), None)?;
        if native_log_output::is_loggable(TAG, 2) {
            let cursor = required(cursor.as_ref())?;
            native_log_output::verbose_nullable(native_log_output::MAIN, Some(&text(TAG)),
                Some(&text(&format!("Instance expansion:  got {} entries", cursor.count()?))))?;
        }
        let result = self.perform_expansion(begin, end, zone, required(cursor.as_ref())?);
        finally(result, || match cursor { Some(cursor) => cursor.close().map_err(Into::into), None => Ok(()) })
    }
    fn perform_expansion(&self, begin: i64, end: i64, local_zone: &[u16], entries: &Cursor) -> Result<()> {
        let rp = RecurrenceProcessor::new()?;
        // Preserve original getColumnIndex evaluation order, rather than relying on
        // a projected positional layout or silently substituting a missing column.
        let status = entries.column_index(&text("eventStatus"))?;
        let start = entries.column_index(&text("dtstart"))?;
        let finish = entries.column_index(&text("dtend"))?;
        let timezone = entries.column_index(&text("eventTimezone"))?;
        let dur = entries.column_index(&text("duration"))?;
        let rule = entries.column_index(&text("rrule"))?;
        let date = entries.column_index(&text("rdate"))?;
        let exrule = entries.column_index(&text("exrule"))?;
        let exdate = entries.column_index(&text("exdate"))?;
        let day = entries.column_index(&text("allDay"))?;
        let id = entries.column_index(&text("_id"))?;
        let sync = entries.column_index(&text("_sync_id"))?;
        let original = entries.column_index(&text("original_sync_id"))?;
        let original_time = entries.column_index(&text("originalInstanceTime"))?;
        let calendar = entries.column_index(&text("calendar_id"))?;
        let deleted = entries.column_index(&text("deleted"))?;
        let map = EventInstancesMap::new()?;
        let mut duration = Duration::default();
        let event_time = Time::new_default()?;
        while entries.move_to_next()? {
            let result: Result<()> = (|| {
                let all_day = entries.int(day)? != 0;
                let zone = entries.string(timezone)?;
                let zone = if all_day || zone.as_ref().map_or(true, Vec::is_empty) {
                    TIMEZONE_UTC
                } else { zone.as_ref().unwrap() };
                let start_millis = entries.long(start)?;
                let event_id = entries.long(id)?;
                let mut duration_string = entries.string(dur)?;
                if let Some(spelling) = &duration_string {
                    match duration.parse(spelling) {
                        Err(error) if error.is_date() => {
                            let mut message = text(&format!("error parsing duration for event {event_id}'"));
                            message.extend(spelling); message.push(39);
                            log_cause(&message, error.original())?;
                            duration = Duration::default(); duration_string = Some(text("+P0S"));
                        }
                        result => result?,
                    }
                }
                let sync_id = entries.string(sync)?;
                let original_event = entries.string(original)?;
                let original_millis = if entries.is_null(original_time)? { -1 }
                    else { entries.long(original_time)? };
                let event_status = entries.int(status)?;
                let is_deleted = entries.int(deleted)? != 0;
                let rrule = entries.string(rule)?;
                let rdate = entries.string(date)?;
                let exrule = entries.string(exrule)?;
                let exdate = entries.string(exdate)?;
                let calendar_id = entries.long(calendar)?;
                let key = sync_key(sync_id.as_deref(), calendar_id);
                let recur = match RecurrenceSet::new(rrule.as_deref(), rdate.as_deref(),
                    exrule.as_deref(), exdate.as_deref()) {
                    Err(error) if error.is_invalid_format() => {
                        let mut message = text("Could not parse RRULE recurrence string: ");
                        message.extend(rrule.as_deref().unwrap_or(&text("null")));
                        log_cause(&message, error.original())?;
                        return Ok(());
                    }
                    result => result?,
                };
                if recur.has_recurrence() {
                    if event_status == 2 {
                        log_message(6, "Found canceled recurring event in Events table.  Ignoring.")?;
                        return Ok(());
                    }
                    if is_deleted {
                        log_message(3, "Found deleted recurring event in Events table.  Ignoring.")?;
                        return Ok(());
                    }
                    event_time.set_timezone(Some(zone))?;
                    event_time.set_millis(start_millis)?;
                    event_time.set_all_day(all_day);
                    if duration_string.is_none() {
                        log_message(6, "Repeating event has no duration -- should not happen.")?;
                        duration = Duration::default();
                        if all_day { duration.days = 1; }
                        else if !entries.is_null(finish)? {
                            duration.seconds = (entries.long(finish)?.wrapping_sub(start_millis) / 1000) as i32;
                        }
                    }
                    let dates = rp.expand(&event_time, &recur, begin, end)?;
                    event_time.set_timezone(Some(if all_day { TIMEZONE_UTC } else { local_zone }))?;
                    let duration_millis = duration.millis();
                    for date in dates {
                        let values = ContentValues::new()?;
                        values.put_long(Some(&text("event_id")), Some(event_id))?;
                        values.put_long(Some(&text("begin")), Some(date))?;
                        let finish = date.wrapping_add(duration_millis);
                        values.put_long(Some(&text("end")), Some(finish))?;
                        compute_fields(date, finish, &event_time, &values)?;
                        map.add(&key, values)?;
                    }
                } else {
                    let values = ContentValues::new()?;
                    if original_event.is_some() && original_millis != -1 {
                        values.put_string(Some(&text(ORIGINAL)),
                            Some(&sync_key(original_event.as_deref(), calendar_id)))?;
                        values.put_long(Some(&text("originalInstanceTime")), Some(original_millis))?;
                        values.put_integer(Some(&text("eventStatus")), Some(event_status))?;
                    }
                    let finish = if duration_string.is_none() {
                        if entries.is_null(finish)? { start_millis } else { entries.long(finish)? }
                    } else { duration.add_to(start_millis) };
                    if finish < begin || start_millis > end {
                        if original_event.is_some() && original_millis != -1 {
                            values.put_integer(Some(&text("eventStatus")), Some(2))?;
                        } else {
                            let mut message = text("Unexpected event outside window: ");
                            message.extend(sync_id.as_deref().unwrap_or(&text("null")));
                            log_warning(&message)?;
                            return Ok(());
                        }
                    }
                    values.put_long(Some(&text("event_id")), Some(event_id))?;
                    values.put_long(Some(&text("begin")), Some(start_millis))?;
                    values.put_long(Some(&text("end")), Some(finish))?;
                    values.put_boolean(Some(&text("deleted")), Some(is_deleted))?;
                    event_time.set_timezone(Some(if all_day { TIMEZONE_UTC } else { local_zone }))?;
                    compute_fields(start_millis, finish, &event_time, &values)?;
                    map.add(&key, values)?;
                }
                Ok(())
            })();
            if let Err(error) = result {
                if !error.is_calendar_date() { return Err(error); }
                log_cause(&text("RecurrenceProcessor error "), error.original())?;
            }
        }
        let keys = map.0.string_keys()?;
        for key in &keys {
            required(map.get(key)?.as_deref())?.for_each(|values| {
                if !values.contains_key(Some(&text(ORIGINAL)))? { return Ok(()); }
                let original = values.get_as_string(Some(&text(ORIGINAL)))?;
                let original_time = *required(values.get_as_long(Some(&text("originalInstanceTime")))?.as_ref())?;
                let Some(original) = map.get(required(original.as_deref())?)? else { return Ok(()); };
                for index in (0..original.size()).rev() {
                    let value = original.get(index)?;
                    let begin = value.get_as_long(Some(&text("begin")))?;
                    if *required(begin.as_ref())? == original_time { original.remove(index)?; }
                }
                Ok(())
            })?;
        }
        for key in &keys {
            required(map.get(key)?.as_deref())?.for_each(|values| {
                let status = values.get_as_integer(Some(&text("eventStatus")))?;
                let deleted = if values.contains_key(Some(&text("deleted")))? {
                    *required(values.get_as_boolean(Some(&text("deleted")))?.as_ref())?
                } else { false };
                if status == Some(2) || deleted { return Ok(()); }
                for field in ["deleted", ORIGINAL, "originalInstanceTime", "eventStatus"] {
                    values.remove(Some(&text(field)))?;
                }
                self.helper.instances_replace(values)?;
                Ok(())
            })?;
        }
        Ok(())
    }
}
fn required<T: ?Sized>(value: Option<&T>) -> Result<&T> {
    value.ok_or_else(|| native_throwable_sdk::null_pointer_failure().into())
}
fn sync_key(sync_id: Option<&[u16]>, calendar_id: i64) -> Vec<u16> {
    let mut key = text(&format!("{calendar_id}:"));
    key.extend(sync_id.unwrap_or(&text("null")));
    key
}
fn compute_fields(begin: i64, end: i64, local: &Time, values: &ContentValues) -> Result<()> {
    local.set_millis(begin)?;
    let start_day = Time::get_julian_day(begin, local.gmt_offset());
    let start_minute = local.hour()?.wrapping_mul(60).wrapping_add(local.minute()?);
    local.set_millis(end)?;
    let mut end_day = Time::get_julian_day(end, local.gmt_offset());
    let mut end_minute = local.hour()?.wrapping_mul(60).wrapping_add(local.minute()?);
    if end_minute == 0 && end_day > start_day { end_minute = 1440; end_day = end_day.wrapping_sub(1); }
    for (key, value) in [("startDay", start_day), ("endDay", end_day),
        ("startMinute", start_minute), ("endMinute", end_minute)] {
        values.put_integer(Some(&text(key)), Some(value))?;
    }
    Ok(())
}
fn log_cause(message: &[u16], original: &native_handler_runtime::CallbackFailure) -> Result<()> {
    if native_log_output::is_loggable(PROVIDER_TAG, 6) {
        let readout = native_throwable_sdk::borrowed_readout(original).ok_or_else(|| original.clone())?;
        // SAFETY: the same original error retains its Throwable/readout and image
        // until this synchronous Log.w callback and all its original failure paths return.
        unsafe { native_log_output::warning_with_exception_utf16(&text(PROVIDER_TAG), message, readout)?; }
    }
    Ok(())
}
fn log_warning(message: &[u16]) -> Result<()> {
    if native_log_output::is_loggable(PROVIDER_TAG, 6) {
        native_log_output::warning_nullable(native_log_output::MAIN, Some(&text(PROVIDER_TAG)), Some(message))?;
    }
    Ok(())
}
fn log_message(priority: i32, message: &str) -> Result<()> {
    if native_log_output::is_loggable(PROVIDER_TAG, priority) {
        if priority == 3 {
            native_log_output::debug_nullable(native_log_output::MAIN, Some(&text(PROVIDER_TAG)), Some(&text(message)))?;
        } else {
            native_log_output::error_nullable(native_log_output::MAIN, Some(&text(PROVIDER_TAG)), Some(&text(message)))?;
        }
    }
    Ok(())
}
