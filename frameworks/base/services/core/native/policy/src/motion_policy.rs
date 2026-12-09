// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneWindowManager's original non-interactive motion policy. Display,
//! keyguard, theater setting and Dream state remain with their existing owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{CallbackFailure, PhoneWindowManager};
use native_framework::native_binder_death::failure::status_to_callback_failure;

impl PhoneWindowManager {
    /// Original InputManager -> WMS callback, on the calling InputReader thread.
    /// No WMS global monitor is added around the original policy callbacks.
    pub fn intercept_motion_before_queueing_non_interactive(&self, display_id: i32,
        when_nanos: i64, policy_flags: u32) -> Result<i32, CallbackFailure> {
        const FLAG_WAKE: u32 = 1;
        if policy_flags & FLAG_WAKE != 0 {
            let allow = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .allow_theater_mode_wake_from_motion;
            if self.wake_up(when_nanos / 1_000_000, allow, 7, "android.policy:MOTION")? {
                return Ok(0);
            }
        }
        if self.should_dispatch_input_when_non_interactive(display_id, 0)? { return Ok(1); }
        // Preserve isTheaterModeEnabled FIRST, even when FLAG_WAKE is absent.
        let observer = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if observer.settings().global_int_original("theater_mode_on", 0)? == 1
            && policy_flags & FLAG_WAKE != 0 {
            let allow = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .allow_theater_mode_wake_from_motion_when_not_dreaming;
            self.wake_up(when_nanos / 1_000_000, allow, 7, "android.policy:MOTION")?;
        }
        Ok(0)
    }

    pub(super) fn should_dispatch_input_when_non_interactive(&self, display_id: i32, key_code: i32)
        -> Result<bool, CallbackFailure> {
        let default = display_id == 0 || display_id == -1;
        let display = if default {
            self.default_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        } else {
            let manager = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .display_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager.get_display(display_id).map_err(|error| {
                use native_framework::native_display_manager_client::GetDisplayError;
                use native_framework::native_display_client::QueryError;
                match error {
                    GetDisplayError::Query(QueryError::Framework(status)
                        | QueryError::DeadSystem(status) | QueryError::RemoteFromSystemServer(status)) =>
                        status_to_callback_failure(status),
                    GetDisplayError::Context(error) | GetDisplayError::Resources(error) =>
                        CallbackFailure::from_boxed(error.into()),
                }
            })?
        };
        let off = match display {
            None => true,
            Some(display) => native_framework::native_display_manager_global::display_state(&display)? == 1,
        };
        let watch = self.init_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .has_feature_watch;
        if off && !watch { return Ok(false); }
        if self.is_keyguard_showing_and_not_occluded() && !off { return Ok(true); }
        const KEYCODE_BACK: i32 = 4;
        const KEYCODE_STEM_PRIMARY: i32 = 264;
        const KEYCODE_STEM_3: i32 = 267;
        if watch && matches!(key_code, KEYCODE_BACK | KEYCODE_STEM_PRIMARY..=KEYCODE_STEM_3) {
            return Ok(false);
        }
        if default {
            let dream = native_framework::native_framework_service_manager::check_service_original("dreams")?;
            if let Some(dream) = dream {
                match crate::native_dream_manager_service::is_dreaming_from_binder(&dream) {
                    Ok(true) => return Ok(true),
                    Ok(false) => {},
                    Err(error) if error.remote_exception => {
                        let original = native_throwable_sdk::borrowed_readout(&error.failure)
                            .ok_or_else(|| error.failure.clone())?;
                        unsafe { native_framework::native_log_output::write_exception_utf16(3, 6,
                            &"WindowManager".to_utf16_vec(),
                            &"RemoteException when checking if dreaming".to_utf16_vec(), original) }
                            .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                    },
                    Err(error) => return Err(error.failure),
                }
            }
        }
        Ok(false)
    }
}
