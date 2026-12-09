// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/security/VerityUtils.java
// Copyright (C) 2018 The Android Open Source Project

//! Original com.android.internal.security.VerityUtils path-based setup.
//! The kernel operation remains in its mature C++ owner; this layer supplies
//! the original String encoding and IOException, not Package-specific policy.
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void};

/// Original capability gate: the shared Build.VERSION snapshot, then the
/// current property only on the original short-circuit branch.
pub fn is_fsverity_supported() -> Result<bool, CallbackFailure> {
    let initial = crate::native_build_time_owner::device_initial_sdk_int()?;
    if initial >= 30 { return Ok(true); }
    native_system_properties::get_int("ro.apk_verity.mode", 0)
        .map(|mode| mode == 2).map_err(|error| native_throwable_sdk::runtime_exception_message(Some(
            &error.to_string().to_utf16_vec())))
}

extern "C" {
    fn native_verity_utils_enable_path(path: *const c_char) -> i32;
    fn native_verity_utils_enable_fd(fd: i32) -> i32;
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(
        input: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn native_libcore_io_error_message(
        errno: i32,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
}

// The original LinuxErrorMessage owns its NUL-terminated std::string through
// this synchronous callback. NewStringUTF decoding stays in the shared codec.
// ABI-INTEROP: Linux_strerror
unsafe extern "C" fn receive_error_message(context: *mut c_void, text: *const u8, _length: usize) {
    let result = &mut *context.cast::<Result<Vec<u16>, CallbackFailure>>();
    let length = native_string_utf_length(text.cast());
    let mut units = Vec::new();
    if length > i32::MAX as usize || units.try_reserve_exact(length).is_err() {
        *result = Err(native_throwable_sdk::out_of_memory_failure());
        return;
    }
    units.resize(length, 0);
    let used = native_platform_string_decode(text.cast(), units.as_mut_ptr());
    units.truncate(used);
    *result = Ok(units);
}

/// Original setUpFsverity(String), reached with the File's absolute pathname.
/// Nonzero errno creates IOException with the original UTF-16 path and
/// Os.strerror text. Allocation/constructor failures remain their own Error.
pub fn set_up_fsverity(path: &[u16]) -> Result<(), CallbackFailure> {
    let length = unsafe { native_platform_string_encoded_length(path.as_ptr(), path.len()) };
    let capacity = length
        .checked_add(1)
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut encoded = Vec::<u8>::new();
    encoded
        .try_reserve_exact(capacity)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    encoded.resize(capacity, 0);
    unsafe {
        native_platform_string_encode(path.as_ptr(), path.len(), encoded.as_mut_ptr().cast());
    }
    let errno = unsafe { native_verity_utils_enable_path(encoded.as_ptr().cast()) };
    // ScopedUtfChars has released its native buffer before Java tests errno.
    drop(encoded);
    if errno == 0 {
        return Ok(());
    }

    let mut reason: Result<Vec<u16>, CallbackFailure> = Ok(Vec::new());
    unsafe {
        native_libcore_io_error_message(
            errno,
            (&mut reason as *mut Result<Vec<u16>, CallbackFailure>).cast(),
            receive_error_message,
        );
    }
    let reason = reason?;
    const PREFIX: &str = "Failed to enable fs-verity on ";
    let length = PREFIX
        .len()
        .checked_add(path.len())
        .and_then(|n| n.checked_add(2))
        .and_then(|n| n.checked_add(reason.len()))
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut message = Vec::new();
    message
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    message.extend(PREFIX.bytes().map(u16::from));
    message.extend_from_slice(path);
    message.extend_from_slice(&[58, 32]);
    message.extend_from_slice(&reason);
    Err(native_throwable_sdk::io_message(Some(&message)))
}

/// Original int overload. The caller's actual ParcelFileDescriptor remains
/// retained; this language call neither opens a path nor closes that descriptor.
pub fn set_up_fsverity_fd(fd: i32) -> Result<(), CallbackFailure> {
    let errno = unsafe { native_verity_utils_enable_fd(fd) };
    if errno == 0 { return Ok(()); }
    let mut reason: Result<Vec<u16>, CallbackFailure> = Ok(Vec::new());
    unsafe { native_libcore_io_error_message(errno,
        (&mut reason as *mut Result<Vec<u16>, CallbackFailure>).cast(), receive_error_message); }
    let mut message = format!("Failed to enable fs-verity on FD({fd}): ").to_utf16_vec();
    message.extend_from_slice(&reason?);
    Err(native_throwable_sdk::io_message(Some(&message)))
}
