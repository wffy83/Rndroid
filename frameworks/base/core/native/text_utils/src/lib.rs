// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Selected original TextUtils consumers: locale direction and String-argument formatting.
#![deny(missing_docs)]
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_utils_layout_direction;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::{c_char, CString};
use native_handler_runtime::CallbackFailure;

extern "C" {
    fn uloc_isRightToLeft(locale: *const c_char) -> i8;
}

/// Original Locale.ROOT short circuit followed by ICU direction and debug.force_rtl.
pub fn layout_direction(locale: &str, is_root: bool) -> Result<i32, String> {
    if !is_root {
        let locale = CString::new(locale).map_err(|error| error.to_string())?;
        // SAFETY: ICU only borrows the NUL-terminated locale identifier for this call.
        if unsafe { uloc_isRightToLeft(locale.as_ptr()) } != 0 {
            return Ok(1);
        }
    }
    let forced = rustutils::system_properties::read("debug.force_rtl")
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    // Generated DisplayProperties Boolean parsing accepts only 1/true and 0/false.
    Ok(i32::from(
        forced == "1" || forced.eq_ignore_ascii_case("true"),
    ))
}

/// TextUtils.formatSimple's original String-argument path, used after ProtoLogTool's
/// String.valueOf conversion. UTF-16 indexes, mutable replacement and width arithmetic
/// follow TextUtils.java; this does not substitute for Number/Boolean object arguments.
pub fn format_simple_strings(format: &[u16], args: &[Option<&[u16]>])
    -> Result<Vec<u16>, CallbackFailure> {
    let mut builder = format.to_vec();
    let mut argument = 0;
    let mut index = 0;
    while index < builder.len() {
        if builder[index] != u16::from(b'%') { index += 1; continue; }
        let char_at = |offset: usize| builder.get(offset).copied().ok_or_else(|| {
            // AbstractStringBuilder.charAt delegates to String.checkIndex.
            let message: Vec<u16> = format!("index {},length {}", offset, builder.len())
                .to_utf16_vec();
            native_throwable_sdk::string_index_out_of_bounds_message(Some(&message))
        });
        let mut code = char_at(index + 1)?;
        let mut prefix = 0;
        let mut width = 0i32;
        let mut consume = 2;
        while (u16::from(b'0')..=u16::from(b'9')).contains(&code) {
            if prefix == 0 { prefix = u16::from(if code == u16::from(b'0') { b'0' } else { b' ' }); }
            width = width.wrapping_mul(10).wrapping_add(i32::from(code - u16::from(b'0')));
            consume += 1;
            code = char_at(index + consume - 1)?;
        }
        let replacement = if code == u16::from(b'%') {
            vec![u16::from(b'%')]
        } else if matches!(code, 98 | 99 | 100 | 102 | 115 | 120) {
            let arg = *args.get(argument).ok_or_else(|| format_failure("Too few arguments"))?;
            argument += 1;
            match code {
                // A String is not a Boolean: the original test uses arg != null.
                98 => if arg.is_some() { "true" } else { "false" }.to_utf16_vec(),
                120 => {
                    if arg.is_none() { return Err(native_throwable_sdk::null_pointer_failure()); }
                    return Err(format_failure("Unsupported hex type class java.lang.String"));
                },
                _ => arg.map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec),
            }
        } else {
            let mut message: Vec<u16> = "Unsupported format code ".to_utf16_vec();
            message.push(code);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        };
        builder.splice(index..index + consume, replacement.iter().copied());
        let prefix_insert = if prefix == u16::from(b'0') {
            let first = replacement.first().ok_or_else(|| {
                // repl.charAt(0) is a String query, not StringBuilder.checkIndex.
                native_throwable_sdk::string_index_out_of_bounds_message(
                    Some(&"length=0; index=0".to_utf16_vec()))
            })?;
            usize::from(*first == u16::from(b'-'))
        } else { 0 };
        for _ in replacement.len() as i32..width {
            builder.insert(index + prefix_insert, prefix);
        }
        index += (replacement.len() as i32).max(width) as usize;
    }
    if argument != args.len() { return Err(format_failure("Too many arguments")); }
    Ok(builder)
}

fn format_failure(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
