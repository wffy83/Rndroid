// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/vibrator/DeviceVibrationEffectAdapter.java
// Copyright (C) 2021 The Android Open Source Project

//! DeviceVibrationEffectAdapter and its four original constructor subobjects.
//! Construction does not adapt an effect or query HAL capabilities. The apply path is not
//! exposed until a real playback consumer is admitted; there is no identity/success stub.
use super::VibrationSettings;

// Original private polymorphic list represented by a closed Rust enum, in the SAME order.
// These immutable parameters belong to the adapter instances, not a second settings cache.
#[allow(dead_code)]
enum SegmentAdapter {
    RampToStep { step_duration: i32 },
    StepToRamp,
    RampDown { ramp_down_duration: i32, step_duration: i32 },
    ClippingAmplitudeAndFrequency,
}

/// Original service-local adapter object; construction retains only its segment adapters.
pub struct DeviceVibrationEffectAdapter {
    _segment_adapters: [SegmentAdapter; 4],
}
impl DeviceVibrationEffectAdapter {
    /// Original constructor evaluation order, including the two separate step-duration reads.
    /// No clamping is added here: VibrationSettings/VibrationConfig own their original getters.
    pub fn new(settings: &VibrationSettings) -> Self {
        let ramp_to_step = SegmentAdapter::RampToStep {
            step_duration: settings.ramp_step_duration_ms(),
        };
        let step_to_ramp = SegmentAdapter::StepToRamp;
        let ramp_down = SegmentAdapter::RampDown {
            ramp_down_duration: settings.ramp_down_duration_ms(),
            step_duration: settings.ramp_step_duration_ms(),
        };
        let clipping = SegmentAdapter::ClippingAmplitudeAndFrequency;
        Self { _segment_adapters: [ramp_to_step, step_to_ramp, ramp_down, clipping] }
    }
}
