// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.util.SimpleTimeZone(rawOffset, ID) fixed-offset constructor path.
//! Rule-setting constructors are not used by TimeZone.getTimeZone's custom-ID branch.
#[derive(Clone)]
pub struct SimpleTimeZone { pub id: String, pub raw_offset: i32 }
impl SimpleTimeZone {
    pub fn new(id: String, raw_offset: i32) -> Self { Self { id, raw_offset } }
    // Original getDSTSavings returns zero when useDaylight is false, although the dormant
    // dstSavings field is one hour for future rule setters. No rule setter is exposed here.
}
