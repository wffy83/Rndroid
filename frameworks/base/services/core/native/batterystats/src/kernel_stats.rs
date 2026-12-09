// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use native_framework::native_log_output::{warning, SYSTEM};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};
use std::fs::File;
use std::io::{self, Read};
use std::ptr::NonNull;

const PROC_WAKELOCKS: &str = "/proc/wakelocks";
const WAKEUP_SOURCES: &str = "/d/wakeup_sources";
const SYS_CLASS_WAKEUP: &str = "/sys/class/wakeup";
const MAX_WAKELOCK_BYTES: usize = 32 * 1024;

extern "C" {
    fn native_battery_stats_suspend_client_create() -> *mut c_void;
    fn native_battery_stats_suspend_client_release(client: *mut c_void);
    fn native_battery_stats_read_suspend_wakelocks(
        client: *mut c_void,
        row: unsafe extern "C" fn(*mut c_void, *const u8, usize, i64, i64),
        row_context: *mut c_void,
        error: *mut c_char,
        error_capacity: usize,
    ) -> bool;
}

#[derive(Clone)]
pub(in crate::native_battery_stats_device_idle) struct KernelWakelockEntry {
    pub(in crate::native_battery_stats_device_idle) count: i32,
    pub(in crate::native_battery_stats_device_idle) total_time_us: i64,
    pub(in crate::native_battery_stats_device_idle) version: i32,
}

pub(in crate::native_battery_stats_device_idle) struct KernelWakelockSnapshot {
    pub(in crate::native_battery_stats_device_idle) version: i32,
    pub(in crate::native_battery_stats_device_idle) entries: BTreeMap<String, KernelWakelockEntry>,
}

struct SuspendClient(NonNull<c_void>);

// The pointer owns a Binder strong reference and mutex and is only accessed through its C API.
unsafe impl Send for SuspendClient {}

impl SuspendClient {
    fn new() -> Result<Self, String> {
        NonNull::new(unsafe { native_battery_stats_suspend_client_create() })
            .map(Self)
            .ok_or_else(|| "allocating SystemSuspend wakelock client failed".to_owned())
    }
}

impl Drop for SuspendClient {
    fn drop(&mut self) {
        unsafe { native_battery_stats_suspend_client_release(self.0.as_ptr()) };
    }
}

pub(in crate::native_battery_stats_device_idle) struct KernelWakelockReader {
    suspend: SuspendClient,
    version: i32,
    entries: BTreeMap<String, KernelWakelockEntry>,
}

impl KernelWakelockReader {
    pub(in crate::native_battery_stats_device_idle) fn new() -> Result<Self, String> {
        Ok(Self {
            suspend: SuspendClient::new()?,
            version: 0,
            entries: BTreeMap::new(),
        })
    }

    pub(in crate::native_battery_stats_device_idle) fn read(&mut self) -> Option<KernelWakelockSnapshot> {
        self.version = self.version.wrapping_add(1);
        if std::path::Path::new(SYS_CLASS_WAKEUP).exists() {
            if let Err(cause) = self.read_system_suspend() {
                warning(
                    SYSTEM,
                    "KernelWakelockReader",
                    &format!("Failed to get wakelock stats from SystemSuspend: {cause}"),
                );
                return None;
            }
        } else {
            // The fallback combines native wakelocks from SystemSuspend with the legacy kernel
            // file. Failure of only the native half is non-fatal in the original reader.
            if let Err(cause) = self.read_system_suspend() {
                warning(
                    SYSTEM,
                    "KernelWakelockReader",
                    &format!("Failed to get Native wakelock stats from SystemSuspend: {cause}"),
                );
            }
            let read_start = native_framework::native_handler_runtime::uptime_millis();
            let (bytes, wakeup_sources) = match read_wakelock_file() {
                Ok(value) => value,
                Err(cause) => {
                    native_framework::native_log_wtf::wtf_stack(
                        SYSTEM,
                        "KernelWakelockReader",
                        &format!("failed to read kernel wakelocks: {cause}"),
                    );
                    return None;
                }
            };
            let read_time = native_framework::native_handler_runtime::uptime_millis().wrapping_sub(read_start);
            if read_time > 100 {
                warning(
                    SYSTEM,
                    "KernelWakelockReader",
                    &format!("Reading wakelock stats took {read_time}ms"),
                );
            }
            self.parse_proc(&bytes, wakeup_sources);
        }
        self.entries
            .retain(|_, entry| entry.version == self.version);
        Some(KernelWakelockSnapshot {
            version: self.version,
            entries: self.entries.clone(),
        })
    }

    fn read_system_suspend(&mut self) -> Result<(), String> {
        unsafe extern "C" fn receive(
            context: *mut c_void,
            name: *const u8,
            name_size: usize,
            active_count: i64,
            total_time_ms: i64,
        ) {
            let reader = &mut *context.cast::<KernelWakelockReader>();
            let name =
                String::from_utf8_lossy(std::slice::from_raw_parts(name, name_size)).into_owned();
            reader.merge(name, active_count as i32, total_time_ms.wrapping_mul(1_000));
        }
        let mut error_buffer = [0 as c_char; 512];
        let client = self.suspend.0.as_ptr();
        let context = (self as *mut Self).cast();
        let success = unsafe {
            native_battery_stats_read_suspend_wakelocks(
                client,
                receive,
                context,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        if success {
            Ok(())
        } else {
            Err(unsafe { CStr::from_ptr(error_buffer.as_ptr()) }
                .to_string_lossy()
                .into_owned())
        }
    }

    fn parse_proc(&mut self, bytes: &[u8], wakeup_sources: bool) {
        let Some(first_newline) = bytes.iter().position(|byte| *byte == b'\n') else {
            return;
        };
        let body = &bytes[first_newline + 1..];
        for raw_line in body.split_inclusive(|byte| *byte == b'\n') {
            if raw_line.last() != Some(&b'\n') {
                break;
            }
            let mut line = raw_line[..raw_line.len() - 1].to_vec();
            for byte in &mut line {
                if *byte & 0x80 != 0 {
                    *byte = b'?';
                }
            }
            let parsed = if wakeup_sources {
                parse_wakeup_source(&line)
            } else {
                parse_proc_wakelock(&line)
            };
            match parsed {
                Some((name, count, total_time_us)) if !name.is_empty() => {
                    self.merge(name, count, total_time_us)
                }
                Some(_) => {}
                None => {
                    native_framework::native_log_wtf::wtf_stack(
                        SYSTEM,
                        "KernelWakelockReader",
                        &format!(
                            "Failed to parse proc line: {}",
                            String::from_utf8_lossy(&line)
                        ),
                    );
                }
            }
        }
    }

    fn merge(&mut self, name: String, count: i32, total_time_us: i64) {
        match self.entries.get_mut(&name) {
            Some(entry) if entry.version == self.version => {
                entry.count = entry.count.wrapping_add(count);
                entry.total_time_us = entry.total_time_us.wrapping_add(total_time_us);
            }
            Some(entry) => {
                *entry = KernelWakelockEntry {
                    count,
                    total_time_us,
                    version: self.version,
                };
            }
            None => {
                self.entries.insert(
                    name,
                    KernelWakelockEntry {
                        count,
                        total_time_us,
                        version: self.version,
                    },
                );
            }
        }
    }
}

fn read_wakelock_file() -> io::Result<(Vec<u8>, bool)> {
    match read_bounded(PROC_WAKELOCKS) {
        Ok(bytes) => Ok((bytes, false)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match read_bounded(WAKEUP_SOURCES) {
                Ok(bytes) => Ok((bytes, true)),
                Err(second) if second.kind() == io::ErrorKind::NotFound => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("neither {PROC_WAKELOCKS} nor {WAKEUP_SOURCES} exists"),
                )),
                Err(second) => Err(second),
            }
        }
        Err(error) => Err(error),
    }
}

fn read_bounded(path: &str) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut bytes = Vec::with_capacity(MAX_WAKELOCK_BYTES);
    file.by_ref()
        .take(MAX_WAKELOCK_BYTES as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() == MAX_WAKELOCK_BYTES {
        native_framework::native_log_wtf::wtf_stack(
            SYSTEM,
            "KernelWakelockReader",
            &format!("Kernel wake locks exceeded buffer size {MAX_WAKELOCK_BYTES}"),
        );
    }
    if let Some(nul) = bytes.iter().position(|byte| *byte == 0) {
        bytes.truncate(nul);
    }
    Ok(bytes)
}

fn parse_proc_wakelock(line: &[u8]) -> Option<(String, i32, i64)> {
    let fields: Vec<_> = line.split(|byte| *byte == b'\t').collect();
    let name = String::from_utf8_lossy(fields.first()?)
        .trim()
        .trim_matches('"')
        .to_owned();
    let count = parse_i64(fields.get(1)?)? as i32;
    let nanos = parse_i64(fields.get(5)?)?;
    Some((name, count, nanos.wrapping_add(500) / 1_000))
}

fn parse_wakeup_source(line: &[u8]) -> Option<(String, i32, i64)> {
    let fields: Vec<_> = line
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|field| !field.is_empty())
        .collect();
    let name = String::from_utf8_lossy(fields.first()?).trim().to_owned();
    let count = parse_i64(fields.get(1)?)? as i32;
    let millis = parse_i64(fields.get(6)?)?;
    Some((name, count, millis.wrapping_mul(1_000)))
}

fn parse_i64(bytes: &[u8]) -> Option<i64> {
    std::str::from_utf8(bytes).ok()?.trim().parse().ok()
}
