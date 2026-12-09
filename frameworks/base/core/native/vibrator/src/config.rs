// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 android.os.vibrator.VibrationConfig: one immutable value per original constructor.
//! Resources and its current configuration remain in the existing shared Resources owner.
use native_system_resources_client::{ResourceReadError, Resources};
mod ids { include!(concat!(env!("OUT_DIR"), "/vibration_config_resource_ids.rs")); }

/// Original vibration usage values. Unknown values select the media default, as in AOSP.
pub mod usage {
    /// Unknown usage.
    pub const UNKNOWN: i32 = 0;
    /// Alarm usage.
    pub const ALARM: i32 = 17;
    /// Touch feedback.
    pub const TOUCH: i32 = 18;
    /// Media usage.
    pub const MEDIA: i32 = 19;
    /// Ringtone usage.
    pub const RINGTONE: i32 = 33;
    /// Physical-emulation feedback.
    pub const PHYSICAL_EMULATION: i32 = 34;
    /// Notification usage.
    pub const NOTIFICATION: i32 = 49;
    /// Hardware feedback.
    pub const HARDWARE_FEEDBACK: i32 = 50;
    /// Communication request.
    pub const COMMUNICATION_REQUEST: i32 = 65;
    /// Accessibility feedback.
    pub const ACCESSIBILITY: i32 = 66;
}

/// AOSP's eight retained configuration fields; no global defaults or resource snapshots.
pub struct VibrationConfig {
    haptic_channel_max_amplitude: f32,
    ramp_down_ms: i32,
    ramp_step_ms: i32,
    alarm: i32,
    haptic: i32,
    media: i32,
    notification: i32,
    ring: i32,
}
impl VibrationConfig {
    /// Reads in original constructor order. Only an absent Resources uses defaults; a missing
    /// or mistyped resource propagates its original read failure rather than using a fallback.
    pub fn new(resources: Option<&Resources>) -> Result<Self, ResourceReadError> {
        fn integer(resources: Option<&Resources>, id: u32, fallback: i32)
            -> Result<i32, ResourceReadError> {
            resources.map_or(Ok(fallback), |resources| resources.integer(id))
        }
        fn intensity(resources: Option<&Resources>, id: u32) -> Result<i32, ResourceReadError> {
            let value = integer(resources, id, 2)?;
            Ok(if (0..=3).contains(&value) { value } else { 2 })
        }
        Ok(Self {
            haptic_channel_max_amplitude: resources.map_or(Ok(0.0), |resources|
                resources.float(ids::CONFIG_HAPTICCHANNELMAXVIBRATIONAMPLITUDE))?,
            ramp_down_ms: integer(resources, ids::CONFIG_VIBRATIONWAVEFORMRAMPDOWNDURATION, 0)?,
            ramp_step_ms: integer(resources, ids::CONFIG_VIBRATIONWAVEFORMRAMPSTEPDURATION, 0)?,
            alarm: intensity(resources, ids::CONFIG_DEFAULTALARMVIBRATIONINTENSITY)?,
            haptic: intensity(resources, ids::CONFIG_DEFAULTHAPTICFEEDBACKINTENSITY)?,
            media: intensity(resources, ids::CONFIG_DEFAULTMEDIAVIBRATIONINTENSITY)?,
            notification: intensity(resources, ids::CONFIG_DEFAULTNOTIFICATIONVIBRATIONINTENSITY)?,
            ring: intensity(resources, ids::CONFIG_DEFAULTRINGVIBRATIONINTENSITY)?,
        })
    }
    /// Original non-positive-to-NaN conversion; NaN and positive infinity pass through.
    pub fn haptic_channel_maximum_amplitude(&self) -> f32 {
        if self.haptic_channel_max_amplitude <= 0.0 { f32::NAN }
        else { self.haptic_channel_max_amplitude }
    }
    /// Duration used by the original ramp-down adapter.
    pub fn ramp_down_duration_ms(&self) -> i32 { self.ramp_down_ms.max(0) }
    /// Duration used by the original ramp-to-step adapter.
    pub fn ramp_step_duration_ms(&self) -> i32 { self.ramp_step_ms.max(0) }
    /// Original usage classification, including the media default for unknown usages.
    pub fn default_vibration_intensity(&self, usage: i32) -> i32 {
        match usage {
            usage::ALARM => self.alarm,
            usage::NOTIFICATION | usage::COMMUNICATION_REQUEST => self.notification,
            usage::RINGTONE => self.ring,
            usage::TOUCH | usage::HARDWARE_FEEDBACK | usage::PHYSICAL_EMULATION
                | usage::ACCESSIBILITY => self.haptic,
            _ => self.media,
        }
    }
}
