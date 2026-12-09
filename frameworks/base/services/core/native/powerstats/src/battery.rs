// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original `BatteryTrigger`: one real Context receiver for `ACTION_BATTERY_CHANGED`.

use crate::power_stats_service::{
    logger::{PowerStatsLogger, BATTERY_DROP},
    Result,
};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverRegistrationSpec,
};
use native_framework::native_battery_broadcast_payload::BatteryChangedExtras;
use native_framework::native_intent::IntentFilter;
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "BatteryTrigger";
const ACTION_BATTERY_CHANGED: &str = "android.intent.action.BATTERY_CHANGED";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Retains the one `Context.registerReceiver` result. Unlike Java process teardown, Rust object
/// release must explicitly unregister its ActivityThread dispatcher and AMS registration.
pub struct BatteryTrigger {
    receiver: Option<NativeRegisteredReceiver>,
}

struct BatteryState {
    battery_level: i32,
    logger: Arc<PowerStatsLogger>,
}

struct BatteryLevelReceiver {
    state: Arc<Mutex<BatteryState>>,
}

impl NativeBroadcastReceiver for BatteryLevelReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        // BatteryTrigger.java's String switch throws on a null action. A registered receiver is
        // normally only delivered the matching action, but retain that failure if the callback
        // boundary is malformed instead of interpreting it as a battery-level update.
        let action = delivery
            .intent
            .action
            .as_deref()
            .ok_or_else(|| "BatteryTrigger received an Intent with null action".to_owned())?;
        if action != ACTION_BATTERY_CHANGED {
            return Ok(());
        }

        let new_battery_level = battery_level(&delivery.owner_payload).map_err(|error| error.to_string())?;
        let mut state = lock(&self.state);
        if new_battery_level < state.battery_level {
            // This remains asynchronous Logger message delivery. An error leaves mBatteryLevel
            // unchanged, as a Java exception from logPowerStatsData would skip the assignment.
            state
                .logger
                .log_power_stats_data(BATTERY_DROP)
                .map_err(|error| error.to_string())?;
        }
        state.battery_level = new_battery_level;
        Ok(())
    }
}

impl BatteryTrigger {
    /// `trigger_enabled` is kept to preserve the original test-only disabled-construction path.
    /// Production phase 1000 passes true and uses the existing system ActivityThread's Context
    /// dispatcher; no new Handler, Looper, callback bus, or battery-level injection is created.
    pub(in crate::power_stats_service) fn new(
        activity_thread: &NativeSystemActivityThread,
        logger: Arc<PowerStatsLogger>,
        trigger_enabled: bool,
    ) -> Result<Self> {
        if !trigger_enabled {
            return Ok(Self { receiver: None });
        }

        let state = Arc::new(Mutex::new(BatteryState {
            battery_level: 0,
            logger,
        }));
        let receiver = activity_thread.broadcast_receiver(Box::new(BatteryLevelReceiver {
            state: Arc::clone(&state),
        }));
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_BATTERY_CHANGED);
        let sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: "android".to_owned(),
            feature_id: None,
            receiver_id: None,
            required_permission: None,
            user_id: 0,
            flags: 0,
        })?;

        // Context returns the current sticky Intent; AMS separately schedules its initial
        // delivery. This constructor assignment remains after registration, exactly as Java.
        if let Some(sticky) = sticky {
            // The original constructor has no unregister catch, including failures while
            // reading the returned sticky Intent. Context still retains this receiver.
            let level = battery_level(&sticky.owner_payload)?;
            lock(&state).battery_level = level;
        }
        Ok(Self {
            receiver: Some(receiver),
        })
    }

    /// Mirrors Context.unregisterReceiver for the exact receiver identity created above.
    pub(in crate::power_stats_service) fn release(&mut self) -> Result<()> {
        let Some(receiver) = self.receiver.take() else {
            return Ok(());
        };
        receiver
            .unregister()
            .map_err(|error| -> Box<dyn std::error::Error + Send + Sync> {
                Box::new(BatteryTriggerFailure(error))
            })
    }
}

impl Drop for BatteryTrigger {
    fn drop(&mut self) {
        if let Err(error) = self.release() {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                TAG,
                &format!("Failed to unregister battery receiver during release: {error}"),
            );
        }
    }
}

/// Java's Intent.getIntExtra(EXTRA_LEVEL, 0) default applies to an Intent with no extras. The
/// current BatteryService producer owns the complete NBC2 extras schema; a nonempty payload must
/// therefore pass its full structural validation before its level is consumed.
fn battery_level(owner_payload: &[u8]) -> Result<i32> {
    if owner_payload.is_empty() {
        return Ok(0);
    }
    Ok(BatteryChangedExtras::decode(owner_payload)?.level)
}

#[derive(Debug)]
struct BatteryTriggerFailure(String);

impl std::fmt::Display for BatteryTriggerFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for BatteryTriggerFailure {}
