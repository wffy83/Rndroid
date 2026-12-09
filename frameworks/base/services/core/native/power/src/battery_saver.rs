// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_power::battery_saver_controller::BatterySaverController;
use native_framework::native_context_impl::NativeApplicationContext;
use native_monitor_client::Monitor;
use std::sync::Arc;
pub const AUTOMATIC_TRIGGER_PERCENTAGE: i32 = 0;
pub const AUTOMATIC_TRIGGER_DYNAMIC: i32 = 1;

pub const REASON_MANUAL_ON: i32 = 2;
pub const REASON_MANUAL_OFF: i32 = 3;
pub const REASON_PERCENTAGE_AUTOMATIC_ON: i32 = 0;
pub const REASON_PERCENTAGE_AUTOMATIC_OFF: i32 = 1;
pub const REASON_SETTING_CHANGED: i32 = 8;
pub const REASON_DYNAMIC_POWER_SAVINGS_AUTOMATIC_ON: i32 = 9;
pub const REASON_DYNAMIC_POWER_SAVINGS_AUTOMATIC_OFF: i32 = 10;
pub const REASON_PLUGGED_IN: i32 = 7;
pub const REASON_STICKY_RESTORE: i32 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatterySaverState {
    Off,
    ManualOn,
    AutomaticOn,
    OffAutomaticSnoozed,
    PendingStickyOn,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BatterySaverSettings {
    pub enabled: bool,
    pub sticky_enabled: bool,
    pub trigger_level: i32,
    pub sticky_auto_disable_enabled: bool,
    pub sticky_auto_disable_level: i32,
    pub automatic_mode: i32,
    pub dynamic_enabled: bool,
    pub dynamic_disable_threshold: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatterySaverTransition {
    Enable {
        enabled: bool,
        reason: i32,
        manual: bool,
        next: Option<BatterySaverState>,
        hide_sticky: bool,
        // MANUAL_ON -> plugged-in: Java reads sticky AFTER enableBatterySaver returns.
        choose_sticky_after: bool,
    },
    StickyDisabled,
    StateOnly(BatterySaverState),
}

pub(in crate::native_power) struct BatterySaverMachine {
    _lock: Arc<Monitor>,
    _context: NativeApplicationContext,
    controller: Arc<BatterySaverController>,
    pub state: BatterySaverState,
    pub settings: BatterySaverSettings,
    pub settings_loaded: bool,
    pub battery_status_set: bool,
    pub boot_completed: bool,
    pub powered: bool,
    pub battery_level: i32,
    pub battery_low: bool,
    pub sticky_behaviour_disabled: bool,
    pub dynamic_default_disable_threshold: i32,
    pub last_adaptive_change_elapsed: i64,
}

impl BatterySaverMachine {
    pub fn new(lock: Arc<Monitor>, context: NativeApplicationContext,
        controller: Arc<BatterySaverController>) -> Result<Self, crate::native_power::PowerError> {
        use crate::native_power::constructor_resources::r::*;
        let sticky_behaviour_disabled = context
            .context_boolean_classified(CONFIG_BATTERYSAVERSTICKYBEHAVIOURDISABLED)
            .map_err(|error| crate::native_power::PowerError::Environment(error.message))?;
        let dynamic_default_disable_threshold = context
            .context_integer(CONFIG_DYNAMICPOWERSAVINGSDEFAULTDISABLETHRESHOLD)
            .map_err(crate::native_power::PowerError::Environment)?;
        Ok(Self {
            _lock: lock,
            _context: context,
            controller,
            state: BatterySaverState::Off,
            settings: BatterySaverSettings::default(),
            settings_loaded: false,
            battery_status_set: false,
            boot_completed: false,
            powered: false,
            battery_level: 0,
            battery_low: false,
            sticky_behaviour_disabled,
            dynamic_default_disable_threshold,
            last_adaptive_change_elapsed: 0,
        })
    }

    fn automatic_active(&self) -> bool {
        self.settings.automatic_mode == AUTOMATIC_TRIGGER_PERCENTAGE
            && self.settings.trigger_level > 0
    }

    fn dynamic_active(&self) -> bool {
        self.settings.automatic_mode == AUTOMATIC_TRIGGER_DYNAMIC && self.settings.dynamic_enabled
    }

    fn automatic_low(&self) -> bool {
        self.battery_low
    }

    fn dynamic_low(&self) -> bool {
        self.battery_level <= self.settings.dynamic_disable_threshold
    }

    fn initialized(&self) -> bool {
        self.boot_completed && self.settings_loaded && self.battery_status_set
    }

    pub fn on_boot_completed(&mut self, sticky: bool) {
        if sticky {
            self.state = BatterySaverState::PendingStickyOn;
        }
        self.boot_completed = true;
    }

    pub fn auto_update(&mut self) -> Option<BatterySaverTransition> {
        self.update(false, false)
    }

    pub fn controller(&self) -> Arc<BatterySaverController> { self.controller.clone() }

    pub fn set_settings(
        &mut self,
        mut settings: BatterySaverSettings,
    ) -> Option<bool> {
        settings.sticky_auto_disable_level = settings
            .sticky_auto_disable_level
            .max(settings.trigger_level);
        self.settings_loaded = true;
        if self.settings == settings {
            return None;
        }
        let enabled_changed = self.settings.enabled != settings.enabled;
        self.settings = settings;
        Some(enabled_changed)
    }

    pub fn setting_enabled_changed(&mut self) -> Option<BatterySaverTransition> {
        Some(BatterySaverTransition::Enable { enabled: self.settings.enabled,
            reason: REASON_SETTING_CHANGED, manual: true, next: None,
            hide_sticky: false, choose_sticky_after: false })
    }

    pub fn set_battery_status(
        &mut self,
        powered: bool,
        level: i32,
        low: bool,
    ) -> bool {
        self.battery_status_set = true;
        if self.powered == powered && self.battery_level == level && self.battery_low == low {
            return false;
        }
        self.powered = powered;
        self.battery_level = level;
        self.battery_low = low;
        true
    }

    pub fn set_manual(&mut self, enabled: bool) -> Option<BatterySaverTransition> {
        self.update(true, enabled)
    }

    fn update(&mut self, manual: bool, enable: bool) -> Option<BatterySaverTransition> {
        if !manual && !self.initialized() { return None; }
        let action = |enabled, reason, manual, next, hide_sticky, choose_sticky_after| {
            Some(BatterySaverTransition::Enable {
                enabled, reason, manual, next, hide_sticky, choose_sticky_after,
            })
        };
        let invalid = |message| {
            native_framework::native_log_output::error_record(
                native_framework::native_log_output::SYSTEM, "BatterySaverStateMachine", message);
            None
        };
        match self.state {
            BatterySaverState::Off => {
                if self.powered { return None; }
                if manual {
                    if !enable { return invalid("Tried to disable BS when it's already OFF"); }
                    action(true, REASON_MANUAL_ON, true, Some(BatterySaverState::ManualOn), true, false)
                } else if self.automatic_active() && self.automatic_low() {
                    action(true, REASON_PERCENTAGE_AUTOMATIC_ON, false,
                        Some(BatterySaverState::AutomaticOn), true, false)
                } else if self.dynamic_active() && self.dynamic_low() {
                    action(true, REASON_DYNAMIC_POWER_SAVINGS_AUTOMATIC_ON, false,
                        Some(BatterySaverState::AutomaticOn), true, false)
                } else { None }
            }
            BatterySaverState::ManualOn => {
                if manual {
                    if enable { return invalid("Tried to enable BS when it's already MANUAL_ON"); }
                    action(false, REASON_MANUAL_OFF, true, Some(BatterySaverState::Off), false, false)
                } else if self.powered {
                    action(false, REASON_PLUGGED_IN, false, None, false, true)
                } else { None }
            }
            BatterySaverState::AutomaticOn => {
                if self.powered {
                    action(false, REASON_PLUGGED_IN, false, Some(BatterySaverState::Off), false, false)
                } else if manual {
                    if enable { return invalid("Tried to enable BS when it's already AUTO_ON"); }
                    action(false, REASON_MANUAL_OFF, true,
                        Some(BatterySaverState::OffAutomaticSnoozed), false, false)
                } else if self.automatic_active() && !self.automatic_low() {
                    action(false, REASON_PERCENTAGE_AUTOMATIC_OFF, false,
                        Some(BatterySaverState::Off), false, false)
                } else if self.dynamic_active() && !self.dynamic_low() {
                    action(false, REASON_DYNAMIC_POWER_SAVINGS_AUTOMATIC_OFF, false,
                        Some(BatterySaverState::Off), false, false)
                } else if !self.automatic_active() && !self.dynamic_active() {
                    action(false, REASON_SETTING_CHANGED, false,
                        Some(BatterySaverState::Off), false, false)
                } else { None }
            }
            BatterySaverState::OffAutomaticSnoozed => {
                if manual {
                    if !enable { return invalid("Tried to disable BS when it's already AUTO_SNOOZED"); }
                    action(true, REASON_MANUAL_ON, true, Some(BatterySaverState::ManualOn), false, false)
                } else if self.powered
                    || (self.automatic_active() && !self.automatic_low())
                    || (self.dynamic_active() && !self.dynamic_low())
                    || (!self.automatic_active() && !self.dynamic_active()) {
                    Some(BatterySaverTransition::StateOnly(BatterySaverState::Off))
                } else { None }
            }
            BatterySaverState::PendingStickyOn => {
                if manual { return invalid("Tried to manually change BS state from PENDING_STICKY_ON"); }
                let auto_disable = self.settings.sticky_auto_disable_enabled
                    && self.battery_level >= self.settings.sticky_auto_disable_level;
                if self.sticky_behaviour_disabled || !self.settings.sticky_enabled || auto_disable {
                    Some(BatterySaverTransition::StickyDisabled)
                } else if !self.powered {
                    action(true, REASON_STICKY_RESTORE, true, Some(BatterySaverState::ManualOn), false, false)
                } else { None }
            }
        }
    }
}
