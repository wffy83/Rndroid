// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ProcTimeInStateReader.java
//   Copyright (C) 2018 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/os/ProcTimeInStateReader.java.
use native_handler_runtime::CallbackFailure;
use crate::native_process_name::{parse_proc_line_longs, read_proc_file_longs};
use std::sync::{Arc, Mutex};

const OUT_LONG: i32 = 0x2000;
const LINE_FREQUENCY_FORMAT: [i32; 2] = [OUT_LONG | 32, 10];
const LINE_TIME_FORMAT: [i32; 2] = [32, OUT_LONG | 10];
const HEADER_LINE_FORMAT: [i32; 1] = [10];

/// - time_format / member / first input's fixed native Process format / reader drop.
/// - frequencies_khz / member and external loan / same mutable frequency array / last holder.
/// The returned Arc aliases the actual cached array, including consumer mutations. A short
/// array lock makes safe native alias access explicit; no file, process, thread or callback
/// is retained. All input descriptors close before constructor success or failure.
pub struct ProcTimeInStateReader {
    time_format: Vec<i32>,
    frequencies_khz: Arc<Mutex<Box<[i64]>>>,
}
impl ProcTimeInStateReader {
    /// Reads the initial Path using its original Core UnixPath/IO operations.
    pub fn new(path: &[u16]) -> Result<Self, CallbackFailure> {
        Self::initialize_time_in_state_format(path)
    }
    fn initialize_time_in_state_format(path: &[u16]) -> Result<Self, CallbackFailure> {
        let mut bytes = crate::native_nio_file_owner::read_all_bytes(path)?;
        let mut frequency_format = Vec::new();
        let mut time_format = Vec::new();
        let mut count = 0;
        let mut index = 0;
        while index < bytes.len() {
            // Java promotes a signed byte to int for Character.isDigit. No non-ASCII
            // byte can be a digit after that promotion; ASCII is the exact predicate.
            let (frequency, time): (&[i32], &[i32]) = if bytes[index].is_ascii_digit() {
                count += 1;
                (&LINE_FREQUENCY_FORMAT, &LINE_TIME_FORMAT)
            } else { (&HEADER_LINE_FORMAT, &HEADER_LINE_FORMAT) };
            frequency_format.try_reserve(frequency.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            time_format.try_reserve(time.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            frequency_format.extend_from_slice(frequency);
            time_format.extend_from_slice(time);
            while index < bytes.len() && bytes[index] != b'\n' { index += 1; }
            index += 1;
        }
        if count == 0 { return Err(native_throwable_sdk::io_message(Some(
            &"Empty time_in_state file".encode_utf16().collect::<Vec<_>>()))); }
        let mut frequencies = Vec::new();
        frequencies.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        frequencies.resize(count, 0);
        if !parse_proc_line_longs(&mut bytes, &frequency_format, &mut frequencies)? {
            return Err(native_throwable_sdk::io_message(Some(
                &"Failed to parse time_in_state file".encode_utf16().collect::<Vec<_>>())));
        }
        Ok(Self { time_format, frequencies_khz: Arc::new(Mutex::new(frequencies.into_boxed_slice())) })
    }
    /// Reads with the immutable initial format; missing/short/unreadable input is null.
    /// Kernel units are 10ms; overflow wraps as Java long multiplication does.
    pub fn get_usage_times_millis(&self, path: &[u16]) -> Result<Option<Vec<i64>>, CallbackFailure> {
        // The initial array has fixed length; obtaining it never waits on a consumer
        // currently reading/modifying the frequency elements.
        let count = self.time_format.iter().filter(|mode| **mode & OUT_LONG != 0).count();
        let mut times = Vec::new();
        times.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        times.resize(count, 0);
        if !read_proc_file_longs(Some(path), Some(&self.time_format), Some(&mut times))? { return Ok(None); }
        for time in &mut times { *time = time.wrapping_mul(10); }
        Ok(Some(times))
    }
    /// Returns the same first-input array, never a reconstructed frequency snapshot.
    /// As with an original long[], mutate elements rather than replacing its backing array.
    pub fn get_frequencies_khz(&self) -> Arc<Mutex<Box<[i64]>>> { self.frequencies_khz.clone() }
}
