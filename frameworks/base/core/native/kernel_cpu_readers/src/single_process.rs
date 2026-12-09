// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete com.android.internal.os.KernelSingleProcessCpuThreadReader and original JNI.
//! All BPF authority stays in the original shared libtimeinstate. Operations are synchronous
//! and have no reader transaction lock, matching the unsynchronized Java owner.
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
const TAG: &str = "KernelSingleProcCpuThreadRdr";
/// Original map of aggregation keys to cluster/frequency nanoseconds. A missing key is empty.
pub type AggregatedTimes = Vec<(u16, Vec<Vec<u64>>)>;
/// Original CpuTimeInStateReader test facet. Typed native values replace its JNI string carrier.
pub trait CpuTimeInStateReader: Send + Sync {
    /// Overall number of cluster/frequency combinations.
    fn get_cpu_frequency_count(&self) -> Result<i32, CallbackFailure>;
    /// Start the original BPF tracking for this process TGID; false means failure.
    fn start_tracking_process_cpu_times(&self, tgid: i32) -> Result<bool, CallbackFailure>;
    /// Assign the thread to the original selected-thread aggregation key.
    fn start_aggregating_task_cpu_times(&self, tid: i32, key: u16)
        -> Result<bool, CallbackFailure>;
    /// Return a new cumulative sample; absent data is the original unavailable result.
    fn get_aggregated_task_cpu_freq_times(
        &self,
        pid: i32,
    ) -> Result<Option<AggregatedTimes>, CallbackFailure>;
}
struct BpfReader;
#[cfg(target_os = "android")]
use crate::native_kernel_stats_bridge::{
    native_single_process_frequency_count,
    native_single_process_tracking_start,
    native_single_process_aggregate,
    native_single_process_times,
    native_single_process_error,
};
#[cfg(not(target_os = "android"))]
extern "C" {
    fn native_single_process_frequency_count() -> i32;
    fn native_single_process_tracking_start(pid: i32) -> bool;
    fn native_single_process_aggregate(tid: i32) -> bool;
    fn native_single_process_times(
        pid: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, u16, *const u64, usize) -> bool,
    ) -> bool;
    fn native_single_process_error(kind: i32, actual: usize, expected: usize, pid: i32);
}
impl CpuTimeInStateReader for BpfReader {
    fn get_cpu_frequency_count(&self) -> Result<i32, CallbackFailure> {
        Ok(unsafe { native_single_process_frequency_count() })
    }
    fn start_tracking_process_cpu_times(&self, pid: i32) -> Result<bool, CallbackFailure> {
        Ok(unsafe { native_single_process_tracking_start(pid) })
    }
    fn start_aggregating_task_cpu_times(
        &self,
        tid: i32,
        key: u16,
    ) -> Result<bool, CallbackFailure> {
        debug_assert_eq!(key, 1);
        Ok(unsafe { native_single_process_aggregate(tid) })
    }
    fn get_aggregated_task_cpu_freq_times(
        &self,
        pid: i32,
    ) -> Result<Option<AggregatedTimes>, CallbackFailure> {
        struct Output {
            values: AggregatedTimes,
            error: Option<CallbackFailure>,
        }
        // ABI-INTEROP: readProcessCpuUsage
        unsafe extern "C" fn receive(
            context: *mut c_void,
            key: u16,
            values: *const u64,
            count: usize,
        ) -> bool {
            let output = &mut *context.cast::<Output>();
            let result = (|| {
                let mut cluster = Vec::new();
                cluster
                    .try_reserve_exact(count)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                if count != 0 {
                    cluster.extend_from_slice(std::slice::from_raw_parts(values, count));
                }
                let clusters = &mut output.values[key as usize].1;
                clusters
                    .try_reserve(1)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                clusters.push(cluster);
                Ok(())
            })();
            match result {
                Ok(()) => true,
                Err(error) => {
                    output.error = Some(error);
                    false
                }
            }
        }
        let mut output = Output {
            values: vec![(0, Vec::new()), (1, Vec::new())],
            error: None,
        };
        // C++ borrows this slot and each cluster only for the duration of the synchronous call.
        let success = unsafe {
            native_single_process_times(pid, (&mut output as *mut Output).cast(), receive)
        };
        if let Some(error) = output.error {
            return Err(error);
        }
        Ok(success.then_some(output.values))
    }
}
struct State {
    selected: Arc<Vec<i32>>,
    frequency_count: i32,
    tracking: bool,
}
/// source / member / concrete injected source or stateless BPF facade / last reader hold.
/// state.selected / member and synchronous loan / immutable cloned native TIDs, original order / last selected-call loan after replacement or reader end.
/// state / member / original cached frequency count and tracking flag / reader end.
/// Each source invocation ends the short data borrow, preserving callback reentry and failure
/// prefixes. No thread, Binder identity, kernel resource or tracking authority is introduced.
pub struct KernelSingleProcessCpuThreadReader {
    pid: i32,
    source: Arc<dyn CpuTimeInStateReader>,
    state: Mutex<State>,
}
/// thread_cpu_times_millis / member / independently owned all-thread cumulative array / usage end.
/// selected_thread_cpu_times_millis / member / independently owned selected-thread array / usage end.
pub struct ProcessCpuUsage {
    /// Cumulative milliseconds for all threads, including the selected ones.
    pub thread_cpu_times_millis: Vec<i64>,
    /// Cumulative milliseconds for just the selected thread group.
    pub selected_thread_cpu_times_millis: Vec<i64>,
}
impl ProcessCpuUsage {
    /// Allocate the original two zero-filled arrays, in declaration order.
    pub fn new(count: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            thread_cpu_times_millis: zeroes(count)?,
            selected_thread_cpu_times_millis: zeroes(count)?,
        })
    }
}
fn zeroes(count: i32) -> Result<Vec<i64>, CallbackFailure> {
    let length = usize::try_from(count).map_err(|_| {
        native_throwable_sdk::negative_array_size_message(Some(
            &count.to_string().encode_utf16().collect::<Vec<_>>(),
        ))
    })?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.resize(length, 0);
    Ok(output)
}
impl KernelSingleProcessCpuThreadReader {
    /// The original constructor has no throwing operations: its unused IOException declaration retires.
    pub fn new(pid: i32, source: Option<Arc<dyn CpuTimeInStateReader>>) -> Self {
        Self {
            pid,
            source: source.unwrap_or_else(|| Arc::new(BpfReader)),
            state: Mutex::new(State {
                selected: Arc::new(Vec::new()),
                frequency_count: 0,
                tracking: false,
            }),
        }
    }
    /// Original create's catch is unreachable because the constructor only assigns fields.
    pub fn create(pid: i32) -> Self {
        Self::new(pid, None)
    }
    /// Start process and selected-thread tracking once, retaining failure metrics and prefixes.
    pub fn start_tracking_thread_cpu_times(&self) -> Result<(), CallbackFailure> {
        if self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tracking
        {
            return Ok(());
        }
        if !self.source.start_tracking_process_cpu_times(self.pid)? {
            crate::native_log_wtf::wtf_message(
                crate::native_log_wtf::SYSTEM,
                TAG,
                &format!(
                    "Failed to start tracking process CPU times for {}",
                    self.pid
                ),
            )
            .map_err(|e| e.into_callback_failure())?;
            native_expresslog_counter::log_increment(
                "cpu.value_process_tracking_start_failure_count",
            );
        }
        let selected = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .selected
            .clone();
        if !selected.is_empty() && !self.start_aggregating(&selected)? {
            let selected = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .selected
                .clone();
            crate::native_log_wtf::wtf_message(
                crate::native_log_wtf::SYSTEM,
                TAG,
                &format!("Failed to start tracking aggregated thread CPU times for {selected:?}"),
            )
            .map_err(|e| e.into_callback_failure())?;
            native_expresslog_counter::log_increment(
                "cpu.value_aggregated_thread_tracking_start_failure_count",
            );
        }
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tracking = true;
        Ok(())
    }
    fn start_aggregating(&self, tids: &[i32]) -> Result<bool, CallbackFailure> {
        for tid in tids {
            if !self.source.start_aggregating_task_cpu_times(*tid, 1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// Clone the caller TIDs and, after tracking starts, update their original BPF aggregation.
    pub fn set_selected_thread_ids(&self, tids: &[i32]) -> Result<(), CallbackFailure> {
        let mut copy = Vec::new();
        copy.try_reserve_exact(tids.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        copy.extend_from_slice(tids);
        let tracking = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.selected = Arc::new(copy);
            state.tracking
        };
        if tracking {
            let selected = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .selected
                .clone();
            self.start_aggregating(&selected)?; // Original setter intentionally ignores false.
        }
        Ok(())
    }
    /// Cache a nonzero frequency count; zero is retried on the next query.
    pub fn get_cpu_frequency_count(&self) -> Result<i32, CallbackFailure> {
        let cached = self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frequency_count;
        if cached != 0 {
            return Ok(cached);
        }
        let count = self.source.get_cpu_frequency_count()?;
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frequency_count = count;
        Ok(count)
    }
    /// Return the original all-thread and selected cumulative arrays, or unavailable data.
    pub fn get_process_cpu_usage(&self) -> Result<Option<ProcessCpuUsage>, CallbackFailure> {
        let mut usage = ProcessCpuUsage::new(self.get_cpu_frequency_count()?)?;
        if self.read_process_cpu_usage(
            &mut usage.thread_cpu_times_millis,
            &mut usage.selected_thread_cpu_times_millis,
        )? {
            Ok(Some(usage))
        } else {
            Ok(None)
        }
    }
    fn read_process_cpu_usage(
        &self,
        all: &mut [i64],
        selected: &mut [i64],
    ) -> Result<bool, CallbackFailure> {
        let count = self.source.get_cpu_frequency_count()? as usize;
        for (kind, length) in [(2, all.len()), (3, selected.len())] {
            if length != count {
                unsafe {
                    native_single_process_error(kind, length, count, self.pid);
                }
                return Ok(false);
            }
        }
        all.fill(0);
        selected.fill(0);
        let Some(data) = self.source.get_aggregated_task_cpu_freq_times(self.pid)? else {
            unsafe {
                native_single_process_error(0, 0, 0, self.pid);
            }
            return Ok(false);
        };
        for (key, output) in [(0, &mut *all), (1, &mut *selected)] {
            let mut index = 0;
            if let Some((_, clusters)) = data.iter().find(|(candidate, _)| *candidate == key) {
                for cluster in clusters {
                    for nanos in cluster {
                        if index < count {
                            output[index] = (nanos / 1_000_000) as i64;
                        }
                        index += 1;
                    }
                }
            }
            if index != count {
                unsafe {
                    native_single_process_error(1, index, count, self.pid);
                }
                return Ok(false);
            }
        }
        for (all, selected) in all.iter_mut().zip(selected.iter()) {
            *all = all.wrapping_add(*selected);
        }
        Ok(true)
    }
}
