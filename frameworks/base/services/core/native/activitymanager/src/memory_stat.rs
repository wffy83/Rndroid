// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.server.am.MemoryStatUtil, shared by the actual app-start logger.
//! No process table or sampling thread; every call reads the selected original file.

#[cfg(not(native_services_image))]
extern crate self as native_activity_manager_memory_stat;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_file_utils::{read_text_file_unbounded_bytes, TextFileError};
use native_file_path_client::{FilePath, OperationError};

struct ClassProperties { page_size: i32, per_app_memcg: bool }
static PROPERTIES: once_cell::sync::OnceCell<ClassProperties> = once_cell::sync::OnceCell::new();
fn properties() -> Result<&'static ClassProperties, CallbackFailure> {
    PROPERTIES.get_or_try_init(|| Ok(ClassProperties {
        // Original Os.sysconf(_SC_PAGESIZE); use the existing libc call, not a
        // second page-size authority or a fixed 4096 value.
        page_size: unsafe { libc::sysconf(libc::_SC_PAGESIZE) as i32 },
        per_app_memcg: native_framework::native_system_properties::get_boolean(
            "ro.config.per_app_memcg", false).map_err(CallbackFailure::new)?,
    }))
}
/// Original five fields, zero-initialized before each parser assigns its available values.
#[derive(Default)]
pub struct MemoryStat {
    /// Total page faults.
    pub pgfault: i64,
    /// Major page faults.
    pub pgmajfault: i64,
    /// Original RSS/page-size multiplication result.
    pub rss_bytes: i64,
    /// Memcg cache bytes; zero for procfs.
    pub cache_bytes: i64,
    /// Memcg swap bytes; zero for procfs.
    pub swap_bytes: i64,
}
fn file_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn text_failure(error: TextFileError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn log_exception(message: &str, exception: native_throwable_print_abi::BorrowedException)
    -> Result<(), CallbackFailure> {
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 6,
        &"ActivityManager".to_utf16_vec(),
        &message.to_utf16_vec(), exception) }
        .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
}
fn read_file(path: &str) -> Result<Option<String>, CallbackFailure> {
    let file = FilePath::new(Some(&path.to_utf16_vec()))
        .map_err(|error| file_failure(error.into()))?;
    if !file.exists().map_err(|error| file_failure(error.into()))? { return Ok(None); }
    match read_text_file_unbounded_bytes(&file) {
        // These kernel files contain ASCII statistic fields. The intervening
        // original String construction has no alternative numeric parser/state.
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.is_io() => {
            let Some(readout) = error.exception_readout() else { return Err(text_failure(error)); };
            log_exception("Failed to read file:", readout)?;
            Ok(None)
        }
        Err(error) => Err(text_failure(error)),
    }
}
fn parse_long(value: &str) -> Result<i64, CallbackFailure> {
    value.parse::<i64>().map_err(|_| native_framework::native_throwable_sdk::number_format_message(
        Some(&format!("For input string: \"{value}\"").to_utf16_vec())))
}
fn parse_error(error: &CallbackFailure) -> Result<(), CallbackFailure> {
    log_exception("Failed to parse value", native_framework::native_throwable_sdk::borrowed_readout(error)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE))
}
fn matching_value(contents: &str, prefix: &str) -> Result<i64, CallbackFailure> {
    // The original Pattern is a literal prefix followed by (\d+), without line
    // anchors. find() skips a literal occurrence not followed by an ASCII digit.
    for (index, _) in contents.match_indices(prefix) {
        let tail = &contents[index + prefix.len()..];
        let length = tail.bytes().take_while(u8::is_ascii_digit).count();
        if length == 0 { continue; }
        return match parse_long(&tail[..length]) {
            Ok(value) => Ok(value), Err(error) => { parse_error(&error)?; Ok(0) }
        };
    }
    Ok(0)
}
/// Original memcg/procfs selection and nullable read/parse result.
pub fn read_memory_stat(uid: i32, pid: i32) -> Result<Option<MemoryStat>, CallbackFailure> {
    let properties = properties()?;
    let path = if properties.per_app_memcg { format!("/dev/memcg/apps/uid_{uid}/pid_{pid}/memory.stat") }
        else { format!("/proc/{pid}/stat") };
    let Some(contents) = read_file(&path)? else { return Ok(None); };
    if contents.is_empty() { return Ok(None); }
    if properties.per_app_memcg {
        let stat = MemoryStat {
            pgfault: matching_value(&contents, "total_pgfault ")?,
            pgmajfault: matching_value(&contents, "total_pgmajfault ")?,
            rss_bytes: matching_value(&contents, "total_rss ")?,
            cache_bytes: matching_value(&contents, "total_cache ")?,
            swap_bytes: matching_value(&contents, "total_swap ")?,
        };
        Ok(Some(stat))
    } else {
        // String.split(" ") does not group the comm parentheses and removes
        // trailing empty elements; retain that original, even for spaced names.
        let mut fields: Vec<_> = contents.split(' ').collect();
        while fields.last() == Some(&"") { fields.pop(); }
        if fields.len() < 24 { return Ok(None); }
        let parsed = (|| {
            Ok(MemoryStat {
                pgfault: parse_long(fields[9])?,
                pgmajfault: parse_long(fields[11])?,
                rss_bytes: parse_long(fields[23])?.wrapping_mul(i64::from(properties.page_size)),
                cache_bytes: 0, swap_bytes: 0,
            })
        })();
        match parsed { Ok(stat) => Ok(Some(stat)), Err(error) => { parse_error(&error)?; Ok(None) } }
    }
}
