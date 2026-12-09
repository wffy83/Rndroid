// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuUidTimeReader.java
//   Copyright (C) 2018 The Android Open Source Project

//! Complete KernelCpuUidTimeReader.java and its four nested readers.
//!
//! These are caller-serialized readers, as in AOSP. BatteryStats' original lock owns that
//! serialization. No thread, Binder identity, kernel authority or shared source is added.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_kernel_cpu_readers::{
    proc_string::{self, KernelCpuProcStringReader as Proc, Line, ProcFileIterator},
    uid_bpf::{self, BpfMapIterator, Cache, KernelCpuUidBpfMapReader as Bpf, Times},
};
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_runtime::NativeStrictMode;
use std::{
    ops::Deref,
    sync::{Arc, Mutex},
};

/// An original process singleton or an independently owned injected source.
pub enum ReaderSource<T: 'static> {
    /// T / member borrowing process owner / original shared singleton / process end.
    Shared(&'static T),
    /// T / member / injected source, shared with fixture or original consumer / last holder.
    Owned(Arc<T>),
}
impl<T> Clone for ReaderSource<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Shared(value) => Self::Shared(value),
            Self::Owned(value) => Self::Owned(value.clone()),
        }
    }
}
impl<T> From<Arc<T>> for ReaderSource<T> {
    fn from(value: Arc<T>) -> Self {
        Self::Owned(value)
    }
}
impl<T> From<&'static T> for ReaderSource<T> {
    fn from(value: &'static T) -> Self {
        Self::Shared(value)
    }
}
impl<T> Deref for ReaderSource<T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Shared(value) => value,
            Self::Owned(value) => value,
        }
    }
}
/// Clock.SYSTEM_CLOCK or the original injected elapsedRealtime callable.
pub type Clock = Arc<dyn Fn() -> Result<i64, CallbackFailure> + Send + Sync>;
/// Synchronous nullable callback; arrays retain the same mutable backing across invocations.
pub type Callback<'a, T> = Option<&'a mut dyn FnMut(i32, T) -> Result<(), CallbackFailure>>;
fn clock() -> Clock {
    Arc::new(|| Ok(native_handler_runtime::elapsed_realtime_millis() as i64))
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
fn zeros(size: i32) -> Result<Vec<i64>, CallbackFailure> {
    if size < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().encode_utf16().collect::<Vec<_>>(),
        )));
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(size as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(size as usize, 0);
    Ok(values)
}
fn array(size: i32) -> Result<Times, CallbackFailure> {
    Ok(Arc::new(Mutex::new(zeros(size)?.into_boxed_slice())))
}
fn log(tag: &str, level: i32, text: &str) -> Result<(), CallbackFailure> {
    crate::native_log_output::record_nullable(
        crate::native_log_output::SYSTEM,
        level,
        Some(&tag.encode_utf16().collect::<Vec<_>>()),
        Some(&text.encode_utf16().collect::<Vec<_>>()),
    )
    .map(|_| ())
}
fn invalid(tag: &str, line: &Line) -> Result<(), CallbackFailure> {
    malformed(
        tag,
        &format!("Invalid line: {}", String::from_utf16_lossy(&line.units())),
    )
}
fn malformed(tag: &str, text: &str) -> Result<(), CallbackFailure> {
    crate::native_log_wtf::wtf_message(crate::native_log_output::SYSTEM, tag, text)
        .map(|_| ())
        .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
}
fn get_or_insert(cache: &Cache, uid: i32, size: i32) -> Result<Times, CallbackFailure> {
    let mut cache = lock(cache);
    match cache.binary_search_by_key(&uid, |(key, _)| *key) {
        Ok(index) => Ok(cache[index].1.clone()),
        Err(index) => {
            let value = array(size)?;
            cache.insert(index, (uid, value.clone()));
            Ok(value)
        }
    }
}
/// reader / member / original shared or injected Proc source / reader end.
/// bpf_reader / member / original shared or injected BPF source / reader end.
/// clock / member / original elapsedRealtime source / reader end.
struct Common {
    tag: &'static str,
    reader: ReaderSource<Proc>,
    bpf_reader: Option<ReaderSource<Bpf>>,
    throttle: bool,
    bpf_available: bool,
    clock: Clock,
    min_time: i64,
    last_read: i64,
}
impl Common {
    fn new(
        tag: &'static str,
        reader: ReaderSource<Proc>,
        bpf: Option<ReaderSource<Bpf>>,
        throttle: bool,
        clock: Clock,
    ) -> Self {
        Self {
            tag,
            reader,
            bpf_available: bpf.is_some(),
            bpf_reader: bpf,
            throttle,
            clock,
            min_time: 1000,
            last_read: 0,
        }
    }
    // Some(None) means an unthrottled call; None means rejected. Clock and last-read are
    // separate from the sources' 500ms cache. The timestamp commits only after normal return.
    fn begin(&self, force: bool) -> Result<Option<Option<i64>>, CallbackFailure> {
        if !self.throttle {
            return Ok(Some(None));
        }
        let now = (self.clock)()?;
        Ok(
            if !force && now < self.last_read.wrapping_add(self.min_time) {
                None
            } else {
                Some(Some(now))
            },
        )
    }
    fn finish(&mut self, now: Option<i64>) {
        if let Some(now) = now {
            self.last_read = now;
        }
    }
    fn set_throttle(&mut self, min_time: i64) {
        if self.throttle && min_time >= 0 {
            self.min_time = min_time;
        }
    }
    fn remove(
        &mut self,
        start: i32,
        end: i32,
        range: bool,
        remove_local: impl FnOnce(),
    ) -> Result<(), CallbackFailure> {
        if range && end < start {
            return log(self.tag, 6, &format!("start UID {start} > end UID {end}"));
        }
        remove_local();
        if self.bpf_available {
            if let Some(bpf) = &self.bpf_reader {
                bpf.remove_uids_in_range(start, end);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ArrayKind {
    UserSys,
    Frequency,
    Cluster,
}
/// common / member / original per-reader accounting and source references / reader end.
/// buffer / member / parser scratch, including failed-parse prefixes / reader end.
/// current, delta / member and external loan / actual reusable callback arrays / last holder.
/// frequencies / member and external loan / same BPF dimension or parsed frequency array / last holder.
/// cluster_cores / member / original policy layout / reader end.
/// proc_path / member / original Files frequency header path / reader end.
/// last_times / member and (frequency) external loan / original sorted SparseArray / last holder.
/// Removed rows release this owner's hold immediately instead of delayed SparseArray
/// compaction; actual array/cache aliases still retain their storage. The Native caller
/// serializes reads, as required by this original non-thread-safe reader; callbacks borrow
/// that exclusive read and can independently retain or mutate their actual Times array.
/// Java GC's delayed reader/array retirement becomes release at the final Native owner or
/// array-loan boundary. BatteryStats holds readers through Impl retirement; retained callback
/// arrays remain independently valid. No file, callback registration or owner cycle escapes.
struct ArrayReader {
    common: Common,
    last_times: Cache,
    kind: ArrayKind,
    buffer: Vec<i64>,
    current: Times,
    delta: Times,
    frequencies: Option<Times>,
    freq_count: i32,
    errors: i32,
    all_available: bool,
    per_cluster: bool,
    cluster_cores: Vec<i32>,
    num_clusters: i32,
    proc_path: Vec<u16>,
}
impl ArrayReader {
    fn new(kind: ArrayKind, common: Common, path: &[u16]) -> Result<Self, CallbackFailure> {
        let user = matches!(kind, ArrayKind::UserSys);
        let current = array(if user { 2 } else { 0 })?;
        let delta = if user { current.clone() } else { array(0)? };
        Ok(Self {
            common,
            last_times: Arc::new(Mutex::new(Vec::new())),
            kind,
            buffer: zeros(if user { 4 } else { 0 })?,
            current,
            delta,
            frequencies: None,
            freq_count: 0,
            errors: 0,
            all_available: true,
            per_cluster: false,
            cluster_cores: Vec::new(),
            num_clusters: 0,
            proc_path: crate::native_nio_file_owner::normalized_path(path)?,
        })
    }
    fn remove(&mut self, start: i32, end: i32, range: bool) -> Result<(), CallbackFailure> {
        let last = &self.last_times;
        self.common.remove(start, end, range, || {
            lock(last).retain(|(uid, _)| *uid < start || *uid > end);
        })
    }
    fn read(
        &mut self,
        absolute: bool,
        force: bool,
        mut cb: Callback<'_, Times>,
    ) -> Result<(), CallbackFailure> {
        let Some(now) = self.common.begin(force && !absolute)? else {
            return Ok(());
        };
        self.read_impl(absolute, force, &mut cb)?;
        self.common.finish(now);
        Ok(())
    }
    fn read_impl(
        &mut self,
        absolute: bool,
        force: bool,
        cb: &mut Callback<'_, Times>,
    ) -> Result<(), CallbackFailure> {
        if self.common.bpf_available {
            let source = self
                .common
                .bpf_reader
                .clone()
                .expect("BPF availability implies source");
            let mut iter = source.open(!self.common.throttle)?;
            if self.check_bpf(iter.as_ref())? {
                let iter = iter.as_mut().expect("successful BPF precondition");
                while iter.get_next_uid(&mut self.buffer)? {
                    self.process(absolute, cb)?;
                }
                return Ok(());
            }
        }
        let source = self.common.reader.clone();
        let user_force = matches!(self.kind, ArrayKind::UserSys) && force && !absolute;
        let mut iter = source.open(!self.common.throttle || user_force)?;
        if !self.check_proc(iter.as_mut())? {
            return Ok(());
        }
        let iter = iter.as_mut().expect("successful proc precondition");
        while let Some(line) = iter.next_line() {
            let count = Line::as_longs(Some(&line), &mut self.buffer);
            if (matches!(self.kind, ArrayKind::UserSys) && count < 3)
                || (!matches!(self.kind, ArrayKind::UserSys) && count != self.buffer.len() as i32)
            {
                invalid(self.common.tag, &line)?;
                continue;
            }
            self.process(absolute, cb)?;
        }
        Ok(())
    }
    fn check_bpf(&mut self, iter: Option<&BpfMapIterator<'_>>) -> Result<bool, CallbackFailure> {
        if iter.is_none() {
            self.common.bpf_available = false;
            return Ok(false);
        }
        match self.kind {
            ArrayKind::Frequency => {
                if self.frequencies.is_some() {
                    return Ok(true);
                }
                self.common.bpf_available = self.read_freqs_bpf()?.is_some();
                Ok(self.common.bpf_available)
            }
            ArrayKind::Cluster => {
                if self.num_clusters > 0 {
                    return Ok(true);
                }
                let dimensions = self
                    .common
                    .bpf_reader
                    .as_ref()
                    .expect("BPF source")
                    .get_data_dimensions()?;
                let Some(dimensions) = dimensions else {
                    self.common.bpf_available = false;
                    return Ok(false);
                };
                let dimensions = lock(&dimensions);
                if dimensions.is_empty() {
                    self.common.bpf_available = false;
                    return Ok(false);
                }
                self.num_clusters = dimensions.len() as i32;
                // Java assigns mNumClusters and mCoresOnClusters before the rest of setup.
                self.cluster_cores = zeros(self.num_clusters)?
                    .into_iter()
                    .map(|_| 0i32)
                    .collect();
                let mut cores = 0i32;
                for (index, value) in dimensions.iter().enumerate() {
                    self.cluster_cores[index] = *value as i32;
                    cores = cores.wrapping_add(self.cluster_cores[index]);
                }
                self.buffer = zeros(cores.wrapping_add(1))?;
                self.current = array(self.num_clusters)?;
                self.delta = array(self.num_clusters)?;
                Ok(true)
            }
            ArrayKind::UserSys => Ok(false),
        }
    }
    fn check_proc(
        &mut self,
        iter: Option<&mut ProcFileIterator<'_>>,
    ) -> Result<bool, CallbackFailure> {
        let Some(iter) = iter else {
            return Ok(false);
        };
        if matches!(self.kind, ArrayKind::UserSys) {
            return Ok(true);
        }
        if !iter.has_next_line() {
            return Ok(false);
        }
        let line = iter.next_line().expect("has next line");
        match self.kind {
            ArrayKind::Frequency => {
                if self.frequencies.is_some() {
                    Ok(true)
                } else {
                    Ok(self.parse_freqs(Some(&line.units()))?.is_some())
                }
            }
            ArrayKind::Cluster => {
                if self.num_clusters > 0 {
                    return Ok(true);
                }
                let units = line.units();
                let units = trim(&units);
                if units.is_empty() {
                    log(self.common.tag, 5, "Empty uid_concurrent_policy_time")?;
                    return Ok(false);
                }
                let parts = split_space(units);
                if parts.len() % 2 != 0 {
                    malformed(
                        self.common.tag,
                        &format!(
                            "Malformed uid_concurrent_policy_time line: {}",
                            String::from_utf16_lossy(units)
                        ),
                    )?;
                    return Ok(false);
                }
                let mut clusters = vec![0i32; parts.len() / 2];
                let mut cores = 0i32;
                for (index, cluster) in clusters.iter_mut().enumerate() {
                    if !parts[index * 2].starts_with(&"policy".encode_utf16().collect::<Vec<_>>()) {
                        malformed(
                            self.common.tag,
                            &format!(
                                "Malformed uid_concurrent_policy_time line: {}",
                                String::from_utf16_lossy(units)
                            ),
                        )?;
                        return Ok(false);
                    }
                    *cluster = parse_int(parts[index * 2 + 1])?;
                    cores = cores.wrapping_add(*cluster);
                }
                self.num_clusters = clusters.len() as i32;
                self.cluster_cores = clusters;
                self.buffer = zeros(cores.wrapping_add(1))?;
                self.current = array(self.num_clusters)?;
                self.delta = array(self.num_clusters)?;
                Ok(true)
            }
            ArrayKind::UserSys => Ok(true),
        }
    }
    fn copy_current(&mut self) -> Result<(), CallbackFailure> {
        let mut current = lock(&self.current);
        match self.kind {
            ArrayKind::UserSys => {
                current[0] = self.buffer[1];
                current[1] = self.buffer[2];
            }
            ArrayKind::Frequency => {
                let factor = if self.common.bpf_available { 1 } else { 10 };
                for index in 0..self.freq_count as usize {
                    current[index] = self.buffer[index + 1].wrapping_mul(factor);
                }
            }
            ArrayKind::Cluster => {
                let factor = if self.common.bpf_available { 1.0 } else { 10.0 };
                let mut core = 1;
                for index in 0..self.num_clusters as usize {
                    let mut sum = 0.0;
                    for concurrent in 1..=self.cluster_cores[index] {
                        let value = *self.buffer.get(core).ok_or_else(|| {
                            native_throwable_sdk::array_index_out_of_bounds(core as i32)
                        })?;
                        sum += value as f64 * factor / concurrent as f64;
                        core += 1;
                    }
                    current[index] = sum as i64;
                }
            }
        }
        Ok(())
    }
    fn process(
        &mut self,
        absolute: bool,
        cb: &mut Callback<'_, Times>,
    ) -> Result<(), CallbackFailure> {
        let uid = self.buffer[0] as i32;
        if absolute {
            self.copy_current()?;
            let output = if matches!(self.kind, ArrayKind::UserSys) {
                let mut delta = lock(&self.delta);
                delta[0] = self.buffer[1];
                delta[1] = self.buffer[2];
                drop(delta);
                self.delta.clone()
            } else {
                self.current.clone()
            };
            if let Some(cb) = cb {
                cb(uid, output)?;
            } else {
                return Err(native_throwable_sdk::null_pointer_failure());
            }
            return Ok(());
        }
        let size = match self.kind {
            ArrayKind::UserSys => 2,
            ArrayKind::Frequency => self.freq_count,
            ArrayKind::Cluster => self.num_clusters,
        };
        let last = get_or_insert(&self.last_times, uid, size)?;
        self.copy_current()?;
        let mut notify = false;
        for index in 0..size as usize {
            let current = lock(&self.current)[index];
            let previous = *lock(&last)
                .get(index)
                .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
            let difference = current.wrapping_sub(previous);
            lock(&self.delta)[index] = difference;
            if difference < 0 && !matches!(self.kind, ArrayKind::UserSys) {
                let kind = if matches!(self.kind, ArrayKind::Frequency) {
                    "freq"
                } else {
                    "cluster"
                };
                log(
                    self.common.tag,
                    6,
                    &format!("Negative delta from {kind} time for uid: {uid}, delta: {difference}"),
                )?;
                return Ok(());
            }
            notify |= difference > 0;
        }
        if matches!(self.kind, ArrayKind::UserSys) {
            let delta = lock(&self.delta);
            let negative = delta[0] < 0 || delta[1] < 0;
            drop(delta);
            if negative {
                let old = lock(&last);
                let message = format!("Negative user/sys time delta for UID={uid}\nPrev times: u={} s={} Curr times: u={} s={}", old[0], old[1], self.buffer[1], self.buffer[2]);
                drop(old);
                log(self.common.tag, 6, &message)?;
            } else if notify {
                if let Some(cb) = cb {
                    cb(uid, self.delta.clone())?;
                }
            }
            // This baseline commit is AFTER callback and does not occur when callback fails.
            let mut last = lock(&last);
            last[0] = self.buffer[1];
            last[1] = self.buffer[2];
        } else if notify {
            // A caller can put an escaped callback array into the publicly returned
            // frequency map. Never lock the same physical array twice.
            if lock(&last).len() < size as usize {
                return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                    Some(
                        &"arraycopy: destination too short"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    ),
                ));
            }
            if !Arc::ptr_eq(&self.current, &last) {
                let current = lock(&self.current);
                let mut last = lock(&last);
                last[..size as usize].copy_from_slice(&current[..size as usize]);
            }
            if let Some(cb) = cb {
                cb(uid, self.delta.clone())?;
            }
        }
        Ok(())
    }
    fn read_freqs_bpf(&mut self) -> Result<Option<Times>, CallbackFailure> {
        if !self.common.bpf_available {
            return Ok(None);
        }
        let Some(bpf) = &self.common.bpf_reader else {
            return Ok(None);
        };
        self.frequencies = bpf.get_data_dimensions()?;
        let Some(frequencies) = &self.frequencies else {
            return Ok(None);
        };
        self.freq_count = lock(frequencies).len() as i32;
        self.current = array(self.freq_count)?;
        self.delta = array(self.freq_count)?;
        self.buffer = zeros(self.freq_count.wrapping_add(1))?;
        Ok(self.frequencies.clone())
    }
    fn parse_freqs(&mut self, line: Option<&[u16]>) -> Result<Option<Times>, CallbackFailure> {
        let Some(line) = line else {
            return Ok(None);
        };
        if trim(line).is_empty() {
            return Ok(None);
        }
        let parts = split_space(line);
        if parts.len() <= 1 {
            malformed(
                self.common.tag,
                &format!("Malformed freq line: {}", String::from_utf16_lossy(line)),
            )?;
            return Ok(None);
        }
        self.freq_count = parts.len() as i32 - 1;
        self.frequencies = Some(array(self.freq_count)?);
        self.current = array(self.freq_count)?;
        self.delta = array(self.freq_count)?;
        self.buffer = zeros(self.freq_count.wrapping_add(1))?;
        for index in 0..self.freq_count as usize {
            let value = native_core_oj::native_long_sdk_owner::parse_long(Some(parts[index + 1]))?;
            lock(self.frequencies.as_ref().expect("frequencies allocated"))[index] = value;
        }
        Ok(self.frequencies.clone())
    }
    fn read_freqs(
        &mut self,
        profile: &dyn CpuClusterProfile,
    ) -> Result<Option<Times>, CallbackFailure> {
        if self.frequencies.is_some() {
            return Ok(self.frequencies.clone());
        }
        if !self.all_available {
            return Ok(None);
        }
        if self.common.bpf_available {
            self.read_freqs_bpf()?;
        }
        if self.frequencies.is_none() {
            let policy = NativeStrictMode::allow_thread_disk_reads_mask();
            let path = self.proc_path.clone();
            let mut parsed = false;
            let result =
                crate::native_nio_file_owner::with_utf8_reads(&path, &mut |read| {
                    let line = first_line(read)?;
                    parsed = self.parse_freqs(line.as_deref())?.is_some();
                    Ok(())
                });
            let result = (|| match result {
                Err(error) if is_io(&error) => {
                    self.errors = self.errors.wrapping_add(1);
                    if self.errors >= 5 {
                        self.all_available = false;
                    }
                    let text = native_throwable_sdk::callback_failure_to_string(&error)?;
                    log(
                        self.common.tag,
                        6,
                        &format!(
                            "Failed to read /proc/uid_time_in_state: {}",
                            String::from_utf16_lossy(&text)
                        ),
                    )?;
                    Ok(false)
                }
                Err(error) => Err(error),
                Ok(()) => Ok(parsed),
            })();
            policy.finish().map_err(|e| e.into_callback_failure())?;
            if !result? {
                return Ok(None);
            }
        }
        let frequencies = lock(self.frequencies.as_ref().expect("frequencies read above"));
        let mut clusters = Vec::new();
        let mut found = 0usize;
        for index in 0..self.freq_count as usize {
            found += 1;
            if index + 1 == self.freq_count as usize || frequencies[index + 1] <= frequencies[index]
            {
                clusters.push(found);
                found = 0;
            }
        }
        drop(frequencies);
        let count = profile.cpu_cluster_count();
        self.per_cluster = clusters.len() == count;
        if self.per_cluster {
            for (index, size) in clusters.iter().enumerate() {
                if *size != profile.speed_steps_in_cluster(index) {
                    self.per_cluster = false;
                    break;
                }
            }
        }
        log(
            self.common.tag,
            4,
            &format!("mPerClusterTimesAvailable={}", self.per_cluster),
        )?;
        Ok(self.frequencies.clone())
    }
}
/// The two existing PowerProfile CPU queries, with no Context/resource ownership transfer.
pub trait CpuClusterProfile {
    /// PowerProfile.getNumCpuClusters: number of clusters in this profile instance.
    fn cpu_cluster_count(&self) -> usize;
    /// PowerProfile.getNumSpeedStepsInCpuCluster for a valid cluster in that instance.
    fn speed_steps_in_cluster(&self, cluster: usize) -> usize;
}
fn trim(mut units: &[u16]) -> &[u16] {
    while units.first().is_some_and(|u| *u <= 32) {
        units = &units[1..];
    }
    while units.last().is_some_and(|u| *u <= 32) {
        units = &units[..units.len() - 1];
    }
    units
}
fn split_space(units: &[u16]) -> Vec<&[u16]> {
    let mut parts: Vec<_> = units.split(|u| *u == 32).collect();
    while parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }
    parts
}
fn parse_int(units: &[u16]) -> Result<i32, CallbackFailure> {
    native_core_oj::native_integer_sdk_owner::parse_int_radix(Some(units), 10)
}
fn is_io(error: &CallbackFailure) -> bool {
    native_throwable_sdk::has_catch_membership(
        error,
        native_throwable_sdk::CatchMembership::IOException,
    )
}
fn first_line(
    read: &mut dyn FnMut(&mut [u16]) -> Result<i32, CallbackFailure>,
) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let mut line = Vec::new();
    let mut buffer = [0u16; 8192];
    loop {
        let count = read(&mut buffer)?;
        if count < 0 {
            return Ok(if line.is_empty() { None } else { Some(line) });
        }
        let count = count as usize;
        let end = buffer[..count]
            .iter()
            .position(|u| *u == 10 || *u == 13)
            .unwrap_or(count);
        line.try_reserve(end)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        line.extend_from_slice(&buffer[..end]);
        if end != count {
            return Ok(Some(line));
        }
    }
}

/// Per-UID user and system CPU times in microseconds, from uid_cputime.
///
/// inner / member / original user/sys reader's arrays and source / reader end.
/// Array callback loans escape only by an explicit Arc clone; no callback is registered.
pub struct KernelCpuUidUserSysTimeReader {
    inner: ArrayReader,
}
/// Per-UID time at each CPU frequency, reported in milliseconds.
///
/// inner / member / original frequency reader and publicly aliased map/dimensions / last holder.
pub struct KernelCpuUidFreqTimeReader {
    inner: ArrayReader,
}
/// Per-UID CPU cluster times in milliseconds, weighted by concurrent core count.
///
/// inner / member / original policy reader's layout, counters and arrays / reader end.
pub struct KernelCpuUidClusterTimeReader {
    inner: ArrayReader,
}
macro_rules! array_methods {
    () => {
        /// Read deltas subject to this reader's throttle; a null callback still updates
        /// accounting. The borrowed callback receives the reader's reusable array, so
        /// retained Times handles observe later writes unless their elements are copied.
        pub fn read_delta(&mut self, cb: Callback<'_, Times>) -> Result<(), CallbackFailure> {
            self.read_delta_forced(false, cb)
        }
        /// Read deltas, bypassing the outer throttle when force is true. User/sys also
        /// bypasses the Proc cache; frequency and cluster retain their original source
        /// cache policy. Callback ownership and array aliasing match read_delta.
        pub fn read_delta_forced(
            &mut self,
            force: bool,
            cb: Callback<'_, Times>,
        ) -> Result<(), CallbackFailure> {
            self.inner.read(false, force, cb)
        }
        /// Deliver cumulative times without changing delta baselines. The callback is
        /// borrowed only for this synchronous call; its Times handles alias the reader's
        /// reusable current-time array. User/sys also uses that array for delta callbacks.
        pub fn read_absolute(
            &mut self,
            cb: &mut dyn FnMut(i32, Times) -> Result<(), CallbackFailure>,
        ) -> Result<(), CallbackFailure> {
            self.inner.read(true, false, Some(cb))
        }
        /// Set the minimum read interval in milliseconds. Negative values and changes
        /// on a reader constructed without throttling have no effect.
        pub fn set_throttle(&mut self, time: i64) {
            self.inner.common.set_throttle(time);
        }
    };
}
impl KernelCpuUidUserSysTimeReader {
    /// Create independent accounting state using the shared Framework user/sys Proc sources
    /// and the system elapsedRealtime clock; this reader creates no thread or kernel owner.
    pub fn new(throttle: bool) -> Result<Self, CallbackFailure> {
        Self::with_clock(throttle, clock())
    }
    /// Use the shared user/sys Proc sources and retain the injected elapsedRealtime callable
    /// through reader retirement. Only this reader's baselines and throttle are independent.
    pub fn with_clock(throttle: bool, clock: Clock) -> Result<Self, CallbackFailure> {
        Self::with_source(proc_string::user_sys_time_reader().into(), throttle, clock)
    }
    /// Bind the original injectable Proc source. An owned source and clock are retained
    /// through reader retirement; a shared source remains owned by its Framework singleton.
    pub fn with_source(
        reader: ReaderSource<Proc>,
        throttle: bool,
        clock: Clock,
    ) -> Result<Self, CallbackFailure> {
        Ok(Self {
            inner: ArrayReader::new(
                ArrayKind::UserSys,
                Common::new(
                    "KernelCpuUidUserSysTimeReader",
                    reader,
                    None,
                    throttle,
                    clock,
                ),
                &[],
            )?,
        })
    }
    array_methods!();
    /// Drop this UID's baseline, then write its removal to the system-wide uid_cputime
    /// module. Only BatteryStatsImpl and its child processes should invoke this mutation.
    /// Checked IO failures are logged; logging and unchecked failures propagate unchanged.
    pub fn remove_uid(&mut self, uid: i32) -> Result<(), CallbackFailure> {
        self.inner.remove(uid, uid, false)?;
        self.remove_from_kernel(uid, uid)
    }
    /// Remove inclusive local UID baselines, then issue the system-wide uid_cputime command.
    /// Preserve AOSP's invalid-range prefix: local validation logs and returns, but this
    /// override still attempts the kernel write. Authority and errors match remove_uid.
    pub fn remove_uids_in_range(&mut self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        self.inner.remove(start, end, true)?;
        self.remove_from_kernel(start, end)
    }
    fn remove_from_kernel(&self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        log(
            self.inner.common.tag,
            3,
            &format!("Removing uids {start}-{end}"),
        )?;
        let policy = NativeStrictMode::allow_thread_disk_writes_mask();
        let result = (|| {
            use native_core_oj::native_file_output_stream::{Error, FileOutputStream};
            let failure = |error: Error| match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(original) => CallbackFailure::new(original),
            };
            let output = FileOutputStream::open(
                &"/proc/uid_cputime/remove_uid_range"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
                false,
            )
            .map_err(failure)?;
            // The complete input is two decimal i32 values and '-': at most 23 ASCII
            // bytes. Android's default UTF-8 writer buffers all of it until flush; no
            // charset conversion or generic Writer object is needed for this fixed input.
            // Perform that same one sink write at the flush slot. FOS.flush is a no-op.
            // StreamEncoder flips its buffer before a failed write, so its following
            // close does not retry these bytes; direct FOS write/close has the same IO
            // prefix. Keep the actual output owner's failures and close suppression.
            let text = format!("{start}-{end}");
            let result = output.write(text.as_bytes()).map_err(failure);
            let close = output.close().map_err(failure);
            match (result, close) {
                (result, Ok(())) => result,
                (Ok(()), Err(close)) => Err(close),
                (Err(primary), Err(close)) => {
                    Err(native_throwable_sdk::suppress_close(primary, close))
                }
            }
        })();
        let result = (|| match result {
            Err(error) if is_io(&error) => {
                let tag: Vec<u16> = self.inner.common.tag.encode_utf16().collect();
                let text: Vec<u16> =
                    format!("failed to remove uids {start} - {end} from uid_cputime module")
                        .encode_utf16()
                        .collect();
                let view =
                    native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                unsafe {
                    crate::native_log_output::write_exception_utf16(
                        crate::native_log_output::SYSTEM,
                        6,
                        &tag,
                        &text,
                        view,
                    )
                }
                .map(|_| ())
                .map_err(native_throwable_sdk::callback_failure_from_print_completion)
            }
            result => result,
        })();
        policy.finish().map_err(|e| e.into_callback_failure())?;
        result
    }
}
impl KernelCpuUidFreqTimeReader {
    /// Create independent accounting state using the shared Framework frequency Proc/BPF sources
    /// and the system elapsedRealtime clock; this reader creates no thread or kernel owner.
    pub fn new(throttle: bool) -> Result<Self, CallbackFailure> {
        Self::with_clock(throttle, clock())
    }
    /// Use the shared frequency Proc/BPF sources and retain the injected elapsedRealtime callable
    /// through reader retirement. Only this reader's baselines and throttle are independent.
    pub fn with_clock(throttle: bool, clock: Clock) -> Result<Self, CallbackFailure> {
        Self::with_sources(
            "/proc/uid_time_in_state",
            proc_string::freq_time_reader().into(),
            Some(uid_bpf::freq_time_reader().into()),
            throttle,
            clock,
        )
    }
    /// Bind injectable Proc/BPF sources and retain owned handles and the clock through
    /// reader retirement. A missing BPF source selects Proc immediately; failed BPF reads
    /// later take the original permanent Proc fallback. Shared source ownership stays put.
    pub fn with_sources(
        path: &str,
        reader: ReaderSource<Proc>,
        bpf: Option<ReaderSource<Bpf>>,
        throttle: bool,
        clock: Clock,
    ) -> Result<Self, CallbackFailure> {
        Ok(Self {
            inner: ArrayReader::new(
                ArrayKind::Frequency,
                Common::new("KernelCpuUidFreqTimeReader", reader, bpf, throttle, clock),
                &path.encode_utf16().collect::<Vec<_>>(),
            )?,
        })
    }
    array_methods!();
    /// Drop this reader's UID baseline and remove its shared BPF row if BPF remains
    /// available. Frequency BPF removal also invokes the original kernel UID removal.
    pub fn remove_uid(&mut self, uid: i32) -> Result<(), CallbackFailure> {
        self.inner.remove(uid, uid, false)
    }
    /// Remove inclusive local UID baselines, then the corresponding shared BPF rows
    /// when available. A reversed range only logs and leaves both caches unchanged.
    pub fn remove_uids_in_range(&mut self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        self.inner.remove(start, end, true)
    }
    /// Whether the last newly read frequency layout matched the supplied PowerProfile.
    pub fn per_cluster_times_available(&self) -> bool {
        self.inner.per_cluster
    }
    /// Whether frequency metadata reads remain enabled; five header IO failures disable
    /// further uncached attempts. Already cached frequencies remain independently usable.
    pub fn all_uid_times_available(&self) -> bool {
        self.inner.all_available
    }
    /// Return the actual sorted UID-to-millisecond-array cache, not a snapshot. The
    /// returned handle and its array handles independently retain their shared storage.
    pub fn get_all_uid_cpu_freq_time_ms(&self) -> Cache {
        self.inner.last_times.clone()
    }
    /// Read and cache frequencies through BPF dimensions or the Proc header, comparing
    /// newly read metadata with this borrowed PowerProfile facet. Return the same shared
    /// frequency array on later calls; unavailable data returns None and parse errors
    /// preserve their original failure and any initialized array prefix.
    pub fn read_freqs(
        &mut self,
        profile: &dyn CpuClusterProfile,
    ) -> Result<Option<Times>, CallbackFailure> {
        self.inner.read_freqs(profile)
    }
    /// Return the live BPF availability flag, including a previous permanent Proc fallback.
    pub fn is_fast_cpu_times_reader(&self) -> bool {
        self.inner.common.bpf_available
    }
}
impl KernelCpuUidClusterTimeReader {
    /// Create independent accounting state using the shared Framework cluster Proc/BPF sources
    /// and the system elapsedRealtime clock; this reader creates no thread or kernel owner.
    pub fn new(throttle: bool) -> Result<Self, CallbackFailure> {
        Self::with_clock(throttle, clock())
    }
    /// Use the shared cluster Proc/BPF sources and retain the injected elapsedRealtime callable
    /// through reader retirement. Only this reader's baselines and throttle are independent.
    pub fn with_clock(throttle: bool, clock: Clock) -> Result<Self, CallbackFailure> {
        Self::with_sources(
            proc_string::cluster_time_reader().into(),
            Some(uid_bpf::cluster_time_reader().into()),
            throttle,
            clock,
        )
    }
    /// Bind injectable Proc/BPF sources and retain owned handles and the clock through
    /// reader retirement. A missing BPF source selects Proc immediately; failed BPF reads
    /// later take the original permanent Proc fallback. Shared source ownership stays put.
    pub fn with_sources(
        reader: ReaderSource<Proc>,
        bpf: Option<ReaderSource<Bpf>>,
        throttle: bool,
        clock: Clock,
    ) -> Result<Self, CallbackFailure> {
        Ok(Self {
            inner: ArrayReader::new(
                ArrayKind::Cluster,
                Common::new(
                    "KernelCpuUidClusterTimeReader",
                    reader,
                    bpf,
                    throttle,
                    clock,
                ),
                &[],
            )?,
        })
    }
    array_methods!();
    /// Drop this reader's UID baseline and remove its row from the shared BPF reader
    /// when BPF remains available; independent array holders retain their actual storage.
    pub fn remove_uid(&mut self, uid: i32) -> Result<(), CallbackFailure> {
        self.inner.remove(uid, uid, false)
    }
    /// Remove inclusive local UID baselines, then the corresponding shared BPF rows
    /// when available. A reversed range only logs and leaves both caches unchanged.
    pub fn remove_uids_in_range(&mut self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        self.inner.remove(start, end, true)
    }
}

/// Per-UID active CPU time in milliseconds, weighted by concurrent core count.
///
/// common / member / original source references and throttle; scalar baselines use the same UID ordering / reader end.
/// buffer / member / original parser scratch / reader end.
/// last / member / original active-time SparseArray / reader end or explicit UID removal.
pub struct KernelCpuUidActiveTimeReader {
    common: Common,
    cores: i32,
    buffer: Vec<i64>,
    last: std::collections::BTreeMap<i32, i64>,
}
impl KernelCpuUidActiveTimeReader {
    /// Create independent accounting state using the shared Framework active-time Proc/BPF sources
    /// and the system elapsedRealtime clock; this reader creates no thread or kernel owner.
    pub fn new(throttle: bool) -> Result<Self, CallbackFailure> {
        Self::with_clock(throttle, clock())
    }
    /// Use the shared active-time Proc/BPF sources and retain the injected elapsedRealtime callable
    /// through reader retirement. Only this reader's baselines and throttle are independent.
    pub fn with_clock(throttle: bool, clock: Clock) -> Result<Self, CallbackFailure> {
        Self::with_sources(
            proc_string::active_time_reader().into(),
            Some(uid_bpf::active_time_reader().into()),
            throttle,
            clock,
        )
    }
    /// Bind injectable Proc/BPF sources and retain owned handles and the clock through
    /// reader retirement. A missing BPF source selects Proc immediately; failed BPF reads
    /// later take the original permanent Proc fallback. Shared source ownership stays put.
    pub fn with_sources(
        reader: ReaderSource<Proc>,
        bpf: Option<ReaderSource<Bpf>>,
        throttle: bool,
        clock: Clock,
    ) -> Result<Self, CallbackFailure> {
        Ok(Self {
            common: Common::new("KernelCpuUidActiveTimeReader", reader, bpf, throttle, clock),
            cores: 0,
            buffer: Vec::new(),
            last: std::collections::BTreeMap::new(),
        })
    }
    /// Set the minimum read interval in milliseconds; ignore negative values and changes
    /// when this reader was constructed without throttling.
    pub fn set_throttle(&mut self, time: i64) {
        self.common.set_throttle(time);
    }
    /// Drop this reader's UID baseline and remove its row from the shared BPF reader
    /// when BPF remains available; independent array holders retain their actual storage.
    pub fn remove_uid(&mut self, uid: i32) -> Result<(), CallbackFailure> {
        let last = &mut self.last;
        self.common.remove(uid, uid, false, || {
            last.remove(&uid);
        })
    }
    /// Remove inclusive local UID baselines, then the corresponding shared BPF rows
    /// when available. A reversed range only logs and leaves both caches unchanged.
    pub fn remove_uids_in_range(&mut self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        let last = &mut self.last;
        self.common.remove(start, end, true, || {
            last.retain(|uid, _| *uid < start || *uid > end);
        })
    }
    /// Deliver positive active-time deltas through a synchronously borrowed callback.
    /// A null callback still commits valid positive baselines; no callback is registered.
    pub fn read_delta(&mut self, cb: Callback<'_, i64>) -> Result<(), CallbackFailure> {
        self.read_delta_forced(false, cb)
    }
    /// Read active-time deltas, bypassing only the outer throttle when force is true.
    /// Preserve the original Proc/BPF cache policy and read_delta callback lifetime.
    pub fn read_delta_forced(
        &mut self,
        force: bool,
        cb: Callback<'_, i64>,
    ) -> Result<(), CallbackFailure> {
        self.read(false, force, cb)
    }
    /// Deliver positive cumulative active times without changing delta baselines.
    /// The callback is borrowed only for this synchronous read and owns each scalar value.
    pub fn read_absolute(
        &mut self,
        cb: &mut dyn FnMut(i32, i64) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        self.read(true, false, Some(cb))
    }
    fn read(
        &mut self,
        absolute: bool,
        force: bool,
        mut cb: Callback<'_, i64>,
    ) -> Result<(), CallbackFailure> {
        let Some(now) = self.common.begin(force && !absolute)? else {
            return Ok(());
        };
        self.read_impl(absolute, &mut cb)?;
        self.common.finish(now);
        Ok(())
    }
    fn process(
        &mut self,
        absolute: bool,
        cb: &mut Callback<'_, i64>,
    ) -> Result<(), CallbackFailure> {
        let factor = if self.common.bpf_available { 1.0 } else { 10.0 };
        let mut sum = 0.0;
        for index in 1..self.buffer.len() {
            sum += self.buffer[index] as f64 * factor / index as f64;
        }
        let current = sum as i64;
        let uid = self.buffer[0] as i32;
        if current > 0 {
            if absolute {
                if let Some(cb) = cb {
                    cb(uid, current)?;
                } else {
                    return Err(native_throwable_sdk::null_pointer_failure());
                }
            } else {
                let delta = current.wrapping_sub(*self.last.get(&uid).unwrap_or(&0));
                if delta > 0 {
                    self.last.insert(uid, current);
                    if let Some(cb) = cb {
                        cb(uid, delta)?;
                    }
                } else if delta < 0 {
                    log(
                        self.common.tag,
                        6,
                        &format!("Negative delta from active time for uid: {uid}, delta: {delta}"),
                    )?;
                }
            }
        }
        Ok(())
    }
    fn read_impl(
        &mut self,
        absolute: bool,
        cb: &mut Callback<'_, i64>,
    ) -> Result<(), CallbackFailure> {
        if self.common.bpf_available {
            let source = self
                .common
                .bpf_reader
                .clone()
                .expect("BPF availability implies source");
            let mut iter = source.open(!self.common.throttle)?;
            if iter.is_none() {
                self.common.bpf_available = false;
            } else {
                let mut ready = self.cores > 0;
                if !ready {
                    let dimensions = source.get_data_dimensions()?;
                    if let Some(dimensions) = dimensions {
                        let dimensions = lock(&dimensions);
                        if !dimensions.is_empty() {
                            self.cores = dimensions[0] as i32;
                            self.buffer = zeros(self.cores.wrapping_add(1))?;
                            ready = true;
                        }
                    }
                    if !ready {
                        self.common.bpf_available = false;
                    }
                }
                if ready {
                    let iter = iter.as_mut().expect("BPF iterator present");
                    while iter.get_next_uid(&mut self.buffer)? {
                        self.process(absolute, cb)?;
                    }
                    return Ok(());
                }
            }
        }
        let source = self.common.reader.clone();
        let Some(mut iter) = source.open(!self.common.throttle)? else {
            return Ok(());
        };
        let Some(line) = iter.next_line() else {
            return Ok(());
        };
        if self.cores <= 0 {
            let units = line.units();
            let units = trim(&units);
            if units.is_empty() {
                log(self.common.tag, 5, "Empty uid_concurrent_active_time")?;
                return Ok(());
            }
            let prefix = [99, 112, 117, 115, 58];
            if !units.starts_with(&prefix) {
                malformed(
                    self.common.tag,
                    &format!(
                        "Malformed uid_concurrent_active_time line: {}",
                        String::from_utf16_lossy(units)
                    ),
                )?;
                return Ok(());
            }
            let cores = parse_int(trim(&units[5..]))?;
            if cores <= 0 {
                malformed(
                    self.common.tag,
                    &format!(
                        "Malformed uid_concurrent_active_time line: {}",
                        String::from_utf16_lossy(units)
                    ),
                )?;
                return Ok(());
            }
            self.cores = cores;
            self.buffer = zeros(cores.wrapping_add(1))?;
        }
        while let Some(line) = iter.next_line() {
            if Line::as_longs(Some(&line), &mut self.buffer) != self.buffer.len() as i32 {
                invalid(self.common.tag, &line)?;
                continue;
            }
            self.process(absolute, cb)?;
        }
        Ok(())
    }
}
