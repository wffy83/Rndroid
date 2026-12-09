// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl daily boundaries, using the original java.util.Calendar logical owner.
//! This does not replace daily history/step trackers with a second persistence format.
use native_framework::native_core_oj::native_calendar;
use crate::native_battery_stats_device_idle::BatteryStatsResult;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Clock, Diagnostics};
use native_framework::native_battery_stats_level_step::LevelStepTracker;
use native_framework::native_xml::{Element, Event, ResolvedReader};
use native_framework::native_xml::serializer::ResolvedSerializer;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};
use std::io::{self, Write};
use std::fmt;

// BatteryStatsImpl.PackageChange is a nullable package-name record in the v212 summary.
pub(in crate::native_battery_stats_device_idle) struct DailyPackageChange {
    pub(in crate::native_battery_stats_device_idle) package_name: Option<Vec<u16>>,
    pub(in crate::native_battery_stats_device_idle) update: bool,
    pub(in crate::native_battery_stats_device_idle) version_code: i64,
}

pub(in crate::native_battery_stats_device_idle) struct DailyStats {
    clock: Arc<dyn Clock>,
    writer: Option<HandlerExecutor>,
    file: Option<PathBuf>,
    diagnostics: Option<Arc<dyn Diagnostics>>,
    checkin_lock: Arc<Mutex<()>>,
    start_ms: i64,
    minimum_ms: i64,
    maximum_ms: i64,
    package_changes: Option<Vec<DailyPackageChange>>,
    items: Vec<DailyItem>,
}

struct DailyItem {
    start_ms: i64,
    end_ms: i64,
    discharge_steps: Option<LevelStepTracker>,
    charge_steps: Option<LevelStepTracker>,
    package_changes: Option<Vec<DailyPackageChange>>,
}

#[derive(Debug)]
struct NullDailyPackageName;
impl fmt::Display for NullDailyPackageName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BatteryStats daily package name is null")
    }
}
impl std::error::Error for NullDailyPackageName {}

#[derive(Debug)]
struct NegativeDailyStepCapacity(i32);
impl fmt::Display for NegativeDailyStepCapacity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "NegativeArraySizeException: {}", self.0)
    }
}
impl std::error::Error for NegativeDailyStepCapacity {}

fn typed_long(element: &Element, name: &str, default: i64) -> i64 {
    element.attributes.iter().find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i64()).unwrap_or(default)
}

fn typed_int(element: &Element, name: &str, default: i32) -> i32 {
    element.attributes.iter().find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32()).unwrap_or(default)
}

fn warn(message: &str) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl", message);
}

fn skip_current_tag(parser: &mut ResolvedReader, depth: usize) -> io::Result<()> {
    loop {
        match parser.next_event()? {
            Event::End { depth: end_depth, .. } if end_depth <= depth => return Ok(()),
            Event::EndDocument => return Ok(()),
            _ => {}
        }
    }
}

fn read_daily_steps(parser: &mut ResolvedReader, start: &Element, tag: &str)
    -> io::Result<Option<LevelStepTracker>> {
    let count = typed_int(start, "n", -1);
    if count == -1 {
        warn("Missing 'n' attribute in daily level steps");
        skip_current_tag(parser, start.depth)?;
        return Ok(None);
    }
    // -1 alone is the original missing-attribute sentinel. Other negative values reach
    // LevelStepTracker's array allocation and throw NegativeArraySizeException, which
    // readDailyItemsLocked does not catch as a malformed XML parse warning.
    let capacity = usize::try_from(count).map_err(|_| io::Error::new(
        io::ErrorKind::InvalidInput, NegativeDailyStepCapacity(count)))?;
    let mut steps = LevelStepTracker::new(capacity);
    let mut used = 0_usize;
    loop {
        match parser.next_event()? {
            Event::Start(element) if element.name == "s" => {
                if used < capacity {
                    if let Some(value) = element.utf16("v") {
                        steps.decode_entry_at(used, &value);
                        used += 1;
                    }
                }
            }
            Event::Start(element) => {
                warn(&format!("Unknown element under <{tag}>: {}", element.name));
                skip_current_tag(parser, element.depth)?;
            }
            Event::End { depth, .. } if depth <= start.depth => break,
            Event::EndDocument => break,
            _ => {}
        }
    }
    steps.finish_daily_decode(used).map_err(|error| io::Error::new(
        io::ErrorKind::InvalidData, error))?;
    Ok(Some(steps))
}

fn read_daily_item(parser: &mut ResolvedReader, start: &Element) -> io::Result<DailyItem> {
    let mut item = DailyItem {
        start_ms: typed_long(start, "start", 0),
        end_ms: typed_long(start, "end", 0),
        discharge_steps: None,
        charge_steps: None,
        package_changes: None,
    };
    loop {
        match parser.next_event()? {
            Event::Start(element) if element.name == "dis" => {
                item.discharge_steps = read_daily_steps(parser, &element, "dis")?;
            }
            Event::Start(element) if element.name == "chg" => {
                item.charge_steps = read_daily_steps(parser, &element, "chg")?;
            }
            Event::Start(element) if element.name == "upd" || element.name == "rem" => {
                let change = DailyPackageChange {
                    package_name: element.utf16("pkg"),
                    update: element.name == "upd",
                    version_code: if element.name == "upd" {
                        typed_long(&element, "ver", 0)
                    } else { 0 },
                };
                item.package_changes.get_or_insert_with(Vec::new).push(change);
                skip_current_tag(parser, element.depth)?;
            }
            Event::Start(element) => {
                warn(&format!("Unknown element under <item>: {}", element.name));
                skip_current_tag(parser, element.depth)?;
            }
            Event::End { depth, .. } if depth <= start.depth => break,
            Event::EndDocument => break,
            _ => {}
        }
    }
    Ok(item)
}

impl DailyStats {
    /// The original mCheckinFile monitor is shared by the daily and full checkin writers.
    /// A later checkin producer must use this same lock, never allocate a parallel monitor.
    #[allow(dead_code)] // The full checkin writer is beyond the current recovered-summary path.
    pub(in crate::native_battery_stats_device_idle) fn checkin_file_lock(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.checkin_lock)
    }
    /// The same BackgroundThread Handler used by BatteryStatsImpl.writeAsyncLocked. Each
    /// posted daily Runnable retains the original checkin-file monitor across its AtomicFile
    /// operation; configuring this does not post or open a file.
    pub(in crate::native_battery_stats_device_idle) fn configure_writer(&mut self, handler: Option<&Handler>, path: PathBuf,
        diagnostics: Arc<dyn Diagnostics>) {
        self.writer = handler.map(HandlerExecutor::new);
        self.file = Some(path);
        self.diagnostics = Some(diagnostics);
    }

    /// writeDailyItemsLocked serializes the complete retained mDailyItems list before its
    /// BackgroundThread post. The original `pkg` attribute is a Java UTF-16 String, not a
    /// lossy UTF-8 conversion or a second package-name authority.
    #[allow(dead_code)] // Consumed by recordDailyStatsLocked's pending async-write closure.
    fn serialize_items(&self) -> BatteryStatsResult<Vec<u8>> {
        let mut bytes = Vec::new();
        {
            let mut out = ResolvedSerializer::new(&mut bytes)?;
            out.start_document()?;
            out.start_tag("daily-items")?;
            for item in &self.items {
                out.start_tag("item")?;
                out.attribute_long("start", item.start_ms)?;
                out.attribute_long("end", item.end_ms)?;
                for (tag, steps) in [("dis", item.discharge_steps.as_ref()),
                    ("chg", item.charge_steps.as_ref())] {
                    if let Some(steps) = steps {
                        out.start_tag(tag)?;
                        out.attribute_int("n", steps.num_step_durations())?;
                        for index in 0..steps.num_step_durations().max(0) as usize {
                            out.start_tag("s")?;
                            out.attribute("v", &steps.encode_entry_at(index))?;
                            out.end_tag("s")?;
                        }
                        out.end_tag(tag)?;
                    }
                }
                if let Some(changes) = &item.package_changes {
                    for change in changes {
                        let tag = if change.update { "upd" } else { "rem" };
                        out.start_tag(tag)?;
                        let package = change.package_name.as_deref()
                            .ok_or(NullDailyPackageName)?;
                        out.attribute_utf16("pkg", package)?;
                        if change.update { out.attribute_long("ver", change.version_code)?; }
                        out.end_tag(tag)?;
                    }
                }
                out.end_tag("item")?;
            }
            out.end_tag("daily-items")?;
            out.end_document()?;
        }
        Ok(bytes)
    }

    /// The original readDailyStatsLocked clears mDailyItems before AtomicFile.openRead,
    /// returns only for FileNotFoundException, and retains every completed item before a
    /// parser error. It does not require a complete XML document to keep that prefix.
    pub(in crate::native_battery_stats_device_idle) fn read_file(&mut self, path: &Path) -> BatteryStatsResult<()> {
        self.items.clear();
        let input = match native_framework::native_atomic_file::open_atomic_read(path) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let mut parser = match ResolvedReader::from_input_stream(input) {
            Ok(parser) => parser.with_utf16_attributes(),
            Err(error) if native_framework::native_xml::is_sniff_runtime_exception(&error) == Some(true) => {
                return Err(error.into());
            }
            // readDailyStatsLocked catches only IOException around resolvePullParser.
            Err(_) => return Ok(()),
        };
        let parsed = (|| -> io::Result<()> {
            let outer_depth = loop {
                match parser.next_event()? {
                    Event::Start(element) => break element.depth,
                    Event::EndDocument => return Err(io::Error::new(
                        io::ErrorKind::InvalidData, "no start tag found")),
                    _ => {}
                }
            };
            loop {
                match parser.next_event()? {
                    Event::Start(element) if element.name == "item" => {
                        self.items.push(read_daily_item(&mut parser, &element)?);
                    }
                    Event::Start(element) => {
                        warn(&format!("Unknown element under <daily-items>: {}", element.name));
                        skip_current_tag(&mut parser, element.depth)?;
                    }
                    Event::End { depth, .. } if depth <= outer_depth => return Ok(()),
                    Event::EndDocument => return Ok(()),
                    _ => {}
                }
            }
        })();
        if let Err(error) = parsed {
            if native_framework::native_atomic_file::is_runtime_exception(&error)
                || error.get_ref().and_then(|cause|
                    cause.downcast_ref::<NegativeDailyStepCapacity>()).is_some() {
                return Err(error.into());
            }
            warn(&format!("Failed parsing daily {error}"));
        }
        Ok(())
    }
    pub(in crate::native_battery_stats_device_idle) fn new(clock: &Arc<dyn Clock>) -> BatteryStatsResult<Self> {
        let start_ms = clock.current_time_millis();
        let mut calendar = native_calendar::get_instance_owned()?;
        calendar.set_time_in_millis(start_ms);
        calendar.next_day_clock([1, 0, 0, 0]);
        let minimum_ms = calendar.time_in_millis();
        calendar.set_hour_of_day(3);
        let maximum_ms = calendar.time_in_millis();
        Ok(Self { clock: Arc::clone(clock), writer: None, file: None, diagnostics: None,
            checkin_lock: Arc::new(Mutex::new(())), start_ms, minimum_ms, maximum_ms,
            package_changes: None, items: Vec::new() })
    }
    #[allow(dead_code)] // Wired only by the complete BatteryStatsImpl v212 reader.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel)
        -> native_framework::native_battery_stats_history::Result<()> {
        let count = input.read_i32();
        if count > 0 {
            let mut changes = Vec::new();
            changes.try_reserve_exact(count as usize)
                .map_err(|error| native_framework::native_battery_stats_history::Error::Dependency(Box::new(error)))?;
            for _ in 0..count {
                changes.push(DailyPackageChange {
                    package_name: input.read_string16()?,
                    update: input.read_i32() != 0,
                    version_code: input.read_i64(),
                });
            }
            self.package_changes = Some(changes);
        } else {
            // Java sets null for zero and negative counts, not an empty ArrayList.
            self.package_changes = None;
        }
        self.start_ms = input.read_i64();
        self.minimum_ms = input.read_i64();
        self.maximum_ms = input.read_i64();
        Ok(())
    }
    #[allow(dead_code)] // Wired only by the complete BatteryStatsImpl v212 writer.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(&self, output: &mut BatteryStatsParcel)
        -> native_framework::native_battery_stats_history::Result<()> {
        if let Some(changes) = &self.package_changes {
            let count = i32::try_from(changes.len()).map_err(|_| {
                native_framework::native_battery_stats_history::Error::Format(
                    "BatteryStats daily package changes exceed Parcel count".to_owned())
            })?;
            output.i32(count)?;
            for change in changes {
                output.string16(change.package_name.as_deref())?;
                output.i32(i32::from(change.update))?;
                output.i64(change.version_code)?;
            }
        } else {
            output.i32(0)?;
        }
        output.i64(self.start_ms)?;
        output.i64(self.minimum_ms)?;
        output.i64(self.maximum_ms)
    }
    pub(in crate::native_battery_stats_device_idle) fn record_if_needed(&mut self, settled: bool, current_ms: i64,
        discharge: &mut LevelStepTracker, charge: &mut LevelStepTracker)
        -> BatteryStatsResult<()> {
        if current_ms >= self.maximum_ms || (settled && current_ms >= self.minimum_ms)
            || current_ms < self.start_ms.wrapping_sub(86_400_000) {
            // recordDailyStatsLocked samples end time independently of the threshold sample.
            let mut item = DailyItem { start_ms: self.start_ms,
                end_ms: self.clock.current_time_millis(), discharge_steps: None,
                charge_steps: None, package_changes: None };
            let mut has_data = false;
            if discharge.num_step_durations() > 0 {
                has_data = true;
                item.discharge_steps = Some(discharge.daily_snapshot()?);
            }
            if charge.num_step_durations() > 0 {
                has_data = true;
                item.charge_steps = Some(charge.daily_snapshot()?);
            }
            if self.package_changes.is_some() {
                has_data = true;
                item.package_changes = self.package_changes.take();
            }
            discharge.init();
            charge.init();
            self.start_ms = self.clock.current_time_millis();
            let mut calendar = native_calendar::get_instance_owned()?;
            calendar.set_time_in_millis(self.start_ms);
            calendar.next_day_clock([1, 0, 0, 0]);
            self.minimum_ms = calendar.time_in_millis();
            calendar.set_hour_of_day(3);
            self.maximum_ms = calendar.time_in_millis();

            if has_data {
                self.items.push(item);
                if self.items.len() > 10 { self.items.remove(0); }
                let start_ms = self.clock.uptime_millis();
                let bytes = match self.serialize_items() {
                    Ok(bytes) => bytes,
                    Err(error) if native_framework::native_xml::serializer::is_io_error(error.as_ref()) => {
                        // Original recordDailyStatsLocked catches IOException without logging.
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                let initial_ms = self.clock.uptime_millis().wrapping_sub(start_ms);
                let writer = self.writer.as_ref().ok_or_else(|| io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "BatteryStats BackgroundThread Handler is not published"))?;
                let path = self.file.as_ref().ok_or_else(|| io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "BatteryStats daily AtomicFile is not configured"))?.clone();
                let diagnostics = self.diagnostics.as_ref().ok_or_else(|| io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "BatteryStats daily diagnostics are not configured"))?.clone();
                let clock = Arc::clone(&self.clock);
                let checkin_lock = Arc::clone(&self.checkin_lock);
                match writer.execute_fallible(move || {
                    let _monitor = checkin_lock.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let start_ms = clock.uptime_millis();
                    match native_framework::native_atomic_file::start_atomic_write(&path) {
                        Ok((mut stream, _)) => {
                            let result = stream.write_all(&bytes).and_then(|_| stream.flush())
                                .and_then(|_| native_framework::native_atomic_file::finish_atomic_write(
                                    &path, &stream));
                            match result {
                                Ok(()) => diagnostics.commit_sys_config_file(
                                    "batterystats-daily", initial_ms.wrapping_add(
                                        clock.uptime_millis().wrapping_sub(start_ms))),
                                Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                                        "BatteryStats", &format!(
                                            "Error writing battery daily items: {error}"));
                                    native_framework::native_atomic_file::fail_atomic_write(&path, &stream)
                                        .map_err(CallbackFailure::new)?;
                                }
                                Err(error) => return Err(CallbackFailure::new(error)),
                            }
                        }
                        Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                                "BatteryStats", &format!(
                                    "Error writing battery daily items: {error}"));
                        }
                        Err(error) => return Err(CallbackFailure::new(error)),
                    }
                    Ok(())
                }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {}
                    Err(error) => return Err(Box::new(error)),
                }
            }
        }
        Ok(())
    }
}
