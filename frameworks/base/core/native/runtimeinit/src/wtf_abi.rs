// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/os/RuntimeInit.java
// Copyright (C) 2006 The Android Open Source Project

//! RuntimeInit's existing local IActivityManager WTF edge. Same-platform Rust calls only.
/// Original system_server receiver, selected without holding the routing lock.
/// Tag and CrashInfo.exceptionMessage are nullable UTF-16; stackTrace is a String.
pub trait SystemServerWtf: Send + Sync + 'static {
    /// Original exit decision or native transport status (-32 is DeadObjectException).
    fn handle(
        &self,
        tag: Option<&[u16]>,
        message: Option<&[u16]>,
        stack: &[u16],
        system: bool,
        immediate_pid: i32,
    ) -> i32;
}
