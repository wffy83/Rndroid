// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceIdleController.Constants resource initialization and DeviceConfig listener.
//! Only the currently registered owner's fields are stored here; no shared cache is duplicated.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{NativeDeviceConfigProperties, NativeDeviceConfigListenerRegistration};
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;

mod ids { include!(concat!(env!("OUT_DIR"), "/device_idle_resource_ids.rs")); }

#[derive(Clone, Copy)]
enum Value { Long(i64), Float(f32), Bool(bool) }
pub(in crate::native_device_idle) struct Constants {
    defaults: BTreeMap<&'static str, Value>,
    values: BTreeMap<&'static str, Value>,
    pub(in crate::native_device_idle) registration: Option<NativeDeviceConfigListenerRegistration>,
}

impl Constants {
    pub(in crate::native_device_idle) fn new(context: &NativeApplicationContext, ids: [u32; 34])
        -> Result<Self, CallbackFailure> {
        // initDefault reads every original resource, even when auto-power modes are disabled.
        // AOSP COMPRESS_TIME is false, so getTimeout returns each resource unchanged.
        let mut defaults = BTreeMap::new();
        defaults.insert("flex_time_short", Value::Long(context.context_integer_classified(ids[0]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_after_inactive_to", Value::Long(context.context_integer_classified(ids[1]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_idle_to", Value::Long(context.context_integer_classified(ids[2]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_idle_to_initial_flex", Value::Long(context.context_integer_classified(ids[3]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_max_idle_to_flex", Value::Long(context.context_integer_classified(ids[4]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_idle_factor", Value::Float(context.context_float(ids[5]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("light_max_idle_to", Value::Long(context.context_integer_classified(ids[6]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_idle_maintenance_min_budget", Value::Long(context.context_integer_classified(ids[7]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("light_idle_maintenance_max_budget", Value::Long(context.context_integer_classified(ids[8]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("min_light_maintenance_time", Value::Long(context.context_integer_classified(ids[9]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("min_deep_maintenance_time", Value::Long(context.context_integer_classified(ids[10]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("inactive_to", Value::Long(context.context_integer_classified(ids[11]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("sensing_to", Value::Long(context.context_integer_classified(ids[12]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("locating_to", Value::Long(context.context_integer_classified(ids[13]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("location_accuracy", Value::Float(context.context_float(ids[14]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("motion_inactive_to", Value::Long(context.context_integer_classified(ids[15]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("motion_inactive_to_flex", Value::Long(context.context_integer_classified(ids[16]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("idle_after_inactive_to", Value::Long(context.context_integer_classified(ids[17]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("idle_pending_to", Value::Long(context.context_integer_classified(ids[18]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("max_idle_pending_to", Value::Long(context.context_integer_classified(ids[19]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("idle_pending_factor", Value::Float(context.context_float(ids[20]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("quick_doze_delay_to", Value::Long(context.context_integer_classified(ids[21]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("idle_to", Value::Long(context.context_integer_classified(ids[22]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("max_idle_to", Value::Long(context.context_integer_classified(ids[23]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("idle_factor", Value::Float(context.context_float(ids[24]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("min_time_to_alarm", Value::Long(context.context_integer_classified(ids[25]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("max_temp_app_allowlist_duration_ms", Value::Long(context.context_integer_classified(ids[26]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("mms_temp_app_allowlist_duration_ms", Value::Long(context.context_integer_classified(ids[27]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("sms_temp_app_allowlist_duration_ms", Value::Long(context.context_integer_classified(ids[28]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("notification_allowlist_duration_ms", Value::Long(context.context_integer_classified(ids[29]).map_err(crate::native_device_idle::injector::resource_failure)? as i64));
        defaults.insert("wait_for_unlock", Value::Bool(context.context_boolean_classified(ids[30]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("pre_idle_factor_long", Value::Float(context.context_float(ids[31]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("pre_idle_factor_short", Value::Float(context.context_float(ids[32]).map_err(crate::native_device_idle::injector::resource_failure)?));
        defaults.insert("use_window_alarms", Value::Bool(context.context_boolean_classified(ids[33]).map_err(crate::native_device_idle::injector::resource_failure)?));
        let mut values = defaults.clone();
        if native_activity_manager_framework_client::is_small_battery_device()? {
            values.insert("inactive_to", Value::Long(15 * 60_000));
            values.insert("idle_after_inactive_to", Value::Long(15 * 60_000));
            // The onPropertiesChanged default for these two fields is also the small-battery
            // constant, not the resource default; no other resource/default is changed.
            defaults.insert("inactive_to", Value::Long(15 * 60_000));
            defaults.insert("idle_after_inactive_to", Value::Long(15 * 60_000));
        }
        Ok(Self { defaults, values, registration: None })
    }
    pub(in crate::native_device_idle) fn apply(&mut self, properties: NativeDeviceConfigProperties) {
        for (key, raw) in &properties.properties {
            let Some((&name, &default)) = self.defaults.get_key_value(key.as_str()) else {
                native_log_output::error(native_log_output::SYSTEM, "DeviceIdleController",
                    &format!("Unknown configuration key: {key}"));
                continue;
            };
            let value = match default {
                Value::Long(default) => Value::Long(native_device_config_properties::get_long(
                    &properties.properties, name, default)),
                Value::Bool(default) => Value::Bool(raw.as_deref()
                    .map_or(default, |text| text.eq_ignore_ascii_case("true"))),
                Value::Float(default) => {
                    let mut value = raw.as_deref().map_or(default, |text|
                        match native_float_client::parse(text) {
                            Ok(value) => value,
                            Err(_) => {
                                native_log_output::error(native_log_output::MAIN, "DeviceConfig",
                                    &format!("Parsing float failed for {name}"));
                                default
                            }
                        });
                    // Original Math.max(1, value) preserves NaN rather than Rust f32::max.
                    if name == "light_idle_factor" && value < 1.0 { value = 1.0; }
                    Value::Float(value)
                }
            };
            self.values.insert(name, value);
        }
    }
    pub(in crate::native_device_idle) fn wait_for_unlock(&self) -> bool {
        match self.values["wait_for_unlock"] { Value::Bool(value) => value, _ => unreachable!() }
    }
    pub(in crate::native_device_idle) fn max_temp_duration(&self) -> i64 {
        match self.values["max_temp_app_allowlist_duration_ms"] { Value::Long(value) => value, _ => unreachable!() }
    }
}

/// IDs from the original framework-res R inventory, never default or RRO-selected values.
pub(in crate::native_device_idle) fn resource_ids() -> [u32; 34] {
    [ids::DEVICE_IDLE_FLEX_TIME_SHORT_MS, ids::DEVICE_IDLE_LIGHT_AFTER_INACTIVE_TO_MS, ids::DEVICE_IDLE_LIGHT_IDLE_TO_MS, ids::DEVICE_IDLE_LIGHT_IDLE_TO_INIT_FLEX_MS, ids::DEVICE_IDLE_LIGHT_IDLE_TO_MAX_FLEX_MS, ids::DEVICE_IDLE_LIGHT_IDLE_FACTOR, ids::DEVICE_IDLE_LIGHT_MAX_IDLE_TO_MS, ids::DEVICE_IDLE_LIGHT_IDLE_MAINTENANCE_MIN_BUDGET_MS, ids::DEVICE_IDLE_LIGHT_IDLE_MAINTENANCE_MAX_BUDGET_MS, ids::DEVICE_IDLE_MIN_LIGHT_MAINTENANCE_TIME_MS, ids::DEVICE_IDLE_MIN_DEEP_MAINTENANCE_TIME_MS, ids::DEVICE_IDLE_INACTIVE_TO_MS, ids::DEVICE_IDLE_SENSING_TO_MS, ids::DEVICE_IDLE_LOCATING_TO_MS, ids::DEVICE_IDLE_LOCATION_ACCURACY, ids::DEVICE_IDLE_MOTION_INACTIVE_TO_MS, ids::DEVICE_IDLE_MOTION_INACTIVE_TO_FLEX_MS, ids::DEVICE_IDLE_IDLE_AFTER_INACTIVE_TO_MS, ids::DEVICE_IDLE_IDLE_PENDING_TO_MS, ids::DEVICE_IDLE_MAX_IDLE_PENDING_TO_MS, ids::DEVICE_IDLE_IDLE_PENDING_FACTOR, ids::DEVICE_IDLE_QUICK_DOZE_DELAY_TO_MS, ids::DEVICE_IDLE_IDLE_TO_MS, ids::DEVICE_IDLE_MAX_IDLE_TO_MS, ids::DEVICE_IDLE_IDLE_FACTOR, ids::DEVICE_IDLE_MIN_TIME_TO_ALARM_MS, ids::DEVICE_IDLE_MAX_TEMP_APP_ALLOWLIST_DURATION_MS, ids::DEVICE_IDLE_MMS_TEMP_APP_ALLOWLIST_DURATION_MS, ids::DEVICE_IDLE_SMS_TEMP_APP_ALLOWLIST_DURATION_MS, ids::DEVICE_IDLE_NOTIFICATION_ALLOWLIST_DURATION_MS, ids::DEVICE_IDLE_WAIT_FOR_UNLOCK, ids::DEVICE_IDLE_PRE_IDLE_FACTOR_LONG, ids::DEVICE_IDLE_PRE_IDLE_FACTOR_SHORT, ids::DEVICE_IDLE_USE_WINDOW_ALARMS]
}
pub(in crate::native_device_idle) fn framework_ids() -> crate::native_device_idle::DeviceIdleResourceIds {
    crate::native_device_idle::DeviceIdleResourceIds {
        enable_auto_power_modes: ids::CONFIG_ENABLEAUTOPOWERMODES,
        prefetch_location: ids::CONFIG_AUTOPOWERMODEPREFETCHLOCATION,
        use_motion_sensor: ids::CONFIG_AUTOPOWERMODEUSEMOTIONSENSOR,
        motion_sensor: ids::CONFIG_AUTOPOWERMODEANYMOTIONSENSOR,
        prefer_wrist_tilt: ids::CONFIG_AUTOPOWERMODEPREFERWRISTTILT,
        threshold_angle: ids::CONFIG_AUTOPOWERMODETHRESHOLDANGLE,
    }
}
