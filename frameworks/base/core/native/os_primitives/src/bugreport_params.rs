// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BugreportParams.java
//   Copyright (C) 2019 The Android Open Source Project

//! Complete core/java/android/os/BugreportParams.java. The source-retention
//! IntDef annotations do not insert validation, enum dispatch or runtime state.
//! Holding table: mode, flags / two instance scalars / original getter values /
//! instance end. No report, permission, consent, listener or dumpstate owner.

/// Original immutable parameters passed by the BugreportManager caller.
pub struct BugreportParams {
    mode: i32,
    flags: i32,
}
impl BugreportParams {
    /// Original IDumpstate.BUGREPORT_MODE_FULL.
    pub const BUGREPORT_MODE_FULL: i32 = 0;
    /// Original IDumpstate.BUGREPORT_MODE_INTERACTIVE.
    pub const BUGREPORT_MODE_INTERACTIVE: i32 = 1;
    /// Original IDumpstate.BUGREPORT_MODE_REMOTE.
    pub const BUGREPORT_MODE_REMOTE: i32 = 2;
    /// Original IDumpstate.BUGREPORT_MODE_WEAR.
    pub const BUGREPORT_MODE_WEAR: i32 = 3;
    /// Original IDumpstate.BUGREPORT_MODE_TELEPHONY.
    pub const BUGREPORT_MODE_TELEPHONY: i32 = 4;
    /// Original IDumpstate.BUGREPORT_MODE_WIFI.
    pub const BUGREPORT_MODE_WIFI: i32 = 5;
    /// Original IDumpstate.BUGREPORT_FLAG_USE_PREDUMPED_UI_DATA.
    pub const BUGREPORT_FLAG_USE_PREDUMPED_UI_DATA: i32 = 0x1;
    /// Original IDumpstate.BUGREPORT_FLAG_DEFER_CONSENT.
    pub const BUGREPORT_FLAG_DEFER_CONSENT: i32 = 0x2;
    /// Original one-argument constructor sets flags to zero.
    pub fn new(mode: i32) -> Self {
        Self { mode, flags: 0 }
    }
    /// Original two-argument constructor stores both ints without validation.
    pub fn with_flags(mode: i32, flags: i32) -> Self {
        Self { mode, flags }
    }
    /// Original getMode; an out-of-annotation-range int remains unchanged.
    pub fn mode(&self) -> i32 {
        self.mode
    }
    /// Original getFlags; unknown and negative bits remain unchanged.
    pub fn flags(&self) -> i32 {
        self.flags
    }
}
