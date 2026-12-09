// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PowerManagerInternal on PMS's original authority in the Services image.
use crate::native_power::{
    LowPowerModeListener, LowPowerState, NativePowerAuthority, PowerError, SleepData, WakeData,
};
use native_framework::{
    native_handler_runtime::CallbackFailure,
    native_local_services::{add_typed_service, get_typed_service, DuplicateService},
};
use std::sync::Arc;

const SERVICE_NAME: &str = "android.os.PowerManagerInternal";

#[derive(Clone)]
pub(crate) struct PowerManagerInternal(Arc<NativePowerAuthority>);

impl PowerManagerInternal {
    pub(crate) fn get() -> Option<Self> {
        get_typed_service(SERVICE_NAME).map(|owner| {
            Self(owner.downcast().expect("PowerManagerInternal provider type"))
        })
    }

    pub(crate) fn start_uid_changes(&self) -> Result<(), CallbackFailure> {
        self.0.start_uid_changes().map_err(CallbackFailure::new)
    }

    pub(crate) fn finish_uid_changes(&self) -> Result<(), CallbackFailure> {
        self.0.finish_uid_changes().map_err(CallbackFailure::new)
    }

    pub(crate) fn uid_active(&self, uid: u32) -> Result<(), CallbackFailure> {
        self.0.uid_active(uid).map_err(CallbackFailure::new)
    }

    pub(crate) fn uid_idle(&self, uid: u32) -> Result<(), CallbackFailure> {
        self.0.uid_idle(uid).map_err(CallbackFailure::new)
    }

    pub(crate) fn uid_gone(&self, uid: u32) -> Result<(), CallbackFailure> {
        self.0.uid_gone(uid).map_err(CallbackFailure::new)
    }

    pub(crate) fn update_uid_proc_state(&self, uid: u32, state: i32) -> Result<(), CallbackFailure> {
        self.0.update_uid_proc_state(uid, state).map_err(CallbackFailure::new)
    }

    pub(crate) fn get_last_go_to_sleep(&self) -> Result<SleepData, CallbackFailure> {
        self.0.last_go_to_sleep().map_err(CallbackFailure::new)
    }

    pub(crate) fn get_last_wakeup(&self) -> Result<WakeData, CallbackFailure> {
        self.0.last_wakeup().map_err(CallbackFailure::new)
    }

    pub(crate) fn intercept_power_key_down(&self) -> Result<bool, CallbackFailure> {
        self.0.intercept_power_key_down().map_err(CallbackFailure::new)
    }

    pub(crate) fn get_low_power_state(&self, service_type: i32) -> Result<LowPowerState, CallbackFailure> {
        self.0.power_save_state(service_type).map(LowPowerState::from).map_err(CallbackFailure::new)
    }

    pub(crate) fn register_low_power_mode_observer(
        &self, service_type: i32, listener: Arc<dyn LowPowerModeListener>,
    ) -> Result<(), CallbackFailure> {
        self.0.register_low_power_mode_observer(service_type, listener);
        Ok(())
    }

    pub(crate) fn set_low_power_standby_active(&self, active: bool) -> Result<(), CallbackFailure> {
        self.0.set_low_power_standby_active(active).map_err(CallbackFailure::new)
    }

    pub(crate) fn set_low_power_standby_allowlist(&self, uids: &[u32]) -> Result<(), CallbackFailure> {
        self.0.set_low_power_standby_allowlist(uids.to_vec()).map_err(CallbackFailure::new)
    }

    pub(crate) fn set_power_boost(&self, boost: i32, duration_millis: i32) -> Result<(), CallbackFailure> {
        self.0.set_power_boost_internal(boost, duration_millis).map_err(CallbackFailure::new)
    }

    pub(crate) fn set_power_mode(&self, mode: i32, enabled: bool) -> Result<(), CallbackFailure> {
        self.0.set_power_mode_internal(mode, enabled).map_err(CallbackFailure::new)
    }

    pub(crate) fn set_screen_brightness_override_from_window_manager(
        &self, brightness: f32,
    ) -> Result<(), CallbackFailure> {
        self.0.set_screen_brightness_override(brightness).map_err(CallbackFailure::new)
    }

    pub(crate) fn set_user_activity_timeout_override_from_window_manager(
        &self, timeout: i64,
    ) -> Result<(), CallbackFailure> {
        self.0.set_user_activity_timeout_override(timeout).map_err(CallbackFailure::new)
    }

    pub(crate) fn set_doze_override_from_dream_manager(&self, state: i32, brightness: i32)
        -> Result<(), CallbackFailure> {
        self.0.set_doze_override(state, brightness).map_err(PowerError::into_callback_failure)
    }

    pub(crate) fn is_ambient_display_suppressed(&self) -> Result<bool, CallbackFailure> {
        self.0.is_ambient_display_suppressed().map_err(CallbackFailure::new)
    }

    pub(crate) fn set_maximum_screen_off_timeout_from_device_admin(
        &self, user: i32, timeout: i64,
    ) -> Result<(), CallbackFailure> {
        self.0.set_maximum_screen_off_timeout(user, timeout).map_err(PowerError::into_callback_failure)
    }
}

impl From<crate::native_power::PowerSaveState> for LowPowerState {
    fn from(state: crate::native_power::PowerSaveState) -> Self {
        Self {
            battery_saver_enabled: state.battery_saver_enabled(),
            global_battery_saver_enabled: state.global_battery_saver_enabled(),
            location_mode: state.location_mode(),
            sound_trigger_mode: state.sound_trigger_mode(),
            brightness_factor: state.brightness_factor(),
        }
    }
}

pub(super) fn publish_local_service(authority: Arc<NativePowerAuthority>) -> Result<(), DuplicateService> {
    match add_typed_service(SERVICE_NAME, authority) {
        0 => Ok(()),
        _ => Err(DuplicateService),
    }
}
