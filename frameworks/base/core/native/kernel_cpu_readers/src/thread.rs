// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuThreadReader.java
//   Copyright (C) 2018 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/os/KernelCpuThreadReader.java.
//! One original Framework owner; scans synchronously on the caller's thread. The only
//! consumers are SettingsObserver (configuration), StatsPullAtomService (readout) and
//! the original tests. Their Context/service integration remains with those L2 owners.
#![allow(missing_docs)]
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_nio_file_owner::{self as files, DirectoryVisitError};
use native_handler_runtime::CallbackFailure;
use crate::native_proc_time_in_state_reader::ProcTimeInStateReader;
use native_throwable_sdk::{has_catch_membership, CatchMembership};
use std::sync::{Arc, Mutex};

const TAG: &str = "KernelCpuThreadReader";
const ID_ERROR: i32 = -1;
/// Same fixed mutable array: returned aliases share elements, never replace the backing.
pub type CpuTimes = Arc<Mutex<Box<[i32]>>>;
pub type UidPredicate = Arc<dyn Fn(i32) -> Result<bool, CallbackFailure> + Send + Sync>;
pub type UidForPid = Arc<dyn Fn(i32) -> Result<i32, CallbackFailure> + Send + Sync>;

/// process_name / member / immutable UTF-16 value / usage drop.
/// thread_cpu_usages / member / original ordered thread readouts / replace or usage drop.
pub struct ProcessCpuUsage {
    pub process_id: i32,
    pub process_name: Vec<u16>,
    pub uid: i32,
    pub thread_cpu_usages: Vec<ThreadCpuUsage>,
}
impl ProcessCpuUsage {
    pub fn new(process_id: i32, process_name: Vec<u16>, uid: i32,
        thread_cpu_usages: Vec<ThreadCpuUsage>) -> Self {
        Self { process_id, process_name, uid, thread_cpu_usages }
    }
}
/// thread_name / member / immutable UTF-16 value / usage drop.
/// usage_times_millis / member and external loan / mutable int[] / replace or last holder.
pub struct ThreadCpuUsage {
    pub thread_id: i32,
    pub thread_name: Vec<u16>,
    pub usage_times_millis: CpuTimes,
}
impl ThreadCpuUsage {
    pub fn new(thread_id: i32, thread_name: Vec<u16>, usage_times_millis: CpuTimes) -> Self {
        Self { thread_id, thread_name, usage_times_millis }
    }
}

/// Original injectable Process.getUidForPid operation, without a process/UID cache.
pub struct Injector;
impl Injector {
    pub fn get_uid_for_pid(pid: i32) -> Result<i32, CallbackFailure> {
        crate::native_process_name::get_uid_for_pid(pid)
    }
}

/// Source seam for the original Mockito fixture; production is KernelCpuThreadReader.
/// No IPC, dispatcher, additional thread or alternate collection implementation exists.
pub trait CpuThreadSource: Send + Sync {
    fn get_process_cpu_usage(&self) -> Result<Option<Vec<ProcessCpuUsage>>, CallbackFailure>;
    fn get_cpu_frequencies_khz(&self) -> CpuTimes;
}

/// uid_predicate / member / actual configurable callable / replacement or reader drop.
/// frequencies_khz / member and external loan / same mutable cached int[] / last holder.
/// frequency_bucket_creator / member / immutable current bucket indices / replacement.
struct Configuration {
    uid_predicate: UidPredicate,
    frequencies_khz: Option<CpuTimes>,
    frequency_bucket_creator: Option<Arc<FrequencyBucketCreator>>,
}
/// proc_path / member / normalized original proc root / reader drop.
/// proc_time_in_state_reader / member / original first-file format and frequencies / drop.
/// injector / member / actual Process UID operation or original test override / drop.
/// configuration / member / original fields, short native alias-access lock / drop.
/// No descriptor or directory entry is retained. Every traversal closes before its catch.
/// No callbacks execute under this data lock. setUidPredicate/bucket changes are read at
/// their original per-process/per-thread points, including changes made by the predicate.
/// A predicate that refers back to this reader uses a Weak backedge, per the owner
/// closure rule; current SettingsObserver predicates contain only inclusive UID ranges.
/// Native ownership ends on last legal holder rather than an unreachable Java graph;
/// there are no backedges, registrations or implicit GC cleanup in this component.
pub struct KernelCpuThreadReader {
    proc_path: Vec<u16>,
    proc_time_in_state_reader: ProcTimeInStateReader,
    injector: UidForPid,
    configuration: Mutex<Configuration>,
}
impl KernelCpuThreadReader {
    pub fn new(num_buckets: i32, uid_predicate: UidPredicate, proc_path: &[u16],
        initial_time_in_state_path: &[u16], injector: UidForPid) -> Result<Self, CallbackFailure> {
        let proc_path = files::normalized_path(proc_path)?;
        let reader = Self {
            proc_path, proc_time_in_state_reader: ProcTimeInStateReader::new(initial_time_in_state_path)?,
            injector,
            configuration: Mutex::new(Configuration { uid_predicate,
                frequencies_khz: None,
                frequency_bucket_creator: None }),
        };
        reader.set_num_buckets(num_buckets)?;
        Ok(reader)
    }
    /// Only the original IOException catch becomes null; unchecked/error failures escape.
    pub fn create(num_buckets: i32, uid_predicate: UidPredicate) -> Result<Option<Self>, CallbackFailure> {
        match Self::new(num_buckets, uid_predicate, &units("/proc"),
            &units("/proc/self/time_in_state"), Arc::new(Injector::get_uid_for_pid)) {
            Ok(reader) => Ok(Some(reader)),
            Err(error) if is_io(&error) => {
                log(6, TAG, "Failed to initialize KernelCpuThreadReader", Some(&error))?;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
    pub fn get_process_cpu_usage(&self) -> Result<Option<Vec<ProcessCpuUsage>>, CallbackFailure> {
        let mut usages = Vec::new();
        let read = files::for_each_directory_entry(&self.proc_path, &mut |path, name| {
            // Java's [0-9]* glob means an ASCII digit followed by arbitrary characters;
            // it does not mean an entirely numeric directory name or check isDirectory.
            if !name.first().is_some_and(|unit| (48..=57).contains(unit)) { return Ok(()); }
            let pid = self.get_process_id(name)?;
            // Preserve the injector call even for a malformed PID, before either -1 check.
            let uid = (self.injector)(pid)?;
            if uid == ID_ERROR || pid == ID_ERROR { return Ok(()); }
            let predicate = self.configuration.lock().unwrap_or_else(|e| e.into_inner()).uid_predicate.clone();
            if !predicate(uid)? { return Ok(()); }
            if let Some(usage) = self.read_process(path, pid, uid)? { push(&mut usages, usage)?; }
            Ok(())
        });
        match read {
            Err(DirectoryVisitError::Failure(error)) if is_io(&error) => {
                log(5, TAG, "Failed to iterate over process paths", Some(&error))?;
                return Ok(None);
            }
            Err(error) => return Err(error.into_failure()),
            Ok(()) => {}
        }
        if usages.is_empty() {
            log(5, TAG, "Didn't successfully get any process CPU information for UIDs specified", None)?;
            return Ok(None);
        }
        Ok(Some(usages))
    }
    pub fn get_cpu_frequencies_khz(&self) -> CpuTimes {
        // Constructor calls setNumBuckets before publishing the reader; no public native
        // operation can observe Java's transient null field during construction.
        self.configuration.lock().unwrap_or_else(|e| e.into_inner()).frequencies_khz.clone()
            .expect("constructor initialized frequencies")
    }
    pub fn set_num_buckets(&self, num_buckets: i32) -> Result<(), CallbackFailure> {
        let current = self.configuration.lock().unwrap_or_else(|e| e.into_inner()).frequencies_khz.clone();
        if let Some(current) = current {
            if current.lock().unwrap_or_else(|e| e.into_inner()).len() as i64 == i64::from(num_buckets) { return Ok(()); }
        }
        let frequencies = self.proc_time_in_state_reader.get_frequencies_khz();
        let frequencies = frequencies.lock().unwrap_or_else(|e| e.into_inner());
        let creator = if num_buckets != 0 {
            Some(Arc::new(FrequencyBucketCreator::new(&frequencies, num_buckets)?))
        } else { None };
        // Java commits the new creator before computing/assigning the frequency array.
        // Preserve that prefix if bucketFrequencies allocation fails.
        let old_creator = {
            let mut state = self.configuration.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut state.frequency_bucket_creator, creator.clone())
        };
        drop(old_creator);
        let bucketed = match &creator {
            Some(creator) => creator.bucket_frequencies(&frequencies)?,
            None => cast_values(&frequencies)?,
        };
        drop(frequencies);
        let old_frequencies = {
            let mut state = self.configuration.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut state.frequencies_khz, Some(array(bucketed)))
        };
        drop(old_frequencies);
        Ok(())
    }
    pub fn set_uid_predicate(&self, predicate: UidPredicate) {
        let old = std::mem::replace(&mut self.configuration.lock().unwrap_or_else(|e| e.into_inner()).uid_predicate, predicate);
        drop(old);
    }
    fn read_process(&self, path: &[u16], pid: i32, uid: i32) -> Result<Option<ProcessCpuUsage>, CallbackFailure> {
        let mut threads = Vec::new();
        let read = files::for_each_directory_entry(&resolve(path, "task"), &mut |path, name| {
            if let Some(usage) = self.get_thread_cpu_usage(path, name)? { push(&mut threads, usage)?; }
            Ok(())
        });
        match read {
            Err(DirectoryVisitError::Iterator(_)) => return Ok(None),
            Err(DirectoryVisitError::Failure(error)) if is_io(&error) => return Ok(None),
            Err(error) => return Err(error.into_failure()),
            Ok(()) => {}
        }
        if threads.is_empty() { return Ok(None); }
        Ok(Some(ProcessCpuUsage::new(pid, self.get_process_name(path)?, uid, threads)))
    }
    fn get_thread_cpu_usage(&self, path: &[u16], name: &[u16]) -> Result<Option<ThreadCpuUsage>, CallbackFailure> {
        let tid = match native_core_oj::native_integer_sdk_owner::parse_int(Some(name)) {
            Ok(tid) => tid,
            Err(error) if has_catch_membership(&error, CatchMembership::NumberFormat) => {
                log(5, TAG, "Failed to parse thread ID when iterating over /proc/*/task", Some(&error))?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let thread_name = self.get_thread_name(path)?;
        let Some(usages) = self.proc_time_in_state_reader.get_usage_times_millis(&resolve(path, "time_in_state"))? else { return Ok(None); };
        let creator = self.configuration.lock().unwrap_or_else(|e| e.into_inner()).frequency_bucket_creator.clone();
        let usages = match creator { Some(creator) => creator.bucket_values(&usages)?, None => cast_values(&usages)? };
        Ok(Some(ThreadCpuUsage::new(tid, thread_name, array(usages))))
    }
    fn get_process_name(&self, path: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
        Ok(crate::native_proc_stats_util::read_single_line_proc_file(&resolve(path, "cmdline"))?
            .unwrap_or_else(|| units("unknown_process")))
    }
    fn get_thread_name(&self, path: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
        Ok(crate::native_proc_stats_util::read_null_separated_file(&resolve(path, "comm"))?
            .unwrap_or_else(|| units("unknown_thread")))
    }
    fn get_process_id(&self, name: &[u16]) -> Result<i32, CallbackFailure> {
        match native_core_oj::native_integer_sdk_owner::parse_int(Some(name)) {
            Ok(pid) => Ok(pid),
            Err(error) if has_catch_membership(&error, CatchMembership::NumberFormat) => {
                let mut message = units("Failed to parse "); message.extend_from_slice(name);
                message.extend(units(" as process ID"));
                log_units(5, TAG, &message, Some(&error))?; Ok(ID_ERROR)
            }
            Err(error) => Err(error),
        }
    }
}
impl CpuThreadSource for KernelCpuThreadReader {
    fn get_process_cpu_usage(&self) -> Result<Option<Vec<ProcessCpuUsage>>, CallbackFailure> { self.get_process_cpu_usage() }
    fn get_cpu_frequencies_khz(&self) -> CpuTimes { self.get_cpu_frequencies_khz() }
}

/// bucket_start_indices / member / ordered cluster-aware bucket boundaries / creator drop.
pub struct FrequencyBucketCreator { num_frequencies: usize, bucket_start_indices: Vec<usize> }
impl FrequencyBucketCreator {
    pub fn new(frequencies: &[i64], target_num_buckets: i32) -> Result<Self, CallbackFailure> {
        let clusters = Self::get_cluster_start_indices(frequencies)?;
        Ok(Self { num_frequencies: frequencies.len(), bucket_start_indices:
            Self::get_bucket_start_indices(&clusters, target_num_buckets, frequencies.len())? })
    }
    pub fn bucket_values(&self, values: &[i64]) -> Result<Vec<i32>, CallbackFailure> {
        self.check_length(values.len())?;
        let mut buckets = zeros(self.bucket_start_indices.len())?;
        for (index, bucket) in buckets.iter_mut().enumerate() {
            let start = Self::get_lower_bound(index, &self.bucket_start_indices);
            let end = Self::get_upper_bound(index, &self.bucket_start_indices, values.len());
            for value in &values[start..end] { *bucket = bucket.wrapping_add(*value as i32); }
        }
        Ok(buckets)
    }
    pub fn bucket_frequencies(&self, frequencies: &[i64]) -> Result<Vec<i32>, CallbackFailure> {
        self.check_length(frequencies.len())?;
        let mut buckets = Vec::new();
        for index in &self.bucket_start_indices {
            let frequency = frequencies.get(*index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(*index as i32))?;
            push(&mut buckets, *frequency as i32)?;
        }
        Ok(buckets)
    }
    fn check_length(&self, length: usize) -> Result<(), CallbackFailure> {
        if length != self.num_frequencies { Err(native_throwable_sdk::illegal_argument_message(None)) } else { Ok(()) }
    }
    fn get_cluster_start_indices(frequencies: &[i64]) -> Result<Vec<usize>, CallbackFailure> {
        let mut indices = Vec::new(); push(&mut indices, 0)?;
        for (index, pair) in frequencies.windows(2).enumerate() {
            if pair[0] >= pair[1] { push(&mut indices, index + 1)?; }
        }
        Ok(indices)
    }
    fn get_bucket_start_indices(clusters: &[usize], target: i32, count: usize) -> Result<Vec<usize>, CallbackFailure> {
        if target < 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(&units(&format!("0 > {target}"))))); }
        let target = target as usize;
        let mut starts = Vec::new();
        if clusters.len() > target {
            starts.try_reserve_exact(target).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            starts.extend_from_slice(&clusters[..target]); return Ok(starts);
        }
        for cluster in 0..clusters.len() {
            let start = Self::get_lower_bound(cluster, clusters);
            let end = Self::get_upper_bound(cluster, clusters, count);
            let normal = target / clusters.len();
            let buckets = if cluster != clusters.len() - 1 { normal } else { target - normal * (clusters.len() - 1) };
            let per_bucket = ((end - start) / buckets).max(1);
            for bucket in 0..buckets {
                let index = start + bucket * per_bucket;
                if index >= end { break; }
                push(&mut starts, index)?;
            }
        }
        Ok(starts)
    }
    fn get_lower_bound(index: usize, starts: &[usize]) -> usize { starts[index] }
    fn get_upper_bound(index: usize, starts: &[usize], max: usize) -> usize { starts.get(index + 1).copied().unwrap_or(max) }
}

pub(crate) fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
pub(crate) fn array(values: Vec<i32>) -> CpuTimes { Arc::new(Mutex::new(values.into_boxed_slice())) }
pub(crate) fn zeros(count: usize) -> Result<Vec<i32>, CallbackFailure> {
    let mut values = Vec::new(); values.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(count, 0); Ok(values)
}
pub(crate) fn push<T>(values: &mut Vec<T>, value: T) -> Result<(), CallbackFailure> {
    values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?; values.push(value); Ok(())
}
fn cast_values(values: &[i64]) -> Result<Vec<i32>, CallbackFailure> {
    let mut output = zeros(values.len())?;
    for (output, value) in output.iter_mut().zip(values) { *output = *value as i32; }
    Ok(output)
}
fn resolve(path: &[u16], child: &str) -> Vec<u16> {
    let mut result = path.to_vec(); if !result.is_empty() && result.last() != Some(&47) { result.push(47); }
    result.extend(child.encode_utf16()); result
}
fn is_io(error: &CallbackFailure) -> bool { has_catch_membership(error, CatchMembership::IOException) }
pub(crate) fn log(priority: i32, tag: &str, message: &str, error: Option<&CallbackFailure>) -> Result<(), CallbackFailure> {
    log_units(priority, tag, &units(message), error)
}
fn log_units(priority: i32, tag: &str, message: &[u16], error: Option<&CallbackFailure>) -> Result<(), CallbackFailure> {
    match error {
        Some(error) => unsafe { crate::native_log_output::slog_with_exception(priority, Some(&units(tag)),
            Some(Some(message)), native_throwable_sdk::borrowed_readout(error)).map(|_| ()) },
        None => crate::native_log_output::record_nullable(crate::native_log_output::SYSTEM, priority, Some(&units(tag)), Some(message)).map(|_| ()),
    }
}
