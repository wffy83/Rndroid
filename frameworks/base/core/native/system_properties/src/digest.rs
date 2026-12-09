// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! Original SystemProperties.digestOf over the shared libcore MessageDigest.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure as Failure;
use crate::native_system_properties_values_owner::{copy_units, SystemProperties};
use native_utf16::EncodeUtf16 as _;

extern "C" {
    fn native_charset_utils_utf8_length(input: *const u16, length: usize) -> usize;
    fn native_charset_utils_utf8_encode(
        input: *const u16,
        length: usize,
        output: *mut u8,
        capacity: usize,
    ) -> usize;
}

/// Original in-place UTF-16 key ordering and SHA-1 of successive key=value\n strings.
/// String values are represented directly, without Class/Charset/VM objects.
pub fn digest_of(keys: Option<&mut [Option<Vec<u16>>]>) -> Result<Vec<u16>, Failure> {
    let keys = keys.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    native_core_oj::native_arrays::sort_nullable_strings(keys)?;
    use crate::native_message_digest_owner::MessageDigest;
    let digest =
        MessageDigest::get_instance(Some(&"SHA-1".to_utf16_vec())).map_err(|failure| {
            if native_throwable_sdk::has_catch_membership(
                &failure,
                native_throwable_sdk::CatchMembership::NoSuchAlgorithm,
            ) {
                native_throwable_sdk::retained_cause(&failure).map_or_else(
                    || failure.clone(),
                    native_throwable_sdk::runtime_exception_cause,
                )
            } else {
                failure
            }
        })?;
    for key in keys {
        let value = SystemProperties::get(key.as_deref())?;
        let mut item = copy_units(key.as_deref().unwrap_or(&[110, 117, 108, 108]))?;
        item.push(61);
        item.extend(value);
        item.push(10);
        let length = unsafe { native_charset_utils_utf8_length(item.as_ptr(), item.len()) };
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        bytes.resize(length, 0);
        let used = unsafe {
            native_charset_utils_utf8_encode(
                item.as_ptr(),
                item.len(),
                bytes.as_mut_ptr(),
                length,
            )
        };
        // Both calls use the same immutable source and the shared mature codec.
        debug_assert_eq!(used, length);
        digest.update(Some(&bytes))?;
    }
    let bytes = digest.digest_without_input()?;
    let mut text = Vec::new();
    text.try_reserve_exact(bytes.len() * 2)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let digits = b"0123456789abcdef";
    for byte in bytes {
        text.push(u16::from(digits[usize::from(byte >> 4)]));
        text.push(u16::from(digits[usize::from(byte & 15)]));
    }
    Ok(text)
}
