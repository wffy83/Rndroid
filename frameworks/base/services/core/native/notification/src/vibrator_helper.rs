// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/VibratorHelper.java
// Copyright (C) 2021 The Android Open Source Project

//! Original NMS onStart VibratorHelper construction and retained resource state.
//!
//! The Context-cached Vibrator and four Resources arrays are read and retained in original
//! constructor order. Unconnected Record effect factories are withdrawn, not replaced by
//! fallback effects; constructing this helper never starts vibration.

use native_framework::native_context_impl::{NativeApplicationContext, NativeContextVibrator};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_vibration_effect::VibrationEffect;

use crate::notification_manager_service::resource_ids::record as ids;

const MAX_PATTERN_LENGTH: usize = 17;

fn long_array(
    context: &NativeApplicationContext,
    resource: u32,
) -> Result<Vec<i64>, CallbackFailure> {
    let values = context
        .context_int_array(resource)
        .map_err(crate::notification_manager_service::notification_record::resource_failure)?;
    Ok(values
        .into_iter()
        .take(MAX_PATTERN_LENGTH)
        .map(i64::from)
        .collect())
}

fn float_array(
    context: &NativeApplicationContext,
    resource: u32,
) -> Result<Option<Vec<f32>>, CallbackFailure> {
    let values = context
        .context_numeric_float_array(resource, f32::NAN)
        .map_err(crate::notification_manager_service::notification_record::resource_failure)?;
    Ok((!values.iter().any(|value| value.is_nan())).then_some(values))
}

/// Same original helper owner; no separate Vibrator cache or notification effect registry.
pub(in crate::notification_manager_service) struct VibratorHelper {
    // Original constructor-owned state/lifetime; its unconnected future reader is withdrawn.
    _retained_vibrator: NativeContextVibrator,
    _retained_default_pattern: Vec<i64>,
    _retained_fallback_pattern: Vec<i64>,
    _retained_default_pwle_pattern: Option<Vec<f32>>,
    _retained_fallback_pwle_pattern: Option<Vec<f32>>,
}

impl VibratorHelper {
    /// Original NotificationVibratorHelper filter, on the retained Context vibrator.
    pub(in crate::notification_manager_service) fn cancel_vibration(&self) -> Result<(), CallbackFailure> {
        self._retained_vibrator.cancel(0x1 | !0xf)
    }
    /// Java constructor obtains the Context Vibrator first, then four resource arrays.
    pub(in crate::notification_manager_service) fn new(context: &NativeApplicationContext) -> Result<Self, CallbackFailure> {
        let _retained_vibrator = context.vibrator().map_err(CallbackFailure::from_boxed)?;
        let _retained_default_pattern = long_array(context, ids::CONFIG_DEFAULTNOTIFICATIONVIBEPATTERN)?;
        let _retained_fallback_pattern = long_array(context, ids::CONFIG_NOTIFICATIONFALLBACKVIBEPATTERN)?;
        let _retained_default_pwle_pattern =
            float_array(context, ids::CONFIG_DEFAULTNOTIFICATIONVIBEWAVEFORM)?;
        let _retained_fallback_pwle_pattern =
            float_array(context, ids::CONFIG_NOTIFICATIONFALLBACKVIBEWAVEFORM)?;
        Ok(Self {
            _retained_vibrator,
            _retained_default_pattern,
            _retained_fallback_pattern,
            _retained_default_pwle_pattern,
            _retained_fallback_pwle_pattern,
        })
    }

    pub(in crate::notification_manager_service) fn create_default_vibration(
        &self,
        insistent: bool,
    ) -> Result<Option<VibrationEffect>, CallbackFailure> {
        self.create(
            self._retained_default_pwle_pattern.as_deref(),
            &self._retained_default_pattern,
            insistent,
        )
    }

    fn create(
        &self,
        pwle: Option<&[f32]>,
        pattern: &[i64],
        insistent: bool,
    ) -> Result<Option<VibrationEffect>, CallbackFailure> {
        if self
            ._retained_vibrator
            .has_frequency_control()
            .map_err(CallbackFailure::from_boxed)?
        {
            if let Some(values) = pwle.filter(|values| !values.is_empty() && values.len() % 3 == 0)
            {
                // A nonempty valid PWLE reaches VibrationEffect's original WaveformBuilder.
                // That Framework value producer has not yet been paired in this Native tree;
                // returning the integer fallback here would change the device effect.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("Notification PWLE waveform requires original VibrationEffect producer ({} values)", values.len()))));
            }
        }
        Self::create_waveform_vibration(Some(pattern), insistent)
    }

    /// Original nullable custom waveform factory used after the unconditional default one.
    pub(in crate::notification_manager_service) fn create_waveform_vibration(
        pattern: Option<&[i64]>,
        insistent: bool,
    ) -> Result<Option<VibrationEffect>, CallbackFailure> {
        let Some(pattern) = pattern else { return Ok(None); };
        if insistent {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "insistent notification waveform requires repeat=0 VibrationEffect producer",
            )));
        }
        match VibrationEffect::waveform_off_on(pattern) {
            Ok(effect) => Ok(Some(effect)),
            // VibratorHelper catches only IllegalArgumentException from the waveform factory,
            // logs it and returns null; native factory returns the corresponding Status.
            Err(error) if error.exception_code() == binder::ExceptionCode::ILLEGAL_ARGUMENT => {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::SYSTEM,
                    "NotificationVibratorHelper",
                    &format!("Error creating vibration waveform with pattern: {pattern:?}"),
                );
                Ok(None)
            }
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
