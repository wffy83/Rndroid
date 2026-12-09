// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryControllerImpl's original MAIN battery and power-save publisher.
use crate::{
    broadcast_dispatcher::{BroadcastDispatcher, Registration},
    concurrency::executor_impl::ExecutorImpl,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, IntentFilter, PowerManager, ReceivedIntent};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::null_pointer_failure;
use std::sync::{Arc, Mutex, OnceLock};

const BATTERY_CHANGED: &str = "android.intent.action.BATTERY_CHANGED";
const POWER_SAVE_CHANGED: &str = "android.os.action.POWER_SAVE_MODE_CHANGED";
const ACTIONS: &[&str] = &[BATTERY_CHANGED, POWER_SAVE_CHANGED];
const ADAPTIVE_LONGLIFE: i32 = 4;
const PLUGGED_WIRELESS: i32 = 4;
const STATUS_CHARGING: i32 = 2;
const STATUS_FULL: i32 = 5;

#[derive(Clone, Copy, Default)]
struct State {
    has_battery: bool,
    level: i32,
    plugged_in: bool,
    charging: bool,
    charged: bool,
    charging_source: i32,
    power_save: bool,
    aod_power_save: bool,
    unknown: bool,
    wireless: bool,
    defender: bool,
}

pub(crate) trait BatteryStateChangeCallback: Send + Sync {
    fn level_changed(&self, level: i32, plugged: bool, charging: bool) -> Result<(), CallbackFailure>;
    fn power_save_changed(&self, power_save: bool) -> Result<(), CallbackFailure>;
    fn unknown_state_changed(&self, unknown: bool) -> Result<(), CallbackFailure>;
    fn wireless_changed(&self, _wireless: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn defender_changed(&self, defender: bool) -> Result<(), CallbackFailure>;
}

pub(crate) struct BatteryController {
    power_manager: PowerManager,
    state: Mutex<State>,
    callbacks: Mutex<Vec<Arc<dyn BatteryStateChangeCallback>>>,
    _registration: OnceLock<Arc<Registration>>,
}

impl BatteryController {
    pub(crate) fn new(
        application: InwardApplicationContext, broadcasts: &Arc<BroadcastDispatcher>,
        main: Arc<ExecutorImpl>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let application = application.rooted()?;
        let context = Context::from(&application);
        let power_manager = context.power_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let controller = Arc::new(Self { power_manager, state: Mutex::new(State::default()),
            callbacks: Mutex::new(Vec::new()), _registration: OnceLock::new() });
        let owner = Arc::downgrade(&controller);
        let registration = broadcasts.register(ACTIONS, false, main, Arc::new(move |intent| {
            let Some(controller) = owner.upgrade() else { return Ok(()); };
            match intent.action.as_deref() {
                Some(BATTERY_CHANGED) => {
                    let intent = ReceivedIntent::from_delivery(intent).ok_or_else(null_pointer_failure)?;
                    controller.receive_battery(&intent)
                }
                Some(POWER_SAVE_CHANGED) => controller.update_power_save(),
                _ => Ok(()),
            }
        }))?;
        let _ = controller._registration.set(registration);
        if !controller.state().has_battery {
            let mut filter = IntentFilter::default();
            filter.add_action(BATTERY_CHANGED);
            if let Some(sticky) = context.query_sticky_broadcast(filter)
                .map_err(native_context_sdk::Error::into_callback_failure)? {
                if !controller.state().has_battery {
                    controller.receive_battery(&sticky)?;
                }
            }
        }
        controller.update_power_save()?;
        Ok(controller)
    }

    pub(crate) fn add_callback(&self, callback: Arc<dyn BatteryStateChangeCallback>) -> Result<(), CallbackFailure> {
        self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(callback.clone());
        let state = self.state();
        if !state.has_battery { return Ok(()); }
        callback.level_changed(state.level, state.plugged_in, state.charging)?;
        callback.power_save_changed(state.power_save)?;
        callback.unknown_state_changed(state.unknown)?;
        callback.wireless_changed(state.wireless)?;
        callback.defender_changed(state.defender)
    }

    pub(crate) fn remove_callback(&self, callback: &Arc<dyn BatteryStateChangeCallback>) {
        let retired = {
            let mut callbacks = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            callbacks.iter().position(|registered| Arc::ptr_eq(registered, callback))
                .map(|slot| callbacks.remove(slot))
        };
        drop(retired);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn for_each(&self, mut notify: impl FnMut(&dyn BatteryStateChangeCallback) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let callbacks = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for callback in callbacks {
            notify(callback.as_ref())?;
        }
        Ok(())
    }

    fn receive_battery(&self, intent: &ReceivedIntent) -> Result<(), CallbackFailure> {
        self.state().has_battery = true;
        let level = intent.int_extra("level", 0)?;
        let scale = intent.int_extra("scale", 100)?;
        self.state().level = (100.0 * level as f32 / scale as f32) as i32;
        let source = intent.int_extra("plugged", 0)?;
        {
            let mut state = self.state();
            state.charging_source = source;
            state.plugged_in = source != 0;
        }
        let status = intent.int_extra("status", 1)?;
        let charging = {
            let mut state = self.state();
            state.charged = status == STATUS_FULL;
            state.charging = state.charged || status == STATUS_CHARGING;
            state.charging
        };
        let wireless = charging && intent.int_extra("plugged", 0)? == PLUGGED_WIRELESS;
        if self.set_flag(|state| &mut state.wireless, wireless) {
            self.for_each(|listener| listener.wireless_changed(wireless))?;
        }
        let unknown = !intent.boolean_extra("present", true)?;
        if self.set_flag(|state| &mut state.unknown, unknown) {
            self.for_each(|listener| listener.unknown_state_changed(unknown))?;
        }
        let defender = intent.int_extra("android.os.extra.CHARGING_STATUS", 1)? == ADAPTIVE_LONGLIFE;
        if self.set_flag(|state| &mut state.defender, defender) {
            self.for_each(|listener| listener.defender_changed(defender))?;
        }
        let state = *self.state();
        self.for_each(|listener| listener.level_changed(state.level, state.plugged_in, state.charging))
    }

    fn set_flag(&self, field: impl FnOnce(&mut State) -> &mut bool, value: bool) -> bool {
        std::mem::replace(field(&mut self.state()), value) != value
    }

    pub(crate) fn is_aod_power_save(&self) -> bool { self.state().aod_power_save }

    fn update_power_save(&self) -> Result<(), CallbackFailure> {
        let enabled = self.power_manager.is_power_save_mode()?;
        if self.set_flag(|state| &mut state.power_save, enabled) {
            const SERVICE_TYPE_AOD: i32 = 14;
            let policy = self.power_manager.power_save_state(SERVICE_TYPE_AOD)?
                .ok_or_else(null_pointer_failure)?;
            self.state().aod_power_save = policy.battery_saver_enabled;
            self.for_each(|listener| listener.power_save_changed(enabled))?;
        }
        Ok(())
    }
}
