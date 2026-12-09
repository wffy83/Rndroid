// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable VibrationAttributes constructor/value surface for vibrator owner data.
//! Builder audio-usage inference and Parcel are not supplied by this slice.
#![allow(missing_docs)]

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VibrationAttributes {
    usage: i32,
    original_audio_usage: i32,
    flags: i32,
}

impl VibrationAttributes {
    /// `createForUsage`: the default Builder supplies unknown audio usage and no flags.
    pub fn create_for_usage(usage: i32) -> Self {
        Self::new(usage, 0, 0)
    }

    /// Original private three-field constructor, after the caller's Builder work. It masks
    /// supported flags but does not validate/clamp usage or replace the original audio usage.
    pub fn new(usage: i32, original_audio_usage: i32, flags: i32) -> Self {
        Self { usage, original_audio_usage, flags: flags & 0xf }
    }
    pub fn usage(&self) -> i32 { self.usage }
    pub fn original_audio_usage(&self) -> i32 { self.original_audio_usage }
    pub fn usage_class(&self) -> i32 { self.usage & 0xf }
    pub fn flags(&self) -> i32 { self.flags }
    pub fn is_flag_set(&self, flag: i32) -> bool { self.flags & flag > 0 }
    pub fn usage_to_string(&self) -> std::borrow::Cow<'static, str> {
        use std::borrow::Cow;
        Cow::Borrowed(match self.usage {
            0 => "UNKNOWN", 17 => "ALARM", 18 => "TOUCH", 19 => "MEDIA", 33 => "RINGTONE",
            34 => "PHYSICAL_EMULATION", 49 => "NOTIFICATION", 50 => "HARDWARE_FEEDBACK",
            65 => "COMMUNICATION_REQUEST", 66 => "ACCESSIBILITY",
            usage => return Cow::Owned(format!("unknown usage {usage}")),
        })
    }
}
impl std::fmt::Display for VibrationAttributes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VibrationAttributes: Usage={} Audio Usage= {} Flags={}",
            self.usage_to_string(), crate::native_audio_attributes::usage_to_string(self.original_audio_usage), self.flags)
    }
}
