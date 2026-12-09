// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original frameworks/base/core/java/android/util/Log.java JNI primitives.
//! No logger state is copied: liblog retains property filtering, buffers and output.

/// Original Log.VERBOSE constant.
pub const VERBOSE: i32 = 2;
/// Original Log.DEBUG constant.
pub const DEBUG: i32 = 3;
/// Original Log.INFO constant.
pub const INFO: i32 = 4;
/// Original Log.WARN constant.
pub const WARN: i32 = 5;
/// Original Log.ERROR constant.
pub const ERROR: i32 = 6;
/// Original Log.ASSERT constant.
pub const ASSERT: i32 = 7;
/// Original Log.LOG_ID_MAIN constant.
pub const LOG_ID_MAIN: i32 = 0;
/// Original Log.LOG_ID_RADIO constant.
pub const LOG_ID_RADIO: i32 = 1;
/// Original Log.LOG_ID_EVENTS constant.
pub const LOG_ID_EVENTS: i32 = 2;
/// Original Log.LOG_ID_SYSTEM constant.
pub const LOG_ID_SYSTEM: i32 = 3;
/// Original Log.LOG_ID_CRASH constant.
pub const LOG_ID_CRASH: i32 = 4;

/// Log.PreloadHolder lazily captures the original native constant once.
pub fn logger_entry_max_payload() -> i32 {
    extern "C" {
        fn native_log_logger_entry_max_payload() -> i32;
    }
    static PAYLOAD: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *PAYLOAD.get_or_init(|| unsafe { native_log_logger_entry_max_payload() })
}

use std::os::raw::c_char;
extern "C" {
    fn native_platform_string_encode(
        input: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
    fn __android_log_buf_write(
        buffer: i32,
        priority: i32,
        tag: *const c_char,
        text: *const c_char,
    ) -> i32;
    fn __android_log_is_loggable(priority: i32, tag: *const c_char, default_priority: i32) -> i32;
}
fn platform_string(units: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0; units.len() * 3 + 1];
    unsafe {
        native_platform_string_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr().cast());
    }
    bytes
}
/// Original Log.isLoggable: null is false; properties and defaults belong to shared liblog.
/// The caller, not this stateless primitive, owns any original static-final snapshot.
pub fn is_loggable(tag: Option<&[u16]>, priority: i32) -> bool {
    let Some(tag) = tag else {
        return false;
    };
    let tag = platform_string(tag);
    unsafe { __android_log_is_loggable(priority, tag.as_ptr().cast(), 4) != 0 }
}

/// Queries liblog for a statically encoded diagnostic tag without allocating.
pub fn is_debug_loggable(tag: &std::ffi::CStr) -> bool {
    unsafe { __android_log_is_loggable(DEBUG, tag.as_ptr(), INFO) != 0 }
}
/// One original log record, preserving GetStringUTFChars bytes and liblog truncation/filtering.
/// No newline is appended, embedded NUL is not rewritten as a printable escape, and long lines
/// are not split into extra records. AndroidPrintStream ignores the returned log status.
pub fn println(priority: i32, tag: &[u16], line: &[u16]) -> i32 {
    println_buffer(0, priority, tag, line)
}
/// Log.println_native with the original buffer selected by Log/Slog. Keeps a single record.
pub fn println_buffer(buffer: i32, priority: i32, tag: &[u16], line: &[u16]) -> i32 {
    let tag = platform_string(tag);
    let line = platform_string(line);
    unsafe { __android_log_buf_write(buffer, priority, tag.as_ptr().cast(), line.as_ptr().cast()) }
}

/// Original JNI println_native boundary: nullable message fails before buffer validation,
/// then nullable tag conversion. The original liblog owner still filters/truncates/writes.
#[cfg(target_os = "android")]
pub fn println_buffer_nullable(
    buffer: i32,
    priority: i32,
    tag: Option<&[u16]>,
    line: Option<&[u16]>,
) -> Result<i32, native_handler_runtime::CallbackFailure> {
    let line = line.ok_or_else(null_message_failure)?;
    if !(0..8).contains(&buffer) {
        return Err(native_throwable_sdk::null_pointer_message(Some(
            &"bad bufID".encode_utf16().collect::<Vec<_>>(),
        )));
    }
    let tag = tag.map(platform_string_checked).transpose()?;
    let line = platform_string_checked(line)?;
    Ok(unsafe {
        __android_log_buf_write(
            buffer,
            priority,
            tag.as_ref()
                .map_or(std::ptr::null(), |tag| tag.as_ptr().cast()),
            line.as_ptr().cast(),
        )
    })
}

#[cfg(target_os = "android")]
fn platform_string_checked(
    units: &[u16],
) -> Result<Vec<u8>, native_handler_runtime::CallbackFailure> {
    let length = units
        .len()
        .checked_mul(3)
        .and_then(|n| n.checked_add(1))
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.resize(length, 0);
    unsafe {
        native_platform_string_encode(units.as_ptr(), units.len(), output.as_mut_ptr().cast());
    }
    Ok(output)
}
/// Original isLoggable boundary with its original allocation failure retained.
#[cfg(target_os = "android")]
pub fn is_loggable_checked(
    tag: Option<&[u16]>,
    priority: i32,
) -> Result<bool, native_handler_runtime::CallbackFailure> {
    let Some(tag) = tag else {
        return Ok(false);
    };
    let tag = platform_string_checked(tag)?;
    Ok(unsafe { __android_log_is_loggable(priority, tag.as_ptr().cast(), 4) != 0 })
}
/// Original Log.isLoggable nullable/raw UTF-16 transport; liblog still owns all filtering.
/// # Safety
/// A non-null tag span is readable and output is writable.
// API: M:android.util.Log#isLoggable(String,int)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_is_loggable(
    tag: *const u16,
    tag_length: usize,
    priority: i32,
    output: *mut bool,
) -> *mut std::ffi::c_void {
    output.write(false);
    match is_loggable_checked(
        (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_length)),
        priority,
    ) {
        Ok(result) => {
            output.write(result);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Log.e(String,String), sharing the same argument order and record backend.
/// # Safety
/// Non-null UTF-16 buffers are borrowed for their lengths and output is writable.
// API: M:android.util.Log#e(String,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_log_sdk_error(
    tag: *const u16,
    tag_len: usize,
    message: *const u16,
    message_len: usize,
    output: *mut i32,
) -> *mut std::ffi::c_void {
    output.write(-1);
    let tag = (!tag.is_null()).then(|| std::slice::from_raw_parts(tag, tag_len));
    let message = (!message.is_null()).then(|| std::slice::from_raw_parts(message, message_len));
    match println_buffer_nullable(0, 6, tag, message) {
        Ok(result) => {
            output.write(result);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
#[cfg(target_os = "android")]
fn null_message_failure() -> native_handler_runtime::CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &"println needs a message".encode_utf16().collect::<Vec<_>>(),
    ))
}
