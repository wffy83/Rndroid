// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CalendarProvider2 acquireInstanceRange[Locked], not a new range authority.
use crate::{calendar_cache::{CalendarCache, TIMEZONE_TYPE_AUTO},
    database::CalendarDatabaseHelper, error::{finally, text, Result},
    instances::CalendarInstancesHelper, metadata::MetaData};
use native_sqlite_runtime_client::Database;
use std::sync::Arc;

pub(crate) struct InstanceRange {
    metadata: Arc<MetaData>,
    cache: CalendarCache, instances: CalendarInstancesHelper,
}
impl InstanceRange {
    pub(crate) fn new(helper: Arc<CalendarDatabaseHelper>, metadata: Arc<MetaData>) -> Self {
        Self { metadata, cache: CalendarCache::new(helper.clone()),
            instances: CalendarInstancesHelper::new(helper) }
    }
    pub(crate) fn acquire(&self, database: &Database, bounds: (i64, i64),
        flags: (bool, bool, bool), zone: Option<&[u16]>,
        events_projection: &[(Option<&[u16]>, Option<&[u16]>)]) -> Result<()> {
        database.begin_transaction()?;
        let result = (|| {
            self.acquire_locked(database, bounds, flags, zone, events_projection)?;
            database.set_transaction_successful()?;
            Ok(())
        })();
        finally(result, || database.end_transaction().map_err(Into::into))
    }
    fn acquire_locked(&self, database: &Database, (begin, end): (i64, i64),
        (minimum_window, force, home): (bool, bool, bool), zone: Option<&[u16]>,
        events_projection: &[(Option<&[u16]>, Option<&[u16]>)]) -> Result<()> {
        let Some(zone) = zone else {
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&text("CalendarProvider2")), Some(&text(
                    "Cannot run acquireInstanceRangeLocked() because instancesTimezone is null")))?;
            return Ok(()); // Original explicit nullable-zone early return, not missing data success.
        };
        let (mut expand_begin, mut expand_end) = (begin, end);
        if minimum_window {
            let span = end.wrapping_sub(begin);
            const MINIMUM: i64 = 2 * 31 * 24 * 60 * 60 * 1000;
            if span < MINIMUM {
                let additional = MINIMUM.wrapping_sub(span) / 2;
                expand_begin = expand_begin.wrapping_sub(additional);
                expand_end = expand_end.wrapping_add(additional);
            }
        }
        let fields = self.metadata.get_fields_locked()?;
        let mut maximum = fields.max_instance;
        let mut minimum = fields.min_instance;
        let mut zone = zone.to_vec();
        let timezone_changed = if home {
            self.cache.read_timezone_instances_previous()?.as_deref() != Some(zone.as_slice())
        } else {
            let local: Vec<_> = native_time_zone_client::TimeZone::get_default()
                .map_err(|error| error.into_callback_failure())?.id().encode_utf16().collect();
            let changed = zone != local;
            if changed { zone = local; }
            changed
        };
        if maximum == 0 || timezone_changed || force {
            database.exec_sql(&text("DELETE FROM Instances;"), &[])?;
            if native_log_output::is_loggable("CalendarProvider2", 2) {
                native_log_output::verbose_nullable(native_log_output::MAIN,
                    Some(&text("CalendarProvider2")), Some(&text(&format!(
                        "acquireInstanceRangeLocked() deleted Instances, timezone changed: {timezone_changed}"))))?;
            }
            self.instances.expand_range(expand_begin, expand_end, &zone, events_projection)?;
            self.metadata.write_locked(Some(&zone), expand_begin, expand_end)?;
            let kind = self.cache.read_timezone_type()?;
            self.cache.write_timezone_instances(Some(&zone))?;
            if kind.as_deref() == Some(text(TIMEZONE_TYPE_AUTO).as_slice()) {
                let previous = self.cache.read_timezone_instances_previous()?;
                if previous.as_deref() == Some(text("GMT").as_slice()) {
                    self.cache.write_timezone_instances_previous(Some(&zone))?;
                }
            }
            return Ok(());
        }
        if begin >= minimum && end <= maximum {
            if native_log_output::is_loggable("CalendarProvider2", 2) {
                native_log_output::verbose_nullable(native_log_output::MAIN,
                    Some(&text("CalendarProvider2")), Some(&text(&format!(
                        "Canceled instance query ({expand_begin}, {expand_end}) falls within previously expanded range."))))?;
            }
            return Ok(());
        }
        if begin < minimum {
            self.instances.expand_range(expand_begin, minimum, &zone, events_projection)?;
            minimum = expand_begin;
        }
        if end > maximum {
            self.instances.expand_range(maximum, expand_end, &zone, events_projection)?;
            maximum = expand_end;
        }
        self.metadata.write_locked(Some(&zone), minimum, maximum)
    }
}
