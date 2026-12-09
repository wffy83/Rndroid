// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/TrafficStatsConstants.java
//   Copyright (C) 2019 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/TrafficStatsConstants.java.
/// Original constant holder; no fields, references or GC dependence.
pub struct TrafficStatsConstants;
impl TrafficStatsConstants {
    /// Original implicit public constructor.
    pub fn new() -> Self {
        Self
    }
    /// Original signed 0xffffff41 NTP socket accounting tag.
    pub const TAG_SYSTEM_NTP: i32 = -191;
    /// Original signed 0xffffff44 GPS socket accounting tag.
    pub const TAG_SYSTEM_GPS: i32 = -188;
    /// Original signed 0xffffff45 PAC socket accounting tag.
    pub const TAG_SYSTEM_PAC: i32 = -187;
}
