// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/FileUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! FileUtils.java's three stateless mode conversions used by PFD.
//! PFD API constants are compile-time values, as in the original Java callers;
//! no descriptor, provider, policy or parsing state is introduced here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_file_utils_modes;

use native_handler_runtime::CallbackFailure;
const READ_ONLY: i32 = 0x10000000;
const WRITE_ONLY: i32 = 0x20000000;
const READ_WRITE: i32 = 0x30000000;
const CREATE: i32 = 0x08000000;
const TRUNCATE: i32 = 0x04000000;
const APPEND: i32 = 0x02000000;
fn bad_mode(mode: &[u16]) -> CallbackFailure {
    let mut message: Vec<u16> = "Bad mode: ".encode_utf16().collect();
    message.extend_from_slice(mode);
    native_throwable_sdk::illegal_argument_message(Some(&message))
}
fn bad_integer(mode: i32) -> CallbackFailure {
    bad_mode(&mode.to_string().encode_utf16().collect::<Vec<_>>())
}
/// Original character scan precedes startsWith, then independent t/a presence.
pub fn translate_mode_string_to_posix(mode: Option<&[u16]>) -> Result<i32, CallbackFailure> {
    let mode = mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if mode.iter().any(|unit| !matches!(*unit, 114 | 119 | 116 | 97)) {
        return Err(bad_mode(mode));
    }
    let mut result = if mode.starts_with(&[114, 119]) { libc::O_RDWR | libc::O_CREAT }
        else if mode.starts_with(&[119]) { libc::O_WRONLY | libc::O_CREAT }
        else if mode.starts_with(&[114]) { libc::O_RDONLY }
        else { return Err(bad_mode(mode)); };
    if mode.contains(&116) { result |= libc::O_TRUNC; }
    if mode.contains(&97) { result |= libc::O_APPEND; }
    Ok(result)
}
/// Original POSIX access-mode mask plus independent create/truncate/append bits.
pub fn translate_mode_posix_to_pfd(mode: i32) -> Result<i32, CallbackFailure> {
    let mut result = match mode & libc::O_ACCMODE {
        libc::O_RDWR => READ_WRITE,
        libc::O_WRONLY => WRITE_ONLY,
        libc::O_RDONLY => READ_ONLY,
        _ => return Err(bad_integer(mode)),
    };
    if mode & libc::O_CREAT == libc::O_CREAT { result |= CREATE; }
    if mode & libc::O_TRUNC == libc::O_TRUNC { result |= TRUNCATE; }
    if mode & libc::O_APPEND == libc::O_APPEND { result |= APPEND; }
    Ok(result)
}
/// Original PFD bit tests preserve ignored bits, including world permissions.
pub fn translate_mode_pfd_to_posix(mode: i32) -> Result<i32, CallbackFailure> {
    let mut result = if mode & READ_WRITE == READ_WRITE { libc::O_RDWR }
        else if mode & WRITE_ONLY == WRITE_ONLY { libc::O_WRONLY }
        else if mode & READ_ONLY == READ_ONLY { libc::O_RDONLY }
        else { return Err(bad_integer(mode)); };
    if mode & CREATE == CREATE { result |= libc::O_CREAT; }
    if mode & TRUNCATE == TRUNCATE { result |= libc::O_TRUNC; }
    if mode & APPEND == APPEND { result |= libc::O_APPEND; }
    Ok(result)
}
