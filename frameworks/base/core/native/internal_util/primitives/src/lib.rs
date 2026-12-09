// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared implementations of the original com.android.internal.util classes.

#[cfg(not(native_framework_libcore))]
extern crate self as native_internal_util_primitives;
#[cfg(not(native_framework_libcore))]
extern crate native_array_set;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

/// Original ArrayUtils.java array and collection helpers.
pub mod array_utils;
/// Original QuickSelect.java in-place list and array selection.
pub mod quick_select;
pub mod int_pair;
pub mod ring_buffer_indices;
pub mod bitwise_input_stream;
pub mod bitwise_output_stream;
pub mod bit_utils;
pub mod fast_math;
pub mod object_utils;
pub mod to_boolean_function;
pub mod string_pool;
pub mod traffic_stats_constants;
pub mod protocol;
pub mod parse_utils;
pub mod callback_registry;
pub mod perfetto_trigger;

use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;

fn allocate_zeroed(length: usize) -> Result<Vec<u8>, CallbackFailure> {
    let mut v = Vec::new();
    v.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    v.resize(length, 0);
    Ok(v)
}
fn access(class: &'static str, message: String) -> CallbackFailure {
    match native_throwable_sdk::exception_message(Some(&message.to_utf16_vec()), Some(class)) {
        Ok(value) => value.into_callback_failure(),
        Err(failure) => failure,
    }
}
fn access_exception(class:&'static str,prefix:&str,message:Option<&[u16]>)
    ->Result<native_throwable_sdk::Throwable,CallbackFailure>{
    let message=message.unwrap_or(&[110,117,108,108]);
    let mut text=Vec::new();
    text.try_reserve_exact(prefix.len()+message.len())
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    text.extend(prefix.encode_utf16());text.extend_from_slice(message);
    native_throwable_sdk::exception_message(Some(&text),Some(class))
}
fn bounds(length:usize,index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec()))
}
fn copy_bounds(source:usize,destination:usize,length:usize)->CallbackFailure{
    native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!(
        "src.length={source} srcPos=0 dst.length={destination} dstPos=0 length={length}").to_utf16_vec()))
}

pub mod virtual_ref_base_ptr;
