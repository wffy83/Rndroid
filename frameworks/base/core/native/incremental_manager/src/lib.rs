// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/incremental/IncrementalManager.java
// Copyright (C) 2019 The Android Open Source Project

//! Original IncrementalManager.isIncrementalPath, retaining the existing incfs C owner.
extern "C" { fn IncFs_IsIncFsPath(path: *const std::os::raw::c_char) -> bool; }
/// Original JNI ScopedUtfChars path encoding and existing incfs query. No new C definition.
pub fn is_incremental_path(path: &str) -> bool {
    let mut bytes = Vec::with_capacity(path.len() + 1);
    // Android 14 GetStringUTFChars uses four bytes for valid pairs and C0 80 for
    // NUL. Package paths here are already Unicode strings from the same producer.
    for byte in path.bytes() {
        if byte == 0 { bytes.extend_from_slice(&[0xc0, 0x80]); } else { bytes.push(byte); }
    }
    bytes.push(0);
    unsafe { IncFs_IsIncFsPath(bytes.as_ptr().cast()) }
}
