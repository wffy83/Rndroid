// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native `CachedDeviceStateService` lifecycle and its original state inputs.

use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverRegistrationSpec,
};
use native_framework::native_battery_broadcast_payload::BatteryChangedExtras;
use crate::battery_service::BatteryManagerInternal;
use native_framework::native_cached_device_state::CachedDeviceState;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_intent::IntentFilter;
use crate::native_system_service::{SystemService, PHASE_SYSTEM_SERVICES_READY};
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "CachedDeviceStateService";
const ACTION_BATTERY_CHANGED: &str = "android.intent.action.BATTERY_CHANGED";
const ACTION_SCREEN_ON: &str = "android.intent.action.SCREEN_ON";
const ACTION_SCREEN_OFF: &str = "android.intent.action.SCREEN_OFF";
const SYSTEM_HIGH_PRIORITY: i32 = 1000;
const BATTERY_PLUGGED_NONE: i32 = 0;
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Original `CachedDeviceStateService`, constructed around the system Context and ActivityThread.
pub struct NativeCachedDeviceStateService {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    device_state: CachedDeviceState,
    _receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

impl NativeCachedDeviceStateService {
    /// Construction initializes only CachedDeviceState's original safe defaults.
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
    ) -> Self {
        Self {
            context,
            activity_thread,
            device_state: CachedDeviceState::new(),
            _receiver: Mutex::new(None),
        }
    }

    fn on_system_services_ready(&self) -> Result<(), String> {
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_BATTERY_CHANGED);
        filter.add_action(ACTION_SCREEN_ON);
        filter.add_action(ACTION_SCREEN_OFF);
        filter.priority = SYSTEM_HIGH_PRIORITY;

        let receiver = self
            .activity_thread
            .broadcast_receiver(Box::new(DeviceStateReceiver {
                device_state: self.device_state.clone(),
            }));
        // Context.registerReceiver's sticky return is ignored by the Java service. Registration
        // still precedes both initial queries, so no later state change can be missed.
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: "android".to_owned(),
            feature_id: None,
            receiver_id: None,
            required_permission: None,
            user_id: self.context.user_id() as i32,
            flags: 0,
        }).map_err(|error| error.to_string())?;
        *lock(&self._receiver) = Some(receiver);

        let charging = match BatteryManagerInternal::get() {
            Some(battery) => battery.get_plug_type() != BATTERY_PLUGGED_NONE,
            None => {
                native_framework::native_log_wtf::wtf(
                    native_framework::native_log_wtf::SYSTEM,
                    TAG,
                    "BatteryManager null while starting CachedDeviceStateService",
                    None,
                );
                // Original fail-safe suppresses collection until a real battery update arrives.
                true
            }
        };
        self.device_state.set_charging(charging);

        let interactive = match self.context.power_manager() {
            Ok(Some(power)) => power.is_interactive().map_err(|error| {
                format!(
                    "PowerManager.isInteractive failed while starting CachedDeviceStateService: {error}"
                )
            })?,
            Ok(None) => {
                native_framework::native_log_wtf::wtf(
                    native_framework::native_log_wtf::SYSTEM,
                    TAG,
                    "PowerManager null while starting CachedDeviceStateService",
                    None,
                );
                false
            }
            Err(error) => return Err(format!(
                "PowerManager lookup failed while starting CachedDeviceStateService: {error:?}"
            )),
        };
        self.device_state.set_screen_interactive(interactive);
        Ok(())
    }
}

impl SystemService for NativeCachedDeviceStateService {
    fn name(&self) -> &'static str {
        "com.android.server.CachedDeviceStateService"
    }

    fn on_start(&self) -> Result<(), String> {
        self.device_state.publish_readonly()
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            self.on_system_services_ready()
        } else {
            Ok(())
        }
    }
}

struct DeviceStateReceiver {
    device_state: CachedDeviceState,
}

impl NativeBroadcastReceiver for DeviceStateReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().ok_or_else(|| {
            "CachedDeviceStateService received an Intent with null action".to_owned()
        })?;
        match action {
            ACTION_BATTERY_CHANGED => {
                self.device_state
                    .set_charging(battery_plugged(&delivery.owner_payload)?);
            }
            ACTION_SCREEN_ON => self.device_state.set_screen_interactive(true),
            ACTION_SCREEN_OFF => self.device_state.set_screen_interactive(false),
            _ => {}
        }
        Ok(())
    }
}

fn battery_plugged(owner_payload: &[u8]) -> Result<bool, String> {
    if owner_payload.is_empty() {
        // Intent.getIntExtra(EXTRA_PLUGGED, BATTERY_PLUGGED_NONE).
        return Ok(false);
    }
    BatteryChangedExtras::decode(owner_payload)
        .map(|extras| extras.plugged != BATTERY_PLUGGED_NONE)
        .map_err(|error| error.to_string())
}
