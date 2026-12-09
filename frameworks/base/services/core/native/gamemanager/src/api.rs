// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GameManagerService's original Binder query and configuration operations.

use super::{configuration::{CUSTOM, DEFAULT_SCALING, STANDARD, UNSUPPORTED}, interventions,
    runtime::{GameManagerRuntime, UserMessage, WRITE_DELAY_MILLIS, incoming_user}};
use native_framework::{native_activity_manager_framework_client as am, native_binder_failure_sdk::status_to_callback_failure,
    native_binder_process::BinderTransactionContext, native_floating_decimal as native_float_sdk,
    native_handler_runtime::CallbackFailure, native_log_output::{self as log, SYSTEM},
    native_throwable_sdk as failure};
use std::{io::Write, sync::PoisonError};

const TAG: &str = "GameManagerService";

#[derive(Clone, Copy)]
pub(super) struct PublicConfiguration {
    pub(super) scaling: f32,
    pub(super) fps: i32,
}

pub(super) struct ModeInfo {
    pub(super) active: i32,
    pub(super) available: Vec<i32>,
    pub(super) overridden: Vec<i32>,
    pub(super) allow_downscale: bool,
    pub(super) allow_fps_override: bool,
    pub(super) configurations: Vec<(i32, PublicConfiguration)>,
}

impl GameManagerRuntime {
    pub(super) fn dump(&self, mut file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), CallbackFailure> {
        const DUMP: &str = "android.permission.DUMP";
        if self.work.context().check_calling_or_self_permission(DUMP).map_err(status_to_callback_failure)? != 0 {
            let caller = BinderTransactionContext::capture();
            return writeln!(file, "Permission Denial: can't dump GameManagerService from from pid={}, uid={} without permission {DUMP}",
                caller.calling_pid(), caller.calling_uid()).map_err(CallbackFailure::new);
        }
        if !args.is_empty() { return Ok(()); }
        writeln!(file, "*Dump GameManagerService*").map_err(CallbackFailure::new)?;
        let user = am::current_user_id().map_err(status_to_callback_failure)?;
        for package in self.work.packages.installed_games(user)? {
            self.work.check_permission("android.permission.QUERY_ALL_PACKAGES")?;
            if let Some(config) = self.work.service.config_for_user(&package, user) {
                write!(file, "\n[Name:{package} Modes: {{").map_err(CallbackFailure::new)?;
                for (index, (mode, value)) in config.modes.iter().enumerate() {
                    if index != 0 { write!(file, ", ").map_err(CallbackFailure::new)?; }
                    write!(file, "{mode}=[Game Mode:{mode},Scaling:{},Use Angle:{},Fps:{},Loading Boost Duration:{}]",
                        native_float_sdk::to_string(value.scaling), value.use_angle, value.fps,
                        value.loading_boost_duration).map_err(CallbackFailure::new)?;
                }
                writeln!(file, "}}]").map_err(CallbackFailure::new)?;
            } else {
                writeln!(file, "\n No intervention found for package {package}").map_err(CallbackFailure::new)?;
            }
        }
        Ok(())
    }

    pub(super) fn available_game_modes(&self, package: &str, user: i32) -> Result<Vec<i32>, CallbackFailure> {
        self.work.check_manage_permission()?;
        if !self.work.packages.is_game(package, user)? { return Ok(Vec::new()); }
        Ok(self.work.service.config_for_user(package, user)
            .map_or_else(|| vec![STANDARD, CUSTOM], |config| config.available_modes().collect()))
    }

    pub(super) fn is_angle_enabled(&self, package: &str, user: i32) -> Result<bool, CallbackFailure> {
        let mode = self.game_mode(package, user)?;
        if mode == UNSUPPORTED { return Ok(false); }
        Ok(self.work.service.base_config(package).is_some_and(|config|
            config.mode_configuration(mode).is_some_and(|mode| mode.use_angle)))
    }

    pub(super) fn game_mode_info(&self, package: &str, user: i32) -> Result<Option<ModeInfo>, CallbackFailure> {
        let user = incoming_user(&BinderTransactionContext::capture(), user, "getGameModeInfo")?;
        self.work.check_manage_permission()?;
        if !self.work.packages.is_game(package, user)? { return Ok(None); }
        let active = self.work.service.game_mode_from_settings(package, user);
        let Some(config) = self.work.service.config_for_user(package, user) else {
            return Ok(Some(ModeInfo { active, available: vec![STANDARD, CUSTOM], overridden: Vec::new(),
                allow_downscale: false, allow_fps_override: false, configurations: Vec::new() }));
        };
        let available: Vec<_> = config.available_modes().collect();
        let mut configurations = Vec::new();
        for &mode in &available {
            if config.will_optimize(mode) { continue; }
            let Some(value) = config.mode_configuration(mode) else { continue; };
            let scaling = if value.scaling == DEFAULT_SCALING { 1.0 } else { value.scaling };
            if !(0.1..=1.0).contains(&scaling) {
                let message: Vec<u16> = "Scaling factor should fall between 0.1 and 1.0 (inclusive)".encode_utf16().collect();
                return Err(failure::illegal_argument_message(Some(&message)));
            }
            configurations.push((mode, PublicConfiguration { scaling, fps: value.fps_value().max(0) }));
        }
        Ok(Some(ModeInfo { active, available, overridden: config.overridden_modes(),
            allow_downscale: config.allows_downscale(), allow_fps_override: config.allows_fps_override(), configurations }))
    }

    pub(super) fn set_game_service_provider(&self, _package: Option<&[u16]>) -> Result<(), CallbackFailure> {
        // This runtime is constructed only when Package reports no FEATURE_GAME_SERVICE.
        // The original null controller branch succeeds after SET_GAME_SERVICE enforcement.
        self.work.check_permission("android.permission.SET_GAME_SERVICE")
    }

    pub(super) fn resolution_scaling(&self, package: &str, mode: i32, user: i32) -> Result<f32, CallbackFailure> {
        self.work.check_manage_permission()?;
        self.require_started_user(user)?;
        Ok(self.work.service.resolution_scaling_for_mode(package, mode, user))
    }

    pub(super) fn update_resolution_scaling(&self, package: &str, mode: i32, scale: f32, user: i32)
        -> Result<(), CallbackFailure> {
        self.work.check_manage_permission()?;
        self.require_started_user(user)?;
        self.work.check_manage_permission()?;
        let uid = self.game_uid_for_stats(package, user)?;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let previous = self.work.service.config_for_user(package, user).as_ref()
            .and_then(|config| config.mode_configuration(mode).map(|value| (value.scaling, value.fps_value())))
            .unwrap_or((DEFAULT_SCALING, 0));
        interventions::report_configuration_changed(uid, caller, mode, previous, (scale, previous.1));
        let scale = native_float_sdk::to_string(scale);
        let scale = native_float_sdk::parse(&scale).map_err(CallbackFailure::new)?;
        {
            let _monitor = self.work.service.settings_monitor.enter();
            let settings = self.work.service.settings.lock().unwrap_or_else(PoisonError::into_inner)
                .get(&user).cloned();
            let Some(settings) = settings else { return Ok(()); };
            settings.update_mode_override(package, mode, |override_config| {
                override_config.fps.clear();
                override_config.scaling = scale;
            });
        }
        log::info(SYSTEM, TAG, &format!("Package Name: {package} FPS: 0 Scaling: {scale}"));
        self.set_game_mode(package, mode, user)
    }

    pub(super) fn update_custom_configuration(&self, package: &str, value: Option<PublicConfiguration>, user: i32)
        -> Result<(), CallbackFailure> {
        self.work.check_manage_permission()?;
        if !self.work.packages.is_game(package, user)? {
            log::debug(SYSTEM, TAG, &format!("No-op for attempt to update custom game mode for non-game app: {package}"));
            return Ok(());
        }
        self.require_started_user(user)?;
        let (previous, value) = {
            let _monitor = self.work.service.settings_monitor.enter();
            let settings = self.work.service.settings.lock().unwrap_or_else(PoisonError::into_inner)
                .get(&user).cloned();
            let Some(settings) = settings else { return Ok(()); };
            settings.update_mode_override(package, CUSTOM, |config| {
                let previous = (config.scaling, config.fps_value());
                let Some(value) = value else { return None; };
                config.scaling = value.scaling;
                config.fps = value.fps.to_string();
                Some((previous, value))
            }).ok_or_else(failure::null_pointer_failure)?
        };
        self.work.send_user(UserMessage::WriteSettings, user, "updateCustomGameModeConfiguration", WRITE_DELAY_MILLIS)?;
        self.work.send_user(UserMessage::WriteInterventions, user, "updateCustomGameModeConfiguration", WRITE_DELAY_MILLIS)?;
        if self.game_mode(package, user)? == CUSTOM {
            self.work.update_interventions(package, CUSTOM, user)?;
        }
        log::info(SYSTEM, TAG, &format!("Updated custom game mode config for package: {package} with FPS={};Scaling={} under user {user}",
            value.fps, native_float_sdk::to_string(value.scaling)));
        let uid = self.game_uid_for_stats(package, user)?;
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        interventions::report_configuration_changed(uid, caller, CUSTOM, previous, (value.scaling, value.fps));
        Ok(())
    }

    fn require_started_user(&self, user: i32) -> Result<(), CallbackFailure> {
        if self.work.has_settings(user) { return Ok(()); }
        let message: Vec<u16> = format!("User {user} wasn't started").encode_utf16().collect();
        Err(failure::illegal_argument_message(Some(&message)))
    }

    fn game_uid_for_stats(&self, package: &str, user: i32) -> Result<i32, CallbackFailure> {
        Ok(self.work.packages.uid(package, user)?.unwrap_or_else(|| {
            log::debug(SYSTEM, TAG, &format!("Cannot find the UID for package {package} under user {user}"));
            -1
        }))
    }
}
