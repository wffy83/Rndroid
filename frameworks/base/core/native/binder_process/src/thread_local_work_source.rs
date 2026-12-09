// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ThreadLocalWorkSource.java
//   Copyright (C) 2018 The Android Open Source Project

//! frameworks/base/core/java/android/os/ThreadLocalWorkSource.java.
//! The original ThreadLocal<int[1]> becomes one scalar TLS slot in Framework.
//! No references or GC edges: thread exit drops the slot; it is independent of
//! libbinder IPCThreadState's separate work-source value.
use std::cell::Cell;
/// Original Message.UID_NONE, used by this class without creating any Message.
pub const UID_NONE: i32 = -1;
thread_local! { static WORK_SOURCE_UID: Cell<i32> = const { Cell::new(UID_NONE) }; }
/// Original final static utility class; its private constructor is not exposed.
pub struct ThreadLocalWorkSource { _private: () }
impl ThreadLocalWorkSource {
    /// Original getUid on this execution thread.
    pub fn get_uid() -> i32 { WORK_SOURCE_UID.with(Cell::get) }
    /// Original setUid, returning the sign-extended old int as a Java long token.
    pub fn set_uid(uid: i32) -> i64 {
        let token = Self::get_token(); WORK_SOURCE_UID.with(|current| current.set(uid)); token
    }
    /// Original restore truncates all long tokens to an int, without validation.
    pub fn restore(token: i64) { WORK_SOURCE_UID.with(|current| current.set(Self::parse_uid_from_token(token))); }
    /// Original clear returns a restoration token and attributes no new work.
    pub fn clear() -> i64 { Self::set_uid(UID_NONE) }
    fn get_token() -> i64 { i64::from(Self::get_uid()) }
    fn parse_uid_from_token(token: i64) -> i32 { token as i32 }
}
