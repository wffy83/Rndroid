
// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! AppIdleHistory's user records, retained intact for both idle queries and original persistence.
//! Duration/display state uses the original persisted timebase, not raw boot uptime.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(target_os = "android")]
use native_framework::native_fast_xml_serializer;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_atomic_file::{fail_atomic_write, finish_atomic_write, open_atomic_read, start_atomic_write};
use native_decimal_parse::{i32_from_utf16, i32_radix_from_utf16, i64_from_utf16};
use native_fast_xml_serializer::{FastXmlSerializer, Utf8Serializer};
use native_xml::{Element, Event, ResolvedReader};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::path::Path;
use file_stream::{FileInputStream, ScopedInput};

const TAG: &str = "AppIdleHistory";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// AppIdleHistory's original screen/elapsed clocks, guarded by the same AppStandby lock.
pub(super) struct Durations {
    screen_on: bool,
    screen_snapshot: i64,
    elapsed_snapshot: i64,
    screen_duration: i64,
    elapsed_duration: i64,
}
impl Durations {
    pub fn restore(directory: &Path, elapsed: i64) -> Result<Self> {
        let mut value = Self { screen_on: false, screen_snapshot: elapsed,
            elapsed_snapshot: elapsed, screen_duration: 0, elapsed_duration: 0 };
        let path = directory.join("screen_on_time");
        // Original File.exists/FileReader: unlike user XML, do NOT restore AtomicFile .bak
        // or prefer .new while reading this base file.
        let exists = native_file_path_client::FilePath::from_native_path(&path)?
            .exists().map_err(io::Error::from)?;
        if !exists { value.write(directory)?; return Ok(value); }
        let read = (|| -> Result<()> {
            let spelling = path.to_str().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput,
                "AppIdleHistory path is not Unicode"))?.to_utf16_vec();
            let input = ScopedInput(FileInputStream::open(&spelling)?);
            let mut reader = std::io::BufReader::with_capacity(8192, input);
            let mut skip_lf = false;
            // Keep the first accepted assignment if the second line fails parsing/reading.
            value.screen_duration = duration_line(&mut reader, &mut skip_lf)?;
            value.elapsed_duration = duration_line(&mut reader, &mut skip_lf)?;
            reader.get_ref().close()?;
            Ok(())
        })();
        if let Err(cause) = read {
            let caught = cause.is::<NumberFormat>()
                || cause.downcast_ref::<io::Error>().map_or(false, caught_io)
                || cause.downcast_ref::<file_stream::Error>()
                    .map_or(false, |error| error.is_io());
            if !caught { return Err(cause); }
        }
        Ok(value)
    }
    pub fn update_display(&mut self, screen_on: bool, elapsed: i64) {
        if self.screen_on == screen_on { return; }
        self.screen_on = screen_on;
        if screen_on { self.screen_snapshot = elapsed; }
        else {
            self.screen_duration = self.screen_duration.wrapping_add(elapsed.wrapping_sub(self.screen_snapshot));
            self.elapsed_duration = self.elapsed_duration.wrapping_add(elapsed.wrapping_sub(self.elapsed_snapshot));
            self.elapsed_snapshot = elapsed;
        }
    }
    pub fn elapsed_time(&self, elapsed: i64) -> i64 {
        elapsed.wrapping_sub(self.elapsed_snapshot).wrapping_add(self.elapsed_duration)
    }
    pub fn persist(&mut self, directory: &Path, elapsed: i64) -> Result<()> {
        // writeAppIdleDurations only snapshots elapsed time, never live screen-on duration.
        self.elapsed_duration = self.elapsed_time(elapsed);
        self.elapsed_snapshot = elapsed;
        self.write(directory)
    }
    fn write(&self, directory: &Path) -> Result<()> {
        let path = directory.join("screen_on_time");
        let mut stream = None;
        let result = (|| -> io::Result<()> {
            stream = Some(start_atomic_write(&path)?.0);
            stream.as_mut().expect("startWrite assigned stream").write_all(
                format!("{}\n{}\n", self.screen_duration, self.elapsed_duration).as_bytes())?;
            finish_atomic_write(&path, stream.as_ref().expect("startWrite assigned stream"))
        })();
        if let Err(cause) = result {
            if !caught_io(&cause) { return Err(cause.into()); }
            if let Some(stream) = &stream { fail_atomic_write(&path, stream)?; }
        }
        Ok(())
    }
}

// The two persisted decimal lines accept BufferedReader's LF/CR/CRLF terminators, EOF and
// Long.parseLong Unicode digits. UTF-8 decoding replacement cannot produce a valid decimal
// digit, so malformed input follows the same NumberFormatException catch without data repair.
fn duration_line(reader: &mut impl BufRead, skip_lf: &mut bool) -> Result<i64> {
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() { break; }
        if *skip_lf {
            *skip_lf = false;
            if available[0] == b'\n' { reader.consume(1); continue; }
        }
        let end = available.iter().position(|c| *c == b'\n' || *c == b'\r');
        let length = end.unwrap_or(available.len());
        bytes.extend_from_slice(&available[..length]);
        if let Some(end) = end {
            *skip_lf = available[end] == b'\r';
            reader.consume(end + 1);
            break;
        }
        reader.consume(length);
    }
    let text = String::from_utf8_lossy(&bytes);
    i64_from_utf16(&text.to_utf16_vec())
        .ok_or_else(|| NumberFormat(Some(text.into_owned())).into())
}

// ArrayMap order matters to partial read/write and duplicate replacement; null package names
// are retained on read and skipped only by the original writer, not rejected by the parser.
#[derive(Default)]
pub(super) struct UserHistory(Vec<(Option<String>, AppUsageHistory)>);
#[derive(Default)]
pub(super) struct AppUsageHistory {
    last_used_elapsed: i64, last_used_by_user: i64, last_used_screen: i64,
    last_predicted_time: i64,
    pub bucket: i32,
    reason: i32,
    #[allow(dead_code)] // Original in-memory fields consumed by the subsequent idle update path.
    last_predicted_bucket: i32,
    last_informed_bucket: i32,
    last_job: i64, next_launch: i64,
    expiry: Option<BTreeMap<i32, i64>>,
    restrict_attempt: i64, restrict_reason: i32,
}
fn hash(name: Option<&str>) -> i32 {
    name.map_or(0, |name| name.encode_utf16().fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c))))
}
impl UserHistory {
    /// Original getPackageHistory(create=false), including its wall-clock expiry check.
    pub fn estimated_launch_time(&self, package: &str) -> i64 {
        let Some((_, value)) = self.0.iter().find(|entry|
            entry.0.as_deref() == Some(package)) else { return i64::MAX; };
        if value.next_launch < native_system_time::current_time_millis() {
            i64::MAX
        } else { value.next_launch }
    }

    /// Original getPackageHistory(create=true) followed by the sole field assignment.
    /// Existing XML read/write already owns nextEstimatedAppLaunchTime.
    pub fn set_estimated_launch_time(&mut self, package: &str, when: i64) {
        self.bucket(package);
        self.0.iter_mut().find(|entry| entry.0.as_deref() == Some(package))
            .expect("original package history inserted").1.next_launch = when;
    }

    /// Original setAppStandbyBucket's non-predicted, non-resetting minBucket path.
    pub fn set_min_bucket(&mut self, package: &str, bucket: i32) -> (bool, bool) {
        let previous = self.bucket(package);
        let value = &mut self.0.iter_mut()
            .find(|entry| entry.0.as_deref() == Some(package)).expect("package history").1;
        value.bucket = bucket;
        value.reason = 0x0100;
        (previous >= 40, previous != bucket)
    }

    /// Commits lastInformedBucket before queuing MSG3.
    pub fn should_inform(&mut self, package: &str, bucket: i32) -> bool {
        self.bucket(package);
        let value = &mut self.0.iter_mut()
            .find(|entry| entry.0.as_deref() == Some(package)).expect("package history").1;
        if value.last_informed_bucket == bucket { return false; }
        value.last_informed_bucket = bucket;
        true
    }
    fn put(&mut self, name: Option<String>, value: AppUsageHistory) -> usize {
        if let Some(index) = self.0.iter().position(|entry| entry.0 == name) {
            self.0[index].1 = value; return index;
        }
        let index = self.0.iter().position(|entry| hash(entry.0.as_deref()) > hash(name.as_deref()))
            .unwrap_or(self.0.len());
        self.0.insert(index, (name, value)); index
    }
    pub fn bucket(&mut self, package: &str) -> i32 {
        if let Some(entry) = self.0.iter().find(|entry| entry.0.as_deref() == Some(package)) {
            return entry.1.bucket;
        }
        // Original isIdle -> getPackageHistory(create=true), not a non-mutating default.
        self.put(Some(package.to_owned()), AppUsageHistory {
            last_used_elapsed: i64::from(i32::MIN), last_used_by_user: i64::from(i32::MIN),
            last_used_screen: i64::from(i32::MIN), last_predicted_time: i64::from(i32::MIN),
            bucket: 50, reason: 0x100, last_informed_bucket: -1, last_predicted_bucket: -1,
            last_job: i64::MIN, ..AppUsageHistory::default()
        });
        50
    }
    /// Original setLastJobRunTime changes only this package's elapsed-timebase job timestamp.
    pub fn set_last_job_run_time(&mut self, package: &str, elapsed_history_time: i64) {
        // Reuse getPackageHistory(create=true)'s original defaults and insertion ordering.
        self.bucket(package);
        let entry = self.0.iter_mut().find(|entry| entry.0.as_deref() == Some(package))
            .expect("original package history inserted");
        entry.1.last_job = elapsed_history_time;
    }

    /// AppIdleHistory.getAppStandbyBucket uses getPackageHistory(create=false): a missing
    /// package returns NEVER without inserting a default record into this user's history.
    pub fn existing_bucket(&self, package: Option<&str>) -> i32 {
        self.0.iter().find(|entry| entry.0.as_deref() == package)
            .map_or(50, |entry| entry.1.bucket)
    }

    /// `initializeDefaultsForSystemApps` calls reportUsage with ACTIVE, SYSTEM_UPDATE,
    /// nowElapsedRealtimeMs=0 and the system-update expiry. Preserve the existing restricted
    /// bucket's non-timeout reason, the converted elapsed-time expiry and ArrayMap insertion
    /// order; the subsequent write observes each mutation even if a later package fails.
    pub fn report_system_update(&mut self, package: &str, expiry_elapsed_realtime: i64,
        expiry_history_time: i64, elapsed_at_zero: i64) {
        const STANDBY_BUCKET_ACTIVE: i32 = 10;
        const STANDBY_BUCKET_RESTRICTED: i32 = 45;
        const REASON_MAIN_TIMEOUT: i32 = 0x0200;
        const REASON_MAIN_MASK: i32 = 0xff00;
        const SYSTEM_UPDATE_REASON: i32 = 0x0306;
        let index = self.0.iter().position(|entry| entry.0.as_deref() == Some(package))
            .unwrap_or_else(|| self.put(Some(package.to_owned()), AppUsageHistory {
                last_used_elapsed: i64::from(i32::MIN),
                last_used_by_user: i64::from(i32::MIN),
                last_used_screen: i64::from(i32::MIN),
                last_predicted_time: i64::from(i32::MIN),
                bucket: 50, reason: 0x0100,
                last_informed_bucket: -1, last_predicted_bucket: -1,
                last_job: i64::MIN, ..AppUsageHistory::default()
            }));
        let value = &mut self.0[index].1;
        if value.bucket == STANDBY_BUCKET_RESTRICTED
            && (value.reason & REASON_MAIN_MASK) != REASON_MAIN_TIMEOUT {
            // SYSTEM_UPDATE is not user usage, so it cannot undo a forced restriction.
            return;
        }
        if expiry_elapsed_realtime > 0 {
            let expiry = value.expiry.get_or_insert_with(BTreeMap::new);
            let old = expiry.get(&STANDBY_BUCKET_ACTIVE).copied().unwrap_or(0);
            expiry.insert(STANDBY_BUCKET_ACTIVE, old.max(expiry_history_time));
            expiry.retain(|_, time| *time >= elapsed_at_zero);
        }
        if value.bucket >= STANDBY_BUCKET_ACTIVE {
            value.bucket = STANDBY_BUCKET_ACTIVE;
            value.reason = SYSTEM_UPDATE_REASON;
        }
    }
    pub fn read(&mut self, path: &Path, user: i32) -> Result<()> {
        let result = self.read_inner(path);
        match result {
            // Original catch(IOException | XmlPullParserException), preserving accepted prefix.
            Err(cause) if cause.downcast_ref::<io::Error>().map_or(false, |error|
                caught_io(error) || matches!(native_xml::file_exception(error),
                    Some(native_xml::FileException::XmlPullParser))) => {
                native_log_output::error(native_log_output::SYSTEM, TAG,
                    &format!("Unable to read app idle file for user {user}: {cause}"));
                Ok(())
            }
            other => other,
        }
    }
    fn read_inner(&mut self, path: &Path) -> Result<()> {
        let input = open_atomic_read(path)?;
        let mut parser = ResolvedReader::from_utf8_input(&input)?;
        let root = loop {
            match parser.next_event()? {
                Event::Start(element) => break element,
                Event::EndDocument => return Err(io::Error::new(io::ErrorKind::InvalidData,
                    "Unable to read app idle file: no start tag").into()),
                _ => {},
            }
        };
        if root.name != "packages" { return Ok(()); }
        let version = integer(&root, "version", 0)?;
        loop {
            let element = match parser.next_event()? {
                Event::Start(element) if element.name == "package" => element,
                Event::EndDocument => return Ok(()), _ => continue,
            };
            let elapsed = required_long(&element, "elapsedIdleTime")?;
            let mut value = AppUsageHistory {
                last_used_elapsed: elapsed,
                last_used_by_user: long(&element, "lastUsedByUserElapsedTime", elapsed)?,
                last_used_screen: required_long(&element, "screenIdleTime")?,
                last_predicted_time: long(&element, "lastPredictedTime", 0)?,
                bucket: integer(&element, "appLimitBucket", 10)?,
                last_job: long(&element, "lastJobRunTime", i64::MIN)?,
                reason: 0x100, last_predicted_bucket: -1, last_informed_bucket: -1,
                ..AppUsageHistory::default()
            };
            value.reason = hex_reason(&element, "bucketReason", value.reason,
                "Unable to read bucketing reason");
            value.restrict_attempt = long(&element, "lastRestrictionAttemptElapsedTime", 0)?;
            value.restrict_reason = hex_reason(&element, "lastRestrictionAttemptReason", 0,
                "Unable to read last restrict reason");
            value.next_launch = long(&element, "nextEstimatedAppLaunchTime", 0)?;
            let index = self.put(element.string("name"), value);
            if version >= 1 {
                // XmlUtils.nextElementWithin skips deeper descendants of unknown parent tags.
                while let Some(child) = next_within(&mut parser, element.depth)? {
                    if child.name == "expiryTimes" {
                        while let Some(item) = next_within(&mut parser, child.depth)? {
                            if item.name != "item" { continue; }
                            let bucket = integer(&item, "bucket", -1)?;
                            if bucket == -1 {
                                native_log_output::error(native_log_output::SYSTEM, TAG,
                                    "Error reading the buckets expiry times");
                                continue;
                            }
                            let expiry = long(&item, "expiry", 0)?;
                            insert_expiry(&mut self.0[index].1, bucket, expiry);
                        }
                    }
                }
            } else {
                let active = long(&element, "activeTimeoutTime", 0)?;
                let working = long(&element, "workingSetTimeoutTime", 0)?;
                if active != 0 || working != 0 {
                    insert_expiry(&mut self.0[index].1, 10, active);
                    insert_expiry(&mut self.0[index].1, 20, working);
                }
            }
        }
    }

    /// Called under the original AppStandby lock, with AppIdleHistory.getElapsedTime's value.
    /// Do not substitute raw elapsedRealtime for this persisted timebase.
    pub fn write(&self, path: &Path, user: i32, elapsed_time: i64) -> Result<()> {
        let mut stream = None;
        let result = (|| -> Result<()> {
            stream = Some(start_atomic_write(path)?.0);
            let written_file = stream.as_ref().expect("startWrite assigned stream");
            #[cfg(native_services_image)]
            let mut output = native_framework::native_core_oj::native_buffered_output_stream::
                BufferedOutputStream::from_file(&written_file.0);
            #[cfg(not(native_services_image))]
            let mut output = BufferedOutput::new(written_file)?;
            let mut xml = FastXmlSerializer::utf8(&mut output)?;
            xml.start_document(Some(true))?;
            xml.set_indent_output(true);
            xml.start_tag(None, "packages")?; attr(&mut xml, "version", "1")?;
            for (name, value) in &self.0 {
                let Some(name) = name else {
                    native_log_output::warning(native_log_output::SYSTEM, TAG,
                        "Skipping App Idle write for unexpected null package"); continue;
                };
                xml.start_tag(None, "package")?; attr(&mut xml, "name", name)?;
                for (name, time) in [
                    ("elapsedIdleTime", value.last_used_elapsed),
                    ("lastUsedByUserElapsedTime", value.last_used_by_user),
                    ("screenIdleTime", value.last_used_screen),
                    ("lastPredictedTime", value.last_predicted_time),
                ] { attr(&mut xml, name, &time.to_string())?; }
                attr(&mut xml, "appLimitBucket", &value.bucket.to_string())?;
                attr(&mut xml, "bucketReason", &format!("{:x}", value.reason as u32))?;
                if value.last_job != i64::MIN { attr(&mut xml, "lastJobRunTime", &value.last_job.to_string())?; }
                if value.restrict_attempt > 0 {
                    attr(&mut xml, "lastRestrictionAttemptElapsedTime", &value.restrict_attempt.to_string())?;
                }
                attr(&mut xml, "lastRestrictionAttemptReason", &format!("{:x}", value.restrict_reason as u32))?;
                if value.next_launch > 0 { attr(&mut xml, "nextEstimatedAppLaunchTime", &value.next_launch.to_string())?; }
                if let Some(expiry) = &value.expiry {
                    xml.start_tag(None, "expiryTimes")?;
                    for (&bucket, &time) in expiry {
                        if time < elapsed_time { continue; } // Equality remains persisted.
                        xml.start_tag(None, "item")?;
                        attr(&mut xml, "bucket", &bucket.to_string())?;
                        attr(&mut xml, "expiry", &time.to_string())?;
                        xml.end_tag(None, "item")?;
                    }
                    xml.end_tag(None, "expiryTimes")?;
                }
                xml.end_tag(None, "package")?;
            }
            xml.end_tag(None, "packages")?; xml.end_document()?;
            finish_atomic_write(path, stream.as_ref().expect("startWrite assigned stream"))?;
            Ok(())
        })();
        if let Err(cause) = result {
            // The serializer's new original completion carries its actual Exception
            // fact. Existing Native stream carriers retain their original classifier.
            let caught = cause.downcast_ref::<io::Error>().map_or(false, caught_io)
                || cause.downcast_ref::<native_fast_xml_serializer::Error>().map_or(false, |error|match error{
                    native_fast_xml_serializer::Error::Io(io)=>caught_io(io),
                    #[cfg(target_os="android")]
                    native_fast_xml_serializer::Error::Original(error)=>native_throwable_sdk::is_exception(error),
                    #[cfg(not(target_os="android"))]
                    _=>false,
                });
            if caught {
                if let Some(stream) = &stream { fail_atomic_write(path, stream)?; }
                #[cfg(target_os="android")]
                if let Some(native_fast_xml_serializer::Error::Original(error))=
                    cause.downcast_ref::<native_fast_xml_serializer::Error>() {
                    // Catch retained this same canonical root through the complete log call.
                    let exception=native_throwable_sdk::borrowed_readout(error)
                        .expect("actual Exception catch has its producer readout");
                    unsafe{native_log_output::write_exception_utf16(native_log_output::SYSTEM,
                        native_log_output::ERROR,&TAG.to_utf16_vec(),
                        &format!("Error writing app idle file for user {user}").to_utf16_vec(),exception)}
                        .map_err(native_throwable_sdk::callback_failure_from_print_completion)?;
                    return Ok(());
                }
                native_log_output::error(native_log_output::SYSTEM, TAG,
                    &format!("Error writing app idle file for user {user}: {cause}"));
                return Ok(());
            }
            return Err(cause);
        }
        Ok(())
    }
}

fn next_within(parser: &mut ResolvedReader, depth: usize) -> Result<Option<Element>> {
    loop {
        match parser.next_event()? {
            Event::Start(element) if element.depth == depth + 1 => return Ok(Some(element)),
            Event::End { depth: end, .. } if end == depth => return Ok(None),
            Event::EndDocument => return Ok(None), _ => {},
        }
    }
}
fn caught_io(error: &io::Error) -> bool {
    error.kind() != io::ErrorKind::OutOfMemory && native_atomic_file::is_io_error(error)
}
fn insert_expiry(value: &mut AppUsageHistory, bucket: i32, time: i64) {
    if time != 0 { value.expiry.get_or_insert_with(BTreeMap::new).insert(bucket, time); }
}
#[derive(Debug)]
struct NumberFormat(Option<String>);
impl std::fmt::Display for NumberFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "java.lang.NumberFormatException: {:?}", self.0)
    }
}
impl std::error::Error for NumberFormat {}
fn required_long(element: &Element, name: &str) -> Result<i64> {
    let text = element.utf16(name);
    text.as_deref().and_then(i64_from_utf16)
        .ok_or_else(|| NumberFormat(element.string(name)).into())
}
fn long(element: &Element, name: &str, default: i64) -> Result<i64> {
    if element.utf16(name).is_none() { Ok(default) } else { required_long(element, name) }
}
fn integer(element: &Element, name: &str, default: i32) -> Result<i32> {
    match element.utf16(name) {
        None => Ok(default), Some(value) => i32_from_utf16(&value)
            .ok_or_else(|| NumberFormat(element.string(name)).into()),
    }
}
fn hex_reason(element: &Element, name: &str, default: i32, message: &str) -> i32 {
    let Some(value) = element.utf16(name) else { return default; };
    match i32_radix_from_utf16(&value, 16) {
        Some(value) => value,
        None => {
            native_log_wtf::wtf(native_log_output::SYSTEM, TAG, message,
                Some(&NumberFormat(element.string(name)).to_string()));
            default
        }
    }
}
fn attr(xml: &mut Utf8Serializer<'_>, name: &str, value: &str) -> Result<()> {
    Ok(xml.attribute(None, name, &value.to_utf16_vec())?)
}

// Stateless access to the existing BufferedOutputStream DSO; no copied buffering algorithm.
#[cfg(not(native_services_image))]
struct BufferedOutput(*const std::ffi::c_void);
#[cfg(not(native_services_image))]
impl BufferedOutput {
    fn new(file: &native_atomic_file::ScopedOutput) -> Result<Self> {
        let raw = unsafe { native_buffered_output_stream_abi::native_buffered_output_stream_create(file.0.as_raw(), 8192) };
        if raw.is_null() { return Err(io::Error::new(io::ErrorKind::OutOfMemory, "BufferedOutputStream allocation").into()); }
        Ok(Self(raw))
    }
}
#[cfg(not(native_services_image))]
impl Write for BufferedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = i32::try_from(bytes.len()).map_err(|_| io::Error::new(io::ErrorKind::OutOfMemory, "output array length"))?;
        native_file_output_stream_client::Error::written(unsafe {
            native_buffered_output_stream_abi::native_buffered_output_stream_write(self.0, bytes.as_ptr(), bytes.len(), 0, count)
        }).map_err(|e| e.into_io())?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        native_file_output_stream_client::Error::written(unsafe {
            native_buffered_output_stream_abi::native_buffered_output_stream_flush(self.0)
        }).map_err(|e| e.into_io())
    }
}
#[cfg(not(native_services_image))]
impl Drop for BufferedOutput {
    fn drop(&mut self) { unsafe { native_buffered_output_stream_abi::native_buffered_output_stream_release(self.0) }; }
}

#[cfg(native_services_image)]
use native_framework::{native_atomic_file, native_xml};
