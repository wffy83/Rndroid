// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuSpeedReader.java
//   Copyright (C) 2015 The Android Open Source Project

//! KernelCpuSpeedReader.java. BatteryStats' original lock continues to serialize each reader.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_file_input_stream::FileInputStream;
use native_core_oj::native_input_stream_reader::{InputStreamReader, Reader};
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_runtime::NativeStrictMode;
use std::sync::{Arc, Mutex};
/// Same mutable fixed array; aliases may mutate elements but must not replace its backing.
pub type SpeedTimes = Arc<Mutex<Box<[i64]>>>;
/// proc_file / member / original cpu's sysfs spelling / reader end.
/// last_speed_times_ms / member / prior successfully parsed counters / reader end.
/// delta_speed_times_ms / member and external loan / same mutable fixed long[] / last holder.
/// Each explicit read closes its original Core descriptor before restoring StrictMode. No file,
/// thread or callback escapes. readDelta's existing aliases see later changes, including clear
/// on IOException; readAbsolute owns a fresh array and never changes the delta/last fields.
pub struct KernelCpuSpeedReader {
    proc_file: Vec<u16>, num_speed_steps: usize, last_speed_times_ms: Vec<i64>,
    delta_speed_times_ms: SpeedTimes, jiffy_millis: i64,
}
impl KernelCpuSpeedReader {
    /// Construct original cpu/sysfs state and query the platform clock tick rate.
    pub fn new(cpu_number: i32, num_speed_steps: i32) -> Result<Self, CallbackFailure> {
        // String.format uses Android's actual FORMAT default, including localized decimal
        // digits in cpuNumber. Reuse its existing Core scalar facet; do not substitute the
        // ICU global default or introduce a Java Formatter/client compatibility wrapper.
        let proc_file = native_core_oj::native_formatter_string_argument::format_default_integers(
            &"/sys/devices/system/cpu/cpu%d/cpufreq/stats/time_in_state".encode_utf16().collect::<Vec<_>>(),
            &[Some(cpu_number)])?;
        if num_speed_steps < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &num_speed_steps.to_string().encode_utf16().collect::<Vec<_>>()))); }
        let size = num_speed_steps as usize;
        let mut last = Vec::new(); last.try_reserve_exact(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        last.resize(size, 0);
        let mut delta = Vec::new(); delta.try_reserve_exact(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        delta.resize(size, 0);
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as i64;
        if hz == 0 { return Err(native_throwable_sdk::arithmetic_message(Some(&"divide by zero".encode_utf16().collect::<Vec<_>>()))); }
        Ok(Self { proc_file,
            num_speed_steps: size, last_speed_times_ms: last,
            delta_speed_times_ms: Arc::new(Mutex::new(delta.into_boxed_slice())), jiffy_millis: 1000 / hz })
    }
    /// Update and return the same delta array, keeping partial last-counter commits on failure.
    pub fn read_delta(&mut self) -> Result<SpeedTimes, CallbackFailure> {
        let policy = NativeStrictMode::allow_thread_disk_reads().map_err(|e| e.into_callback_failure())?;
        let result = read_times(&self.proc_file, self.num_speed_steps, self.jiffy_millis, &mut |index, time| {
            let old = self.last_speed_times_ms[index];
            self.delta_speed_times_ms.lock().unwrap_or_else(|e| e.into_inner())[index] =
                if time < old { time } else { time.wrapping_sub(old) };
            self.last_speed_times_ms[index] = time;
        });
        let result = catch_io(result, &self.delta_speed_times_ms);
        policy.finish().map_err(|e| e.into_callback_failure())?;
        result?; Ok(self.delta_speed_times_ms.clone())
    }
    /// Read a fresh absolute array without changing this reader's last or delta counters.
    pub fn read_absolute(&self) -> Result<SpeedTimes, CallbackFailure> {
        let policy = NativeStrictMode::allow_thread_disk_reads().map_err(|e| e.into_callback_failure())?;
        let mut array = Vec::new();
        // Original allocation is before the try/finally. On that failure the allowed policy
        // remains installed; do not let Native scope cleanup invent a missing Java finally.
        if array.try_reserve_exact(self.num_speed_steps).is_err() {
            policy.abandon_restore(); return Err(native_throwable_sdk::out_of_memory_failure());
        }
        array.resize(self.num_speed_steps, 0);
        let output = Arc::new(Mutex::new(array.into_boxed_slice()));
        let result = read_times(&self.proc_file, self.num_speed_steps, self.jiffy_millis,
            &mut |index, time| output.lock().unwrap_or_else(|e| e.into_inner())[index] = time);
        let result = catch_io(result, &output);
        policy.finish().map_err(|e| e.into_callback_failure())?;
        result?; Ok(output)
    }
}
fn catch_io(result: Result<(), CallbackFailure>, times: &SpeedTimes) -> Result<(), CallbackFailure> {
    match result {
        Err(error) if native_throwable_sdk::has_catch_membership(&error, native_throwable_sdk::CatchMembership::IOException) => {
            let view = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
            let root = unsafe { view.root() }.ok_or_else(|| error.clone())?;
            let message = unsafe { (&*root.description).nullable_message() }.map_err(|_| error.clone())?;
            let mut text: Vec<u16> = "Failed to read cpu-freq: ".encode_utf16().collect();
            if let Some(message) = message { text.extend_from_slice(&message); } else { text.extend("null".encode_utf16()); }
            let tag: Vec<u16> = "KernelCpuSpeedReader".encode_utf16().collect();
            crate::native_log_output::error_nullable(crate::native_log_output::SYSTEM, Some(&tag), Some(&text))?;
            times.lock().unwrap_or_else(|e| e.into_inner()).fill(0); Ok(())
        }
        result => result,
    }
}
fn read_times(path: &[u16], count: usize, jiffy: i64, commit: &mut dyn FnMut(usize, i64)) -> Result<(), CallbackFailure> {
    // Reuse the actual Core file/decoder implementations, including BlockGuard, close errors
    // and Android ICU default-UTF8 replacement. No Java class, stream hierarchy or local codec
    // is introduced by this reader. The original unescaped Reader is borrowed only in this call.
    let input = FileInputStream::open(path).map_err(native_core_oj::native_buffered_input_stream::stream_error)?;
    let mut reader = unsafe { InputStreamReader::new(&input) }?;
    let result = (|| {
        let mut chars = [0u16; 8192];
        let (mut position, mut limit, mut skip_lf) = (0usize, 0usize, false);
        for index in 0..count {
            let mut line = Vec::new();
            let mut eof = false;
            loop {
                if position == limit {
                    let got = reader.read(&mut chars)?;
                    if got < 0 { eof = true; break; }
                    position = 0; limit = got as usize;
                }
                let unit = chars[position]; position += 1;
                if skip_lf { skip_lf = false; if unit == 10 { continue; } }
                if unit == 10 || unit == 13 { skip_lf = unit == 13; break; }
                line.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?; line.push(unit);
            }
            if eof && line.is_empty() { return Ok(()); }
            let start = line.iter().position(|u| *u == 32).map_or(line.len() + 1, |i| i + 1);
            if start > line.len() { return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
                &format!("begin {start}, end {}, length {}", line.len(), line.len()).encode_utf16().collect::<Vec<_>>()))); }
            let end = line[start..].iter().position(|u| *u == 32).map_or(line.len(), |i| start + i);
            let time = native_core_oj::native_long_sdk_owner::parse_long(Some(&line[start..end]))?.wrapping_mul(jiffy);
            commit(index, time);
        }
        Ok(())
    })();
    let close = reader.close();
    match (result, close) {
        (result, Ok(())) => result, (Ok(()), Err(close)) => Err(close),
        (Err(primary), Err(close)) => Err(native_throwable_sdk::suppress_close(primary, close)),
    }
}
