// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original fuelgauge controllers of PowerUsageSummary and BatterySaverSettings:
//! BatteryHeaderPreferenceController, BatterySaverController, BatteryPercentagePreferenceController,
//! BatterySaverButtonPreferenceController, BatterySaverSchedulePreferenceController and
//! BatterySaverStickyPreferenceController, with SettingsLib Utils/BatteryStatus/BatterySaverUtils.
//!
//! Local deviation (BACKLOG): BatteryInfoLoader's BatteryUsageStats estimate is not ported, so
//! BatteryInfo.remainingLabel stays null and the header shows Utils.getBatteryStatus; the
//! incompatible-charger (UsbManager port status) check is not ported. Utils.formatPercentage
//! uses the ASCII "N%" form.
use crate::homepage_resources as r;
use crate::sub_controllers::{ControllerContext, PreferenceState};
use native_activity_client::Activity;
use native_context_sdk::{IntentFilter, ReceivedIntent};
use native_handler_runtime::CallbackFailure;
use native_intent_sdk::Intent;
use native_system_resources_client::Resources;

const ACTION_BATTERY_CHANGED: &str = "android.intent.action.BATTERY_CHANGED";
const BATTERY_STATUS_UNKNOWN: i32 = 1;
const BATTERY_STATUS_CHARGING: i32 = 2;
const BATTERY_STATUS_DISCHARGING: i32 = 3;
const BATTERY_STATUS_NOT_CHARGING: i32 = 4;
const BATTERY_STATUS_FULL: i32 = 5;
const BATTERY_PLUGGED_AC: i32 = 1;
const BATTERY_PLUGGED_USB: i32 = 2;
const BATTERY_PLUGGED_DOCK: i32 = 8;
const CHARGING_POLICY_DEFAULT: i32 = 1;
const CHARGING_POLICY_ADAPTIVE_LONGLIFE: i32 = 4;
const DEFAULT_CHARGING_VOLTAGE_MICRO_VOLT: i32 = 5_000_000;
const POWER_SAVE_MODE_TRIGGER_PERCENTAGE: i32 = 0;
const POWER_SAVE_MODE_TRIGGER_DYNAMIC: i32 = 1;
const DEFAULT_STICKY_SHUTOFF_LEVEL: i32 = 90;
const SYSUI_PACKAGE: &str = "com.android.systemui";
const ACTION_SHOW_AUTO_SAVER_SUGGESTION: &str =
    "PNW.autoSaverSuggestion";
const ACTION_SAVER_STATE_MANUAL_UPDATE: &str =
    "com.android.settingslib.fuelgauge.ACTION_SAVER_STATE_MANUAL_UPDATE";
const EXTRA_CONFIRM_TEXT_ONLY: &str = "extra_confirm_only";
const EXTRA_POWER_SAVE_MODE_MANUAL_ENABLED_REASON: &str =
    "extra_power_save_mode_manual_enabled_reason";
const EXTRA_POWER_SAVE_MODE_MANUAL_ENABLED: &str = "extra_power_save_mode_manual_enabled";
/// BatterySaverLogging.SAVER_ENABLED_SETTINGS.
const SAVER_ENABLED_SETTINGS: i32 = 3;
const FLAG_RECEIVER_FOREGROUND: i32 = 0x1000_0000;
const AUTO_SAVER_SUGGESTION_START_NTH: i32 = 4;
const AUTO_SAVER_SUGGESTION_END_NTH: i32 = 8;

fn utf16(text: &str) -> Vec<u16> { text.encode_utf16().collect() }

/// Utils.formatPercentage(int).
pub(crate) fn format_percentage(percentage: i32) -> String { format!("{percentage}%") }

fn format_string(resources: &Resources, id: u32, argument: &str) -> Option<String> {
    resources.string(id).ok().map(|text| text.replace("%1$s", argument))
}

/// The sticky ACTION_BATTERY_CHANGED Intent (BatteryUtils.getBatteryIntent:
/// registerReceiver(null, IntentFilter(ACTION_BATTERY_CHANGED))).
fn battery_intent(activity: &Activity) -> Result<Option<ReceivedIntent>, CallbackFailure> {
    let Some(application) = (activity.application_context())? else { return Ok(None) };
    let context = native_context_sdk::Context::from(&application);
    let mut filter = IntentFilter::default();
    filter.add_action(ACTION_BATTERY_CHANGED);
    context.query_sticky_broadcast(filter).map_err(native_context_sdk::Error::into_callback_failure)
}

/// SettingsLib BatteryStatus fields read from one battery broadcast.
struct BatteryStatus {
    status: i32,
    plugged: i32,
    level: i32,
    charging_status: i32,
    present: bool,
    max_charging_wattage: i32,
}

impl BatteryStatus {
    fn new(intent: &ReceivedIntent) -> Result<Self, CallbackFailure> {
        let max_current = intent.int_extra("max_charging_current", -1)?;
        let mut max_voltage = intent.int_extra("max_charging_voltage", -1)?;
        if max_voltage <= 0 {
            max_voltage = DEFAULT_CHARGING_VOLTAGE_MICRO_VOLT;
        }
        Ok(Self {
            status: intent.int_extra("status", BATTERY_STATUS_UNKNOWN)?,
            plugged: intent.int_extra("plugged", 0)?,
            level: battery_level(intent)?,
            charging_status: intent.int_extra("android.os.extra.CHARGING_STATUS", CHARGING_POLICY_DEFAULT)?,
            present: intent.boolean_extra("present", true)?,
            max_charging_wattage: if max_current > 0 {
                (max_current / 1000) * (max_voltage / 1000)
            } else {
                -1
            },
        })
    }
    fn is_charged(&self) -> bool { self.status == BATTERY_STATUS_FULL || self.level >= 100 }
    fn is_plugged_in_wired(&self) -> bool {
        self.plugged == BATTERY_PLUGGED_AC || self.plugged == BATTERY_PLUGGED_USB
    }
}

/// Utils.getBatteryLevel.
fn battery_level(intent: &ReceivedIntent) -> Result<i32, CallbackFailure> {
    let level = intent.int_extra("level", 0)?;
    let scale = intent.int_extra("scale", 100)?;
    Ok(if scale == 0 { 0 } else { level * 100 / scale })
}

/// Utils.getBatteryStatus(context, intent, compactStatus = false).
fn battery_status_label(resources: &Resources, status: &BatteryStatus) -> Option<String> {
    let id = if status.is_charged() {
        r::STR_BATTERY_INFO_STATUS_FULL
    } else if status.status == BATTERY_STATUS_CHARGING {
        if status.is_plugged_in_wired() {
            let slow = resources.integer(r::INT_CONFIG_CHARGING_SLOWLY_THRESHOLD).unwrap_or(0);
            let fast = resources.integer(r::INT_CONFIG_CHARGING_FAST_THRESHOLD).unwrap_or(0);
            let watts = status.max_charging_wattage;
            if watts <= 0 {
                r::STR_BATTERY_INFO_STATUS_CHARGING
            } else if watts < slow {
                r::STR_BATTERY_INFO_STATUS_CHARGING_SLOW
            } else if watts > fast {
                r::STR_BATTERY_INFO_STATUS_CHARGING_FAST
            } else {
                r::STR_BATTERY_INFO_STATUS_CHARGING
            }
        } else if status.plugged == BATTERY_PLUGGED_DOCK {
            r::STR_BATTERY_INFO_STATUS_CHARGING_DOCK
        } else {
            r::STR_BATTERY_INFO_STATUS_CHARGING_WIRELESS
        }
    } else if status.status == BATTERY_STATUS_DISCHARGING {
        r::STR_BATTERY_INFO_STATUS_DISCHARGING
    } else if status.status == BATTERY_STATUS_NOT_CHARGING {
        r::STR_BATTERY_INFO_STATUS_NOT_CHARGING
    } else {
        r::STR_BATTERY_INFO_STATUS_UNKNOWN
    };
    resources.string(id).ok()
}

/// Utils.isBatteryPresent.
pub(crate) fn is_battery_present(ctx: &ControllerContext<'_>) -> Result<bool, CallbackFailure> {
    match battery_intent(ctx.activity)? {
        Some(intent) => intent.boolean_extra("present", true),
        None => Ok(true),
    }
}

/// TopLevelBatteryPreferenceController label from BatteryService's current state.
pub(crate) fn battery_summary(activity: &Activity, resources: &Resources) -> Result<Option<String>, CallbackFailure> {
    let Some(intent) = battery_intent(activity)? else { return Ok(None) };
    let status = BatteryStatus::new(&intent)?;
    if !status.present {
        return Ok(resources.string(r::STR_BATTERY_MISSING_MESSAGE).ok());
    }
    let percent = format_percentage(status.level);
    if status.plugged == 0 {
        return Ok(Some(percent));
    }
    if status.charging_status == CHARGING_POLICY_ADAPTIVE_LONGLIFE
        && status.status != BATTERY_STATUS_FULL {
        return Ok(format_string(resources, r::STR_POWER_CHARGING_LIMITED, &percent));
    }
    if status.level == 100 {
        return Ok(Some(percent));
    }
    Ok(battery_status_label(resources, &status).and_then(|state| {
        format_string(resources, r::STR_POWER_CHARGING, &percent).map(|label| label.replace("%2$s", &state))
    }))
}

/// The battery header's bound values: usage summary, bottom summary and percent.
pub(crate) struct BatteryHeader {
    pub usage_summary: String,
    pub bottom_summary: Option<String>,
    pub percent: i32,
}

/// BatteryHeaderPreferenceController.updateHeaderPreference(BatteryInfo) with the BatteryInfo
/// that BatteryInfo.getBatteryInfo builds from the sticky broadcast.
pub(crate) fn battery_header(ctx: &ControllerContext<'_>)
    -> Result<Option<BatteryHeader>, CallbackFailure> {
    let Some(intent) = battery_intent(ctx.activity)? else { return Ok(None) };
    let status = BatteryStatus::new(&intent)?;
    // formatBatteryPercentageText: expandTemplate(battery_header_title_alternate, level).
    let usage_summary = ctx.resources.string(r::STR_BATTERY_HEADER_TITLE_ALTERNATE)
        .map_err(|error| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound, error)))?
        .replace("^1", &status.level.to_string());
    // generateLabel: no remaining estimate, so status only; Battery Defender shows none.
    let discharging = status.plugged == 0;
    let bottom_summary = if status.charging_status == CHARGING_POLICY_ADAPTIVE_LONGLIFE && !discharging {
        None
    } else {
        battery_status_label(ctx.resources, &status)
    };
    Ok(Some(BatteryHeader { usage_summary, bottom_summary, percent: status.level }))
}

fn global_int(ctx: &ControllerContext<'_>, key: &str, default: i32) -> i32 {
    ctx.settings.and_then(|s| s.global_int(key, default).ok()).unwrap_or(default)
}

/// BatterySaverUtils.revertScheduleToNoneIfNeeded.
fn revert_schedule_to_none_if_needed(ctx: &ControllerContext<'_>) -> Result<(), CallbackFailure> {
    if global_int(ctx, "automatic_power_save_mode", POWER_SAVE_MODE_TRIGGER_PERCENTAGE)
        == POWER_SAVE_MODE_TRIGGER_DYNAMIC {
        if let Some(settings) = ctx.settings {
            settings.global_put_int("low_power_trigger_level", 0)?;
            settings.global_put_int("automatic_power_save_mode", POWER_SAVE_MODE_TRIGGER_PERCENTAGE)?;
        }
    }
    Ok(())
}

fn is_power_save_mode(ctx: &ControllerContext<'_>) -> Result<bool, CallbackFailure> {
    let manager = ctx.activity.power_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    manager.is_power_save_mode()
}

/// The fuelgauge row state by preference key; None when the key is not a fuelgauge row.
pub(crate) fn state(key: &str, default_summary: Option<&str>, ctx: &ControllerContext<'_>)
    -> Result<Option<PreferenceState>, CallbackFailure> {
    Ok(Some(match key {
        "battery_header" => {
            let header = battery_header(ctx)?;
            PreferenceState { enabled: true, checked: None,
                summary: header.and_then(|header| header.bottom_summary) }
        }
        // BatterySaverController.getSummary (revertScheduleToNoneIfNeeded runs at construction).
        "battery_saver_summary" => {
            revert_schedule_to_none_if_needed(ctx)?;
            let summary = if is_power_save_mode(ctx)? {
                ctx.resources.string(r::STR_BATTERY_SAVER_ON_SUMMARY).ok()
            } else if global_int(ctx, "automatic_power_save_mode", POWER_SAVE_MODE_TRIGGER_PERCENTAGE)
                == POWER_SAVE_MODE_TRIGGER_PERCENTAGE {
                let percent = global_int(ctx, "low_power_trigger_level", 0);
                if percent != 0 {
                    format_string(ctx.resources, r::STR_BATTERY_SAVER_OFF_SCHEDULED_SUMMARY, &format_percentage(percent))
                } else {
                    ctx.resources.string(r::STR_BATTERY_SAVER_OFF_SUMMARY).ok()
                }
            } else {
                ctx.resources.string(r::STR_BATTERY_SAVER_PREF_AUTO_ROUTINE_SUMMARY).ok()
            };
            PreferenceState { enabled: true, checked: None, summary }
        }
        // BatteryPercentagePreferenceController.updateState.
        "battery_percentage" => {
            let setting = ctx.settings.and_then(|s| s.system_string("status_bar_show_battery_percent").ok().flatten())
                .and_then(|value| value.parse::<i32>().ok()).unwrap_or(0);
            PreferenceState { enabled: true, checked: Some(setting == 1),
                summary: default_summary.map(str::to_owned) }
        }
        // BatterySaverButtonPreferenceController: isChecked, and BatterySaverReceiver's
        // onBatteryChanged(pluggedIn) -> setEnabled(!pluggedIn).
        "battery_saver" => {
            let plugged = match battery_intent(ctx.activity)? {
                Some(intent) => intent.int_extra("plugged", 0)? != 0,
                None => false,
            };
            PreferenceState { enabled: !plugged, checked: Some(is_power_save_mode(ctx)?), summary: None }
        }
        // BatterySaverSchedulePreferenceController.getSummary.
        "battery_saver_schedule" => {
            revert_schedule_to_none_if_needed(ctx)?;
            let threshold = global_int(ctx, "low_power_trigger_level", 0);
            let percentage = global_int(ctx, "automatic_power_save_mode", POWER_SAVE_MODE_TRIGGER_PERCENTAGE)
                == POWER_SAVE_MODE_TRIGGER_PERCENTAGE && threshold > 0;
            let summary = if percentage {
                format_string(ctx.resources, r::STR_BATTERY_SAVER_AUTO_PERCENTAGE_SUMMARY, &format_percentage(threshold))
            } else {
                ctx.resources.string(r::STR_BATTERY_SAVER_AUTO_NO_SCHEDULE).ok()
            };
            PreferenceState { enabled: true, checked: None, summary }
        }
        // BatterySaverStickyPreferenceController.updateState / refreshSummary.
        "battery_saver_sticky" => {
            let level = global_int(ctx, "low_power_sticky_auto_disable_level", DEFAULT_STICKY_SHUTOFF_LEVEL);
            PreferenceState {
                enabled: true,
                checked: Some(global_int(ctx, "low_power_sticky_auto_disable_enabled", 1) == 1),
                summary: format_string(ctx.resources, r::STR_BATTERY_SAVER_STICKY_DESCRIPTION_NEW, &format_percentage(level)),
            }
        }
        _ => return Ok(None),
    }))
}

/// Preference titles that controllers replace in updateState.
pub(crate) fn title(key: &str, ctx: &ControllerContext<'_>) -> Option<String> {
    match key {
        "battery_saver_sticky" => {
            let level = global_int(ctx, "low_power_sticky_auto_disable_level", DEFAULT_STICKY_SHUTOFF_LEVEL);
            format_string(ctx.resources, r::STR_BATTERY_SAVER_STICKY_TITLE_PERCENTAGE, &format_percentage(level))
        }
        _ => None,
    }
}

/// getAvailabilityStatus for fuelgauge controllers; None when not a fuelgauge controller.
pub(crate) fn is_available(controller: &str, ctx: &ControllerContext<'_>)
    -> Result<Option<bool>, CallbackFailure> {
    Ok(Some(match controller {
        // BatteryHeaderPreferenceController.displayPreference hides it without a battery.
        "com.android.settings.fuelgauge.BatteryHeaderPreferenceController" => is_battery_present(ctx)?,
        "com.android.settings.display.BatteryPercentagePreferenceController" => {
            is_battery_present(ctx)? && ctx.resources
                .boolean(r::ANDROID_BOOL_CONFIG_BATTERY_PERCENTAGE_SETTING_AVAILABLE).unwrap_or(true)
        }
        "com.android.settings.fuelgauge.BatterySaverController"
        | "com.android.settings.fuelgauge.batterysaver.BatterySaverButtonPreferenceController"
        | "com.android.settings.fuelgauge.batterysaver.BatterySaverSchedulePreferenceController"
        | "com.android.settings.fuelgauge.batterysaver.BatterySaverStickyPreferenceController" => true,
        // BatteryTipPreferenceController: no tip is loaded, so the CardPreference stays hidden.
        "com.android.settings.fuelgauge.batterytip.BatteryTipPreferenceController" => false,
        _ => return Ok(None),
    }))
}

fn send_system_ui_broadcast(ctx: &ControllerContext<'_>, action: &str,
    extras: impl FnOnce(&Intent) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    let intent = Intent::new_action(Some(&utf16(action)))?;
    intent.set_flags(FLAG_RECEIVER_FOREGROUND)?;
    intent.set_package(Some(&utf16(SYSUI_PACKAGE)))?;
    extras(&intent)?;
    ctx.activity.send_broadcast(&intent)
}

/// BatterySaverUtils.setPowerSaveMode(context, enable, needFirstTimeWarning = false,
/// SAVER_ENABLED_SETTINGS).
fn set_power_save_mode(ctx: &ControllerContext<'_>, enable: bool) -> Result<bool, CallbackFailure> {
    if enable {
        // setBatterySaverConfirmationAcknowledged.
        if let Some(settings) = ctx.settings {
            settings.secure_put_int("low_power_warning_acknowledged", 1)?;
            settings.secure_put_int("extra_low_power_warning_acknowledged", 1)?;
        }
    }
    let manager = ctx.activity.power_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !manager.set_power_save_mode_enabled(enable)? {
        return Ok(false);
    }
    if enable {
        if let Some(settings) = ctx.settings {
            let count = settings.secure_int("low_power_manual_activation_count", 0)
                .map_err(|error| error.into_callback_failure())? + 1;
            settings.secure_put_int("low_power_manual_activation_count", count)?;
            let (start, end) = suggestion_parameters(ctx);
            if count >= start && count <= end && global_int(ctx, "low_power_trigger_level", 0) == 0
                && settings.secure_int("suppress_auto_battery_saver_suggestion", 0)
                    .map_err(|error| error.into_callback_failure())? == 0 {
                send_system_ui_broadcast(ctx, ACTION_SHOW_AUTO_SAVER_SUGGESTION, |intent| {
                    intent.put_boolean_extra(EXTRA_CONFIRM_TEXT_ONLY, false).map(|_| ())
                })?;
            }
        }
    }
    // recordBatterySaverEnabledReason.
    send_system_ui_broadcast(ctx, ACTION_SAVER_STATE_MANUAL_UPDATE, |intent| {
        intent.put_int_extra(EXTRA_POWER_SAVE_MODE_MANUAL_ENABLED_REASON, SAVER_ENABLED_SETTINGS)?;
        intent.put_boolean_extra(EXTRA_POWER_SAVE_MODE_MANUAL_ENABLED, enable).map(|_| ())
    })?;
    Ok(true)
}

/// BatterySaverUtils.Parameters over Global.LOW_POWER_MODE_SUGGESTION_PARAMS.
fn suggestion_parameters(ctx: &ControllerContext<'_>) -> (i32, i32) {
    let mut start = AUTO_SAVER_SUGGESTION_START_NTH;
    let mut end = AUTO_SAVER_SUGGESTION_END_NTH;
    if let Some(value) = ctx.settings.and_then(|s| s.global_string("low_power_mode_suggestion_params").ok().flatten()) {
        for pair in value.split(',') {
            let mut parts = pair.splitn(2, '=');
            match (parts.next().map(str::trim), parts.next().and_then(|v| v.trim().parse::<i32>().ok())) {
                (Some("start_nth"), Some(v)) => start = v,
                (Some("end_nth"), Some(v)) => end = v,
                _ => {}
            }
        }
    }
    (start, end)
}

/// handlePreferenceTreeClick / onPreferenceChange for fuelgauge rows.
pub(crate) fn handle_click(key: &str, new_checked: Option<bool>, ctx: &ControllerContext<'_>)
    -> Result<Option<bool>, CallbackFailure> {
    Ok(Some(match key {
        "battery_percentage" => {
            let Some(show) = new_checked else { return Ok(Some(false)) };
            if let Some(settings) = ctx.settings {
                settings.system_put_string("status_bar_show_battery_percent", Some(if show { "1" } else { "0" }))?;
            }
            true
        }
        "battery_saver" => {
            let Some(enable) = new_checked else { return Ok(Some(false)) };
            set_power_save_mode(ctx, enable)?;
            true
        }
        "battery_saver_sticky" => {
            let Some(checked) = new_checked else { return Ok(Some(false)) };
            if let Some(settings) = ctx.settings {
                settings.global_put_int("low_power_sticky_auto_disable_enabled", i32::from(checked))?;
            }
            true
        }
        _ => return Ok(None),
    }))
}
