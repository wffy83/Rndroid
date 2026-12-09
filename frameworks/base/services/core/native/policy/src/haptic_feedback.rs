// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneWindowManager's original mapping from haptic requests to Vibrator.
use super::PhoneWindowManager;
use native_framework::{
    native_handler_runtime::CallbackFailure,
    native_vibration_attributes::VibrationAttributes,
    native_vibration_effect::{VibrationEffect, CLICK, DOUBLE_CLICK, HEAVY_CLICK, TEXTURE_TICK, TICK},
    native_vibrator_client::into_callback_failure,
};
use native_throwable_sdk::null_pointer_failure;
use std::sync::PoisonError;

const SAFE_MODE_ENABLED: i32 = 10001;
const ASSISTANT_BUTTON: i32 = 10002;
const LONG_PRESS_POWER_BUTTON: i32 = 10003;
const QUICK_RISE: i32 = 4;
const PRIMITIVE_TICK: i32 = 7;
const LOW_TICK: i32 = 8;
const USAGE_TOUCH: i32 = 18;
const USAGE_PHYSICAL_EMULATION: i32 = 34;
const USAGE_HARDWARE_FEEDBACK: i32 = 50;
const BYPASS_USER_INTENSITY_OFF: i32 = 1 << 1;

impl PhoneWindowManager {
    /// Original mNavBarVirtualKeyHapticFeedbackEnabled set under the WMS monitor.
    pub fn set_nav_bar_virtual_key_haptic_feedback_enabled(&self, enabled: bool) {
        self.initial.nav_bar_virtual_key_haptic_feedback_enabled.store(enabled, std::sync::atomic::Ordering::Relaxed);
    }

    /// The original caller-attributed policy operation reached by WMS Session.
    pub fn perform_haptic_feedback(&self, uid: i32, package: Option<&str>, effect_id: i32,
        always: bool, reason: Option<&str>) -> Result<bool, CallbackFailure> {
        let vibrator = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
            .vibrator.clone().ok_or_else(null_pointer_failure)?;
        if !vibrator.sdk_reference().has_vibrator()? {
            return Ok(false);
        }
        let prebaked = |id| VibrationEffect::prebaked(id, true);
        let status = native_framework::native_binder_failure_sdk::status_to_callback_failure;
        let scaled = |primitive, scale, fallback| {
            if vibrator.all_primitives_supported(&[primitive]).map_err(into_callback_failure)? {
                VibrationEffect::primitives(&[(primitive, scale, 0)]).map_err(status)
            } else {
                Ok(prebaked(fallback))
            }
        };
        let effect = match effect_id {
            // CONTEXT_CLICK, GESTURE_END, GESTURE_THRESHOLD_ACTIVATE,
            // ROTARY_SCROLL_TICK and SEGMENT_TICK.
            6 | 13 | 23 | 18 | 26 => prebaked(TICK),
            9 => {
                let enabled = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
                    .haptic_text_handle_enabled;
                if !enabled { return Ok(false); }
                prebaked(TEXTURE_TICK)
            }
            4 | 27 => prebaked(TEXTURE_TICK), // CLOCK_TICK, SEGMENT_FREQUENT_TICK
            7 | 8 | 10 | 11 => VibrationEffect::prebaked_tick_without_fallback(),
            3 | 1 | 15 | 5 | 16 | 12 | 19 | 20 => prebaked(CLICK),
            0 | LONG_PRESS_POWER_BUTTON | 25 | 14 => prebaked(HEAVY_CLICK),
            17 => prebaked(DOUBLE_CLICK), // REJECT
            SAFE_MODE_ENABLED => {
                let pattern = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
                    .safe_mode_enabled_vibe_pattern.clone().ok_or_else(null_pointer_failure)?;
                match pattern.as_slice() {
                    [] => return Ok(false),
                    &[duration] => VibrationEffect::one_shot_default(duration).map_err(status)?,
                    _ => VibrationEffect::waveform_off_on(&pattern).map_err(status)?,
                }
            }
            ASSISTANT_BUTTON => {
                if vibrator.all_primitives_supported(&[QUICK_RISE, PRIMITIVE_TICK])
                    .map_err(into_callback_failure)?
                {
                    VibrationEffect::primitives(&[(QUICK_RISE, 0.25, 0), (PRIMITIVE_TICK, 1.0, 50)])
                        .map_err(status)?
                } else {
                    prebaked(HEAVY_CLICK)
                }
            }
            24 => scaled(PRIMITIVE_TICK, 0.4, TEXTURE_TICK)?,
            21 => scaled(PRIMITIVE_TICK, 0.5, TICK)?,
            22 => scaled(LOW_TICK, 0.2, TEXTURE_TICK)?,
            _ => return Ok(false),
        };
        let usage = match effect_id {
            14 | 15 => USAGE_PHYSICAL_EMULATION,
            ASSISTANT_BUTTON | LONG_PRESS_POWER_BUTTON | 18 | 19 | 20 => USAGE_HARDWARE_FEEDBACK,
            _ => USAGE_TOUCH,
        };
        let flags = if always { BYPASS_USER_INTENSITY_OFF } else { 0 };
        vibrator.vibrate(uid, package, effect, reason, &VibrationAttributes::new(usage, 0, flags))?;
        Ok(true)
    }

    pub(super) fn perform_system_haptic_feedback(&self, effect: i32, always: bool, reason: &str)
        -> Result<bool, CallbackFailure> {
        let context = self.init_state.lock().unwrap_or_else(PoisonError::into_inner)
            .context.clone().ok_or_else(null_pointer_failure)?;
        let package = context.op_package_name()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        self.perform_haptic_feedback(native_framework::native_process_uid::my_uid(),
            Some(&package), effect, always, Some(reason))
    }
}
