// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous language boundary into the original ResStringPool, not a
//! Native text/markup parser. Rust allocation represents original Java arrays.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_string_block_create(data: *const u8, length: usize) -> *mut c_void;
    fn native_string_block_destroy(pool: *mut c_void);
    fn native_string_block_size(pool: *const c_void) -> i32;
    fn native_string_block_string(pool: *const c_void, index: i32,
        allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut u16,
        context: *mut c_void) -> i32;
    fn native_string_block_style(pool: *const c_void, index: i32,
        emit: unsafe extern "C" fn(*mut c_void, *const i32, usize) -> bool,
        context: *mut c_void) -> bool;
}

pub(in crate::native_apk_assets) unsafe fn create(data: *const u8, length: usize) -> *mut c_void {
    unsafe { native_string_block_create(data, length) }
}
pub(in crate::native_apk_assets) unsafe fn destroy(pool: *mut c_void) {
    unsafe { native_string_block_destroy(pool) };
}
fn check(pool: *const c_void) -> Result<(), CallbackFailure> {
    if pool.is_null() { Err(native_throwable_sdk::null_pointer_failure()) } else { Ok(()) }
}
pub(in crate::native_apk_assets) unsafe fn size(pool: *const c_void) -> Result<i32, CallbackFailure> {
    check(pool)?;
    Ok(unsafe { native_string_block_size(pool) })
}
struct StringResult { units: Vec<u16>, failure: Option<CallbackFailure> }
// ABI-INTEROP: android_content_StringBlock_nativeGetString
unsafe extern "C" fn allocate(context: *mut c_void, count: usize) -> *mut u16 {
    let result = unsafe { &mut *context.cast::<StringResult>() };
    if count > i32::MAX as usize {
        let message = format!("NewStringUTF input has 2^31 or more characters: {count}");
        result.failure = Some(native_throwable_sdk::out_of_memory_message(Some(
            &message.to_utf16_vec())));
        return std::ptr::null_mut();
    }
    if result.units.try_reserve_exact(count).is_err() {
        result.failure = Some(native_throwable_sdk::out_of_memory_failure());
        return std::ptr::null_mut();
    }
    result.units.resize(count, 0);
    result.units.as_mut_ptr()
}
pub(in crate::native_apk_assets) unsafe fn string(pool: *const c_void, index: i32)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    check(pool)?;
    let mut result = StringResult { units: Vec::new(), failure: None };
    let status = unsafe { native_string_block_string(pool, index, allocate,
        (&mut result as *mut StringResult).cast()) };
    if let Some(failure) = result.failure { return Err(failure); }
    match status {
        1 => Ok(Some(result.units)),
        0 => Ok(None),
        -1 => Err(native_throwable_sdk::index_out_of_bounds_failure()),
        _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "StringBlock native string conversion did not complete"))),
    }
}
struct StyleResult { values: Option<Vec<i32>>, failure: Option<CallbackFailure> }
// ABI-INTEROP: android_content_StringBlock_nativeGetStyle
unsafe extern "C" fn style_emit(context: *mut c_void, data: *const i32, count: usize) -> bool {
    let result = unsafe { &mut *context.cast::<StyleResult>() };
    let mut values = Vec::new();
    if values.try_reserve_exact(count).is_err() {
        result.failure = Some(native_throwable_sdk::out_of_memory_failure());
        return false;
    }
    values.extend_from_slice(unsafe { std::slice::from_raw_parts(data, count) });
    result.values = Some(values);
    true
}
pub(in crate::native_apk_assets) unsafe fn style(pool: *const c_void, index: i32)
    -> Result<Option<Vec<i32>>, CallbackFailure> {
    check(pool)?;
    let mut result = StyleResult { values: None, failure: None };
    unsafe { native_string_block_style(pool, index, style_emit,
        (&mut result as *mut StyleResult).cast()) };
    if let Some(failure) = result.failure { Err(failure) } else { Ok(result.values) }
}
