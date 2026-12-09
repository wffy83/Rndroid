// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ATMS's API-34 updateConfiguration entry and its original synchronous boundaries.
//!
//! Only the service owns the global sequence and transaction ordering. Each external effect
//! below remains at its original owner; an unpaired edge fails at that point instead of
//! returning a successful Boolean to UiMode or a remote caller.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::{
    ActivityTaskManagerAuthority, ActivityTaskManagerError, ActivityTaskWindowManager,
    CallerIdentity,
};
use native_framework::native_configuration::Configuration;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_framework::native_locale_list_client::LocaleList;

const CONFIGURATION_CHANGED_EVENT_TAG: i32 = 2719;
const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
const UI_MODE_TYPE_MASK: i32 = 0x0f;
const UI_MODE_TYPE_CAR: i32 = 0x03;
const UI_MODE_TYPE_TELEVISION: i32 = 0x04;
const UI_MODE_TYPE_WATCH: i32 = 0x06;
const UI_MODE_TYPE_VR_HEADSET: i32 = 0x07;

extern "C" {
    fn getuid() -> u32;
}

/// PooledLambda.obtainMessage retains this exact AMI receiver until DisplayThread dispatch.
pub(in crate::native_activity_task_manager) enum ConfigurationMessage {
    UpdateOom {
        am_internal: ActivityManagerInternal,
        display_id: i32,
    },
    Broadcast {
        am_internal: ActivityManagerInternal,
        changes: i32,
        init_locale: bool,
    },
    KillBackgroundProcessesExcept {
        am_internal: ActivityManagerInternal,
        min_target_sdk: i32,
        max_proc_state: i32,
    },
}

/// Dispatches the original ATMS.mH callback on its existing DisplayThread Looper.
pub(in crate::native_activity_task_manager) struct ConfigurationMessageDispatcher;

impl TypedEventDispatcher<ConfigurationMessage> for ConfigurationMessageDispatcher {
    fn dispatch(&self, message: ConfigurationMessage) {
        self.try_dispatch(message).expect("ATMS configuration Handler callback failed");
    }

    fn try_dispatch(&self, message: ConfigurationMessage) -> Result<(), CallbackFailure> {
        match message {
            ConfigurationMessage::UpdateOom { am_internal, display_id } =>
                am_internal.update_oom_levels_for_display(display_id),
            ConfigurationMessage::Broadcast { am_internal, changes, init_locale } =>
                am_internal.broadcast_global_configuration_changed(changes, init_locale),
            ConfigurationMessage::KillBackgroundProcessesExcept { am_internal,
                min_target_sdk, max_proc_state } =>
                am_internal.kill_all_background_processes_except(
                    min_target_sdk, max_proc_state),
        }.map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
}

impl ActivityTaskManagerAuthority {
    /// ATMS.updateAssetConfiguration's framework update through the original global configuration.
    pub fn update_framework_asset_configuration(&self) -> Result<(), ActivityTaskManagerError> {
        let _monitor = self.global_lock.monitor.enter();
        let (assets_seq, window_manager) = {
            let mut state = self.lock_state()?;
            let window_manager = state.window_manager.clone().ok_or(
                ActivityTaskManagerError::DependencyUnavailable("ATMS.mWindowManager"))?;
            state.asset_configuration_seq = state.asset_configuration_seq.wrapping_add(1).max(1);
            (state.asset_configuration_seq, window_manager)
        };
        let values = Configuration { assets_seq, ..Configuration::default() };
        self.update_configuration_locked(Some(&values), window_manager.as_ref(), false).map(|_| ())
    }
    /// DisplayContent's default-display values branch reuses ATMS's sole global config
    /// transaction. Its existing legacy error boundaries are not reclassified as Throwable.
    pub fn update_global_configuration_for_launch(&self, values: &Configuration)
        -> Result<u32, ActivityTaskManagerError> {
        self.update_global_configuration_locked(values, false)
    }
    /// DisplayContent's default-display density side effect runs while WMS holds the shared
    /// global monitor. AppWarnings removes/posts its android.ui message synchronously; only
    /// then does ATMS post the retained AMI receiver to its existing DisplayThread mH. AMS
    /// executes later, outside this monitor, as in the original PooledLambda callback.
    pub fn on_default_display_density_changed(&self, display_id: i32)
        -> Result<(), ActivityTaskManagerError> {
        if display_id != 0 {
            return Err(ActivityTaskManagerError::ConfigurationEdgeUnpaired(
                "non-default-display density side effects"));
        }
        let _monitor = self.global_lock.monitor.enter();
        self.app_warnings.on_density_changed()?;
        let am_internal = self.activity_manager_internal.lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
            .clone()
            .ok_or(ActivityTaskManagerError::DependencyUnavailable(
                "ATMS.mAmInternal.killAllBackgroundProcessesExcept"))?;
        // Build.VERSION_CODES.N and PROCESS_STATE_IMPORTANT_FOREGROUND respectively.
        let message = ConfigurationMessage::KillBackgroundProcessesExcept {
            am_internal, min_target_sdk: 24, max_proc_state: 6,
        };
        let options = MessageOptions { callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default() };
        match self.configuration_messages.send(message, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ActivityTaskManagerError::ExternalEffect(format!(
                "ATMS.mH killAllBackgroundProcessesExcept enqueue: {error}"))),
        }
    }

    /// DisplayContent's default-display `updateDisplayOverrideConfigurationLocked` is a
    /// distinct, earlier WMS.displayReady entry. WMS owns recents cancellation and screen
    /// computation; ATMS owns its mH OOM message and default-global configuration transaction.
    /// The caller already holds the shared global monitor, and this method reenters that monitor.
    pub fn update_default_display_override_configuration(
        &self, values: &mut Configuration, display_id: i32,
    ) -> Result<bool, ActivityTaskManagerError> {
        if display_id != 0 {
            return Err(ActivityTaskManagerError::ConfigurationEdgeUnpaired(
                "non-default display override configuration"));
        }
        let _monitor = self.global_lock.monitor.enter();
        let window_manager = self.lock_state()?.window_manager.clone().ok_or(
            ActivityTaskManagerError::DependencyUnavailable("ATMS.mWindowManager"))?;
        let am_internal = self.activity_manager_internal.lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
            .clone()
            .ok_or(ActivityTaskManagerError::DependencyUnavailable(
                "ATMS.mAmInternal.updateOomLevelsForDisplay"))?;
        self.post_update_oom_levels_for_default_display(am_internal)?;
        clear_settings_configuration(values);
        self.update_configuration_locked(Some(values), window_manager.as_ref(), false)
    }

    /// `IActivityTaskManager.updateConfiguration`. A local Framework call passes the original
    /// mutable Configuration, so Settings.System.clearConfiguration also changes UiMode's value.
    /// The Binder ingress passes its decoded Parcel copy to this same method.
    pub fn update_configuration(
        &self,
        _caller: CallerIdentity,
        values: Option<&mut Configuration>,
    ) -> Result<bool, ActivityTaskManagerError> {
        // Java calls mAmInternal.enforceCallingPermission before taking mGlobalLock.
        let am_internal = self
            .activity_manager_internal
            .lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
            .clone()
            .ok_or(ActivityTaskManagerError::DependencyUnavailable(
                "ActivityManagerInternal.enforceCallingPermission"))?;
        am_internal.enforce_calling_permission(
            "android.permission.CHANGE_CONFIGURATION", "updateConfiguration()")
            .map_err(|status| ActivityTaskManagerError::ConfigurationPermission(
                std::sync::Arc::new(status)))?;

        let _monitor = self.global_lock.monitor.enter();
        let window_manager = self.lock_state()?.window_manager.clone();
        let Some(window_manager) = window_manager else {
            log::warn!("Skip updateConfiguration because mWindowManager isn't set");
            return Ok(false);
        };
        let mut computed = if values.is_none() {
            window_manager
                .compute_new_configuration(0)
                .map_err(ActivityTaskManagerError::ConfigurationOriginal)?
        } else {
            None
        };
        let values = match values {
            Some(value) => Some(value),
            None => computed.as_mut(),
        };

        // mH.sendMessage(updateOomLevelsForDisplay(DEFAULT_DISPLAY)) precedes identity clear.
        self.post_update_oom_levels_for_default_display(am_internal)?;

        let identity = native_framework::native_binder_process::clear_calling_identity();
        let values = values.map(|value| {
            clear_settings_configuration(value);
            &*value
        });
        let result = self.update_configuration_locked(values, window_manager.as_ref(), false);
        native_framework::native_binder_process::restore_calling_identity(identity);
        result
    }

    fn post_update_oom_levels_for_default_display(&self,
        am_internal: ActivityManagerInternal)
        -> Result<(), ActivityTaskManagerError> {
        let message = ConfigurationMessage::UpdateOom { am_internal, display_id: 0 };
        let options = MessageOptions { callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default() };
        match self.configuration_messages.send(message, options) {
            // Java ignores sendMessage's false result if DisplayThread's queue has quit.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ActivityTaskManagerError::ExternalEffect(format!(
                "ATMS.mH updateOomLevelsForDisplay enqueue: {error}"))),
        }
    }

    /// Original same-global-lock configuration update, also called inline by
    /// RootWindowContainer.onSettingsRetrieved on this same ATMS authority.
    pub fn update_configuration_locked(
        &self,
        values: Option<&Configuration>,
        window_manager: &dyn ActivityTaskWindowManager,
        init_locale: bool,
    ) -> Result<bool, ActivityTaskManagerError> {
        self.defer_window_layout(window_manager)?;
        let result = match values {
            Some(value) => self.update_global_configuration_locked(value, init_locale),
            None => Ok(0),
        }.and_then(|changes| {
            self.ensure_config_and_visibility_after_update(changes)?;
            Ok(changes != 0)
        });
        // Java's finally runs continueWindowLayout even when update/visibility throws. A
        // failure in finally supersedes the earlier error, just as an escaping Java exception.
        let continued = self.continue_window_layout(window_manager);
        match continued {
            Err(error) => Err(error),
            Ok(()) => result,
        }
    }

    fn ensure_config_and_visibility_after_update(&self, changes: u32)
        -> Result<(), ActivityTaskManagerError> {
        self.ensure_config_and_visibility_after_launch_update(None, changes)
            .map(|_| ()).map_err(ActivityTaskManagerError::ConfigurationOriginal)
    }

    fn defer_window_layout(
        &self,
        window_manager: &dyn ActivityTaskWindowManager,
    ) -> Result<(), ActivityTaskManagerError> {
        if !window_manager
            .is_layout_deferred()
            .map_err(ActivityTaskManagerError::ExternalEffect)?
        {
            self.lock_state()?.layout_reasons = 0;
        }
        window_manager
            .defer_layout()
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    fn continue_window_layout(
        &self,
        window_manager: &dyn ActivityTaskWindowManager,
    ) -> Result<(), ActivityTaskManagerError> {
        let force = self.lock_state()?.layout_reasons != 0;
        window_manager
            .continue_layout(force)
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    fn update_global_configuration_locked(
        &self,
        values: &Configuration,
        init_locale: bool,
    ) -> Result<u32, ActivityTaskManagerError> {
        let root = self.current_root_window_container()?;
        let global=root.global_configuration_reference_for_tree()
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;
        let temp=TempConfigurationFields::new(self);
        native_framework::native_configuration::set_to_fields_original(&temp,&global)
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;
        let changes=native_framework::native_configuration::update_from_fields_original(&temp,values,true)
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;
        if changes == 0 {
            return Ok(0);
        }

        native_framework::native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
            Some("updateGlobalConfiguration"));
        // The original "Updating global configuration" line is a conditional ProtoLog group,
        // not an unconditional Slog entry. Its group-specific sink is not paired in this batch.
        // EventLogTags.writeConfigurationChanged discards EventLog.writeEvent's integer result.
        let _ = native_framework::native_event_log_client::write_event_int32(
            CONFIGURATION_CHANGED_EVENT_TAG, changes as i32);
        native_framework::native_framework_stats_log_configuration_client::report(values);

        // Process.myUid, not the Binder caller UID, controls debug-property writes. Binder
        // identity has already been cleared by the outer entry, but this distinction remains
        // observable for callers outside system_server.
        if unsafe { getuid() } == crate::native_activity_task_manager::SYSTEM_UID {
            if values.mcc != 0 {
                native_framework::native_system_properties_values_owner::SystemProperties::set_str("debug.tracing.mcc", &values.mcc.to_string())
                    .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))?;
            }
            if values.mnc != 0 {
                native_framework::native_system_properties_values_owner::SystemProperties::set_str("debug.tracing.mnc", &values.mnc.to_string())
                    .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))?;
            }
        }

        // UiMode's current delta does not choose a user locale. The original branch must stay
        // explicit until Resources' supported locales and LocaleList.setDefault are paired.
        if !init_locale && values.user_set_locale && !values.locales.is_empty() {
            return Err(ActivityTaskManagerError::ConfigurationEdgeUnpaired(
                "ATMS supported-system-locale selection and LocaleList.setDefault"));
        }

        let usage_stats = {
            let mut state = self.lock_state()?;
            state.configuration_seq = state.configuration_seq.wrapping_add(1).max(1);
            state.temp_config.seq = state.configuration_seq;
            state.usage_stats_internal.clone()
        };
        // Original Slog.i evaluates mTempConfig.toString on the same actual member.
        let mut message=format!("Config changes={changes:x} ").to_utf16_vec();
        message.extend(native_framework::native_configuration::diagnostic_text_from_fields(&temp)
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?);
        native_framework::native_log_output::info_nullable(native_framework::native_log_output::SYSTEM,
            Some(&"ActivityTaskManager".to_utf16_vec()),Some(&message))
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;

        let reported_config=self.lock_state()?.temp_config.clone();
        let usage_stats = usage_stats.ok_or(
            ActivityTaskManagerError::DependencyUnavailable(
                "ATMS.mUsageStatsInternal set by AMS.setUsageStatsManager"))?;
        let am_internal = self.activity_manager_internal.lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
            .clone()
            .ok_or(ActivityTaskManagerError::DependencyUnavailable(
                "ATMS.mAmInternal.getCurrentUserId"))?;
        usage_stats.report_configuration_change(
            &reported_config, am_internal.current_user_id())
            .map_err(ActivityTaskManagerError::ExternalEffect)?;

        self.update_should_show_dialogs_locked()?;

        native_framework::native_attribute_cache::update_configuration(&reported_config)
            .map_err(ActivityTaskManagerError::ExternalEffect)?;
        self.system_thread.apply_configuration_to_resources_from_fields(&temp)
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;

        // SparseArray's reverse PID order is descending key order, independent of insertion.
        let processes = self.process_map.lock()
            .map_err(|_| ActivityTaskManagerError::OwnerPoisoned)?
            .processes_reverse();
        for process in processes {
            process.on_configuration_changed(&temp)?;
        }

        let message = ConfigurationMessage::Broadcast { am_internal,
            changes: changes as i32, init_locale };
        let options = MessageOptions { callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default() };
        match self.configuration_messages.send(message, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => (),
            Err(error) => return Err(ActivityTaskManagerError::ExternalEffect(format!(
                "ATMS.mH broadcastGlobalConfigurationChanged enqueue: {error}"))),
        }

        native_framework::native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("RootConfigChange"));
        root.on_configuration_changed(&temp)
            .map_err(ActivityTaskManagerError::ConfigurationOriginal)?;
        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(changes)
    }

    fn update_should_show_dialogs_locked(&self) -> Result<(), ActivityTaskManagerError> {
        let (config, settings) = {
            let state = self.lock_state()?;
            (state.temp_config.clone(), state.configuration_settings.clone())
        };
        let input_method_exists = !(config.keyboard == 1
            && config.touchscreen == 1 && config.navigation == 1);
        let settings = settings.ok_or(ActivityTaskManagerError::DependencyUnavailable(
            "ATMS mContext Settings.Global reader"))?;
        // Settings.Global.getInt is evaluated regardless of input-method availability.
        let hide_dialogs_set = settings.global("hide_error_dialogs", 0)
            .map_err(|error| ActivityTaskManagerError::ExternalEffect(error.to_string()))? != 0;
        let mode_type = config.ui_mode & UI_MODE_TYPE_MASK;
        let show_dialogs = input_method_exists
            && mode_type != UI_MODE_TYPE_CAR
            && !(mode_type == UI_MODE_TYPE_WATCH
                && native_framework::native_build_time::is_user()
                    .map_err(|error| ActivityTaskManagerError::ExternalEffect(
                        error.to_string()))?)
            && mode_type != UI_MODE_TYPE_TELEVISION
            && mode_type != UI_MODE_TYPE_VR_HEADSET
            && !hide_dialogs_set;
        self.lock_state()?.show_dialogs = show_dialogs;
        Ok(())
    }
}

/// Settings.System.clearConfiguration leaves the layout-direction bits untouched when it
/// clears a non-user locale. Configuration.setLocales would recompute those bits, so assigning
/// the shared empty LocaleList is intentional here.
fn clear_settings_configuration(values: &mut Configuration) {
    values.font_scale = 0.0;
    if !values.user_set_locale && !values.locales.is_empty() {
        values.locales = LocaleList::empty();
        values.locale = None;
    }
    values.font_weight_adjustment = i32::MAX;
}

/// The original ATMS.mTempConfig member, never an early reported-config snapshot.
pub(super) struct TempConfigurationFields<'a>(&'a ActivityTaskManagerAuthority);
impl<'a> TempConfigurationFields<'a> {
    pub(super) fn new(owner:&'a ActivityTaskManagerAuthority)->Self {Self(owner)}
}
impl native_framework::native_configuration::ConfigurationFieldAccess for TempConfigurationFields<'_> {
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))
        ->Result<(),native_framework::native_handler_runtime::CallbackFailure>{
        let mut state=self.0.lock_state().map_err(ActivityTaskManagerError::into_callback_failure)?;
        visit(&mut state.temp_config);Ok(())
    }
}
