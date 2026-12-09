// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete com.android.internal.os.StoragedUidIoStatsReader.java.
//! Files/REPORT UTF-8 decoding, channel interruption and TWR close stay in CoreOj.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_runtime::NativeStrictMode;
use native_throwable_sdk::{has_catch_membership, CatchMembership};
use std::sync::{Mutex, OnceLock};
const TAG: &str = "StoragedUidIoStatsReader";
fn file_slot() -> &'static Mutex<Option<Vec<u16>>> {
    static FILE: OnceLock<Mutex<Option<Vec<u16>>>> = OnceLock::new();
    FILE.get_or_init(|| Mutex::new(Some("/proc/uid_io/stats".encode_utf16().collect())))
}
/// Stateless original reader. The testing path is the original process-wide static,
/// linked once in Framework, shared by all instances and changed only by with_file.
/// No callback is retained; each line's values are borrowed on the caller's thread.
pub struct StoragedUidIoStatsReader;
impl Default for StoragedUidIoStatsReader {
    fn default() -> Self {
        Self::new()
    }
}
impl StoragedUidIoStatsReader {
    /// Construct a reader without changing the process-wide proc path.
    pub fn new() -> Self {
        Self
    }
    /// Original test constructor: replace the shared path for every reader instance.
    pub fn with_file(file: Option<&[u16]>) -> Self {
        *file_slot().lock().unwrap_or_else(|e| e.into_inner()) = file.map(<[u16]>::to_vec);
        Self
    }
    /// Callback values follow the original ten long parameters, in the same field order.
    pub fn read_absolute(
        &self,
        callback: &mut dyn FnMut(i32, [i64; 10]) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let policy = NativeStrictMode::allow_thread_disk_reads_mask();
        let path = file_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(path) = path else {
            // Java new File(null) occurs before its try/finally.
            policy.abandon_restore();
            return Err(native_throwable_sdk::null_pointer_failure());
        };
        let result = crate::native_nio_file_owner::with_utf8_reads(&path, &mut |read| {
            let mut chars = [0u16; 8192];
            let (mut position, mut limit, mut skip_lf) = (0, 0, false);
            loop {
                let mut line = Vec::new();
                let mut at_eof = false;
                loop {
                    if position == limit {
                        let count = read(&mut chars)?;
                        if count < 0 {
                            at_eof = true;
                            break;
                        }
                        position = 0;
                        limit = count as usize;
                        if limit == 0 {
                            continue;
                        }
                    }
                    let unit = chars[position];
                    position += 1;
                    if skip_lf {
                        skip_lf = false;
                        if unit == 10 {
                            continue;
                        }
                    }
                    if unit == 10 || unit == 13 {
                        skip_lf = unit == 13;
                        break;
                    }
                    line.try_reserve(1)
                        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    line.push(unit);
                }
                if at_eof && line.is_empty() {
                    break;
                }
                // TextUtils.split(" ") uses limit=-1: preserve every empty field, including
                // trailing empties. Empty input returns its special zero-length array.
                let fields: Vec<&[u16]> = if line.is_empty() {
                    Vec::new()
                } else {
                    line.split(|u| *u == 32).collect()
                };
                if fields.len() != 11 {
                    let mut message = diagnostic_prefix("Malformed entry in ");
                    message.extend_from_slice(&line);
                    error(&message)?;
                    continue;
                }
                let parsed = (|| {
                    let uid = native_core_oj::native_integer_sdk_owner::parse_int_radix(
                        Some(fields[0]),
                        10,
                    )?;
                    let mut values = [0; 10];
                    for (value, field) in values.iter_mut().zip(&fields[1..]) {
                        *value = native_core_oj::native_long_sdk_owner::parse_long_radix(
                            Some(field),
                            10,
                        )?;
                    }
                    callback(uid, values)
                })();
                match parsed {
                    Err(original)
                        if has_catch_membership(&original, CatchMembership::NumberFormat) =>
                    {
                        let mut message = diagnostic_prefix("Could not parse entry in ");
                        message.extend(exception_message(&original)?);
                        error(&message)?;
                    }
                    other => other?,
                }
            }
            Ok(())
        });
        let result = match result {
            Err(original) if has_catch_membership(&original, CatchMembership::IOException) => {
                let mut message: Vec<u16> = "Failed to read ".encode_utf16().collect();
                append_live_path(&mut message);
                message.extend(": ".encode_utf16());
                message.extend(exception_message(&original)?);
                error(&message)
            }
            other => other,
        };
        policy.finish().map_err(|e| e.into_callback_failure())?;
        result
    }
}
fn append_live_path(message: &mut Vec<u16>) {
    match &*file_slot().lock().unwrap_or_else(|e| e.into_inner()) {
        Some(file) => message.extend_from_slice(file),
        None => message.extend("null".encode_utf16()),
    }
}
fn diagnostic_prefix(prefix: &str) -> Vec<u16> {
    let mut message: Vec<u16> = prefix.encode_utf16().collect();
    append_live_path(&mut message);
    message.extend(": ".encode_utf16());
    message
}
fn exception_message(original: &CallbackFailure) -> Result<Vec<u16>, CallbackFailure> {
    let view = native_throwable_sdk::borrowed_readout(original).ok_or_else(|| original.clone())?;
    let root = unsafe { view.root() }.ok_or_else(|| original.clone())?;
    let message =
        unsafe { (&*root.description).nullable_message() }.map_err(|_| original.clone())?;
    Ok(message
        .map(<[u16]>::to_vec)
        .unwrap_or_else(|| "null".encode_utf16().collect()))
}
fn error(message: &[u16]) -> Result<(), CallbackFailure> {
    crate::native_log_output::error_nullable(
        crate::native_log_output::SYSTEM,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()),
        Some(message),
    )
    .map(|_| ())
}
