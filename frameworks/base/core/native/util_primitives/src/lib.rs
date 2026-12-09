// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.util file units without VM object or class machinery.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
pub mod printer;
pub mod pair;
pub mod mutable_boolean;
pub mod mutable_int;
pub mod mutable_byte;
pub mod mutable_char;
pub mod mutable_double;
pub mod mutable_float;
pub mod mutable_long;
pub mod mutable_short;
pub mod config;
pub mod layout_direction;
pub mod data_unit;
pub mod singleton;
/// Complete original generic Property and owner-issued named access.
pub mod property;
/// Original FloatProperty primitive override and final unboxing setter.
pub mod float_property;
/// Original IntProperty primitive override and final unboxing setter.
pub mod int_property;
/// C SDK for the same Property owner; concrete values retain their issuer ABI.
pub mod property_sdk;
pub mod math_utils;
pub mod string_builder_printer;
pub mod print_writer_printer;
pub mod print_stream_printer;

use native_handler_runtime::CallbackFailure;
fn append(out:&mut Vec<u16>,value:&[u16])->Result<(),CallbackFailure>{
    out.try_reserve(value.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    out.extend_from_slice(value);Ok(())
}

pub mod json_token;
pub mod json_scope;

pub mod prefix_printer;
pub mod fast_immutable_array_set;

pub mod log_printer;
pub mod log_writer;
pub mod event_log_tags;
pub mod char_sequences;
pub mod tee_writer;

/// Original android.util.Rational immutable Number and Comparable.
pub mod rational;
/// Original android.util.Range immutable Comparable endpoint container.
pub mod range;
/// Original camera2 HashCodeHelpers dependency used by Range.
pub mod hash_code_helpers;
/// Original Calendar-backed month grid.
pub mod month_display_helper;
/// Original selected-day subclass of the same month grid.
pub mod day_of_month_cursor;

/// Original LruCache over the shared Core LinkedHashMap access-order owner.
pub mod lru_cache;

// Shared conversion of the original Core StringBuilder failure facts.
fn builder_failure(error: native_core_oj::native_string_builder::Error) -> CallbackFailure {
    use native_core_oj::native_string_builder::Error;
    match error {
        Error::Allocation(message) => match message {
            Some(message) => native_throwable_sdk::out_of_memory_message(Some(
                &message.encode_utf16().collect::<Vec<_>>(),
            )),
            None => native_throwable_sdk::out_of_memory_failure(),
        },
        Error::StringBounds(message) => native_throwable_sdk::string_index_out_of_bounds_message(
            Some(&message.encode_utf16().collect::<Vec<_>>()),
        ),
        Error::Bounds(message) => native_throwable_sdk::index_out_of_bounds_message(Some(
            &message.encode_utf16().collect::<Vec<_>>(),
        )),
        Error::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().encode_utf16().collect::<Vec<_>>(),
        )),
        Error::ArrayBounds { length, index } => {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={index}")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))
        }
    }
}

/// Complete original android.util.Half native value and shared FP16 operations.
pub mod half;
mod half_sdk;
