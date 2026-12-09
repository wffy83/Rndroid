// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AppOps aggregate and discrete-history persistence.
//!
//! These are owner-local value and storage types. Scheduling and locks remain in the AppOps
//! runtime crate; this module creates no thread and owns no Binder surface.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::{parse_abx_tree, parse_text_tree, Node};
use android_binary_xml::Writer;
use native_framework::native_atomic_file::{appended_path, start_atomic_write};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read};
#[cfg(target_family = "unix")]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Android 14 aggregate history persistence version.
pub const AGGREGATE_HISTORY_VERSION: i32 = 2;
/// Android 14 discrete timeline persistence version.
pub const DISCRETE_HISTORY_VERSION: i32 = 1;
/// Seven-day default discrete retention.
pub const DEFAULT_DISCRETE_HISTORY_CUTOFF_MILLIS: i64 = 7 * 24 * 60 * 60 * 1_000;
/// Thirty-day production maximum discrete retention.
pub const MAX_DISCRETE_HISTORY_CUTOFF_MILLIS: i64 = 30 * 24 * 60 * 60 * 1_000;
/// One-minute default discrete timestamp/duration quantum.
pub const DEFAULT_DISCRETE_HISTORY_QUANTIZATION_MILLIS: i64 = 60 * 1_000;
/// Android's sentinel for an event outside an attribution chain.
pub const ATTRIBUTION_CHAIN_ID_NONE: i32 = -1;
/// All API-34 AppOps self/proxy/proxied flag bits.
pub const OP_FLAGS_ALL: u32 = 0x1f;
/// `AppOpsManager.ATTRIBUTION_FLAG_ACCESSOR`.
pub const ATTRIBUTION_FLAG_ACCESSOR: u32 = 0x1;
/// `AppOpsManager.ATTRIBUTION_FLAG_RECEIVER`.
pub const ATTRIBUTION_FLAG_RECEIVER: u32 = 0x4;
/// `AppOpsManager.ATTRIBUTION_FLAG_TRUSTED`.
pub const ATTRIBUTION_FLAG_TRUSTED: u32 = 0x8;

const DISCRETE_HISTORY_FILE_SUFFIX: &str = "tl";

/// Value-level filters shared by aggregate and discrete AppOps history queries.
///
/// `filter_by_attribution_tag` is separate because Android distinguishes no attribution filter
/// from an exact filter for the null attribution tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalFilter {
    /// Exact UID, or all UIDs.
    pub uid: Option<u32>,
    /// Exact package, or all packages.
    pub package_name: Option<String>,
    /// Exact nullable attribution tag when `filter_by_attribution_tag` is true.
    pub attribution_tag: Option<String>,
    /// Whether the nullable attribution-tag value is an active filter.
    pub filter_by_attribution_tag: bool,
    /// Exact operation allowlist, or all operations.
    pub op_codes: Option<BTreeSet<u32>>,
    /// AppOps self/proxy/proxied flag mask.
    pub flags: u32,
}

impl Default for AppOpsHistoricalFilter {
    fn default() -> Self {
        Self {
            uid: None,
            package_name: None,
            attribution_tag: None,
            filter_by_attribution_tag: false,
            op_codes: None,
            flags: OP_FLAGS_ALL,
        }
    }
}

impl AppOpsHistoricalFilter {
    fn matches_container(
        &self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> bool {
        self.uid.map_or(true, |filter| filter == uid)
            && self
                .package_name
                .as_deref()
                .map_or(true, |filter| filter == package_name)
            && (!self.filter_by_attribution_tag
                || self.attribution_tag.as_deref() == attribution_tag)
            && self
                .op_codes
                .as_ref()
                .map_or(true, |filter| filter.contains(&op_code))
    }
}

/// Visible proxy attached to a complete discrete attribution chain's receiver event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalDiscreteProxy {
    /// Proxy UID.
    pub uid: u32,
    /// Proxy package.
    pub package_name: String,
    /// Proxy attribution tag.
    pub attribution_tag: Option<String>,
}

/// AppOps state/flag key inside one timestamp-coalesced discrete access.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AppOpsHistoricalDiscreteStateKey {
    /// AppOps UID state.
    pub uid_state: i32,
    /// Exact self/proxy/proxied flag value.
    pub flags: u32,
}

/// Event value inside one timestamp-coalesced discrete access.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalDiscreteState {
    /// Quantized duration, or `-1` for a note/start count.
    pub duration_millis: i64,
    /// Last visible proxy for a complete attribution chain, if requested.
    pub proxy: Option<AppOpsHistoricalDiscreteProxy>,
}

/// Native value projection of one Android `AttributedOpEntry` in historical discrete results.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalDiscreteAccess {
    /// API-34 operation code.
    pub op_code: u32,
    /// Full Android UID.
    pub uid: u32,
    /// Verified package name.
    pub package_name: String,
    /// Nullable attribution tag.
    pub attribution_tag: Option<String>,
    /// Quantized wall-clock access time.
    pub access_time_millis: i64,
    /// State/flag events merged at the same access time like `mergeAttributedOpEntries`.
    pub states: BTreeMap<AppOpsHistoricalDiscreteStateKey, AppOpsHistoricalDiscreteState>,
}

/// One aggregate bucket. Historical counts split a multi-bit op flag into single-bit keys.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AppOpsHistoricalOpsKey {
    /// Exact API-34 operation code.
    pub op_code: u32,
    /// Full Android UID.
    pub uid: u32,
    /// Verified package name.
    pub package_name: String,
    /// Nullable attribution tag.
    pub attribution_tag: Option<String>,
    /// AppOps UID state.
    pub uid_state: i32,
    /// One AppOps flag bit.
    pub flags: u32,
}

/// Aggregate values persisted in a v2 `<st>` element.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AppOpsHistoricalMetrics {
    /// Number of accesses.
    pub access_count: i64,
    /// Number of rejections.
    pub reject_count: i64,
    /// Total access duration in milliseconds.
    pub access_duration_millis: i64,
}

/// One relative-time aggregate snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsHistoricalOps {
    begin_time_millis: i64,
    end_time_millis: i64,
    entries: BTreeMap<AppOpsHistoricalOpsKey, AppOpsHistoricalMetrics>,
}

impl AppOpsHistoricalOps {
    /// Creates an empty snapshot for one relative interval.
    pub fn new(begin_time_millis: i64, end_time_millis: i64) -> Self {
        debug_assert!(begin_time_millis <= end_time_millis);
        Self {
            begin_time_millis,
            end_time_millis,
            entries: BTreeMap::new(),
        }
    }

    /// Relative interval beginning.
    pub fn begin_time_millis(&self) -> i64 {
        self.begin_time_millis
    }

    /// Relative interval end.
    pub fn end_time_millis(&self) -> i64 {
        self.end_time_millis
    }

    /// Relative interval duration.
    pub fn duration_millis(&self) -> i64 {
        self.end_time_millis - self.begin_time_millis
    }

    /// Aggregate buckets in persistent traversal order.
    pub fn entries(&self) -> &BTreeMap<AppOpsHistoricalOpsKey, AppOpsHistoricalMetrics> {
        &self.entries
    }

    /// Whether Android treats this interval as empty.
    pub fn is_empty(&self) -> bool {
        self.begin_time_millis >= self.end_time_millis || self.entries.is_empty()
    }

    /// Replaces both relative interval endpoints.
    pub fn set_begin_and_end_time(&mut self, begin_time_millis: i64, end_time_millis: i64) {
        self.begin_time_millis = begin_time_millis;
        self.end_time_millis = end_time_millis;
    }

    /// Replaces the relative interval beginning.
    pub fn set_begin_time(&mut self, begin_time_millis: i64) {
        self.begin_time_millis = begin_time_millis;
    }

    /// Replaces the relative interval end.
    pub fn set_end_time(&mut self, end_time_millis: i64) {
        self.end_time_millis = end_time_millis;
    }

    /// Offsets both relative endpoints with Java-long wrapping behavior.
    pub fn offset_begin_and_end_time(&mut self, offset_millis: i64) {
        self.begin_time_millis = self.begin_time_millis.wrapping_add(offset_millis);
        self.end_time_millis = self.end_time_millis.wrapping_add(offset_millis);
    }

    /// Increases access count once for every set flag bit.
    #[allow(clippy::too_many_arguments)]
    pub fn increase_access_count(
        &mut self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
        increment: i64,
    ) {
        self.increase(
            op_code,
            uid,
            package_name,
            attribution_tag,
            uid_state,
            flags,
            |metrics| {
                metrics.access_count = metrics.access_count.wrapping_add(increment);
            },
        );
    }

    /// Increases rejection count once for every set flag bit.
    #[allow(clippy::too_many_arguments)]
    pub fn increase_reject_count(
        &mut self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
        increment: i64,
    ) {
        self.increase(
            op_code,
            uid,
            package_name,
            attribution_tag,
            uid_state,
            flags,
            |metrics| {
                metrics.reject_count = metrics.reject_count.wrapping_add(increment);
            },
        );
    }

    /// Increases aggregate access duration once for every set flag bit.
    #[allow(clippy::too_many_arguments)]
    pub fn increase_access_duration(
        &mut self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        flags: u32,
        increment: i64,
    ) {
        self.increase(
            op_code,
            uid,
            package_name,
            attribution_tag,
            uid_state,
            flags,
            |metrics| {
                metrics.access_duration_millis =
                    metrics.access_duration_millis.wrapping_add(increment);
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn increase(
        &mut self,
        op_code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        uid_state: i32,
        mut flags: u32,
        mut update: impl FnMut(&mut AppOpsHistoricalMetrics),
    ) {
        while flags != 0 {
            let flag = 1_u32 << flags.trailing_zeros();
            flags &= !flag;
            let metrics = self
                .entries
                .entry(AppOpsHistoricalOpsKey {
                    op_code,
                    uid,
                    package_name: package_name.to_owned(),
                    attribution_tag: attribution_tag.map(str::to_owned),
                    uid_state,
                    flags: flag,
                })
                .or_default();
            update(metrics);
        }
    }

    /// Removes one package's aggregate state from this interval.
    pub fn clear_history(&mut self, uid: u32, package_name: &str) {
        self.entries
            .retain(|key, _| key.uid != uid || key.package_name != package_name);
    }

    /// Applies the aggregate query path used while parsing persisted history.
    ///
    /// Android scales a partially intersecting persisted snapshot by the exact intersection
    /// fraction and applies the requested AppOps flag mask while reading each `<st>` element.
    pub fn filtered_for_disk_query(
        &self,
        filter: &AppOpsHistoricalFilter,
        begin_time_millis: i64,
        end_time_millis: i64,
    ) -> Option<Self> {
        let filtered_begin = self.begin_time_millis.max(begin_time_millis);
        let filtered_end = self.end_time_millis.min(end_time_millis);
        if filtered_begin >= filtered_end || self.duration_millis() <= 0 {
            return None;
        }
        let scale_factor = (filtered_end - filtered_begin) as f64 / self.duration_millis() as f64;
        self.filtered_with_scale(
            filter,
            filtered_begin,
            filtered_end,
            filter.flags,
            scale_factor,
        )
    }

    /// Applies `HistoricalOps.filter` to the current in-memory aggregate snapshot.
    ///
    /// API 34 passes `historyFlags` rather than the request's op flags into this path. Since this
    /// value type contains only aggregate data, that observable behavior means current-memory
    /// entries retain all AppOps flags. Its scale is the full query duration divided by the
    /// snapshot duration (capped at one), even when only one edge intersects.
    pub fn filtered_for_current_query(
        &self,
        filter: &AppOpsHistoricalFilter,
        begin_time_millis: i64,
        end_time_millis: i64,
    ) -> Option<Self> {
        let filtered_begin = self.begin_time_millis.max(begin_time_millis);
        let filtered_end = self.end_time_millis.min(end_time_millis);
        if filtered_begin >= filtered_end || self.duration_millis() <= 0 {
            return None;
        }
        let scale_factor =
            ((end_time_millis - begin_time_millis) as f64 / self.duration_millis() as f64).min(1.0);
        self.filtered_with_scale(
            filter,
            filtered_begin,
            filtered_end,
            OP_FLAGS_ALL,
            scale_factor,
        )
    }

    fn filtered_with_scale(
        &self,
        filter: &AppOpsHistoricalFilter,
        begin_time_millis: i64,
        end_time_millis: i64,
        flags_filter: u32,
        scale_factor: f64,
    ) -> Option<Self> {
        let mut entries = BTreeMap::new();
        for (key, metrics) in &self.entries {
            if !filter.matches_container(
                key.op_code,
                key.uid,
                &key.package_name,
                key.attribution_tag.as_deref(),
            ) {
                continue;
            }
            let flags = key.flags & flags_filter;
            if flags == 0 {
                continue;
            }
            entries.insert(
                AppOpsHistoricalOpsKey {
                    flags,
                    ..key.clone()
                },
                AppOpsHistoricalMetrics {
                    access_count: scale_historical_metric(metrics.access_count, scale_factor),
                    reject_count: scale_historical_metric(metrics.reject_count, scale_factor),
                    access_duration_millis: scale_historical_metric(
                        metrics.access_duration_millis,
                        scale_factor,
                    ),
                },
            );
        }
        (!entries.is_empty()).then_some(Self {
            begin_time_millis,
            end_time_millis,
            entries,
        })
    }

    /// Merges another interval and takes the union of both time ranges.
    pub fn merge(&mut self, other: AppOpsHistoricalOps) {
        self.begin_time_millis = self.begin_time_millis.min(other.begin_time_millis);
        self.end_time_millis = self.end_time_millis.max(other.end_time_millis);
        for (key, other_metrics) in other.entries {
            let metrics = self.entries.entry(key).or_default();
            metrics.access_count = metrics
                .access_count
                .wrapping_add(other_metrics.access_count);
            metrics.reject_count = metrics
                .reject_count
                .wrapping_add(other_metrics.reject_count);
            metrics.access_duration_millis = metrics
                .access_duration_millis
                .wrapping_add(other_metrics.access_duration_millis);
        }
    }

    /// Splices a fraction from the beginning, mutating this interval like `HistoricalOps`.
    pub fn splice_from_beginning(&mut self, fraction: f64) -> Option<Self> {
        self.splice(fraction, true)
    }

    /// Splices a fraction from the end, mutating this interval like `HistoricalOps`.
    pub fn splice_from_end(&mut self, fraction: f64) -> Option<Self> {
        self.splice(fraction, false)
    }

    fn splice(&mut self, fraction: f64, beginning: bool) -> Option<Self> {
        let duration = self.duration_millis();
        let removed_duration = (duration as f64 * fraction) as i64;
        let (splice_begin, splice_end) = if beginning {
            let splice_end = self.begin_time_millis.wrapping_add(removed_duration);
            let splice_begin = self.begin_time_millis;
            self.begin_time_millis = splice_end;
            (splice_begin, splice_end)
        } else {
            let splice_begin = self.end_time_millis.wrapping_sub(removed_duration);
            let splice_end = self.end_time_millis;
            self.end_time_millis = splice_begin;
            (splice_begin, splice_end)
        };

        let mut removed = BTreeMap::new();
        for (key, metrics) in &mut self.entries {
            let removed_metrics = AppOpsHistoricalMetrics {
                access_count: splice_value(&mut metrics.access_count, fraction),
                reject_count: splice_value(&mut metrics.reject_count, fraction),
                access_duration_millis: splice_value(&mut metrics.access_duration_millis, fraction),
            };
            if removed_metrics != AppOpsHistoricalMetrics::default() {
                removed.insert(key.clone(), removed_metrics);
            }
        }
        (!removed.is_empty()).then_some(Self {
            begin_time_millis: splice_begin,
            end_time_millis: splice_end,
            entries: removed,
        })
    }
}

fn splice_value(value: &mut i64, fraction: f64) -> i64 {
    let removed = ((*value as f64 * fraction) + 0.5).floor() as i64;
    if removed > 0 {
        *value = value.wrapping_sub(removed);
        removed
    } else {
        0
    }
}

fn scale_historical_metric(value: i64, scale_factor: f64) -> i64 {
    if value > 0 {
        ((value as f64 * scale_factor) + 0.5).floor() as i64
    } else {
        0
    }
}

/// AtomicDirectory-backed aggregate AppOps history authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsAggregateHistoryFiles {
    directory: PathBuf,
    base_snapshot_interval_millis: i64,
    interval_compression_multiplier: i64,
}

impl AppOpsAggregateHistoryFiles {
    /// Creates an explicit aggregate history authority.
    pub fn new(
        directory: impl Into<PathBuf>,
        base_snapshot_interval_millis: i64,
        interval_compression_multiplier: i64,
    ) -> Self {
        Self {
            directory: directory.into(),
            base_snapshot_interval_millis,
            interval_compression_multiplier,
        }
    }

    /// Resolves Android's `/data/system/appops/history` authority below a data root.
    pub fn for_data_root(
        data_root: impl AsRef<Path>,
        base_snapshot_interval_millis: i64,
        interval_compression_multiplier: i64,
    ) -> Self {
        Self::new(
            data_root.as_ref().join("system/appops/history"),
            base_snapshot_interval_millis,
            interval_compression_multiplier,
        )
    }

    /// Base directory protected by AtomicDirectory.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// AtomicDirectory backup path.
    pub fn backup_directory(&self) -> PathBuf {
        appended_path(&self.directory, "_bak")
    }

    /// Last-modified time chosen by Android's shortest-filename rule.
    pub fn last_persist_time_millis(&self) -> io::Result<i64> {
        let directory = self.start_read()?;
        let mut shortest: Option<PathBuf> = None;
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.ends_with(".xml") {
                continue;
            }
            if shortest.as_ref().map_or(true, |candidate| {
                name.len()
                    < candidate
                        .file_name()
                        .and_then(|candidate| candidate.to_str())
                        .map_or(usize::MAX, str::len)
            }) {
                shortest = Some(path);
            }
        }
        let Some(path) = shortest else {
            return Ok(0);
        };
        system_time_millis(fs::metadata(path)?.modified()?)
    }

    /// Reads all aggregate snapshots and offsets them past the in-memory base interval.
    pub fn read_history(&self) -> io::Result<Vec<AppOpsHistoricalOps>> {
        let mut history = self.read_history_raw()?;
        for ops in &mut history {
            ops.offset_begin_and_end_time(self.base_snapshot_interval_millis);
        }
        Ok(history)
    }

    /// Reads aggregate snapshots using their raw on-disk relative intervals.
    pub fn read_history_raw(&self) -> io::Result<Vec<AppOpsHistoricalOps>> {
        let directory = self.start_read()?;
        let mut names = history_file_names(&directory)?;
        let mut cumulative_overflow = 0_i64;
        let result = self
            .read_recursive(&directory, 0, &mut names, &mut cumulative_overflow)
            .map(|history| history.unwrap_or_default());
        if result.is_err() {
            self.clear();
        }
        result
    }

    /// Atomically folds new snapshots through Android's logarithmic history files.
    pub fn persist(&self, mut ops: Vec<AppOpsHistoricalOps>) -> io::Result<()> {
        let backup = self.backup_directory();
        let base = self.start_write()?;
        let result = (|| {
            let mut old_names = history_file_names(&backup)?;
            self.persist_recursive(&base, &backup, &mut ops, &mut old_names, 0)
        })();
        match result {
            Ok(()) => self.finish_write(),
            Err(error) => {
                let _ = self.fail_write();
                Err(error)
            }
        }
    }

    /// Removes both AtomicDirectory generations.
    pub fn clear(&self) {
        let _ = fs::remove_dir_all(&self.directory);
        let _ = fs::remove_dir_all(self.backup_directory());
        let _ = sync_parent(&self.directory);
    }

    /// Rewrites all aggregate files after removing one UID/package.
    pub fn clear_package(&self, uid: u32, package_name: &str) -> io::Result<()> {
        let mut history = self.read_history()?;
        for ops in &mut history {
            ops.clear_history(uid, package_name);
        }
        self.clear();
        self.persist(history)
    }

    fn interval_end(&self, exponent: u32) -> io::Result<i64> {
        let power = checked_pow_i64(self.interval_compression_multiplier, exponent)?;
        self.base_snapshot_interval_millis
            .checked_mul(power)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "history interval overflow"))
    }

    fn global_interval_begin(&self, depth: u32) -> io::Result<i64> {
        let mut sum = 0_i64;
        for exponent in 0..=depth {
            sum = sum
                .checked_add(checked_pow_i64(
                    self.interval_compression_multiplier,
                    exponent,
                )?)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "history filename overflow")
                })?;
        }
        sum.checked_mul(self.base_snapshot_interval_millis)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "history filename overflow"))
    }

    fn file_for_depth(&self, directory: &Path, depth: u32) -> io::Result<PathBuf> {
        Ok(directory.join(format!("{}.xml", self.global_interval_begin(depth)?)))
    }

    fn read_recursive(
        &self,
        directory: &Path,
        depth: u32,
        names: &mut BTreeSet<String>,
        cumulative_overflow: &mut i64,
    ) -> io::Result<Option<Vec<AppOpsHistoricalOps>>> {
        if depth > 63 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "aggregate history depth exceeds Android long range",
            ));
        }
        let current_interval_end = self.interval_end(depth + 1)?;
        let file = self.file_for_depth(directory, depth)?;
        let file_name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let has_file = names.remove(&file_name) && file.exists();
        let mut current = if has_file {
            let (mut parsed, overflow) = read_aggregate_file(&file)?;
            for ops in &mut parsed {
                ops.offset_begin_and_end_time(*cumulative_overflow);
            }
            *cumulative_overflow = cumulative_overflow.wrapping_add(overflow);
            Some(parsed)
        } else {
            None
        };

        if names.is_empty() {
            return Ok(current);
        }
        let mut older = self.read_recursive(directory, depth + 1, names, cumulative_overflow)?;
        if let Some(older) = &mut older {
            for ops in older.iter_mut() {
                ops.offset_begin_and_end_time(current_interval_end);
            }
        }
        match (&mut current, older) {
            (Some(current), Some(mut older)) => {
                current.append(&mut older);
                Ok(Some(std::mem::take(current)))
            }
            (Some(current), None) => Ok(Some(std::mem::take(current))),
            (None, older) => Ok(older),
        }
    }

    fn persist_recursive(
        &self,
        new_directory: &Path,
        old_directory: &Path,
        passed_ops: &mut Vec<AppOpsHistoricalOps>,
        old_names: &mut BTreeSet<String>,
        depth: u32,
    ) -> io::Result<()> {
        if depth > 63 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "aggregate history depth exceeds Android long range",
            ));
        }
        if passed_ops.is_empty() {
            if old_names.is_empty() {
                return Ok(());
            }
            let old_file = self.file_for_depth(old_directory, depth)?;
            let name = old_file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned();
            if old_names.remove(&name) {
                fs::hard_link(old_file, self.file_for_depth(new_directory, depth)?)?;
            }
            return self.persist_recursive(
                new_directory,
                old_directory,
                passed_ops,
                old_names,
                depth + 1,
            );
        }

        let previous_interval_end = self.interval_end(depth)?;
        let current_interval_end = self.interval_end(depth + 1)?;
        for ops in passed_ops.iter_mut() {
            ops.offset_begin_and_end_time(previous_interval_end.wrapping_neg());
        }

        let old_file = self.file_for_depth(old_directory, depth)?;
        let mut existing = if old_file.exists() {
            read_aggregate_file(&old_file)?.0
        } else {
            Vec::new()
        };
        if let Some(last) = passed_ops.last() {
            let elapsed = last.end_time_millis();
            for ops in &mut existing {
                ops.offset_begin_and_end_time(elapsed);
            }
        }

        let mut all = std::mem::take(passed_ops);
        all.append(&mut existing);
        let mut persisted = Vec::new();
        let mut overflowed = Vec::new();
        let mut interval_overflow = 0_i64;
        for mut ops in all {
            if ops.end_time_millis() <= current_interval_end {
                persisted.push(ops);
            } else if ops.begin_time_millis() < current_interval_end {
                interval_overflow = ops.end_time_millis() - current_interval_end;
                if interval_overflow > previous_interval_end {
                    let ratio = interval_overflow as f64 / ops.duration_millis() as f64;
                    if let Some(overflow) = ops.splice_from_end(ratio) {
                        overflowed.push(overflow);
                    }
                    interval_overflow = ops.end_time_millis() - current_interval_end;
                }
                persisted.push(ops);
            } else {
                overflowed.push(ops);
            }
        }

        let new_file = self.file_for_depth(new_directory, depth)?;
        if let Some(name) = new_file.file_name().and_then(|name| name.to_str()) {
            old_names.remove(name);
        }
        if !persisted.is_empty() {
            normalize_for_slot_duration(&mut persisted, previous_interval_end);
            write_aggregate_file(&new_file, &persisted, interval_overflow)?;
        }
        self.persist_recursive(
            new_directory,
            old_directory,
            &mut overflowed,
            old_names,
            depth + 1,
        )
    }

    fn start_read(&self) -> io::Result<PathBuf> {
        restore_atomic_directory(&self.directory)?;
        ensure_directory(&self.directory)?;
        Ok(self.directory.clone())
    }

    fn start_write(&self) -> io::Result<PathBuf> {
        let backup = self.backup_directory();
        if self.directory.exists() {
            if backup.exists() {
                fs::remove_dir_all(&backup)?;
            }
            fs::rename(&self.directory, &backup)?;
            sync_parent(&self.directory)?;
        }
        ensure_directory(&self.directory)?;
        Ok(self.directory.clone())
    }

    fn finish_write(&self) -> io::Result<()> {
        sync_directory(&self.directory)?;
        sync_parent(&self.directory)?;
        let backup = self.backup_directory();
        if backup.exists() {
            fs::remove_dir_all(backup)?;
            sync_parent(&self.directory)?;
        }
        Ok(())
    }

    fn fail_write(&self) -> io::Result<()> {
        restore_atomic_directory(&self.directory)
    }
}

fn normalize_for_slot_duration(ops: &mut Vec<AppOpsHistoricalOps>, slot_duration: i64) {
    let mut processed_index = ops.len();
    while processed_index > 0 {
        processed_index -= 1;
        let slot_begin = ops[processed_index]
            .end_time_millis()
            .saturating_sub(slot_duration)
            .max(0);
        let mut candidate_index = processed_index;
        while candidate_index > 0 {
            candidate_index -= 1;
            let intersection = ops[candidate_index].end_time_millis()
                - slot_begin.min(ops[processed_index].begin_time_millis());
            if intersection <= 0 {
                break;
            }
            let duration = ops[candidate_index].duration_millis();
            let ratio = intersection as f64 / duration as f64;
            if ratio >= 1.0 {
                let candidate = ops.remove(candidate_index);
                processed_index -= 1;
                ops[processed_index].merge(candidate);
            } else {
                let splice = ops[candidate_index].splice_from_end(ratio);
                if let Some(splice) = splice {
                    ops[processed_index].merge(splice);
                }
                if ops[candidate_index].is_empty() {
                    ops.remove(candidate_index);
                    processed_index -= 1;
                }
            }
        }
    }
}

fn write_aggregate_file(
    path: &Path,
    all_ops: &[AppOpsHistoricalOps],
    interval_overflow_millis: i64,
) -> io::Result<()> {
    let mut output = File::create(path)?;
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    writer.start_tag("history")?;
    writer.attribute_int("ver", AGGREGATE_HISTORY_VERSION)?;
    if interval_overflow_millis != 0 {
        writer.attribute_long("ov", interval_overflow_millis)?;
    }
    for ops in all_ops {
        writer.start_tag("ops")?;
        writer.attribute_long("beg", ops.begin_time_millis())?;
        writer.attribute_long("end", ops.end_time_millis())?;
        write_aggregate_entries(&mut writer, ops.entries())?;
        writer.end_tag("ops")?;
    }
    writer.end_tag("history")?;
    writer.end_document()?;
    drop(writer);
    output.sync_all()
}

fn write_aggregate_entries<W: io::Write>(
    writer: &mut Writer<W>,
    entries: &BTreeMap<AppOpsHistoricalOpsKey, AppOpsHistoricalMetrics>,
) -> io::Result<()> {
    let mut uids =
        BTreeMap::<u32, BTreeMap<String, BTreeMap<Option<String>, BTreeMap<u32, Vec<_>>>>>::new();
    for (key, metrics) in entries {
        if metrics.access_count <= 0
            && metrics.reject_count <= 0
            && metrics.access_duration_millis <= 0
        {
            continue;
        }
        uids.entry(key.uid)
            .or_default()
            .entry(key.package_name.clone())
            .or_default()
            .entry(key.attribution_tag.clone())
            .or_default()
            .entry(key.op_code)
            .or_default()
            .push((key, metrics));
    }
    for (uid, packages) in uids {
        writer.start_tag("uid")?;
        writer.attribute_int("na", checked_i32(uid, "history UID")?)?;
        for (package_name, attributions) in packages {
            writer.start_tag("pkg")?;
            writer.attribute_string("na", &package_name)?;
            for (attribution_tag, operations) in attributions {
                writer.start_tag("ftr")?;
                if let Some(attribution_tag) = attribution_tag {
                    writer.attribute_string("na", &attribution_tag)?;
                }
                for (op_code, states) in operations {
                    writer.start_tag("op")?;
                    writer.attribute_int("na", checked_i32(op_code, "history op")?)?;
                    for (key, metrics) in states {
                        writer.start_tag("st")?;
                        writer.attribute_long("na", persistent_key(key.uid_state, key.flags))?;
                        if metrics.access_count > 0 {
                            writer.attribute_long("ac", metrics.access_count)?;
                        }
                        if metrics.reject_count > 0 {
                            writer.attribute_long("rc", metrics.reject_count)?;
                        }
                        if metrics.access_duration_millis > 0 {
                            writer.attribute_long("du", metrics.access_duration_millis)?;
                        }
                        writer.end_tag("st")?;
                    }
                    writer.end_tag("op")?;
                }
                writer.end_tag("ftr")?;
            }
            writer.end_tag("pkg")?;
        }
        writer.end_tag("uid")?;
    }
    Ok(())
}

fn read_aggregate_file(path: &Path) -> io::Result<(Vec<AppOpsHistoricalOps>, i64)> {
    let root = read_xml_tree(path)?;
    if root.name != "history" {
        return Err(invalid_data(format!(
            "expected aggregate <history>, found <{}>",
            root.name
        )));
    }
    let version = required_i32(&root, "ver")?;
    if version < AGGREGATE_HISTORY_VERSION {
        return Err(invalid_data(format!(
            "unsupported aggregate history version {version}"
        )));
    }
    let overflow = optional_i64(&root, "ov")?.unwrap_or(0);
    let mut result = Vec::new();
    for node in root.children.iter().filter(|node| node.name == "ops") {
        let mut ops = AppOpsHistoricalOps::new(
            optional_i64(node, "beg")?.unwrap_or(0),
            optional_i64(node, "end")?.unwrap_or(0),
        );
        parse_aggregate_entries(node, &mut ops)?;
        if !ops.is_empty() {
            result.push(ops);
        }
    }
    Ok((result, overflow))
}

fn parse_aggregate_entries(node: &Node, ops: &mut AppOpsHistoricalOps) -> io::Result<()> {
    for uid_node in node.children.iter().filter(|node| node.name == "uid") {
        let uid = nonnegative(required_i32(uid_node, "na")?, "history UID")?;
        for package_node in uid_node.children.iter().filter(|node| node.name == "pkg") {
            let package_name = required_string(package_node, "na")?;
            for attribution_node in package_node
                .children
                .iter()
                .filter(|node| node.name == "ftr")
            {
                let attribution_tag = optional_string(attribution_node, "na")?;
                for op_node in attribution_node
                    .children
                    .iter()
                    .filter(|node| node.name == "op")
                {
                    let op_code = nonnegative(required_i32(op_node, "na")?, "history op")?;
                    for state_node in op_node.children.iter().filter(|node| node.name == "st") {
                        let key = required_i64(state_node, "na")?;
                        let flags = key as u32;
                        let uid_state = (key >> 31) as i32;
                        let metrics = AppOpsHistoricalMetrics {
                            access_count: optional_i64(state_node, "ac")?.unwrap_or(0),
                            reject_count: optional_i64(state_node, "rc")?.unwrap_or(0),
                            access_duration_millis: optional_i64(state_node, "du")?.unwrap_or(0),
                        };
                        if metrics.access_count > 0
                            || metrics.reject_count > 0
                            || metrics.access_duration_millis > 0
                        {
                            ops.entries.insert(
                                AppOpsHistoricalOpsKey {
                                    op_code,
                                    uid,
                                    package_name: package_name.clone(),
                                    attribution_tag: attribution_tag.clone(),
                                    uid_state,
                                    flags,
                                },
                                metrics,
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Runtime DeviceConfig projection for discrete AppOps history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsDiscreteHistoryConfig {
    /// Retention window.
    pub cutoff_millis: i64,
    /// Timestamp and duration quantum.
    pub quantization_millis: i64,
    /// Exact operation allowlist.
    pub op_codes: BTreeSet<u32>,
    /// Flags whose intersection makes an event eligible.
    pub flags: u32,
}

impl Default for AppOpsDiscreteHistoryConfig {
    fn default() -> Self {
        Self {
            cutoff_millis: DEFAULT_DISCRETE_HISTORY_CUTOFF_MILLIS,
            quantization_millis: DEFAULT_DISCRETE_HISTORY_QUANTIZATION_MILLIS,
            op_codes: BTreeSet::from([0, 1, 26, 27, 100, 101, 120]),
            flags: 0x1 | 0x2 | 0x8,
        }
    }
}

/// Exact discrete event stored in Android's timeline files.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsDiscreteHistoryEvent {
    /// Raw wall-clock access time.
    pub note_time_millis: i64,
    /// Raw duration or `-1` for a note/start count.
    pub note_duration_millis: i64,
    /// AppOps UID state.
    pub uid_state: i32,
    /// Exact self/proxy/proxied flag value.
    pub flags: u32,
    /// Attribution-chain role flags.
    pub attribution_flags: u32,
    /// Offset attribution chain ID, or `-1`.
    pub attribution_chain_id: i32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct AppOpsDiscreteHistoryKey {
    uid: u32,
    package_name: String,
    op_code: u32,
    attribution_tag: Option<String>,
}

#[derive(Clone, Debug)]
struct AttributionChainOpEvent {
    key: AppOpsDiscreteHistoryKey,
    event: AppOpsDiscreteHistoryEvent,
}

impl AttributionChainOpEvent {
    fn matches(&self, key: &AppOpsDiscreteHistoryKey, event: &AppOpsDiscreteHistoryEvent) -> bool {
        self.key == *key
            && self.event.attribution_chain_id == event.attribution_chain_id
            && self.event.attribution_flags == event.attribution_flags
            && self.event.note_time_millis == event.note_time_millis
    }

    fn equals_except_duration(&self, other: &Self) -> bool {
        self.event.note_duration_millis != other.event.note_duration_millis
            && self.key == other.key
            && self.event.note_time_millis == other.event.note_time_millis
            && self.event.uid_state == other.event.uid_state
            && self.event.flags == other.event.flags
            && self.event.attribution_flags == other.event.attribution_flags
            && self.event.attribution_chain_id == other.event.attribution_chain_id
    }
}

#[derive(Clone, Debug)]
struct AttributionChain {
    chain: Vec<AttributionChainOpEvent>,
    exempt_packages: BTreeSet<String>,
}

impl AttributionChain {
    fn new(exempt_packages: &BTreeSet<String>) -> Self {
        Self {
            chain: Vec::new(),
            exempt_packages: exempt_packages.clone(),
        }
    }

    fn is_complete(&self) -> bool {
        !self.chain.is_empty()
            && self.chain.first().map_or(false, chain_event_is_start)
            && self.chain.last().map_or(false, chain_event_is_end)
    }

    fn is_start(&self, key: &AppOpsDiscreteHistoryKey, event: &AppOpsDiscreteHistoryEvent) -> bool {
        self.is_complete()
            && self
                .chain
                .first()
                .map_or(false, |start| start.matches(key, event))
    }

    fn last_visible(&self) -> Option<&AttributionChainOpEvent> {
        self.is_complete().then(|| {
            self.chain
                .iter()
                .skip(1)
                .rev()
                .find(|event| !self.exempt_packages.contains(&event.key.package_name))
        })?
    }

    fn add_event(&mut self, key: &AppOpsDiscreteHistoryKey, event: &AppOpsDiscreteHistoryEvent) {
        let incoming = AttributionChainOpEvent {
            key: key.clone(),
            event: event.clone(),
        };
        for item in &mut self.chain {
            if item.equals_except_duration(&incoming) {
                if incoming.event.note_duration_millis != -1 {
                    item.event = incoming.event;
                }
                return;
            }
        }

        if self.chain.is_empty() || chain_event_is_end(&incoming) {
            self.chain.push(incoming);
        } else if chain_event_is_start(&incoming) {
            self.chain.insert(0, incoming);
        } else {
            let mut insertion = self.chain.len();
            for (index, current) in self.chain.iter().enumerate() {
                if (!chain_event_is_start(current)
                    && current.event.note_time_millis > incoming.event.note_time_millis)
                    || (index == self.chain.len() - 1 && chain_event_is_end(current))
                {
                    insertion = index;
                    break;
                }
            }
            self.chain.insert(insertion, incoming);
        }
    }
}

fn chain_event_is_start(event: &AttributionChainOpEvent) -> bool {
    event.event.attribution_flags & ATTRIBUTION_FLAG_RECEIVER != 0
}

fn chain_event_is_end(event: &AttributionChainOpEvent) -> bool {
    event.event.attribution_flags & ATTRIBUTION_FLAG_ACCESSOR != 0
}

/// In-memory discrete timeline and Android chain-ID offset state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsDiscreteHistory {
    events: BTreeMap<AppOpsDiscreteHistoryKey, Vec<AppOpsDiscreteHistoryEvent>>,
    chain_id_offset: i32,
    largest_chain_id: i32,
}

impl AppOpsDiscreteHistory {
    /// Creates an empty timeline using the largest previously persisted chain ID as its offset.
    pub fn new(chain_id_offset: i32) -> Self {
        Self {
            events: BTreeMap::new(),
            chain_id_offset,
            largest_chain_id: chain_id_offset,
        }
    }

    /// Whether this timeline has no UID/package/op/tag events.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Offset inherited by the next in-memory timeline after a write.
    pub fn chain_id_offset(&self) -> i32 {
        self.chain_id_offset
    }

    /// Largest chain ID serialized at the timeline root.
    pub fn largest_chain_id(&self) -> i32 {
        self.largest_chain_id
    }

    /// Adds one event if it matches DeviceConfig and is not a quantized duplicate.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        config: &AppOpsDiscreteHistoryConfig,
        uid: u32,
        package_name: &str,
        op_code: u32,
        attribution_tag: Option<&str>,
        flags: u32,
        uid_state: i32,
        access_time_millis: i64,
        access_duration_millis: i64,
        attribution_flags: u32,
        attribution_chain_id: i32,
    ) {
        if !config.op_codes.contains(&op_code) || flags & config.flags == 0 {
            return;
        }
        let mut offset_chain_id = attribution_chain_id;
        if attribution_chain_id != ATTRIBUTION_CHAIN_ID_NONE {
            offset_chain_id = attribution_chain_id.wrapping_add(self.chain_id_offset);
            if offset_chain_id > self.largest_chain_id {
                self.largest_chain_id = offset_chain_id;
            } else if offset_chain_id < 0 {
                offset_chain_id = 0;
                self.largest_chain_id = 0;
                self.chain_id_offset = attribution_chain_id.wrapping_neg();
            }
        }
        let event = AppOpsDiscreteHistoryEvent {
            note_time_millis: access_time_millis,
            note_duration_millis: access_duration_millis,
            uid_state,
            flags,
            attribution_flags,
            attribution_chain_id: offset_chain_id,
        };
        let events = self
            .events
            .entry(AppOpsDiscreteHistoryKey {
                uid,
                package_name: package_name.to_owned(),
                op_code,
                attribution_tag: attribution_tag.map(str::to_owned),
            })
            .or_default();
        let mut insertion = events.len();
        while insertion > 0 {
            let previous = &events[insertion - 1];
            if discretize_timestamp(previous.note_time_millis, config.quantization_millis)
                < discretize_timestamp(access_time_millis, config.quantization_millis)
            {
                break;
            }
            if previous.flags == flags
                && previous.uid_state == uid_state
                && previous.attribution_flags == attribution_flags
                && previous.attribution_chain_id == offset_chain_id
            {
                if discretize_duration(access_duration_millis, config.quantization_millis)
                    != discretize_duration(
                        previous.note_duration_millis,
                        config.quantization_millis,
                    )
                {
                    break;
                }
                return;
            }
            insertion -= 1;
        }
        events.insert(insertion, event);
    }

    /// Merges another time-sorted timeline with Android's stable tie order.
    pub fn merge(&mut self, other: &Self) {
        self.largest_chain_id = self.largest_chain_id.max(other.largest_chain_id);
        for (key, other_events) in &other.events {
            let events = self.events.entry(key.clone()).or_default();
            *events = stable_event_merge(events, other_events);
        }
    }

    /// Removes one UID/package from the timeline.
    pub fn clear_package(&mut self, uid: u32, package_name: &str) {
        self.events
            .retain(|key, _| key.uid != uid || key.package_name != package_name);
    }

    /// Offsets raw event time as `DiscreteRegistry.offsetHistory` does.
    pub fn offset_history(&mut self, offset_millis: i64) {
        for events in self.events.values_mut() {
            for event in events {
                event.note_time_millis = event.note_time_millis.wrapping_sub(offset_millis);
            }
        }
    }

    /// Returns raw events for one exact attribution container.
    pub fn events_for(
        &self,
        uid: u32,
        package_name: &str,
        op_code: u32,
        attribution_tag: Option<&str>,
    ) -> &[AppOpsDiscreteHistoryEvent] {
        self.events
            .get(&AppOpsDiscreteHistoryKey {
                uid,
                package_name: package_name.to_owned(),
                op_code,
                attribution_tag: attribution_tag.map(str::to_owned),
            })
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Projects the retained timeline into API-34 discrete historical accesses.
    ///
    /// Attribution chains are assembled from the complete merged timeline before any request
    /// filter is applied. Passing `None` disables chain assembly, matching the internal raw path;
    /// an empty set still assembles chains and exposes the final non-exempt node as the proxy.
    #[allow(clippy::too_many_arguments)]
    pub fn query_accesses(
        &self,
        config: &AppOpsDiscreteHistoryConfig,
        now_millis: i64,
        begin_time_millis: i64,
        end_time_millis: i64,
        filter: &AppOpsHistoricalFilter,
        attribution_exempt_packages: Option<&BTreeSet<String>>,
    ) -> Vec<AppOpsHistoricalDiscreteAccess> {
        let chains = attribution_exempt_packages
            .map(|packages| self.create_attribution_chains(packages))
            .unwrap_or_default();
        let begin_time_millis =
            begin_time_millis.max(now_millis.wrapping_sub(config.cutoff_millis));
        let mut result: Vec<AppOpsHistoricalDiscreteAccess> = Vec::new();

        for (key, events) in &self.events {
            if !filter.matches_container(
                key.op_code,
                key.uid,
                &key.package_name,
                key.attribution_tag.as_deref(),
            ) {
                continue;
            }
            for event in events {
                let chain = chains.get(&event.attribution_chain_id);
                if event.attribution_chain_id != ATTRIBUTION_CHAIN_ID_NONE
                    && chain.map_or(false, AttributionChain::is_complete)
                    && !chain.map_or(false, |chain| chain.is_start(key, event))
                {
                    continue;
                }
                if event.flags & filter.flags == 0
                    || event
                        .note_time_millis
                        .wrapping_add(event.note_duration_millis)
                        <= begin_time_millis
                    || event.note_time_millis >= end_time_millis
                {
                    continue;
                }

                let access_time_millis =
                    discretize_timestamp(event.note_time_millis, config.quantization_millis);
                let proxy = chain
                    .filter(|chain| chain.is_start(key, event))
                    .and_then(|chain| chain.last_visible())
                    .map(|proxy| AppOpsHistoricalDiscreteProxy {
                        uid: proxy.key.uid,
                        package_name: proxy.key.package_name.clone(),
                        attribution_tag: proxy.key.attribution_tag.clone(),
                    });
                let state_key = AppOpsHistoricalDiscreteStateKey {
                    uid_state: event.uid_state,
                    flags: event.flags,
                };
                let state = AppOpsHistoricalDiscreteState {
                    duration_millis: discretize_duration(
                        event.note_duration_millis,
                        config.quantization_millis,
                    ),
                    proxy,
                };

                let access = result.last_mut().filter(|access| {
                    access.op_code == key.op_code
                        && access.uid == key.uid
                        && access.package_name == key.package_name
                        && access.attribution_tag == key.attribution_tag
                        && access.access_time_millis == access_time_millis
                });
                if let Some(access) = access {
                    merge_discrete_state(&mut access.states, state_key, state);
                } else {
                    result.push(AppOpsHistoricalDiscreteAccess {
                        op_code: key.op_code,
                        uid: key.uid,
                        package_name: key.package_name.clone(),
                        attribution_tag: key.attribution_tag.clone(),
                        access_time_millis,
                        states: BTreeMap::from([(state_key, state)]),
                    });
                }
            }
        }
        result
    }

    fn create_attribution_chains(
        &self,
        exempt_packages: &BTreeSet<String>,
    ) -> BTreeMap<i32, AttributionChain> {
        let mut chains = BTreeMap::new();
        for (key, events) in &self.events {
            for event in events {
                if event.attribution_chain_id == ATTRIBUTION_CHAIN_ID_NONE
                    || event.attribution_flags & ATTRIBUTION_FLAG_TRUSTED == 0
                {
                    continue;
                }
                chains
                    .entry(event.attribution_chain_id)
                    .or_insert_with(|| AttributionChain::new(exempt_packages))
                    .add_event(key, event);
            }
        }
        chains
    }

    fn retain_since(&mut self, begin_time_millis: i64) {
        self.events.retain(|_, events| {
            events.retain(|event| {
                event
                    .note_time_millis
                    .wrapping_add(event.note_duration_millis)
                    >= begin_time_millis
            });
            !events.is_empty()
        });
    }
}

fn merge_discrete_state(
    states: &mut BTreeMap<AppOpsHistoricalDiscreteStateKey, AppOpsHistoricalDiscreteState>,
    key: AppOpsHistoricalDiscreteStateKey,
    incoming: AppOpsHistoricalDiscreteState,
) {
    match states.get_mut(&key) {
        None => {
            states.insert(key, incoming);
        }
        Some(existing) if existing.duration_millis == -1 => {
            *existing = incoming;
        }
        Some(existing) if existing.proxy.is_none() && incoming.proxy.is_some() => {
            existing.proxy = incoming.proxy;
        }
        Some(_) => {}
    }
}

impl Default for AppOpsDiscreteHistory {
    fn default() -> Self {
        Self::new(0)
    }
}

/// AtomicFile collection under `/data/system/appops/discrete`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsDiscreteHistoryFiles {
    directory: PathBuf,
}

impl AppOpsDiscreteHistoryFiles {
    /// Creates an explicit discrete timeline authority.
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    /// Resolves Android's discrete directory below a data root.
    pub fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self::new(data_root.as_ref().join("system/appops/discrete"))
    }

    /// Timeline directory.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Ensures Android's 0771 timeline directory exists.
    pub fn initialize(&self) -> io::Result<()> {
        ensure_directory(&self.directory)
    }

    /// Reads the largest chain ID from the latest validly named file.
    pub fn largest_chain_id(&self) -> i32 {
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return 0;
        };
        let mut latest: Option<(i64, PathBuf)> = None;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(timestamp) = discrete_file_timestamp(&path) else {
                continue;
            };
            if latest
                .as_ref()
                .map_or(true, |(latest, _)| timestamp > *latest)
            {
                latest = Some((timestamp, path));
            }
        }
        latest
            .and_then(|(_, path)| read_discrete_file(&path, i64::MIN).ok())
            .map_or(0, |history| history.largest_chain_id)
    }

    /// Reads and merges retained timeline files, ignoring malformed individual files.
    pub fn read_all(
        &self,
        now_millis: i64,
        config: &AppOpsDiscreteHistoryConfig,
    ) -> AppOpsDiscreteHistory {
        let begin = now_millis.wrapping_sub(config.cutoff_millis);
        let mut result = AppOpsDiscreteHistory::default();
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return result;
        };
        let mut files = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let timestamp = discrete_file_timestamp(&path)?;
                (timestamp >= begin).then_some((timestamp, path))
            })
            .collect::<Vec<_>>();
        files.sort_by_key(|(timestamp, _)| *timestamp);
        for (_, path) in files {
            if let Ok(history) = read_discrete_file(&path, begin) {
                result.merge(&history);
            }
        }
        result
    }

    /// Prunes files whose filename timestamp falls before the retention cutoff.
    pub fn delete_old_files(&self, now_millis: i64, config: &AppOpsDiscreteHistoryConfig) {
        let begin = now_millis.wrapping_sub(config.cutoff_millis);
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if discrete_file_timestamp(&path).map_or(false, |timestamp| timestamp < begin) {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Writes one `<epochMillis>tl` AtomicFile.
    pub fn persist(&self, now_millis: i64, history: &AppOpsDiscreteHistory) -> io::Result<PathBuf> {
        self.initialize()?;
        let path = self
            .directory
            .join(format!("{now_millis}{DISCRETE_HISTORY_FILE_SUFFIX}"));
        let (mut output, _) = start_atomic_write(&path)?;
        let result = write_discrete(&mut output, history)
            .and_then(|()| native_framework::native_atomic_file::finish_atomic_write(&path, &output));
        if let Err(error) = result {
            // DiscreteRegistry catches Throwable, including a finishWrite policy failure.
            native_framework::native_atomic_file::fail_atomic_write(&path, &output)?;
            return Err(error);
        }
        Ok(path)
    }

    /// Clears all timeline files and recreates the owner directory.
    pub fn clear(&self) -> io::Result<()> {
        if self.directory.exists() {
            fs::remove_dir_all(&self.directory)?;
        }
        self.initialize()
    }

    /// Rewrites retained disk state after removing one UID/package.
    pub fn clear_package(
        &self,
        now_millis: i64,
        config: &AppOpsDiscreteHistoryConfig,
        in_memory: &AppOpsDiscreteHistory,
        uid: u32,
        package_name: &str,
    ) -> io::Result<AppOpsDiscreteHistory> {
        let mut all = in_memory.clone();
        all.merge(&self.read_all(now_millis, config));
        self.clear()?;
        all.clear_package(uid, package_name);
        self.persist(now_millis, &all)?;
        Ok(all)
    }
}

fn write_discrete(output: &mut impl io::Write, history: &AppOpsDiscreteHistory) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag("h")?;
    writer.attribute_int("v", DISCRETE_HISTORY_VERSION)?;
    writer.attribute_int("lc", history.largest_chain_id)?;
    let mut grouped =
        BTreeMap::<u32, BTreeMap<String, BTreeMap<u32, BTreeMap<Option<String>, Vec<_>>>>>::new();
    for (key, events) in &history.events {
        grouped
            .entry(key.uid)
            .or_default()
            .entry(key.package_name.clone())
            .or_default()
            .entry(key.op_code)
            .or_default()
            .insert(key.attribution_tag.clone(), events.clone());
    }
    for (uid, packages) in grouped {
        writer.start_tag("u")?;
        writer.attribute_int("ui", checked_i32(uid, "discrete UID")?)?;
        for (package_name, operations) in packages {
            writer.start_tag("p")?;
            writer.attribute_string("pn", &package_name)?;
            for (op_code, attributions) in operations {
                writer.start_tag("o")?;
                writer.attribute_int("op", checked_i32(op_code, "discrete op")?)?;
                for (attribution_tag, events) in attributions {
                    writer.start_tag("a")?;
                    if let Some(attribution_tag) = attribution_tag {
                        writer.attribute_string("at", &attribution_tag)?;
                    }
                    for event in events {
                        writer.start_tag("e")?;
                        writer.attribute_long("nt", event.note_time_millis)?;
                        if event.note_duration_millis != -1 {
                            writer.attribute_long("nd", event.note_duration_millis)?;
                        }
                        if event.attribution_flags != 0 {
                            writer.attribute_int(
                                "af",
                                i32::try_from(event.attribution_flags).map_err(|_| {
                                    invalid_data("discrete attribution flags exceed i32")
                                })?,
                            )?;
                        }
                        if event.attribution_chain_id != ATTRIBUTION_CHAIN_ID_NONE {
                            writer.attribute_int("ci", event.attribution_chain_id)?;
                        }
                        writer.attribute_int("us", event.uid_state)?;
                        writer.attribute_int(
                            "f",
                            i32::try_from(event.flags)
                                .map_err(|_| invalid_data("discrete flags exceed i32"))?,
                        )?;
                        writer.end_tag("e")?;
                    }
                    writer.end_tag("a")?;
                }
                writer.end_tag("o")?;
            }
            writer.end_tag("p")?;
        }
        writer.end_tag("u")?;
    }
    writer.end_tag("h")?;
    writer.end_document()
}

fn read_discrete_file(path: &Path, begin_time_millis: i64) -> io::Result<AppOpsDiscreteHistory> {
    let root = read_xml_tree(path)?;
    if root.name != "h" {
        return Err(invalid_data(format!(
            "expected discrete <h>, found <{}>",
            root.name
        )));
    }
    let version = required_i32(&root, "v")?;
    if version != DISCRETE_HISTORY_VERSION {
        return Err(invalid_data(format!(
            "unsupported discrete history version {version}"
        )));
    }
    let largest_chain_id = optional_i32(&root, "lc")?.unwrap_or(0);
    let mut history = AppOpsDiscreteHistory::new(0);
    history.largest_chain_id = largest_chain_id;
    for uid_node in root.children.iter().filter(|node| node.name == "u") {
        let uid = nonnegative(optional_i32(uid_node, "ui")?.unwrap_or(-1), "discrete UID")?;
        for package_node in uid_node.children.iter().filter(|node| node.name == "p") {
            let package_name = required_string(package_node, "pn")?;
            for op_node in package_node.children.iter().filter(|node| node.name == "o") {
                let op_code = nonnegative(required_i32(op_node, "op")?, "discrete op")?;
                for attribution_node in op_node.children.iter().filter(|node| node.name == "a") {
                    let attribution_tag = optional_string(attribution_node, "at")?;
                    let key = AppOpsDiscreteHistoryKey {
                        uid,
                        package_name: package_name.clone(),
                        op_code,
                        attribution_tag,
                    };
                    let events = history.events.entry(key).or_default();
                    for event_node in attribution_node
                        .children
                        .iter()
                        .filter(|node| node.name == "e")
                    {
                        let event = AppOpsDiscreteHistoryEvent {
                            note_time_millis: required_i64(event_node, "nt")?,
                            note_duration_millis: optional_i64(event_node, "nd")?.unwrap_or(-1),
                            uid_state: required_i32(event_node, "us")?,
                            flags: nonnegative(required_i32(event_node, "f")?, "discrete flags")?,
                            attribution_flags: nonnegative(
                                optional_i32(event_node, "af")?.unwrap_or(0),
                                "discrete attribution flags",
                            )?,
                            attribution_chain_id: optional_i32(event_node, "ci")?
                                .unwrap_or(ATTRIBUTION_CHAIN_ID_NONE),
                        };
                        if event
                            .note_time_millis
                            .wrapping_add(event.note_duration_millis)
                            < begin_time_millis
                        {
                            continue;
                        }
                        events.push(event);
                    }
                    native_framework::native_arrays::stable_sort_by(events, |left, right|
                        left.note_time_millis.cmp(&right.note_time_millis));
                }
            }
        }
    }
    history.retain_since(begin_time_millis);
    Ok(history)
}

fn stable_event_merge(
    first: &[AppOpsDiscreteHistoryEvent],
    second: &[AppOpsDiscreteHistoryEvent],
) -> Vec<AppOpsDiscreteHistoryEvent> {
    let mut result = Vec::with_capacity(first.len() + second.len());
    let (mut first_index, mut second_index) = (0, 0);
    while first_index < first.len() || second_index < second.len() {
        if first_index == first.len() {
            result.push(second[second_index].clone());
            second_index += 1;
        } else if second_index == second.len()
            || first[first_index].note_time_millis < second[second_index].note_time_millis
        {
            result.push(first[first_index].clone());
            first_index += 1;
        } else {
            result.push(second[second_index].clone());
            second_index += 1;
        }
    }
    result
}

/// Floors an event timestamp to the configured quantum.
pub fn discretize_timestamp(timestamp_millis: i64, quantization_millis: i64) -> i64 {
    timestamp_millis / quantization_millis * quantization_millis
}

/// Rounds a non-note duration up to the configured quantum.
pub fn discretize_duration(duration_millis: i64, quantization_millis: i64) -> i64 {
    if duration_millis == -1 {
        -1
    } else {
        duration_millis.wrapping_add(quantization_millis - 1) / quantization_millis
            * quantization_millis
    }
}

fn persistent_key(uid_state: i32, flags: u32) -> i64 {
    ((uid_state as i64) << 31) | flags as i64
}

fn checked_pow_i64(base: i64, exponent: u32) -> io::Result<i64> {
    base.checked_pow(exponent)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "history interval overflow"))
}

fn history_file_names(directory: &Path) -> io::Result<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    if !directory.exists() {
        return Ok(result);
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str() {
            result.insert(name.to_owned());
        }
    }
    Ok(result)
}

fn discrete_file_timestamp(path: &Path) -> Option<i64> {
    let name = path.file_name()?.to_str()?;
    let timestamp = name.strip_suffix(DISCRETE_HISTORY_FILE_SUFFIX)?;
    timestamp.parse().ok()
}

fn ensure_directory(path: &Path) -> io::Result<()> {
    if !path.exists() {
        fs::create_dir_all(path)?;
    }
    #[cfg(target_family = "unix")]
    fs::set_permissions(path, fs::Permissions::from_mode(0o771))?;
    Ok(())
}

fn restore_atomic_directory(base: &Path) -> io::Result<()> {
    let backup = appended_path(base, "_bak");
    if !backup.exists() {
        return Ok(());
    }
    if base.exists() {
        fs::remove_dir_all(base)?;
    }
    fs::rename(backup, base)?;
    sync_parent(base)
}

fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

fn sync_parent(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(parent) => sync_directory(parent),
        None => Ok(()),
    }
}

fn system_time_millis(time: SystemTime) -> io::Result<i64> {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .map_err(|error| invalid_data(error.to_string()))?
        .as_millis();
    i64::try_from(millis).map_err(|_| invalid_data("filesystem timestamp exceeds i64"))
}

fn read_xml_tree(path: &Path) -> io::Result<Node> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    let parsed = if bytes.starts_with(b"ABX\0") {
        parse_abx_tree(&bytes)
    } else {
        parse_text_tree(&bytes)
    };
    parsed.map_err(|error| invalid_data(error.to_string()))
}

fn required_i32(node: &Node, name: &str) -> io::Result<i32> {
    optional_i32(node, name)?.ok_or_else(|| {
        invalid_data(format!(
            "<{}> is missing integer attribute {name:?}",
            node.name
        ))
    })
}

fn optional_i32(node: &Node, name: &str) -> io::Result<Option<i32>> {
    let Some(value) = node.attributes.get(name) else {
        return Ok(None);
    };
    value.as_i32().map(Some).ok_or_else(|| {
        invalid_data(format!(
            "<{}> attribute {name:?} is not an integer",
            node.name
        ))
    })
}

fn required_i64(node: &Node, name: &str) -> io::Result<i64> {
    optional_i64(node, name)?.ok_or_else(|| {
        invalid_data(format!(
            "<{}> is missing long attribute {name:?}",
            node.name
        ))
    })
}

fn optional_i64(node: &Node, name: &str) -> io::Result<Option<i64>> {
    let Some(value) = node.attributes.get(name) else {
        return Ok(None);
    };
    value
        .as_i64()
        .map(Some)
        .ok_or_else(|| invalid_data(format!("<{}> attribute {name:?} is not a long", node.name)))
}

fn required_string(node: &Node, name: &str) -> io::Result<String> {
    optional_string(node, name)?.ok_or_else(|| {
        invalid_data(format!(
            "<{}> is missing string attribute {name:?}",
            node.name
        ))
    })
}

fn optional_string(node: &Node, name: &str) -> io::Result<Option<String>> {
    let Some(value) = node.attributes.get(name) else {
        return Ok(None);
    };
    value.as_string().map(Some).ok_or_else(|| {
        invalid_data(format!(
            "<{}> attribute {name:?} is not a string",
            node.name
        ))
    })
}

fn nonnegative(value: i32, label: &str) -> io::Result<u32> {
    u32::try_from(value).map_err(|_| invalid_data(format!("negative {label} {value}")))
}

fn checked_i32(value: u32, label: &str) -> io::Result<i32> {
    i32::try_from(value).map_err(|_| invalid_data(format!("{label} {value} exceeds i32")))
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-appops-history-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn one_snapshot(begin: i64, end: i64, count: i64) -> AppOpsHistoricalOps {
        let mut ops = AppOpsHistoricalOps::new(begin, end);
        ops.increase_access_count(26, 10_123, "pkg", Some("camera"), 200, 0x9, count);
        ops
    }

    #[allow(clippy::too_many_arguments)]
    fn record_discrete(
        history: &mut AppOpsDiscreteHistory,
        config: &AppOpsDiscreteHistoryConfig,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        time: i64,
        duration: i64,
        attribution_flags: u32,
        chain_id: i32,
    ) {
        history.record(
            config,
            uid,
            package_name,
            26,
            attribution_tag,
            0x1,
            200,
            time,
            duration,
            attribution_flags,
            chain_id,
        );
    }

    #[test]
    fn aggregate_counts_split_flags_and_v2_round_trip() {
        let root = temporary_directory("aggregate");
        let files = AppOpsAggregateHistoryFiles::for_data_root(&root, 100, 10);
        files.persist(vec![one_snapshot(100, 200, 3)]).unwrap();
        let restored = files.read_history_raw().unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].entries.len(), 2);
        assert!(fs::read_dir(files.directory())
            .unwrap()
            .any(|entry| entry.unwrap().file_name() == "100.xml"));
        let bytes = fs::read(files.directory().join("100.xml")).unwrap();
        assert!(bytes.starts_with(b"ABX\0"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn aggregate_atomic_directory_restores_backup_after_failed_generation() {
        let root = temporary_directory("atomic-directory");
        let files = AppOpsAggregateHistoryFiles::for_data_root(&root, 100, 10);
        files.persist(vec![one_snapshot(100, 200, 1)]).unwrap();
        fs::rename(files.directory(), files.backup_directory()).unwrap();
        fs::create_dir_all(files.directory()).unwrap();
        fs::write(files.directory().join("partial"), b"bad").unwrap();
        assert_eq!(files.read_history_raw().unwrap().len(), 1);
        assert!(!files.backup_directory().exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn aggregate_empty_persist_still_commits_atomic_directory_generation() {
        let root = temporary_directory("empty-atomic-directory");
        let files = AppOpsAggregateHistoryFiles::for_data_root(&root, 100, 10);
        files.persist(Vec::new()).unwrap();
        assert!(files.directory().is_dir());
        assert!(!files.backup_directory().exists());

        files.persist(vec![one_snapshot(100, 200, 1)]).unwrap();
        files.persist(Vec::new()).unwrap();
        assert_eq!(files.read_history_raw().unwrap().len(), 1);
        assert!(!files.backup_directory().exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn aggregate_query_filters_nullable_attribution_flags_and_scales_half_up() {
        let mut ops = one_snapshot(100, 200, 3);
        ops.increase_access_count(26, 10_123, "pkg", None, 200, 0x1, 9);
        let filter = AppOpsHistoricalFilter {
            uid: Some(10_123),
            package_name: Some("pkg".to_owned()),
            attribution_tag: Some("camera".to_owned()),
            filter_by_attribution_tag: true,
            op_codes: Some(BTreeSet::from([26])),
            flags: 0x1,
        };
        let queried = ops.filtered_for_disk_query(&filter, 125, 175).unwrap();
        assert_eq!(
            (queried.begin_time_millis(), queried.end_time_millis()),
            (125, 175)
        );
        assert_eq!(queried.entries().len(), 1);
        let (key, metrics) = queried.entries().first_key_value().unwrap();
        assert_eq!(key.attribution_tag.as_deref(), Some("camera"));
        assert_eq!(key.flags, 0x1);
        assert_eq!(metrics.access_count, 2);

        let null_filter = AppOpsHistoricalFilter {
            attribution_tag: None,
            filter_by_attribution_tag: true,
            ..filter
        };
        let null_queried = ops.filtered_for_disk_query(&null_filter, 100, 200).unwrap();
        assert_eq!(null_queried.entries().len(), 1);
        let (key, metrics) = null_queried.entries().first_key_value().unwrap();
        assert_eq!(key.attribution_tag, None);
        assert_eq!(metrics.access_count, 9);
    }

    #[test]
    fn current_aggregate_query_preserves_api34_flag_and_edge_scale_behavior() {
        let ops = one_snapshot(100, 200, 3);
        let filter = AppOpsHistoricalFilter {
            flags: 0x1,
            ..AppOpsHistoricalFilter::default()
        };
        let queried = ops.filtered_for_current_query(&filter, 50, 150).unwrap();
        assert_eq!(
            (queried.begin_time_millis(), queried.end_time_millis()),
            (100, 150)
        );
        assert_eq!(queried.entries().len(), 2);
        assert!(queried
            .entries()
            .values()
            .all(|metrics| metrics.access_count == 3));
    }

    #[test]
    fn discrete_deduplicates_quantized_events_and_round_trips_chain_offset() {
        let root = temporary_directory("discrete");
        let files = AppOpsDiscreteHistoryFiles::for_data_root(&root);
        files.initialize().unwrap();
        let config = AppOpsDiscreteHistoryConfig::default();
        let mut history = AppOpsDiscreteHistory::new(7);
        history.record(
            &config,
            10_123,
            "pkg",
            26,
            Some("camera"),
            0x1,
            200,
            120_001,
            -1,
            0x8,
            2,
        );
        history.record(
            &config,
            10_123,
            "pkg",
            26,
            Some("camera"),
            0x1,
            200,
            120_999,
            -1,
            0x8,
            2,
        );
        assert_eq!(
            history.events_for(10_123, "pkg", 26, Some("camera")).len(),
            1
        );
        files.persist(180_000, &history).unwrap();
        assert_eq!(files.largest_chain_id(), 9);
        let restored = files.read_all(180_000, &config);
        assert_eq!(
            restored.events_for(10_123, "pkg", 26, Some("camera")),
            history.events_for(10_123, "pkg", 26, Some("camera"))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discrete_complete_chain_collapses_to_receiver_with_last_visible_proxy() {
        let config = AppOpsDiscreteHistoryConfig {
            cutoff_millis: 10_000,
            quantization_millis: 100,
            ..AppOpsDiscreteHistoryConfig::default()
        };
        let mut history = AppOpsDiscreteHistory::default();
        record_discrete(
            &mut history,
            &config,
            100,
            "receiver",
            Some("start"),
            1_000,
            20,
            ATTRIBUTION_FLAG_TRUSTED | ATTRIBUTION_FLAG_RECEIVER,
            7,
        );
        record_discrete(
            &mut history,
            &config,
            200,
            "visible.proxy",
            Some("middle"),
            1_100,
            20,
            ATTRIBUTION_FLAG_TRUSTED,
            7,
        );
        record_discrete(
            &mut history,
            &config,
            300,
            "role.exempt",
            Some("end"),
            1_200,
            20,
            ATTRIBUTION_FLAG_TRUSTED | ATTRIBUTION_FLAG_ACCESSOR,
            7,
        );

        let exempt = BTreeSet::from(["role.exempt".to_owned()]);
        let accesses = history.query_accesses(
            &config,
            2_000,
            0,
            2_000,
            &AppOpsHistoricalFilter::default(),
            Some(&exempt),
        );
        assert_eq!(accesses.len(), 1);
        assert_eq!(accesses[0].package_name, "receiver");
        assert_eq!(accesses[0].access_time_millis, 1_000);
        let proxy = accesses[0]
            .states
            .first_key_value()
            .unwrap()
            .1
            .proxy
            .as_ref()
            .unwrap();
        assert_eq!(proxy.uid, 200);
        assert_eq!(proxy.package_name, "visible.proxy");
        assert_eq!(proxy.attribution_tag.as_deref(), Some("middle"));

        let unassembled = history.query_accesses(
            &config,
            2_000,
            0,
            2_000,
            &AppOpsHistoricalFilter::default(),
            None,
        );
        assert_eq!(unassembled.len(), 3);
        assert!(unassembled
            .iter()
            .all(|access| access.states.values().all(|state| state.proxy.is_none())));
    }

    #[test]
    fn discrete_query_quantizes_coalesces_and_prefers_completed_duration() {
        let config = AppOpsDiscreteHistoryConfig {
            cutoff_millis: 10_000,
            quantization_millis: 100,
            ..AppOpsDiscreteHistoryConfig::default()
        };
        let mut history = AppOpsDiscreteHistory::default();
        record_discrete(
            &mut history,
            &config,
            10_123,
            "pkg",
            None,
            1_001,
            -1,
            0,
            ATTRIBUTION_CHAIN_ID_NONE,
        );
        record_discrete(
            &mut history,
            &config,
            10_123,
            "pkg",
            None,
            1_001,
            25,
            0,
            ATTRIBUTION_CHAIN_ID_NONE,
        );
        record_discrete(
            &mut history,
            &config,
            10_123,
            "pkg",
            Some("other"),
            1_050,
            25,
            0,
            ATTRIBUTION_CHAIN_ID_NONE,
        );
        let filter = AppOpsHistoricalFilter {
            attribution_tag: None,
            filter_by_attribution_tag: true,
            ..AppOpsHistoricalFilter::default()
        };
        let accesses = history.query_accesses(&config, 2_000, 1_000, 2_000, &filter, None);
        assert_eq!(accesses.len(), 1);
        assert_eq!(accesses[0].attribution_tag, None);
        assert_eq!(accesses[0].access_time_millis, 1_000);
        assert_eq!(accesses[0].states.len(), 1);
        assert_eq!(
            accesses[0]
                .states
                .first_key_value()
                .unwrap()
                .1
                .duration_millis,
            100
        );
    }

    #[test]
    fn splice_uses_android_half_up_metric_rounding() {
        let mut ops = one_snapshot(0, 100, 3);
        let removed = ops.splice_from_end(0.5).unwrap();
        assert_eq!((ops.begin_time_millis(), ops.end_time_millis()), (0, 50));
        assert_eq!(
            (removed.begin_time_millis(), removed.end_time_millis()),
            (50, 100)
        );
        assert!(ops
            .entries
            .values()
            .all(|metrics| metrics.access_count == 1));
        assert!(removed
            .entries
            .values()
            .all(|metrics| metrics.access_count == 2));
    }
}
