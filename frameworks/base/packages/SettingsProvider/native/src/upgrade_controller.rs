// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider.UpgradeController for the original SettingsState tables.
//! Applies the source's version steps to the same records used by SettingsState.
use super::bootstrap::{framework_ids, ids, SettingsBootstrapError, SettingsDatabaseResources};
use super::{
    JavaString, SettingsDocument, SettingsTable, SettingsWriteRequest, SYSTEM_PACKAGE_NAME,
};

type Result<T> = std::result::Result<T, SettingsBootstrapError>;

/// Original system inputs and side effects used by SettingsProvider migrations.
pub trait UpgradeEnvironment: Send + Sync {
    /// Reads PackageManager's current device-upgrade flag.
    fn is_device_upgrading(&self) -> Result<bool>;
    /// Returns package UIDs and names eligible for the legacy SSAID migration.
    fn legacy_ssaid_packages(&self, user: i32) -> Result<Vec<(u32, String)>>;
    /// Reads the user's unknown-source installation restriction.
    fn unknown_sources_restricted(&self, user: i32) -> Result<bool>;
    /// Returns the enabled-by-default VR listener components from SystemConfig.
    fn default_vr_listeners(&self) -> Result<Vec<String>>;
    /// Determines whether the named caller is a system package for this user.
    fn is_system_package(&self, user: i32, package: &str) -> Result<bool>;
    /// Enables the two-button navigation overlay for the current Android user.
    fn set_two_button_navigation(&self) -> Result<()>;
    /// Switches an old gestural overlay and returns the original-to-new inset ratio.
    fn migrate_gestural_overlay(&self, user: i32, inset_resource: u32) -> Result<Option<f32>>;
    /// Returns the old and system menu components when both are installed.
    fn accessibility_menu_migration(&self, user: i32) -> Result<Option<(String, String)>>;
    /// Checks the system feature using PackageManager.
    fn has_system_feature(&self, feature: &str) -> Result<bool>;
}

struct Table<'a> {
    state: &'a mut SettingsDocument,
    kind: SettingsTable,
    user: i32,
}
impl Table<'_> {
    fn has(&self, name: &str) -> bool {
        self.state.setting(name).is_some()
    }

    fn value(&self, name: &str) -> Option<String> {
        self.state
            .setting(name)?
            .value
            .as_ref()
            .map(|value| String::from_utf16_lossy(&value.0))
    }

    fn is(&self, name: &str, expected: &str) -> bool {
        self.value(name).as_deref() == Some(expected)
    }

    fn write(
        &mut self,
        name: &str,
        value: Option<&str>,
        default: bool,
        restore: bool,
    ) -> Result<()> {
        self.state
            .put_provider_setting(&SettingsWriteRequest {
                table: self.kind,
                user_id: self.user,
                name,
                value,
                tag: None,
                make_default: default,
                package_name: SYSTEM_PACKAGE_NAME,
                calling_package_is_system: true,
                force_non_system_package: false,
                overrideable_by_restore: restore,
                critical: true,
            })
            .map(|_| ())
            .map_err(|error| SettingsBootstrapError::Original(error.into_callback_failure()))
    }

    fn put(&mut self, name: &str, value: &str) -> Result<()> {
        self.write(name, Some(value), true, true)
    }

    fn init(&mut self, name: &str, value: impl FnOnce() -> Result<String>) -> Result<()> {
        if !self.has(name) {
            self.put(name, &value()?)?;
        }
        Ok(())
    }

    fn optional_text(&mut self, name: &str, value: impl FnOnce() -> Result<String>) -> Result<()> {
        if self.value(name).is_none() {
            let value = value()?;
            if !value.is_empty() {
                self.put(name, &value)?;
            }
        }
        Ok(())
    }

    fn delete(&mut self, name: &str) {
        self.state.delete_setting(name);
    }

    fn mute_stream(&mut self, mask: i32) -> Result<()> {
        const NAME: &str = "mute_streams_affected";
        if self.has(NAME) {
            match self.value(NAME).and_then(|value| value.parse::<i32>().ok()) {
                Some(value) if value & mask == 0 => self.put(NAME, &(value | mask).to_string())?,
                Some(_) => {}
                None => self.delete(NAME),
            }
        }
        Ok(())
    }

    fn repair_system_defaults(&mut self, environment: &dyn UpgradeEnvironment) -> Result<()> {
        for entry in self.state.settings.clone() {
            let system = entry.package_name == SYSTEM_PACKAGE_NAME
                || environment.is_system_package(self.user, &entry.package_name)?;
            if system {
                let value = entry
                    .value
                    .as_ref()
                    .map(|value| String::from_utf16_lossy(&value.0));
                let tag = entry
                    .tag
                    .as_ref()
                    .map(|tag| String::from_utf16_lossy(&tag.0));
                self.state
                    .put_provider_setting(&SettingsWriteRequest {
                        table: self.kind,
                        user_id: self.user,
                        name: &entry.name,
                        value: value.as_deref(),
                        tag: tag.as_deref(),
                        make_default: true,
                        package_name: &entry.package_name,
                        calling_package_is_system: true,
                        force_non_system_package: false,
                        overrideable_by_restore: true,
                        critical: true,
                    })
                    .map_err(|error| {
                        SettingsBootstrapError::Original(error.into_callback_failure())
                    })?;
            } else if entry.default_from_system && entry.default_value.is_some() {
                let index = self
                    .state
                    .settings
                    .iter()
                    .position(|row| row.name == entry.name)
                    .expect("upgrade owns the SettingsState document");
                let id = self.state.allocate_id();
                let record = &mut self.state.settings[index];
                record.id = id;
                record.default_from_system = false;
                record.default_value = None;
                record.tag = None;
            }
        }
        Ok(())
    }
}

fn input(detail: String) -> SettingsBootstrapError {
    SettingsBootstrapError::DefaultInput { detail }
}
fn boolean(value: bool) -> &'static str {
    if value {
        "1"
    } else {
        "0"
    }
}

pub(super) fn upgrade_system_user(
    global: &mut SettingsDocument,
    secure: &mut SettingsDocument,
    system: &mut SettingsDocument,
    ssaid: &mut SettingsDocument,
    resources: &dyn SettingsDatabaseResources,
    environment: &dyn UpgradeEnvironment,
) -> Result<()> {
    let old_version = secure.version;
    let mut g = Table {
        state: global,
        kind: SettingsTable::Global,
        user: 0,
    };
    let mut s = Table {
        state: secure,
        kind: SettingsTable::Secure,
        user: 0,
    };
    let mut y = Table {
        state: system,
        kind: SettingsTable::System,
        user: 0,
    };
    let b = |id| {
        resources
            .boolean(id)
            .map(|value| boolean(value).to_owned())
            .map_err(input)
    };
    let i = |id| {
        resources
            .integer(id)
            .map(|value| value.to_string())
            .map_err(input)
    };
    let t = |id| resources.string(id).map_err(input);
    for version in old_version..super::CURRENT_SETTINGS_VERSION {
        match version {
            118 => {
                if g.has("zen_mode") {
                    g.write("zen_mode", Some("0"), true, false)?;
                }
                if g.has("mode_ringer") {
                    g.write("mode_ringer", Some("2"), true, false)?;
                }
            }
            119 => s.put("double_tap_to_wake", &b(ids::DEF_DOUBLE_TAP_TO_WAKE)?)?,
            121 => {
                let value = t(ids::DEF_NFC_PAYMENT_COMPONENT)?;
                if !value.is_empty() && !s.has("nfc_payment_default_component") {
                    s.put("nfc_payment_default_component", &value)?;
                }
            }
            122 => g.init("add_users_when_locked", || {
                b(ids::DEF_ADD_USERS_FROM_LOCKSCREEN)
            })?,
            123 => g.put(
                "bluetooth_disabled_profiles",
                &t(ids::DEF_BLUETOOTH_DISABLED_PROFILES)?,
            )?,
            124 => s.init("show_ime_with_hard_keyboard", || {
                b(ids::DEF_SHOW_IME_WITH_HARD_KEYBOARD)
            })?,
            125 if !s.has("enabled_vr_listeners") => {
                let components = environment.default_vr_listeners()?;
                if !components.is_empty() {
                    s.put("enabled_vr_listeners", &components.join(":"))?;
                }
            }
            // Profile-only steps 126 and 159 do not apply to USER_SYSTEM.
            129 if s.is("long_press_timeout", "500") => s.put(
                "long_press_timeout",
                &i(ids::DEF_LONG_PRESS_TIMEOUT_MILLIS)?,
            )?,
            130 if s.is("doze_enabled", "0") => {
                s.put("doze_pulse_on_pick_up", "0")?;
                s.put("doze_pulse_on_double_tap", "0")?;
            }
            131 if s.value("multi_press_timeout").is_none() => s.put(
                "multi_press_timeout",
                &i(ids::DEF_MULTI_PRESS_TIMEOUT_MILLIS)?,
            )?,
            132 => s.put("sync_parent_sounds", &b(ids::DEF_SYNC_PARENT_SOUNDS)?)?,
            133 => y.init("end_button_behavior", || i(ids::DEF_END_BUTTON_BEHAVIOR))?,
            134 => s.delete("accessibility_display_magnification_auto_update"),
            136 if environment.is_device_upgrading()? => {
                let legacy = s
                    .value("android_id")
                    .ok_or_else(|| input("Legacy SSAID is not accessible".to_owned()))?;
                for (uid, package_name) in environment.legacy_ssaid_packages(0)? {
                    let name = uid.to_string();
                    if ssaid
                        .setting(&name)
                        .is_none_or(|record| record.value.is_none())
                    {
                        ssaid
                            .put_provider_setting(&SettingsWriteRequest {
                                table: SettingsTable::Ssaid,
                                user_id: 0,
                                name: &name,
                                value: Some(&legacy),
                                tag: None,
                                make_default: true,
                                package_name: &package_name,
                                calling_package_is_system: environment
                                    .is_system_package(0, &package_name)?,
                                force_non_system_package: false,
                                overrideable_by_restore: true,
                                critical: true,
                            })
                            .map_err(|error| {
                                SettingsBootstrapError::Original(error.into_callback_failure())
                            })?;
                    }
                }
            }
            137 if !environment.unknown_sources_restricted(0)?
                && s.is("install_non_market_apps", "0") =>
            {
                s.put("install_non_market_apps", "1")?;
                s.put("unknown_sources_default_reversed", "1")?;
            }
            139 if s.has("speak_password") => s.write("speak_password", Some("1"), true, false)?,
            142 => g.init("wifi_wakeup_enabled", || b(ids::DEF_WIFI_WAKEUP_ENABLED))?,
            143 => s.init("autofill_service", || {
                t(framework_ids::CONFIG_DEFAULTAUTOFILLSERVICE)
            })?,
            145 => {
                g.repair_system_defaults(environment)?;
                s.repair_system_defaults(environment)?;
                y.repair_system_defaults(environment)?;
            }
            147 => g.init("default_restrict_background_data", || {
                b(ids::DEF_RESTRICT_BACKGROUND_DATA)
            })?,
            148 => s.optional_text("backup_manager_constants", || {
                t(ids::DEF_BACKUP_MANAGER_CONSTANTS)
            })?,
            149 => g.init("mobile_data_always_on", || {
                b(ids::DEF_MOBILE_DATA_ALWAYS_ON)
            })?,
            152 => g.delete("wifi_wakeup_available"),
            153 => s.init("notification_badging", || {
                b(framework_ids::CONFIG_NOTIFICATIONBADGING)
            })?,
            154 => s.optional_text("backup_local_transport_parameters", || {
                t(ids::DEF_BACKUP_LOCAL_TRANSPORT_PARAMETERS)
            })?,
            156 => g.init("zen_duration", || i(ids::DEF_ZEN_DURATION))?,
            157 => g.optional_text("backup_agent_timeout_parameters", || {
                t(ids::DEF_BACKUP_AGENT_TIMEOUT_PARAMETERS)
            })?,
            158 => {
                g.delete("wifi_scan_background_throttle_interval_ms");
                g.delete("wifi_scan_background_throttle_package_whitelist");
            }
            160 => {
                if g.value("max_sound_trigger_detection_service_ops_per_day")
                    .is_none()
                {
                    g.put(
                        "max_sound_trigger_detection_service_ops_per_day",
                        &i(ids::DEF_MAX_SOUND_TRIGGER_DETECTION_SERVICE_OPS_PER_DAY)?,
                    )?;
                }
                if g.value("sound_trigger_detection_service_op_timeout")
                    .is_none()
                {
                    g.put(
                        "sound_trigger_detection_service_op_timeout",
                        &i(ids::DEF_SOUND_TRIGGER_DETECTION_SERVICE_OP_TIMEOUT)?,
                    )?;
                }
            }
            161 => s.init("volume_hush_gesture", || Ok("1".to_owned()))?,
            163 if g
                .state
                .setting("max_sound_trigger_detection_service_ops_per_day")
                .is_some_and(|entry| entry.default_from_system) =>
            {
                g.put(
                    "max_sound_trigger_detection_service_ops_per_day",
                    &i(ids::DEF_MAX_SOUND_TRIGGER_DETECTION_SERVICE_OPS_PER_DAY)?,
                )?
            }
            166 => {
                s.init("hush_gesture_used", || Ok("0".to_owned()))?;
                s.init("manual_ringer_toggle_count", || Ok("0".to_owned()))?;
            }
            168 => y.init("vibrate_when_ringing", || b(ids::DEF_VIBRATE_WHEN_RINGING))?,
            169 => {
                if g.has("zen_duration") {
                    s.write(
                        "zen_duration",
                        g.value("zen_duration").as_deref(),
                        false,
                        true,
                    )?;
                    g.write("zen_duration", None, true, true)?;
                } else {
                    s.init("zen_duration", || i(ids::DEF_ZEN_DURATION))?;
                }
                s.init("show_zen_settings_suggestion", || Ok("1".to_owned()))?;
                s.init("zen_settings_updated", || Ok("0".to_owned()))?;
                s.init("zen_settings_suggestion_viewed", || Ok("0".to_owned()))?;
            }
            170 => {
                if g.has("charging_sounds_enabled") {
                    if !s.has("charging_sounds_enabled") {
                        s.write(
                            "charging_sounds_enabled",
                            g.value("charging_sounds_enabled").as_deref(),
                            false,
                            true,
                        )?;
                    }
                    g.write("charging_sounds_enabled", None, true, true)?;
                } else {
                    s.init("charging_sounds_enabled", || {
                        b(ids::DEF_CHARGING_SOUNDS_ENABLED)
                    })?;
                }
                s.init("charging_vibration_enabled", || {
                    b(ids::DEF_CHARGING_VIBRATION_ENABLED)
                })?;
            }
            171 => y.mute_stream(1)?,
            172 if !s.has("location_mode") => {
                let value = if s.has("location_providers_allowed") {
                    if s.value("location_providers_allowed")
                        .is_some_and(|value| !value.is_empty())
                    {
                        "3".to_owned()
                    } else {
                        "0".to_owned()
                    }
                } else {
                    i(ids::DEF_LOCATION_MODE)?
                };
                s.put("location_mode", &value)?;
            }
            175 if y.has("notification_vibration_intensity")
                && !y.has("ring_vibration_intensity") =>
            {
                y.write(
                    "ring_vibration_intensity",
                    y.value("notification_vibration_intensity").as_deref(),
                    true,
                    true,
                )?
            }
            176 if s.is("swipe_up_to_switch_apps_enabled", "1") => {
                environment.set_two_button_navigation()?
            }
            177 => s.init("aware_enabled", || b(ids::DEF_AWARE_ENABLED))?,
            178 => {
                s.init("skip_gesture", || b(ids::DEF_SKIP_GESTURE))?;
                s.init("silence_gesture", || b(ids::DEF_SILENCE_GESTURE))?;
            }
            180 => s.init("aware_lock_enabled", || b(ids::DEF_AWARE_LOCK_ENABLED))?,
            181 => y.mute_stream(1 << 6)?,
            182 => s.delete("notification_bubbles"),
            183 => {
                let wireless = t(ids::DEF_WIRELESS_CHARGING_STARTED_SOUND)?;
                let wired = t(ids::DEF_CHARGING_STARTED_SOUND)?;
                if g.value("wireless_charging_started_sound").is_none()
                    || g.is("wireless_charging_started_sound", &wired)
                {
                    let value = if wireless.is_empty() {
                        &wired
                    } else {
                        &wireless
                    };
                    if !value.is_empty() {
                        g.put("wireless_charging_started_sound", value)?;
                    }
                }
                if !wired.is_empty() && g.value("charging_started_sound").is_none() {
                    g.put("charging_started_sound", &wired)?;
                }
            }
            185 => {
                if s.is("accessibility_display_magnification_navbar_enabled", "1") {
                    s.write(
                        "accessibility_button_targets",
                        Some(MAGNIFICATION_CONTROLLER),
                        false,
                        false,
                    )?;
                }
                s.delete("accessibility_display_magnification_navbar_enabled");
            }
            186 => {
                for name in [
                    "wifi_rtt_background_exec_gap_ms",
                    "network_recommendation_request_timeout_ms",
                    "wifi_suspend_optimizations_enabled",
                    "wifi_is_unusable_event_metrics_enabled",
                    "wifi_data_stall_min_tx_bad",
                    "wifi_data_stall_min_tx_success_without_rx",
                    "wifi_link_speed_metrics_enabled",
                    "wifi_pno_frequency_culling_enabled",
                    "wifi_pno_recency_sorting_enabled",
                    "wifi_link_probing_enabled",
                    "wifi_saved_state",
                ] {
                    g.delete(name);
                }
            }
            187 => {
                let value = y.value("adaptive_sleep");
                y.delete("adaptive_sleep");
                s.write("adaptive_sleep", value.as_deref(), false, false)?;
            }
            188 => {
                if s.is("accessibility_shortcut_enabled", "0") {
                    s.write(
                        "accessibility_shortcut_target_service",
                        Some(""),
                        false,
                        false,
                    )?;
                }
                s.delete("accessibility_shortcut_enabled");
            }
            189 => {
                let show = s.value("lock_screen_show_notifications");
                let allow = s.value("lock_screen_allow_private_notifications");
                if show.as_deref() == Some("1") && allow.as_deref() == Some("1") {
                    s.write("power_menu_locked_show_content", Some("1"), false, false)?;
                } else if show.as_deref() == Some("0") || allow.as_deref() == Some("0") {
                    s.write("power_menu_locked_show_content", Some("0"), false, false)?;
                }
            }
            191 => {
                let sides = [
                    "back_gesture_inset_scale_left",
                    "back_gesture_inset_scale_right",
                ];
                if resources
                    .integer(framework_ids::CONFIG_NAVBARINTERACTIONMODE)
                    .map_err(input)?
                    == 2
                {
                    if let Some(scale) = environment
                        .migrate_gestural_overlay(0, framework_ids::CONFIG_BACKGESTUREINSET)?
                    {
                        if scale != 1.0 {
                            for side in sides {
                                s.write(side, Some(&scale.to_string()), false, false)?;
                            }
                        }
                    }
                }
                for side in sides {
                    if s.has(side) {
                        let current = s
                            .value(side)
                            .and_then(|value| value.parse::<f32>().ok())
                            .unwrap_or(1.0);
                        let value = if current < 0.76 {
                            "0.6"
                        } else if current < 1.65 {
                            "1.0"
                        } else {
                            "1.33"
                        };
                        s.write(side, Some(value), false, false)?;
                    }
                }
            }
            192 => {
                let supported = resources
                    .boolean(framework_ids::CONFIG_MAGNIFICATION_AREA)
                    .map_err(input)?;
                let capability = if supported {
                    ids::DEF_ACCESSIBILITY_MAGNIFICATION_CAPABILITIES
                } else {
                    1
                };
                let name = "accessibility_magnification_capability";
                if !s.has(name) {
                    s.write(name, Some(&i(capability)?), true, false)?;
                    if s.is("accessibility_display_magnification_enabled", "1")
                        || [
                            "accessibility_button_targets",
                            "accessibility_shortcut_target_service",
                        ]
                        .iter()
                        .any(|key| has_component(s.value(key), MAGNIFICATION_CONTROLLER))
                    {
                        s.write(name, Some("1"), false, false)?;
                        s.write(
                            "accessibility_show_window_magnification_prompt",
                            Some(boolean(supported)),
                            false,
                            false,
                        )?;
                    }
                }
            }
            193 => s.delete("location_providers_allowed"),
            194 if !g.has("gnss_satellite_blocklist") && g.has("gnss_satellite_blacklist") => {
                g.write(
                    "gnss_satellite_blocklist",
                    g.value("gnss_satellite_blacklist").as_deref(),
                    true,
                    false,
                )?;
                g.delete("gnss_satellite_blacklist");
            }
            195 => {
                s.delete("enabled_notification_assistant");
                s.delete("enabled_notification_policy_access_packages");
            }
            196 => {
                s.init("swipe_bottom_to_notification_enabled", || {
                    b(ids::DEF_SWIPE_BOTTOM_TO_NOTIFICATION_ENABLED)
                })?;
                s.init("one_handed_mode_enabled", || {
                    b(ids::DEF_ONE_HANDED_MODE_ENABLED)
                })?;
            }
            197 if !g.has("development_enable_non_resizable_multi_window") => g.write(
                "development_enable_non_resizable_multi_window",
                Some(&b(ids::DEF_ENABLE_NON_RESIZABLE_MULTI_WINDOW)?),
                true,
                false,
            )?,
            198 if !s.has("accessibility_button_mode") => {
                let targets = s
                    .value("accessibility_button_targets")
                    .is_some_and(|value| !value.is_empty());
                if targets
                    && resources
                        .integer(framework_ids::CONFIG_NAVBARINTERACTIONMODE)
                        .map_err(input)?
                        != 2
                {
                    s.write("accessibility_button_mode", Some("0"), false, false)?;
                } else {
                    s.write(
                        "accessibility_button_mode",
                        Some(&i(ids::DEF_ACCESSIBILITY_BUTTON_MODE)?),
                        true,
                        false,
                    )?;
                    if targets {
                        s.write(
                            "accessibility_floating_menu_migration_tooltip_prompt",
                            Some("1"),
                            false,
                            false,
                        )?;
                    }
                }
            }
            199 if !s.has("notification_bubbles") => {
                let value = if g.has("notification_bubbles") {
                    g.value("notification_bubbles")
                } else {
                    Some("1".to_owned())
                };
                s.write(
                    "notification_bubbles",
                    value.as_deref(),
                    value.as_deref() == Some("1"),
                    false,
                )?;
            }
            200 => g.delete("notification_bubbles"),
            201 if !s.has("one_handed_mode_activated") => s.write(
                "one_handed_mode_activated",
                Some(&b(ids::DEF_ONE_HANDED_MODE_ACTIVATED)?),
                true,
                false,
            )?,
            202 if s.has("power_menu_locked_show_content") => {
                let value = s.value("power_menu_locked_show_content");
                s.write("lockscreen_show_controls", value.as_deref(), false, true)?;
                s.write("lockscreen_show_wallet", value.as_deref(), false, true)?;
            }
            203 => initialize_wear_settings(&mut g, &s, resources, environment)?,
            204 if s.has("sysui_qs_tiles") => {
                if let Some(value) = s.value("sysui_qs_tiles") {
                    let mut tiles: Vec<&str> = value
                        .split(',')
                        .map(str::trim)
                        .filter(|tile| !tile.is_empty())
                        .collect();
                    if tiles.contains(&"internet") {
                        remove_first(&mut tiles, "wifi");
                        remove_first(&mut tiles, "cell");
                    } else if let Some(index) = tiles.iter().position(|tile| *tile == "wifi") {
                        tiles[index] = "internet";
                        remove_first(&mut tiles, "cell");
                    } else if let Some(index) = tiles.iter().position(|tile| *tile == "cell") {
                        tiles[index] = "internet";
                    }
                    s.put("sysui_qs_tiles", &tiles.join(","))?;
                }
            }
            205 => s.init("lock_screen_show_qr_code_scanner", || {
                b(ids::DEF_LOCK_SCREEN_SHOW_QR_CODE_SCANNER)
            })?,
            206 if !y.has("apply_ramping_ringer") => {
                if let Some(old) = g.state.setting("apply_ramping_ringer") {
                    let value = old.value.as_ref().and_then(JavaString::valid_rust);
                    let tag = old.tag.as_ref().and_then(JavaString::valid_rust);
                    y.state
                        .put_provider_setting(&SettingsWriteRequest {
                            table: y.kind,
                            user_id: 0,
                            name: "apply_ramping_ringer",
                            value: value.as_deref(),
                            tag: tag.as_deref(),
                            make_default: old.default_from_system,
                            package_name: SYSTEM_PACKAGE_NAME,
                            calling_package_is_system: true,
                            force_non_system_package: false,
                            overrideable_by_restore: true,
                            critical: true,
                        })
                        .map_err(|error| {
                            SettingsBootstrapError::Original(error.into_callback_failure())
                        })?;
                } else {
                    y.put("apply_ramping_ringer", &b(ids::DEF_APPLY_RAMPING_RINGER)?)?;
                }
            }
            207 if s.is("accessibility_button_mode", "1")
                && resources
                    .integer(framework_ids::CONFIG_NAVBARINTERACTIONMODE)
                    .map_err(input)?
                    == 2
                && s.value("accessibility_button_targets")
                    .is_some_and(|value| !value.is_empty()) =>
            {
                s.write(
                    "accessibility_floating_menu_migration_tooltip_prompt",
                    Some("1"),
                    false,
                    false,
                )?
            }
            213 => {
                if let Some((remove, add)) = environment.accessibility_menu_migration(0)? {
                    for name in [
                        "accessibility_button_targets",
                        "accessibility_button_target_component",
                        "accessibility_shortcut_target_service",
                        "enabled_accessibility_services",
                    ] {
                        let Some(value) = s.value(name) else {
                            continue;
                        };
                        let mut components: Vec<_> =
                            value.split(':').filter(|key| !key.is_empty()).collect();
                        if components.contains(&remove.as_str()) {
                            components.retain(|component| *component != remove);
                            if !components.contains(&add.as_str()) {
                                components.push(&add);
                            }
                            s.write(name, Some(&components.join(":")), false, false)?;
                        }
                    }
                }
            }
            215 => {
                if g.is("airplane_mode_radios", "cell,bluetooth,wifi,nfc,wimax") {
                    g.put("airplane_mode_radios", &t(ids::DEF_AIRPLANE_MODE_RADIOS)?)?;
                }
                if g.is("airplane_mode_toggleable_radios", "bluetooth,wifi,nfc") {
                    g.put(
                        "airplane_mode_toggleable_radios",
                        &t(ids::AIRPLANE_MODE_TOGGLEABLE_RADIOS)?,
                    )?;
                }
            }
            216 => init_credential_services(
                &mut s,
                resources,
                "credential_service",
                framework_ids::CONFIG_ENABLEDCREDENTIALPROVIDERSERVICE,
            )?,
            217 => {
                s.init("status_bar_show_vibrate_icon", || {
                    i(ids::DEF_STATUSBARVIBRATEICONENABLED)
                })?;
                s.init("lock_screen_show_only_unseen_notifications", || {
                    b(ids::DEF_LOCK_SCREEN_SHOW_ONLY_UNSEEN_NOTIFICATIONS)
                })?;
                if g.has("bugreport_in_power_menu") {
                    s.write(
                        "bugreport_in_power_menu",
                        g.value("bugreport_in_power_menu").as_deref(),
                        false,
                        false,
                    )?;
                    g.write("bugreport_in_power_menu", None, true, false)?;
                }
                let location = i(ids::DEF_PAIRED_DEVICE_LOCATION_MODE)?;
                let controls = t(framework_ids::CONFIG_WEARMEDIACONTROLSPACKAGE)?;
                let sessions = t(framework_ids::CONFIG_WEARMEDIASESSIONSPACKAGE)?;
                g.init("tethered_config_state", || Ok("0".to_owned()))?;
                g.init("obtain_paired_device_location", || Ok(location))?;
                g.init("wear_media_controls_package", || Ok(controls))?;
                g.init("wear_media_sessions_package", || Ok(sessions))?;
            }
            219 => init_credential_services(
                &mut s,
                resources,
                "credential_service_primary",
                framework_ids::CONFIG_PRIMARYCREDENTIALPROVIDERSERVICE,
            )?,
            // Removed/no-op steps and cases whose old setting didn't select a mutation.
            _ => {}
        }
    }
    for table in [g.state, s.state, y.state] {
        table.version = super::CURRENT_SETTINGS_VERSION;
    }
    Ok(())
}

const MAGNIFICATION_CONTROLLER: &str = "com.android.server.accessibility.MagnificationController";

fn has_component(value: Option<String>, component: &str) -> bool {
    value.is_some_and(|value| value.split(':').any(|entry| entry == component))
}

fn remove_first(list: &mut Vec<&str>, key: &str) {
    if let Some(index) = list.iter().position(|value| *value == key) {
        list.remove(index);
    }
}

fn init_credential_services(
    secure: &mut Table<'_>,
    resources: &dyn SettingsDatabaseResources,
    key: &str,
    id: u32,
) -> Result<()> {
    if !secure.has(key) {
        let providers = resources.optional_string_array(id).map_err(input)?;
        if let Some(providers) = providers.filter(|array| !array.is_empty()) {
            let strings: Vec<_> = providers
                .iter()
                .map(|provider| provider.as_deref().unwrap_or("null"))
                .collect();
            secure.put(key, &strings.join(":"))?;
        }
    }
    Ok(())
}

fn initialize_wear_settings(
    global: &mut Table<'_>,
    secure: &Table<'_>,
    resources: &dyn SettingsDatabaseResources,
    environment: &dyn UpgradeEnvironment,
) -> Result<()> {
    let b = |id| {
        resources
            .boolean(id)
            .map(|value| boolean(value).to_owned())
            .map_err(input)
    };
    let i = |id| {
        resources
            .integer(id)
            .map(|value| value.to_string())
            .map_err(input)
    };
    let t = |id| resources.string(id).map_err(input);

    global.init("has_pay_tokens", || Ok("0".to_owned()))?;
    global.init("gms_checkin_timeout_min", || Ok("6".to_owned()))?;
    global.init(
        "hotword_detection_enabled",
        eager(b(ids::DEF_WEARABLE_HOTWORDDETECTIONENABLED)?),
    )?;
    global.init("smart_replies_enabled", || Ok("1".to_owned()))?;
    global.init(
        "obtain_paired_device_location",
        eager(boolean(secure.has("location_mode") && !secure.is("location_mode", "0")).to_owned()),
    )?;
    global.init("phone_play_store_availability", || Ok("0".to_owned()))?;
    global.init(
        "bug_report",
        eager(
            boolean(
                native_build_time::build_type().map_err(|error| input(error.to_string()))?
                    != "user",
            )
            .to_owned(),
        ),
    )?;
    global.init(
        "smart_illuminate_enabled",
        eager(b(ids::DEF_WEARABLE_SMARTILLUMINATEENABLED)?),
    )?;
    for (name, value) in [
        ("clockwork_auto_time", "0"),
        ("clockwork_auto_time_zone", "0"),
        ("clockwork_24hr_time", "0"),
        ("auto_wifi", "1"),
    ] {
        global.init(name, || Ok(value.to_owned()))?;
    }
    global.init(
        "wifi_power_save",
        eager(i(ids::DEF_WEARABLE_OFFCHARGERWIFIUSAGELIMITMINUTES)?),
    )?;
    for (name, value) in [
        ("alt_bypass_wifi_requirement_time_millis", "0"),
        ("setup_skipped", "0"),
        ("last_call_forward_action", "-1"),
    ] {
        global.init(name, || Ok(value.to_owned()))?;
    }
    global.init(
        "obtain_mute_when_off_body",
        eager(b(ids::DEF_WEARABLE_MUTEWHENOFFBODYENABLED)?),
    )?;
    global.init("wear_os_version_string", || Ok(String::new()))?;
    global.init(
        "side_button",
        eager(b(ids::DEF_WEARABLE_SIDEBUTTONPRESENT)?),
    )?;
    let android_wear_version = t(ids::DEF_WEARABLE_ANDROIDWEARVERSION)?
        .parse::<i64>()
        .map_err(|error| input(error.to_string()))?;
    global.init(
        "android_wear_version",
        eager(android_wear_version.to_string()),
    )?;
    let local_edition = environment.has_system_feature("cn.google")?;
    global.init("android_wear_system_edition", || {
        Ok(if local_edition { "2" } else { "1" }.to_owned())
    })?;
    let mut capabilities = t(if local_edition {
        ids::DEF_WEARABLE_LESYSTEMCAPABILITIES
    } else {
        ids::DEF_WEARABLE_SYSTEMCAPABILITIES
    })?
    .parse::<i64>()
    .map_err(|error| input(error.to_string()))?;
    if !environment.has_system_feature("android.hardware.telephony")? {
        capabilities |= 1 << 4;
    }
    if environment.has_system_feature("android.hardware.audio.output")? {
        capabilities |= 1 << 5;
    }
    capabilities |= 1 << 6;
    global.init("system_capabilities", eager(capabilities.to_string()))?;
    global.init(
        "wear_platform_mr_number",
        eager(prop_int("ro.cw_build.platform_mr", 0)?.to_string()),
    )?;
    global.init(
        "mobile_signal_detector",
        eager(b(ids::DEF_WEARABLE_MOBILESIGNALDETECTORALLOWED)?),
    )?;
    global.init(
        "ambient_enabled",
        eager(b(ids::DEF_WEARABLE_AMBIENTENABLED)?),
    )?;
    global.init(
        "ambient_tilt_to_wake",
        eager(b(ids::DEF_WEARABLE_TILTTOWAKEENABLED)?),
    )?;
    global.init("ambient_low_bit_enabled_dev", || Ok("0".to_owned()))?;
    global.init(
        "ambient_touch_to_wake",
        eager(b(ids::DEF_WEARABLE_TOUCHTOWAKEENABLED)?),
    )?;
    global.init(
        "ambient_tilt_to_bright",
        eager(b(ids::DEF_WEARABLE_TILTTOBRIGHTENABLED)?),
    )?;
    global.init("current_watchface_decomposable", || Ok("0".to_owned()))?;
    global.init(
        "ambient_force_when_docked",
        eager(prop_bool("ro.ambient.force_when_docked")?),
    )?;
    global.init(
        "ambient_low_bit_enabled",
        eager(prop_bool("ro.ambient.low_bit_enabled")?),
    )?;
    global.init(
        "ambient_plugged_timeout_min",
        eager(prop_int("ro.ambient.plugged_timeout_min", -1)?.to_string()),
    )?;
    global.init("paired_device_os_type", || Ok("0".to_owned()))?;
    global.init("user_hfp_client_setting", || Ok("0".to_owned()))?;
    if let Some(disabled_profiles) = global.value("bluetooth_disabled_profiles") {
        disabled_profiles
            .parse::<i64>()
            .map_err(|error| input(error.to_string()))?;
    }
    global.init("wear_companion_os_version", || Ok("-1".to_owned()))?;
    let protection = resources
        .boolean(framework_ids::CONFIG_ENABLEBURNINPROTECTION)
        .map_err(input)?;
    let forced = native_system_properties::get_boolean("persist.debug.force_burn_in", false)
        .map_err(|error| input(error.to_string()))?;
    global.init(
        "burn_in_protection",
        eager(boolean(protection || forced).to_owned()),
    )?;
    global.init(
        "clockwork_sysui_package",
        eager(t(framework_ids::CONFIG_WEARSYSUIPACKAGE)?),
    )?;
    global.init(
        "clockwork_sysui_main_activity",
        eager(t(framework_ids::CONFIG_WEARSYSUIMAINACTIVITY)?),
    )
}

fn eager(value: String) -> impl FnOnce() -> Result<String> {
    || Ok(value)
}
fn prop_bool(name: &str) -> Result<String> {
    native_system_properties::get_boolean(name, false)
        .map(|value| boolean(value).to_owned())
        .map_err(|error| input(error.to_string()))
}
fn prop_int(name: &str, default: i32) -> Result<i32> {
    native_system_properties::get_int(name, default).map_err(|error| input(error.to_string()))
}
