// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UsageStatsDatabase's v5 CE file index and AtomicFile boundaries. The version-upgrade
//! breadcrumb transaction remains explicitly gated; normal v5 recovery, rollover
//! pruning and persistence share the original AtomicFile/index state below.
#![allow(dead_code)]

#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[cfg(target_os = "android")]
use native_framework::{native_build_version, native_log_output};

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ce_proto_v5, error, file, uncaught, Result};
use native_atomic_file::{delete_atomic_file, fail_atomic_write,
    finish_atomic_write, open_atomic_read, start_atomic_write};
use file_stream::{FileInputStream, ScopedInput};
use file_output::{FileOutputStream, ScopedOutput};
use std::collections::BTreeMap;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use once_cell::sync::Lazy;

// Original UsageStatsDatabase class field; users share one property read, not per-user state.
static SELECTION_RETENTION: Lazy<std::result::Result<i32, super::CallbackFailure>> = Lazy::new(||
    native_system_properties::get_int("ro.usagestats.chooser.retention", 14)
        .map_err(super::CallbackFailure::new));

const INTERVAL_DIRS: [&str; 4] = ["daily", "weekly", "monthly", "yearly"];
const MAX_FILES: [usize; 4] = [100, 50, 12, 10];

pub(in crate::native_usage_stats_service) struct CeDatabase {
    directory: PathBuf,
    // TimeSparseArray.put replaces an existing begin-time key; iteration is ascending.
    files: [BTreeMap<i64, PathBuf>; 4],
    pub mappings: ce_proto_v5::PackageTokens,
    pub first_update: bool,
    pub new_update: bool,
    pub upgrade_performed: bool,
}

impl CeDatabase {
    /// `obfuscateCurrentStats` visits daily→weekly→monthly→yearly before writing mappings.
    /// Package stats are obfuscated before event strings for each interval. Removed-package
    /// timestamps remain a separate callback boundary before that producer can populate them.
    pub fn obfuscate_current_stats(&mut self,
        current: &mut [ce_proto_v5::IntervalPackages; 4]) {
        for stats in current {
            stats.obfuscate_raw_packages(&mut self.mappings);
            stats.obfuscate_pending_events(&mut self.mappings);
        }
    }

    pub fn new(directory: PathBuf) -> Result<Self> {
        SELECTION_RETENTION.as_ref().map_err(Clone::clone)?;
        Ok(Self {
            directory,
            files: std::array::from_fn(|_| BTreeMap::new()),
            mappings: ce_proto_v5::PackageTokens::new(),
            first_update: true,
            new_update: true,
            upgrade_performed: false,
        })
    }

    /// Original `UsageStatsDatabase.init` ordering after the caller's mappings read. No
    /// initialized database escapes if version migration or index recovery fails.
    pub fn init_v5(&mut self, now: i64) -> Result<()> {
        self.ensure_interval_dirs()?;
        self.check_version_and_build()?;
        self.index_v5_files(now)
    }

    /// `readMappingsLocked` happens before Database.init. A caught corrupt mapping logs and
    /// returns with the partial token map; only a successful parse rebuilds the inverse map,
    /// where an empty token-string list can throw as in the original implementation.
    pub fn read_mappings(&mut self) -> Result<()> {
        let path = self.directory.join("mappings");
        // The original first checks the plain `mPackageMappingsFile.exists()`. An orphaned
        // `.bak` alone does not enter AtomicFile.openRead and therefore is not restored here.
        if !file(&path)?.exists().map_err(io::Error::from)? {
            return Ok(());
        }
        let read = (|| -> Result<()> {
            let mut input = open_atomic_read(&path)?;
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes)?;
            ce_proto_v5::read_mappings(&bytes, &mut self.mappings)?;
            input.close().map_err(|cause| cause.into_io())?;
            Ok(())
        })();
        if let Err(cause) = read {
            if uncaught(cause.as_ref()) {
                return Err(cause);
            }
            error(format!(
                "Failed to read the obfuscated packages mapping file: {cause}"
            ));
            return Ok(());
        }
        // This is outside the catch: on a parse or close failure the partially populated
        // forward map survives, but the inverse is never reconstructed.
        self.mappings.finish_mappings_read()
    }

    /// The mapping write starts AtomicFile before the Java catch, writes the complete
    /// token table in SparseArray order, and either finishes or fails that same output.
    /// A caught Exception logs and leaves the old base file; Allocation still propagates.
    pub fn write_mappings(&self) -> Result<()> {
        let path = self.directory.join("mappings");
        let (mut output, _) = start_atomic_write(&path)?;
        let write = (|| -> Result<()> {
            let bytes = ce_proto_v5::write_mappings(&self.mappings)?;
            output.write_all(&bytes)?;
            finish_atomic_write(&path, &output)?;
            Ok(())
        })();
        if let Err(cause) = &write {
            if !uncaught(cause.as_ref()) {
                error("Unable to write obfuscated data to proto.".to_owned());
            }
            fail_atomic_write(&path, &output)?;
        }
        if write.as_ref().err().map_or(false, |cause| uncaught(cause.as_ref())) {
            write?;
        }
        Ok(())
    }

    /// The first operation of `UsageStatsDatabase.init`, before reading its version file or
    /// resuming a breadcrumb migration. `mkdirs == false` is allowed only if the directory
    /// exists after the call, exactly as in the original loop.
    pub fn ensure_interval_dirs(&self) -> Result<()> {
        for name in INTERVAL_DIRS {
            let directory = self.directory.join(name);
            let directory_file = file(&directory)?;
            let _ = directory_file.mkdirs()?;
            if !directory_file.exists().map_err(io::Error::from)? {
                let absolute = directory_file.absolute_file()?;
                let mut message: Vec<u16> = "Failed to create directory ".to_utf16_vec();
                message.extend_from_slice(absolute.as_utf16());
                return Err(native_framework::native_throwable_sdk::illegal_state_message(Some(&message)).into());
            }
        }
        Ok(())
    }

    /// The `version` file is a plain FileReader/FileWriter file, not AtomicFile. This runs
    /// between the four `mkdirs` calls and `indexFilesLocked`. An interrupted breadcrumb is
    /// never ignored or cleared; its v2-v4 replay remains an explicit gate until its writer is
    /// paired, so an existing user's data cannot be mistaken for first-boot empty data.
    pub fn check_version_and_build(&mut self) -> Result<()> {
        let fingerprint = native_build_version::usage_stats_build_fingerprint()
            .map_err(|cause| io::Error::new(io::ErrorKind::Other, cause))?;
        self.first_update = true;
        self.new_update = true;
        let version_path = self.directory.join("version");
        let version = match read_version_file(&version_path, |previous| {
            if previous.is_some() { self.first_update = false; }
            if previous.as_deref() == Some(fingerprint.as_str()) { self.new_update = false; }
        }) {
            Ok(version) => version,
            Err(cause) if caught_version_read(cause.as_ref()) => 0,
            Err(cause) => return Err(cause),
        };

        let breadcrumb = self.directory.join("breadcrumb");
        if file(&breadcrumb)?.exists().map_err(io::Error::from)? {
            // AOSP replays the previous version's backup into v5, then deletes the breadcrumb.
            // Failing visibly here prevents the destructive version=0 fallback from erasing an
            // interrupted migration's interval files.
            return Err(super::unfinished(
                "UsageStatsDatabase interrupted upgrade breadcrumb replay",
            ));
        }
        if version != 5 {
            if version < 2 {
                for name in INTERVAL_DIRS {
                    let directory = file(&self.directory.join(name))?;
                    if let Some(entries) = directory.list_files().map_err(io::Error::from)? {
                        for entry in entries {
                            let _ = entry.delete().map_err(io::Error::from)?;
                        }
                    }
                }
            } else {
                // v2/v3 XML and v4 Proto require the original backup+breadcrumb transaction.
                // No fresh v5 index is published while that replay is incomplete.
                return Err(super::unfinished(
                    "UsageStatsDatabase v2-v4 backup upgrade to v5",
                ));
            }
        }

        if version != 5 || self.new_update {
            if let Err(cause) = write_version_file(&version_path, &fingerprint) {
                return if super::ce_migration::is_io_error(cause.as_ref()) {
                    error("Failed to write new version".to_owned());
                    Err(super::ce_migration::runtime_cause(cause))
                } else { Err(cause) };
            }
        }
        let backups = self.directory.join("backups");
        if file(&backups)?.exists().map_err(io::Error::from)? {
            // KEEP_BACKUP_DIR=false; recursive deletion must use the original File tree owner.
            // Do not report `mUpgradePerformed` before that release path is implemented.
            return Err(super::unfinished(
                "UsageStatsDatabase completed backup directory cleanup",
            ));
        }
        Ok(())
    }

    /// Index only after version/build migration is complete. This method preserves the original
    /// File.listFiles materialization, TimeSparseArray replacement, oldest-file retention cap,
    /// then future-file deletion order. It is not a shortcut around checkVersionAndBuildLocked.
    pub fn index_v5_files(&mut self, now: i64) -> Result<()> {
        self.reindex_files()?;
        for indexed in &mut self.files {
            // Original init uses closestIndexOnOrAfter(now), deletes all future/equal files,
            // and only afterwards removes their TimeSparseArray entries.
            let future = indexed
                .range(now..)
                .map(|(&begin, path)| (begin, path.clone()))
                .collect::<Vec<_>>();
            for (_, path) in &future {
                delete_atomic_file(path)?;
            }
            for (begin, _) in future {
                indexed.remove(&begin);
            }
        }
        Ok(())
    }

    /// Time-change recovery calls only `indexFilesLocked` after rename/delete. It must not
    /// repeat `init`'s future-file pruning, including when the wall clock moved backwards.
    fn reindex_files(&mut self) -> Result<()> {
        for (interval, name) in INTERVAL_DIRS.iter().enumerate() {
            let directory = self.directory.join(name);
            let directory_file = file(&directory)?;
            let mut indexed = BTreeMap::new();
            if let Some(entries) = directory_file.list_files().map_err(io::Error::from)? {
                for entry in entries {
                    let filename = entry.name();
                    if filename.ends_with(&[b'.' as u16, b'b' as u16, b'a' as u16, b'k' as u16]) {
                        continue;
                    }
                    let Some(begin) = parse_begin_time(filename) else {
                        error(format!("failed to index file: {:?}", filename));
                        continue;
                    };
                    let Ok(name) = String::from_utf16(filename) else {
                        error(format!("failed to index non-Unicode file: {:?}", filename));
                        continue;
                    };
                    indexed.insert(begin, directory.join(name));
                }
            }
            while indexed.len() > MAX_FILES[interval] {
                let first = *indexed.keys().next().expect("nonempty over-cap index");
                if let Some(path) = indexed.remove(&first) {
                    delete_atomic_file(&path)?;
                }
            }
            self.files[interval] = indexed;
        }
        Ok(())
    }

    /// UsageStatsDatabase.onTimeChanged's per-index deletion/rename, followed by its plain
    /// reindex. AtomicFile.openRead first restores a legacy backup, but IOException is ignored
    /// at this specific call site. A failed rename is also ignored and the physical files are
    /// indexed as they stand; no optimistic index update is retained.
    pub fn on_time_changed(&mut self, delta: i64) -> Result<()> {
        let mut deleted = 0;
        let mut moved = 0;
        for indexed in &mut self.files {
            for (&begin, path) in indexed.iter() {
                let next = begin.wrapping_add(delta);
                if next < 0 {
                    deleted += 1;
                    delete_atomic_file(path)?;
                    continue;
                }
                if let Err(cause) = open_atomic_read(path) {
                    if !native_atomic_file::is_io_error(&cause) {
                        return Err(cause.into());
                    }
                }
                let parent = path.parent().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "interval file has no parent")
                })?;
                let suffix = if matches!(path.file_name().and_then(|name| name.to_str()),
                    Some(name) if name.ends_with("-c")) { "-c" } else { "" };
                let target = parent.join(format!("{next}{suffix}"));
                moved += 1;
                let _ = file(path)?.rename_to(&file(&target)?).map_err(io::Error::from)?;
            }
            indexed.clear();
        }
        native_log_output::info(native_log_output::SYSTEM, "UsageStatsDatabase",
            &format!("Time changed by {delta}ms. files deleted: {deleted} files moved: {moved}"));
        self.reindex_files()
    }

    /// AtomicFile.openRead restores `.bak` before reading. The original getLatestUsageStats
    /// catches a damaged latest file, logs, and returns null; it does not search older entries.
    pub fn latest_packages(
        &self,
        interval: usize,
    ) -> Result<Option<ce_proto_v5::IntervalPackages>> {
        let files = self
            .files
            .get(interval)
            .ok_or_else(|| super::unfinished(&format!("Bad interval type {interval}")))?;
        let Some((&begin, path)) = files.last_key_value() else { return Ok(None); };
        match read_interval(path, begin, &self.mappings) {
            Ok(stats) => Ok(Some(stats)),
            Err(cause) if uncaught(cause.as_ref()) => Err(cause),
            Err(cause) => {
                error(format!(
                    "Failed to read usage stats file {}: {cause}",
                    path.display()
                ));
                Ok(None)
            }
        }
    }

    /// AOSP query skips an individually corrupt interval file and retains earlier results.
    /// `None` means the TimeSparseArray range does not overlap; `Some(empty)` means the range
    /// overlaps but every file is corrupt or its decoded package list is empty.
    pub fn query_disk_packages(
        &self,
        interval: usize,
        begin: i64,
        end: i64,
    ) -> Result<Option<Vec<ce_proto_v5::IntervalPackages>>> {
        self.query_disk_stats(interval, begin, end, |stats, results| {
            results.push(stats);
            true
        })
    }

    /// Original queryUsageStats's StatCombiner can stop the disk scan before opening
    /// later files; earliest-event callers must not eagerly read those files first.
    pub fn query_disk_stats<T>(&self, interval: usize, begin: i64, end: i64,
        mut combine: impl FnMut(ce_proto_v5::IntervalPackages, &mut Vec<T>) -> bool)
        -> Result<Option<Vec<T>>> {
        if end <= begin {
            return Ok(None);
        }
        let files = self
            .files
            .get(interval)
            .ok_or_else(|| super::unfinished(&format!("Bad interval type {interval}")))?;
        let Some((&last_begin, _)) = files.range(..=end).next_back() else { return Ok(None); };
        let last_begin = if last_begin == end {
            let Some((&previous, _)) = files.range(..last_begin).next_back() else {
                return Ok(None);
            };
            previous
        } else {
            last_begin
        };
        let first_begin = files
            .range(..=begin)
            .next_back()
            .map(|(&key, _)| key)
            .or_else(|| files.keys().next().copied());
        let Some(first_begin) = first_begin else { return Ok(None); };
        let mut result = Vec::new();
        for (&file_begin, path) in files.range(first_begin..=last_begin) {
            match read_interval(path, file_begin, &self.mappings) {
                Ok(stats) if begin < stats.end_time => {
                    if !combine(stats, &mut result) { break; }
                },
                Ok(_) => {}
                Err(cause) if uncaught(cause.as_ref()) => return Err(cause),
                Err(cause) => error(format!(
                    "Failed to read usage stats file {}: {cause}",
                    path.display()
                )),
            }
        }
        Ok(Some(result))
    }

    pub fn best_fit_bucket(&self, begin: i64) -> Option<usize> {
        let mut best = None;
        let mut smallest_diff = i64::MAX;
        for interval in (0..self.files.len()).rev() {
            if let Some((&key, _)) = self.files[interval].range(..=begin).next_back() {
                // Java Math.abs(Long.MIN_VALUE) remains negative after overflow.
                let difference = key.wrapping_sub(begin).wrapping_abs();
                if difference < smallest_diff {
                    smallest_diff = difference;
                    best = Some(interval);
                }
            }
        }
        best
    }

    /// `putUsageStats` inserts its AtomicFile into the time index before attempting the
    /// write, then updates `lastTimeSaved` even if the inner write caught an Exception and
    /// kept the old base. The caller must have performed original `obfuscateData` first.
    pub fn put_obfuscated_interval(&mut self, interval: usize,
        stats: &mut ce_proto_v5::IntervalPackages) -> Result<()> {
        let directory_name = INTERVAL_DIRS.get(interval).copied().ok_or_else(||
            super::unfinished(&format!("Bad interval type {interval}")))?;
        let default_path = self.directory.join(directory_name)
            .join(stats.begin_time.to_string());
        let files = self.files.get_mut(interval).ok_or_else(||
            super::unfinished(&format!("Bad interval type {interval}")))?;
        let path = files.entry(stats.begin_time).or_insert(default_path).clone();

        write_interval(&path, stats)?;
        stats.last_time_saved = file(&path)?.last_modified().map_err(io::Error::from)?;
        Ok(())
    }

    /// Original prune visits year→month→week→day, then chooser data in interval order,
    /// and finally reindexes. UnixCalendar is fixed 365/30/7-day arithmetic, not civil dates.
    pub fn prune(&mut self, now: i64) -> Result<()> {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        for (interval, age) in [(3, 3_i64 * 365 * DAY), (2, 6 * 30 * DAY),
            (1, 4 * 7 * DAY), (0, 10 * DAY)] {
            let directory = file(&self.directory.join(INTERVAL_DIRS[interval]))?;
            if let Some(files) = directory.list_files().map_err(io::Error::from)? {
                for entry in files {
                    let begin = entry.as_utf16().rsplit(|unit| *unit == b'/' as u16).next()
                        .and_then(parse_begin_time).unwrap_or(0);
                    if begin < now.wrapping_sub(age) {
                        delete_atomic_file(&file_path(&entry)?)?;
                    }
                }
            }
        }
        let retention = *SELECTION_RETENTION.as_ref().map_err(Clone::clone)?;
        // Original addDays(-int) keeps the unary integer overflow before widening to long.
        let expiry = now.wrapping_add(i64::from(retention.wrapping_neg()).wrapping_mul(DAY));
        for name in INTERVAL_DIRS {
            let directory = file(&self.directory.join(name))?;
            if let Some(files) = directory.list_files().map_err(io::Error::from)? {
                for entry in files {
                    let begin = entry.as_utf16().rsplit(|unit| *unit == b'/' as u16).next()
                        .and_then(parse_begin_time).unwrap_or(0);
                    if begin >= expiry { continue; }
                    let prune = (|| -> Result<()> {
                        let path = file_path(&entry)?;
                        let mut stats = read_interval(&path, begin, &self.mappings)?;
                        stats.clear_chooser_counts();
                        write_interval(&path, &stats)
                    })();
                    if let Err(cause) = prune {
                        if uncaught(cause.as_ref()) { return Err(cause); }
                        log_exception("Failed to delete chooser counts from usage stats file", cause)?;
                    }
                }
            }
        }
        self.reindex_files()
    }
}

fn file_path(file: &native_file_path_client::FilePath) -> Result<PathBuf> {
    Ok(PathBuf::from(String::from_utf16(file.as_utf16())?))
}

fn log_exception(message: &str, cause: Box<dyn std::error::Error + Send + Sync>) -> Result<()> {
    let original = super::callback_failure(cause);
    let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
        .ok_or_else(|| original.clone())?;
    let tag: Vec<u16> = "UsageStatsDatabase".to_utf16_vec();
    let message: Vec<u16> = message.to_utf16_vec();
    unsafe { native_framework::native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
        &tag, &message, readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

/// One original writeLocked body shared by normal persistence and chooser pruning.
fn write_interval(path: &Path, stats: &ce_proto_v5::IntervalPackages) -> Result<()> {
    // startWrite is outside the catch; finishWrite is outside the inner serializer catch.
    let (mut output, _) = start_atomic_write(path)?;
    let serialized = (|| -> Result<()> {
        let bytes = ce_proto_v5::write_interval_packages(stats)?;
        output.write_all(&bytes)?;
        Ok(())
    })();
    let serialized = match serialized {
        Err(cause) if !uncaught(cause.as_ref()) => {
            let original = super::callback_failure(cause);
            match log_exception("Unable to write interval stats to proto.", Box::new(original.clone())) {
                Ok(()) => Err(Box::new(original) as Box<dyn std::error::Error + Send + Sync>),
                Err(cause) => Err(cause),
            }
        },
        other => other,
    };
    let write = serialized.and_then(|()| finish_atomic_write(path, &output).map_err(Into::into));
    if let Err(cause) = write {
        let caught = !uncaught(cause.as_ref());
        // finally executes even for an Error; a failWrite error has the original precedence.
        fail_atomic_write(path, &output)?;
        if !caught { return Err(cause); }
    }
    Ok(())
}

fn caught_version_read(cause: &(dyn std::error::Error + 'static)) -> bool {
    super::ce_migration::number_or_io_error(cause)
}

fn read_version_file(path: &Path, publish_build: impl FnOnce(Option<String>)) -> Result<i32> {
    let pathname = file(path)?;
    let mut input = ScopedInput(FileInputStream::open(pathname.as_utf16())?);
    let primary = (|| -> Result<i32> {
        let mut reader = BufReader::new(&mut input);
        let mut skip_lf = false;
        let first = super::ce_migration::read_line(&mut reader, &mut skip_lf)?;
        let version = native_integer::parse_int(first.as_deref())?;
        let build = super::ce_migration::read_line(&mut reader, &mut skip_lf)?;
        publish_build(build.map(|units| String::from_utf16_lossy(&units)));
        Ok(version)
    })();
    super::ce_migration::finish_resource(primary, input.close().map_err(Into::into))
}

fn write_version_file(path: &Path, fingerprint: &str) -> Result<()> {
    let pathname = file(path)?;
    let mut output = ScopedOutput(FileOutputStream::open(pathname.as_utf16(), false)?);
    let primary = (|| -> Result<()> {
        write!(output, "5\n{fingerprint}\n")?;
        output.flush()?;
        Ok(())
    })();
    super::ce_migration::finish_resource(primary, output.close().map_err(Into::into))
}

fn parse_begin_time(filename: &[u16]) -> Option<i64> {
    let prefix = filename
        .iter()
        .take_while(|&&unit| (b'0' as u16..=b'9' as u16).contains(&unit))
        .copied()
        .collect::<Vec<_>>();
    if prefix.is_empty() {
        return None;
    }
    String::from_utf16(&prefix).ok()?.parse().ok()
}

fn read_interval(path: &Path, begin: i64, tokens: &ce_proto_v5::PackageTokens)
    -> Result<ce_proto_v5::IntervalPackages> {
    let mut input = open_atomic_read(path)?;
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;
    let mut stats = ce_proto_v5::read_interval_packages(&bytes, begin)?;
    // UsageStatsDatabase.readLocked closes in finally and explicitly ignores the only
    // FileInputStream.close producer, an IOException. A successful parse is not a bad file
    // merely because this final close failed.
    let _ = input.close();
    stats.last_time_saved = file(path)?.last_modified().map_err(io::Error::from)?;
    stats.resolve_event_tokens(tokens);
    Ok(stats)
}

#[cfg(native_services_image)]
use native_framework::{native_atomic_file, native_system_properties};
