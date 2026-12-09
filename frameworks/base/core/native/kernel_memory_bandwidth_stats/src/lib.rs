// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! frameworks/base/core/java/com/android/internal/os/KernelMemoryBandwidthStats.java.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_file_input_stream::FileInputStream;
use native_core_oj::native_input_stream_reader::{InputStreamReader, Reader};
use native_handler_runtime::CallbackFailure;
use crate::native_sparse_array::LongSparseLongArray;
use crate::native_strictmode_runtime::NativeStrictMode;
use std::sync::{Arc, Mutex};

const SYSFS_FILE: &str = "/sys/kernel/memory_state_time/show_stat";
const fn ascii<const N: usize>(bytes: &[u8; N]) -> [u16; N] {
    let mut units = [0; N];
    let mut i = 0;
    while i < N { units[i] = bytes[i] as u16; i += 1; }
    units
}
const TAG_UNITS: &[u16] = &ascii(b"KernelMemoryBandwidthStats");
const NO_STATS: &[u16] = &ascii(b"No kernel memory bandwidth stats available");

/// - bandwidth_entries / member and external loan / same mutable sparse array / last holder.
/// mStatsDoNotExist is instance state, sticky only after FileNotFoundException. No open file,
/// callback or thread is retained. The getter independently retains the actual array; update
/// clears/mutates it in place, including the successfully parsed prefix on unchecked failure.
/// Short native array locks only serialize legal alias access; no external call runs under one.
/// Borrowed array guards end before entering update_stats/parse_stats on this same owner.
pub struct KernelMemoryBandwidthStats {
    bandwidth_entries: Arc<Mutex<LongSparseLongArray>>,
    stats_do_not_exist: bool,
}
impl KernelMemoryBandwidthStats {
    /// Original field initialization, including the sparse-array allocation before first read.
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { bandwidth_entries: Arc::new(Mutex::new(LongSparseLongArray::new()?)),
            stats_do_not_exist: false })
    }
    /// Same sysfs probe, original catches, exact ThreadPolicy finally and >100ms warning.
    pub fn update_stats(&mut self) -> Result<(), CallbackFailure> {
        if self.stats_do_not_exist { return Ok(()); }
        let start = native_handler_runtime::uptime_millis() as i64;
        let policy = NativeStrictMode::allow_thread_disk_reads().map_err(|e| e.into_callback_failure())?;
        let result = (|| {
            let path: Vec<u16> = SYSFS_FILE.encode_utf16().collect();
            let input = FileInputStream::open(&path).map_err(|error| {
                let not_found = error.is_file_not_found();
                (not_found, native_core_oj::native_buffered_input_stream::stream_error(error))
            });
            let input = match input { Ok(input) => input, Err(error) => return Err(error) };
            // The original Core FileReader decoder owns the text conversion. Until this
            // constructor succeeds there is no TWR reader: a failed construction leaves
            // input cleanup to its original owner's last-holder cleanup, without adding a
            // close failure to that constructor's primary. No competing input alias exists.
            let mut reader = unsafe { InputStreamReader::new(&input) }.map_err(|error| (false, error))?;
            let read = (|| {
                let mut chars = [0; 8192];
                let (mut position, mut limit, mut skip_lf) = (0, 0, false);
                self.parse_stats(&mut || {
                    let mut line = Vec::new();
                    loop {
                        if position == limit {
                            let count = reader.read(&mut chars)?;
                            if count < 0 { return Ok(if line.is_empty() { None } else { Some(line) }); }
                            position = 0; limit = count as usize;
                        }
                        let unit = chars[position]; position += 1;
                        if skip_lf { skip_lf = false; if unit == 10 { continue; } }
                        if unit == 10 || unit == 13 { skip_lf = unit == 13; return Ok(Some(line)); }
                        line.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                        line.push(unit);
                    }
                })
            })();
            let close = reader.close();
            let result = match (read, close) {
                (result, Ok(())) => result,
                (Ok(()), Err(close)) => Err(close),
                (Err(primary), Err(close)) => Err(native_throwable_sdk::suppress_close(primary, close)),
            };
            result.map_err(|error| (false, error))
        })();
        // Original IOException catches execute before finally; unchecked parse/policy failures
        // leave their committed prefix and skip the timing warning after finally.
        let result = (|| match result {
            Err((true, _)) => {
                crate::native_log_output::warning_nullable(crate::native_log_output::SYSTEM, Some(TAG_UNITS), Some(NO_STATS))?;
                self.bandwidth_entries.lock().unwrap_or_else(|e| e.into_inner()).clear();
                self.stats_do_not_exist = true;
                Ok(())
            },
            Err((false, error)) if native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::IOException) => {
                let view = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                let root = unsafe { view.root() }.ok_or_else(|| error.clone())?;
                let message = unsafe { (&*root.description).nullable_message() }.map_err(|_| error.clone())?;
                let mut text: Vec<u16> = "Failed to read memory bandwidth: ".encode_utf16().collect();
                match message { Some(message) => text.extend_from_slice(&message), None => text.extend("null".encode_utf16()) }
                crate::native_log_output::error_nullable(crate::native_log_output::SYSTEM, Some(TAG_UNITS), Some(&text))?;
                self.bandwidth_entries.lock().unwrap_or_else(|e| e.into_inner()).clear();
                Ok(())
            },
            Err((_, error)) => Err(error),
            Ok(()) => Ok(()),
        })();
        policy.finish().map_err(|e| e.into_callback_failure())?;
        result?;
        let elapsed = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start);
        if elapsed > 100 {
            let text: Vec<u16> = format!("Reading memory bandwidth file took {elapsed}ms").encode_utf16().collect();
            crate::native_log_output::warning_nullable(crate::native_log_output::SYSTEM, Some(TAG_UNITS), Some(&text))?;
        }
        Ok(())
    }
    /// Original BufferedReader.readLine seam, using a synchronous native line source.
    /// A borrowed source stays with its caller, including on IO or unchecked parse failure.
    pub fn parse_stats(&mut self, next_line: &mut dyn FnMut() -> Result<Option<Vec<u16>>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.bandwidth_entries.lock().unwrap_or_else(|e| e.into_inner()).clear();
        while let Some(line) = next_line()? {
            // SimpleStringSplitter.next always advances past the delimiter. The do/while
            // demands one bucket even for a frequency-only row; a final space is ignored.
            let mut position = line.iter().position(|unit| *unit == 32).map_or(line.len() + 1, |i| i + 1);
            let mut bandwidth = 0i32;
            loop {
                let old = {
                    let entries = self.bandwidth_entries.lock().unwrap_or_else(|e| e.into_inner());
                    let index = entries.index_of_key(i64::from(bandwidth))?;
                    if index >= 0 { Some(entries.value_at(index)?) } else { None }
                };
                if position > line.len() {
                    return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(
                        &format!("begin {position}, end {}, length {}", line.len(), line.len())
                            .encode_utf16().collect::<Vec<_>>())));
                }
                let end = line[position..].iter().position(|unit| *unit == 32).map_or(line.len(), |i| position + i);
                let value = native_core_oj::native_long_sdk_owner::parse_long(Some(&line[position..end]))? / 1_000_000;
                self.bandwidth_entries.lock().unwrap_or_else(|e| e.into_inner())
                    .put(i64::from(bandwidth), old.map_or(value, |old| old.wrapping_add(value)))?;
                position = end + 1;
                bandwidth = bandwidth.wrapping_add(1);
                if position >= line.len() { break; }
            }
        }
        Ok(())
    }
    /// The actual mutable entries, shared with the caller rather than a copied stats map.
    pub fn get_bandwidth_entries(&self) -> Arc<Mutex<LongSparseLongArray>> { self.bandwidth_entries.clone() }
}
