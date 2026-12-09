// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/alarm/Alarm.java
// Copyright (C) 2020 The Android Open Source Project

//! Original Constants key-local updates. Grouped getters re-read the same DeviceConfig owner
//! under Alarm's mLock; changing an unrelated key does not reschedule every alarm.
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;

fn alarm_failure(error: AlarmError) -> CallbackFailure {
    error.into_callback_failure()
}
fn status_failure(status: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(status)
}
fn warning(message: &str) {
    native_log_output::warning(native_log_output::SYSTEM, "AlarmManager", message);
}
fn integer(properties: &BTreeMap<String, Option<String>>, name: &str, default: i32) -> i32 {
    let Some(value) = properties.get(name).and_then(Option::as_deref) else { return default; };
    match native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()) {
        Some(value) => value,
        None => {
            native_log_output::error(
                native_log_output::MAIN,
                "DeviceConfig",
                &format!("Parsing int failed for {name}"),
            );
            default
        }
    }
}
fn boolean(properties: &BTreeMap<String, Option<String>>, name: &str, default: bool) -> bool {
    properties
        .get(name)
        .and_then(Option::as_deref)
        .map_or(default, |value| value.eq_ignore_ascii_case("true"))
}
fn hash(name: &str) -> i32 {
    name.encode_utf16().fold(0i32, |value, unit| {
        value.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

impl NativeAlarmManagerService {
    pub(super) fn on_alarm_properties_changed(
        &self,
        properties: NativeDeviceConfigProperties,
    ) -> Result<(), CallbackFailure> {
        let _serial = self.lock_serial();
        {
            let mut state = self.lock_state().map_err(alarm_failure)?;
            state.constants.version = state.constants.version.wrapping_add(1);
        }
        let defaults = AlarmConstants::default();
        let mut quota_updated = false;
        let mut fuzz_updated = false;
        // Properties' original ArrayMap keyset uses String.hashCode order, not key spelling.
        let mut keys: Vec<_> = properties.properties.keys().collect();
        keys.sort_by_key(|key| hash(key));
        for name in keys {
            let values = &properties.properties;
            macro_rules! long {
                ($field:ident) => {{
                    self.lock_state().map_err(alarm_failure)?.constants.$field =
                        native_device_config_properties::get_long(values, name, defaults.$field);
                }};
            }
            macro_rules! flag {
                ($field:ident) => {{
                    self.lock_state().map_err(alarm_failure)?.constants.$field =
                        boolean(values, name, defaults.$field);
                }};
            }
            match name.as_str() {
                "min_futurity" => long!(min_futurity_millis),
                "min_interval" => long!(min_interval_millis),
                "max_interval" => long!(max_interval_millis),
                "min_window" => long!(min_window_millis),
                "listener_timeout" => long!(listener_timeout_millis),
                "priority_alarm_delay" => long!(priority_alarm_delay_millis),
                "cached_listener_removal_delay" => long!(cached_listener_removal_delay_millis),
                "time_tick_allowed_while_idle" => flag!(time_tick_allowed_while_idle),
                "kill_on_schedule_exact_alarm_revoked" => {
                    flag!(kill_on_schedule_exact_alarm_revoked)
                }
                "delay_nonwakeup_alarms_while_screen_off" => {
                    flag!(delay_nonwakeup_while_screen_off)
                }
                "allow_while_idle_whitelist_duration" => {
                    let value = native_device_config_properties::get_long(
                        values,
                        name,
                        defaults.allow_while_idle_whitelist_duration_millis,
                    );
                    let old = self
                        .lock_state()
                        .map_err(alarm_failure)?
                        .constants
                        .allow_while_idle_whitelist_duration_millis;
                    self.lock_state()
                        .map_err(alarm_failure)?
                        .constants
                        .allow_while_idle_whitelist_duration_millis = value;
                    if old != value {
                        self.options
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .update_allowlist_duration(value);
                    }
                }
                "allow_while_idle_quota" | "allow_while_idle_compat_quota" => {
                    let compat = name == "allow_while_idle_compat_quota";
                    let default = if compat {
                        defaults.allow_while_idle_compat_quota
                    } else {
                        defaults.allow_while_idle_quota
                    };
                    let mut value = integer(values, name, default as i32);
                    if value <= 0 {
                        warning(&format!("Must have positive {name} quota"));
                        value = 1;
                    }
                    let mut state = self.lock_state().map_err(alarm_failure)?;
                    if compat {
                        state.constants.allow_while_idle_compat_quota = value as usize;
                    } else {
                        state.constants.allow_while_idle_quota = value as usize;
                    }
                }
                "allow_while_idle_window" | "allow_while_idle_compat_window" => {
                    let compat = name == "allow_while_idle_compat_window";
                    let default = if compat {
                        defaults.allow_while_idle_compat_window_millis
                    } else {
                        defaults.allow_while_idle_window_millis
                    };
                    let mut value =
                        native_device_config_properties::get_long(values, name, default);
                    if value > 3_600_000 {
                        warning(&format!("Cannot have {name} > 3600000"));
                        value = 3_600_000;
                    } else if value != default {
                        warning(&format!("Using a non-default {name} = {value}"));
                    }
                    let mut state = self.lock_state().map_err(alarm_failure)?;
                    if compat {
                        state.constants.allow_while_idle_compat_window_millis = value;
                    } else {
                        state.constants.allow_while_idle_window_millis = value;
                    }
                }
                "max_alarms_per_uid" => {
                    let mut value = integer(values, name, defaults.max_alarms_per_uid as i32);
                    if value < defaults.max_alarms_per_uid as i32 {
                        warning("Cannot set max_alarms_per_uid lower than 500");
                        value = defaults.max_alarms_per_uid as i32;
                    }
                    self.lock_state()
                        .map_err(alarm_failure)?
                        .constants
                        .max_alarms_per_uid = value as usize;
                }
                "temporary_quota_bump" => {
                    self.lock_state()
                        .map_err(alarm_failure)?
                        .constants
                        .temporary_quota_bump = integer(values, name, defaults.temporary_quota_bump)
                }
                "app_standby_window" | "app_standby_restricted_window" => {
                    self.update_standby_windows()?
                }
                "min_device_idle_fuzz" | "max_device_idle_fuzz" => {
                    if !fuzz_updated {
                        self.update_idle_fuzz()?;
                        fuzz_updated = true;
                    }
                }
                "exact_alarm_deny_list" => self
                    .update_deny_list(values.get(name).and_then(Option::as_deref).unwrap_or(""))?,
                _ => {
                    if name.starts_with("standby_quota_") && !quota_updated {
                        self.update_standby_quotas()?;
                        quota_updated = true;
                    }
                }
            }
        }
        Ok(())
    }

    fn alarm_config(
        &self,
    ) -> Result<native_device_config_system_server::SystemServerDeviceConfig, CallbackFailure> {
        self.boot_state().config.clone().ok_or_else(|| {
            alarm_failure(AlarmError::IllegalState(
                "Alarm Constants not started".to_owned(),
            ))
        })
    }

    fn update_standby_quotas(&self) -> Result<(), CallbackFailure> {
        const KEYS: [&str; 5] = [
            "standby_quota_active",
            "standby_quota_working",
            "standby_quota_frequent",
            "standby_quota_rare",
            "standby_quota_never",
        ];
        let config = self.alarm_config()?;
        let values = config
            .read_properties("alarm_manager", &KEYS)
            .map_err(status_failure)?
            .properties;
        let defaults = AlarmConstants::default();
        {
            let mut state = self.lock_state().map_err(alarm_failure)?;
            state.constants.app_standby_quotas[0] =
                integer(&values, KEYS[0], defaults.app_standby_quotas[0]);
            for (index, name) in KEYS.iter().enumerate().skip(1) {
                state.constants.app_standby_quotas[index] = integer(
                    &values,
                    name,
                    state.constants.app_standby_quotas[index - 1]
                        .min(defaults.app_standby_quotas[index]),
                );
            }
        }
        let restricted = config
            .get_int(
                "alarm_manager",
                "standby_quota_restricted",
                defaults.restricted_quota as i32,
            )
            .map_err(status_failure)?;
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .restricted_quota = restricted.max(1) as usize;
        Ok(())
    }

    fn update_standby_windows(&self) -> Result<(), CallbackFailure> {
        let values = self
            .alarm_config()?
            .read_properties(
                "alarm_manager",
                &["app_standby_window", "app_standby_restricted_window"],
            )
            .map_err(status_failure)?
            .properties;
        let defaults = AlarmConstants::default();
        let mut window = native_device_config_properties::get_long(
            &values,
            "app_standby_window",
            defaults.app_standby_window_millis,
        );
        match window.cmp(&defaults.app_standby_window_millis) {
            std::cmp::Ordering::Greater => {
                warning("Cannot exceed the app_standby_window size of 3600000");
                window = defaults.app_standby_window_millis;
            }
            std::cmp::Ordering::Less => warning(&format!(
                "Using a non-default app_standby_window of {window}"
            )),
            std::cmp::Ordering::Equal => {}
        }
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .app_standby_window_millis = window;
        let restricted = native_device_config_properties::get_long(
            &values,
            "app_standby_restricted_window",
            defaults.restricted_window_millis,
        )
        .max(window);
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .restricted_window_millis = restricted;
        Ok(())
    }

    fn update_idle_fuzz(&self) -> Result<(), CallbackFailure> {
        let values = self
            .alarm_config()?
            .read_properties(
                "alarm_manager",
                &["min_device_idle_fuzz", "max_device_idle_fuzz"],
            )
            .map_err(status_failure)?
            .properties;
        let defaults = AlarmConstants::default();
        let min = native_device_config_properties::get_long(
            &values,
            "min_device_idle_fuzz",
            defaults.min_device_idle_fuzz_millis,
        );
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .min_device_idle_fuzz_millis = min;
        let mut max = native_device_config_properties::get_long(
            &values,
            "max_device_idle_fuzz",
            defaults.max_device_idle_fuzz_millis,
        );
        if max < min {
            warning(&format!("max_device_idle_fuzz cannot be smaller than min_device_idle_fuzz! Increasing to {min}"));
            max = min;
        }
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .max_device_idle_fuzz_millis = max;
        Ok(())
    }

    fn update_deny_list(&self, raw: &str) -> Result<(), CallbackFailure> {
        let mut values: Vec<_> = if raw.is_empty() {
            Vec::new()
        } else {
            raw.splitn(251, ',').map(str::to_owned).collect()
        };
        if values.len() > 250 {
            warning("Deny list too long, truncating to 250 elements.");
            values.truncate(250);
        }
        let new: BTreeSet<_> = values.into_iter().collect();
        let old = self
            .lock_state()
            .map_err(alarm_failure)?
            .constants
            .exact_alarm_deny_list
            .clone();
        let mut added: Vec<_> = new.difference(&old).cloned().collect();
        let mut removed: Vec<_> = old.difference(&new).cloned().collect();
        added.sort_by_key(|value| hash(value));
        removed.sort_by_key(|value| hash(value));
        if !added.is_empty() {
            self.post_alarm_message(
                crate::native_alarm::handler::AlarmMessage::DenyListChanged(added, true),
                0,
            )
            .map_err(alarm_failure)?;
        }
        if !removed.is_empty() {
            self.post_alarm_message(
                crate::native_alarm::handler::AlarmMessage::DenyListChanged(removed, false),
                0,
            )
            .map_err(alarm_failure)?;
        }
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .exact_alarm_deny_list = new;
        Ok(())
    }

    pub(super) fn update_tare_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        let _serial = self.lock_serial();
        let old = self.boot_state().tare_mode;
        if old == mode {
            return Ok(());
        }
        self.boot_state().tare_mode = mode;
        self.lock_state()
            .map_err(alarm_failure)?
            .constants
            .tare_enabled = mode == 1;
        // OFF is the reference default. ON/SHADOW transitions require the actual constructor
        // EconomyManagerInternal affordability listener/accounting client, not a bool substitute.
        if !self
            .lock_state()
            .map_err(alarm_failure)?
            .store
            .as_list()
            .is_empty()
            || mode != 0
        {
            return Err(alarm_failure(AlarmError::DependencyUnavailable(
                "Alarm TARE mode-change affordability listener path is unfinished".to_owned(),
            )));
        }
        Ok(())
    }

    pub(super) fn on_temporary_quota_bump(
        &self,
        package: &str,
        user: i32,
    ) -> Result<(), AlarmError> {
        let quota = {
            let _serial = self.lock_serial();
            self.lock_state()?.constants.temporary_quota_bump
        };
        if quota <= 0 {
            return Ok(());
        }
        let Some(uid) = self.package_uid(package, user, 0)? else { return Ok(()); };
        if uid < 0 || is_core_uid(uid) {
            return Ok(());
        }
        {
            let _serial = self.lock_serial();
            self.lock_state()?.policy.replenish_temporary_quota(
                package,
                user,
                quota as usize,
                elapsed_realtime(),
            );
        }
        self.post_alarm_message(
            crate::native_alarm::handler::AlarmMessage::TemporaryQuotaChanged(user, package.to_owned()),
            0,
        )
    }

    pub(super) fn standby_package_changed(
        &self,
        user: i32,
        package: &str,
    ) -> Result<(), AlarmError> {
        let _serial = self.lock_serial();
        if self.reorder_standby_alarms_for(Some((user, package)))? {
            self.reschedule_kernel(self.lock_state()?)?;
            let changed = {
                let mut state = self.lock_state()?;
                recompute_alarm_clocks(&mut state)
            };
            self.schedule_next_alarm_clock_changed(changed)?;
        }
        Ok(())
    }

    pub(super) fn exact_alarm_deny_list_changed(
        &self,
        packages: &[String],
        added: bool,
    ) -> Result<(), AlarmError> {
        warning(&format!(
            "Packages {packages:?} {} the exact alarm deny list.",
            if added { "added to" } else { "removed from" }
        ));
        let users = self.activity_manager_internal()?.get_started_user_ids();
        for package in packages {
            for user in &users {
                let Some(uid) = self.package_uid(package, *user, 0)? else { continue; };
                if uid <= 0
                    || !self
                        .dependencies
                        .permissions
                        .exact_alarm_change_enabled(Some(package), *user)?
                {
                    continue;
                }
                if self
                    .dependencies
                    .permissions
                    .schedule_exact_denied_by_default(Some(package), *user)?
                {
                    continue;
                }
                if self.has_use_exact_alarm_internal(package, uid)? {
                    continue;
                }
                if !self
                    .lock_state()?
                    .exact_alarm_candidates
                    .contains(&app_id(uid))
                {
                    continue;
                }
                let mode = {
                    let _serial = self.lock_serial();
                    let value = self
                        .lock_state()?
                        .last_op_schedule_exact_alarm
                        .get(&uid)
                        .copied();
                    value.unwrap_or(
                        self.dependencies
                            .permissions
                            .schedule_exact_alarm_default_app_op()?,
                    )
                };
                if mode != 3 {
                    continue;
                }
                if added {
                    self.exact_alarm_permission_revoked(uid, Some(package), true)?;
                } else {
                    self.exact_alarm_permission_granted(Some(package), *user)?;
                }
            }
        }
        Ok(())
    }
}
