// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuThreadReaderDiff.java
//   Copyright (C) 2018 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/os/KernelCpuThreadReaderDiff.java.
#![allow(missing_docs)]
use crate::native_kernel_cpu_readers::thread::{array, log, push, units, zeros, CpuThreadSource, CpuTimes, ProcessCpuUsage, ThreadCpuUsage};
use native_handler_runtime::CallbackFailure;
use std::{collections::HashMap, hash::{Hash, Hasher}, sync::Arc};

const TAG: &str = "KernelCpuThreadReaderDiff";
const OTHER_THREADS_ID: i32 = -1;
const OTHER_THREADS_NAME: &str = "__OTHER_THREADS";
type UsageMap = HashMap<ThreadKey, CpuTimes>;

/// reader / member / same supplied reader (also held by SettingsObserver) / diff drop.
/// previous_cpu_usage / member / ThreadKey and original undiffed int[] aliases / next call.
/// No map traversal order is observable: AOSP ArrayMap is used only for put/get. HashMap
/// preserves overwrite/equality while the returned processes/threads retain their order.
/// Caller serializes diff state as in StatsPullAtomService's original locked pull. Reader
/// configuration has its own short data lock, never held through source/predicate calls.
pub struct KernelCpuThreadReaderDiff {
    reader: Arc<dyn CpuThreadSource>,
    previous_cpu_usage: Option<UsageMap>,
    minimum_total_cpu_usage_millis: i32,
}
impl KernelCpuThreadReaderDiff {
    pub fn new(reader: Arc<dyn CpuThreadSource>, minimum_total_cpu_usage_millis: i32) -> Self {
        // A non-null Arc represents checkNotNull's successful construction contract.
        Self { reader, previous_cpu_usage: None, minimum_total_cpu_usage_millis }
    }
    pub fn get_process_cpu_usage_diffed(&mut self) -> Result<Option<Vec<ProcessCpuUsage>>, CallbackFailure> {
        let mut new_cpu_usage = None;
        let result = (|| {
            let mut processes = self.reader.get_process_cpu_usage()?
                // The Java implementation dereferences a nullable source in createCpuUsageMap;
                // despite its prose, null throws NPE and finally clears the baseline.
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            new_cpu_usage = Some(Self::create_cpu_usage_map(&processes)?);
            let Some(previous) = &self.previous_cpu_usage else { return Ok(None); };
            for process in &mut processes {
                Self::change_to_diffs(previous, process)?;
                self.apply_thresholding(process)?;
            }
            Ok(Some(processes))
        })();
        // Original finally: failure before map creation clears the baseline; a later
        // diff/threshold failure retains this call's complete undiffed map. Outputs
        // replace arrays rather than mutating those shared baseline arrays in place.
        self.previous_cpu_usage = new_cpu_usage;
        result
    }
    pub fn get_cpu_frequencies_khz(&self) -> CpuTimes { self.reader.get_cpu_frequencies_khz() }
    pub fn set_minimum_total_cpu_usage_millis(&mut self, minimum: i32) -> Result<(), CallbackFailure> {
        if minimum < 0 {
            log(5, TAG, &format!("Negative minimumTotalCpuUsageMillis: {minimum}"), None)?;
            return Ok(());
        }
        self.minimum_total_cpu_usage_millis = minimum; Ok(())
    }
    fn create_cpu_usage_map(processes: &[ProcessCpuUsage]) -> Result<UsageMap, CallbackFailure> {
        let mut map = HashMap::new();
        for process in processes {
            for thread in &process.thread_cpu_usages {
                map.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                map.insert(ThreadKey::new(process.process_id, thread.thread_id,
                    &process.process_name, &thread.thread_name), thread.usage_times_millis.clone());
            }
        }
        Ok(map)
    }
    fn change_to_diffs(previous: &UsageMap, process: &mut ProcessCpuUsage) -> Result<(), CallbackFailure> {
        for thread in &mut process.thread_cpu_usages {
            let key = ThreadKey::new(process.process_id, thread.thread_id, &process.process_name, &thread.thread_name);
            let current = thread.usage_times_millis.lock().unwrap_or_else(|e| e.into_inner());
            // Do not lock both arrays: the injected reader may return the same int[] on
            // successive calls. Copying the current values preserves that legitimate alias.
            let mut values = zeros(current.len())?; values.copy_from_slice(&current); drop(current);
            let diff = match previous.get(&key) {
                Some(previous) => Self::cpu_time_diff(&values, &previous.lock().unwrap_or_else(|e| e.into_inner()))?,
                None => Self::cpu_time_diff(&values, &zeros(values.len())?)?,
            };
            thread.usage_times_millis = array(diff);
        }
        Ok(())
    }
    fn apply_thresholding(&self, process: &mut ProcessCpuUsage) -> Result<(), CallbackFailure> {
        let mut filtered = None;
        // Keep the entire original list until the replacement is complete, including error
        // paths. Borrowed readouts share original arrays; list membership has no owner backedge.
        let mut thresholded = Vec::new();
        for thread in &process.thread_cpu_usages {
            let values = thread.usage_times_millis.lock().unwrap_or_else(|e| e.into_inner());
            if self.minimum_total_cpu_usage_millis > Self::total_cpu_usage(&values) {
                if filtered.is_none() { filtered = Some(zeros(values.len())?); }
                Self::add_to_cpu_usage(filtered.as_mut().expect("initialized above"), &values)?;
                continue;
            }
            drop(values);
            push(&mut thresholded, ThreadCpuUsage::new(thread.thread_id,
                thread.thread_name.clone(), thread.usage_times_millis.clone()))?;
        }
        if let Some(filtered) = filtered {
            push(&mut thresholded, ThreadCpuUsage::new(OTHER_THREADS_ID, units(OTHER_THREADS_NAME), array(filtered)))?;
        }
        process.thread_cpu_usages = thresholded;
        Ok(())
    }
    fn total_cpu_usage(values: &[i32]) -> i32 { values.iter().fold(0i32, |a, b| a.wrapping_add(*b)) }
    fn add_to_cpu_usage(a: &mut [i32], b: &[i32]) -> Result<(), CallbackFailure> {
        for (index, a) in a.iter_mut().enumerate() {
            let b = b.get(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
            *a = a.wrapping_add(*b);
        }
        Ok(())
    }
    fn cpu_time_diff(a: &[i32], b: &[i32]) -> Result<Vec<i32>, CallbackFailure> {
        let mut diff = zeros(a.len())?;
        for (index, value) in a.iter().enumerate() {
            let previous = b.get(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
            diff[index] = value.wrapping_sub(*previous);
        }
        Ok(diff)
    }
}

/// Original four-scalar ThreadKey. Names use Objects.hash(name)=31+String.hashCode;
/// name-hash collisions deliberately remain equal for the same recycled PID/TID.
#[derive(Eq, PartialEq)]
struct ThreadKey { process_id: i32, thread_id: i32, process_name_hash: i32, thread_name_hash: i32 }
impl ThreadKey {
    fn new(process_id: i32, thread_id: i32, process_name: &[u16], thread_name: &[u16]) -> Self {
        fn name_hash(name: &[u16]) -> i32 {
            name.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit))).wrapping_add(31)
        }
        Self { process_id, thread_id, process_name_hash: name_hash(process_name), thread_name_hash: name_hash(thread_name) }
    }
    fn hash_code(&self) -> i32 {
        [self.process_id, self.thread_id, self.process_name_hash, self.thread_name_hash]
            .iter().fold(1i32, |hash, value| hash.wrapping_mul(31).wrapping_add(*value))
    }
}
impl Hash for ThreadKey { fn hash<H: Hasher>(&self, state: &mut H) { state.write_i32(self.hash_code()); } }
