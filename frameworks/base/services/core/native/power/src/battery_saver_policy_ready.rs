// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatterySaverPolicy.systemReady, its two original Settings registrations, and live defaults.
use super::*;
use native_device_config_read::{DeviceConfigPropertiesExt, NativeDeviceConfigProperties};
use native_framework::native_content_settings_client::NativePowerSettingsClient;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use native_framework::native_ui_mode_manager_interface::{ProjectionListenerObject, ProjectionStateListener};
use native_device_config_system_server::SystemServerDeviceConfig;

const TAG: &str = "BatterySaverPolicy";
const NAMESPACE: &str = "battery_saver";

struct AccessibilityListener(Arc<BatterySaverPolicyOwner>);
impl native_framework::native_accessibility_manager::AccessibilityStateChangeListener
    for AccessibilityListener {
    fn identity(&self) -> usize { self as *const Self as usize }
    fn identity_hash(&self) -> i32 { ((self.identity() >> 3) & 0x7fff_ffff) as i32 }
    fn on_accessibility_state_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.0.update_boolean(false, enabled).map_err(|error| error.into_callback_failure())
    }
}
struct ProjectionListener(Arc<BatterySaverPolicyOwner>);
impl ProjectionStateListener for ProjectionListener {
    fn on_projection_state_changed(&self, _types: i32, packages: Vec<String>)
        -> Result<(), CallbackFailure> {
        self.0.update_boolean(true, !packages.is_empty()).map_err(|error| error.into_callback_failure())
    }
}

impl BatterySaverPolicyOwner {
    pub(in crate::native_power) fn system_ready(self: &Arc<Self>, settings: NativePowerSettingsClient,
        config: SystemServerDeviceConfig) -> Result<(), PowerError> {
        use native_framework::native_content_runtime::{allocate_content_observer_id,
            FallibleContentObserverCallback, NativeContentObserverTransport};
        // Exactly the original class fields. These handles do not create independent holders.
        self.settings_client.set(settings).unwrap_or_else(|_| panic!("BatterySaverPolicy settings initialized"));
        self.config.set(config).unwrap_or_else(|_| panic!("BatterySaverPolicy config initialized"));
        let inward = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(),
            HandlerExecutor::with_original_class_name(&self._handler, "android.os.Handler"),
            Arc::new(move || {
                let policy = inward.upgrade().ok_or_else(|| CallbackFailure::new(
                    PowerError::NotReady("BatterySaverPolicy observer owner")))?;
                let callback: Arc<FallibleContentObserverCallback> = Arc::new(move |change| {
                    for _uri in change.uris {
                        policy.refresh_settings().map_err(|error| error.into_callback_failure())?;
                    }
                    Ok(())
                });
                Ok(callback)
            })).map_err(PowerError::Settings)?;
        self.observer.set(observer.clone())
            .unwrap_or_else(|_| panic!("BatterySaverPolicy observer initialized"));
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(PowerError::Context)?;
        let sdk = self._context.application_target_sdk().map_err(PowerError::Environment)?;
        let settings = self.settings_client.get().expect("original Policy settings field");
        for name in ["battery_saver_constants", "battery_saver_device_specific_constants"] {
            let _ = settings.register_battery_saver_observer(&service, observer.clone(), name, sdk)
                .map_err(PowerError::Settings)?;
        }
        let accessibility = self._context.accessibility_manager().map_err(PowerError::Context)?
            .ok_or_else(null_manager)?;
        // This API handle was issued by that same Frame Manager. Only its original owner
        // reads its private fields. The listener retains this same process-owned Policy.
        unsafe { native_framework::native_accessibility_manager::add_accessibility_state_listener(
            accessibility.borrowed_instance_handle(), Arc::new(AccessibilityListener(self.clone())), None); }
        let enabled = accessibility.is_enabled().map_err(PowerError::Context)?;
        {
            let _lock = self.lock.enter();
            self.policies.lock().unwrap_or_else(|error| error.into_inner())
                .accessibility_enabled = enabled;
        }
        let ui_mode = self._context.ui_mode_manager().map_err(PowerError::Construction)?;
        let executor = HandlerExecutor::with_original_class_name(
            &self._context.main_thread_handler().map_err(PowerError::Context)?,
            "android.app.ActivityThread$H");
        let ui_mode = ui_mode.as_ref().ok_or_else(null_manager)?;
        ui_mode.add_on_projection_state_changed_listener(1, executor,
            &ProjectionListenerObject::new(Arc::new(ProjectionListener(self.clone()))))
            .map_err(|error| PowerError::Construction(error.into_callback_failure()))?;
        let active = ui_mode.get_active_projection_types()
            .map_err(|error| PowerError::Construction(error.into_callback_failure()))? != 0;
        {
            let _lock = self.lock.enter();
            self.policies.lock().unwrap_or_else(|error| error.into_inner())
                .automotive_projection_active = active;
        }
        let policy = self.clone();
        // Re-evaluate Context.getMainExecutor at the original separate call site.
        let executor = HandlerExecutor::with_original_class_name(
            &self._context.main_thread_handler().map_err(PowerError::Context)?,
            "android.app.ActivityThread$H");
        let config = self.config.get().expect("original Policy DeviceConfig field");
        let _registration = config.register_handler_namespace_listener(NAMESPACE, executor,
            Arc::new(move |changed| policy.on_properties_changed(changed)
                .map_err(|error| error.into_callback_failure()))).map_err(PowerError::Context)?;
        let properties = config.read_properties(NAMESPACE, &[]).map_err(PowerError::Context)?;
        self.policies.lock().unwrap_or_else(|error| error.into_inner()).last_properties = Some(properties);
        // Original onChange(true,null) invokes refreshSettings once, not a synthetic URI event.
        self.refresh_settings()
    }

    fn refresh_settings(self: &Arc<Self>) -> Result<(), PowerError> {
        let changed = {
            let _lock = self.lock.enter();
            let settings = self.settings_client.get().expect("original Policy settings field");
            let setting = settings.battery_saver_policy_string("battery_saver_constants")
                .map_err(PowerError::Settings)?;
            let device = settings.battery_saver_policy_string("battery_saver_device_specific_constants")
                .map_err(PowerError::Settings)?;
            let device = match device.as_deref() {
                None | Some("") | Some("null") => self._context.context_string_classified(
                    crate::native_power::constructor_resources::r::CONFIG_BATTERYSAVERDEVICESPECIFICCONFIG)
                    .map_err(|error| PowerError::Construction(error.into_callback_failure()))?,
                Some(value) => value.to_owned(),
            };
            let setting = setting.unwrap_or_default();
            let properties = {
                let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
                if policies.settings.as_ref() == Some(&setting)
                    && policies.device_specific_settings.as_ref() == Some(&device) { return Ok(()); }
                policies.settings = Some(setting.clone());
                policies.device_specific_settings = Some(device.clone());
                policies.last_properties.clone().expect("Policy initial Properties precedes onChange")
            };
            let full = policy_from_settings(&setting, &device, &properties, "", BatterySaverPolicy::default())?;
            let adaptive = policy_from_settings("", "", &properties, "_adaptive", BatterySaverPolicy::off())?;
            let changed = {
                let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
                let full_changed = update_default_full(&mut policies, full);
                let changed = full_changed
                    || (policies.level == 1 && policies.adaptive != adaptive);
                policies.default_adaptive = adaptive;
                policies.adaptive = policies.default_adaptive.clone();
                changed
            };
            self.update_dependencies()?;
            changed
        };
        if changed { self.maybe_notify_listeners()?; }
        Ok(())
    }

    fn on_properties_changed(self: &Arc<Self>, changed: NativeDeviceConfigProperties)
        -> Result<(), PowerError> {
        // Original listener reads ALL properties before taking mLock or scanning changed keys.
        let properties = self.config.get().expect("original Policy config field")
            .read_properties(NAMESPACE, &[]).map_err(PowerError::Context)?;
        self.policies.lock().unwrap_or_else(|error| error.into_inner()).last_properties = Some(properties.clone());
        let changed_policy = {
            let _lock = self.lock.enter();
            let mut full = None;
            let mut adaptive = None;
            for key in changed.properties.keys() {
                if key.ends_with("_adaptive") {
                    if adaptive.is_none() {
                        adaptive = Some(policy_from_settings("", "", &properties, "_adaptive",
                            BatterySaverPolicy::off())?);
                    }
                } else if full.is_none() {
                    let (setting, device) = {
                        let policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
                        (policies.settings.clone().unwrap_or_default(),
                            policies.device_specific_settings.clone().unwrap_or_default())
                    };
                    full = Some(policy_from_settings(&setting, &device, &properties, "",
                        BatterySaverPolicy::default())?);
                }
            }
            let changed_policy = {
                let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
                let mut changed_policy = false;
                if let Some(full) = full {
                    changed_policy |= update_default_full(&mut policies, full);
                }
                // Java compares to the CURRENT adaptive policy, not merely the old default.
                if let Some(adaptive) = adaptive {
                    if policies.adaptive != adaptive {
                        policies.default_adaptive = adaptive;
                        policies.adaptive = policies.default_adaptive.clone();
                        changed_policy |= policies.level == 1;
                    }
                }
                changed_policy
            };
            self.update_dependencies()?;
            changed_policy
        };
        if changed_policy { self.maybe_notify_listeners()?; }
        Ok(())
    }

    fn update_boolean(self: &Arc<Self>, projection: bool, value: bool) -> Result<(), PowerError> {
        let _lock = self.lock.enter();
        {
            let mut policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
            let field = if projection { &mut policies.automotive_projection_active }
                else { &mut policies.accessibility_enabled };
            if *field == value { return Ok(()); }
            let _ = native_framework::native_log_output::debug(
                native_framework::native_log_output::SYSTEM, TAG,
                &format!("{} changed to {value}, updating policy.",
                    if projection { "automotiveProjection" } else { "accessibility" }));
            *field = value;
        }
        self.update_dependencies()?;
        self.maybe_notify_listeners()
    }

    fn maybe_notify_listeners(&self) -> Result<(), PowerError> {
        let listeners = Arc::new({
            let _lock = self.lock.enter();
            let policies = self.policies.lock().unwrap_or_else(|error| error.into_inner());
            if policies.level == 0 { return Ok(()); }
            policies.controllers.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        });
        // Snapshot before post, invoke outside mLock on the same android.bg Handler.
        match HandlerExecutor::new(&self._handler).execute_fallible(move || {
            for controller in listeners.iter() {
                controller.policy_changed().map_err(|error| error.into_callback_failure())?;
            }
            Ok(())
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(PowerError::Construction(error)),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }

    pub(in crate::native_power) fn reset_adaptive(&self) -> Result<bool, PowerError> {
        let _lock = self.lock.enter();
        let default = self.policies.lock().unwrap_or_else(|error| error.into_inner())
            .default_adaptive.clone();
        self.replace_adaptive(default)
    }
}

fn null_manager() -> PowerError {
    PowerError::Construction(native_framework::native_throwable_sdk::null_pointer_message(None))
}

// A runtime override remains until leaving FULL. A new default only replaces mFullPolicy
// when it still equals the previous default, regardless of the current policy level.
fn update_default_full(policies: &mut Policies, full: BatterySaverPolicy) -> bool {
    if policies.default_full == full { return false; }
    let overridden = policies.default_full != policies.full;
    if !overridden { policies.full = full.clone(); }
    policies.default_full = full;
    !overridden && policies.level == 2
}

fn policy_from_settings(setting: &str, device: &str, properties: &NativeDeviceConfigProperties,
    suffix: &str, mut policy: BatterySaverPolicy) -> Result<BatterySaverPolicy, PowerError> {
    use native_framework::native_key_value_list_parser::Utf8Parser;
    let parser = Utf8Parser::new(b',');
    if let Err(error) = parser.set_string(Some(device)) {
        if !native_framework::native_throwable_sdk::has_catch_membership(&error,
            native_framework::native_throwable_sdk::CatchMembership::IllegalArgument) {
            return Err(PowerError::Construction(error));
        }
        native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, TAG,
            &format!("Bad device specific battery saver constants: {device}"))
            .map_err(|error| PowerError::Construction(error.into_callback_failure()))?;
    }
    // setString clears the same parser; do NOT merge device-specific and normal strings.
    if let Err(error) = parser.set_string(Some(setting)) {
        if !native_framework::native_throwable_sdk::has_catch_membership(&error,
            native_framework::native_throwable_sdk::CatchMembership::IllegalArgument) {
            return Err(PowerError::Construction(error));
        }
        native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, TAG,
            &format!("Bad battery saver constants: {setting}"))
            .map_err(|error| PowerError::Construction(error.into_callback_failure()))?;
    }
    let factor = parser.get_float("adjust_brightness_factor",
        properties.get_float(&format!("adjust_brightness_factor{suffix}"), policy.adjust_brightness_factor)).map_err(PowerError::Construction)?;
    let factor = factor.clamp(0.0, 1.0);
    // Math.min(1,Math.max(0,x)) propagates NaN and turns negative zero into positive zero.
    policy.adjust_brightness_factor = if factor == 0.0 { 0.0 } else { factor };
    macro_rules! boolean {
        ($field:ident, $key:literal) => {
            policy.$field = parser.get_boolean($key,
                properties.get_boolean(&format!("{}{suffix}", $key), policy.$field)).map_err(PowerError::Construction)?;
        };
    }
    boolean!(advertise_is_enabled, "advertise_is_enabled");
    boolean!(defer_full_backup, "defer_full_backup");
    boolean!(defer_key_value_backup, "defer_keyvalue_backup");
    boolean!(disable_animation, "disable_animation");
    boolean!(disable_aod, "disable_aod");
    boolean!(disable_launch_boost, "disable_launch_boost");
    boolean!(disable_optional_sensors, "disable_optional_sensors");
    boolean!(disable_vibration, "disable_vibration");
    boolean!(enable_brightness_adjustment, "enable_brightness_adjustment");
    boolean!(enable_data_saver, "enable_datasaver");
    boolean!(enable_firewall, "enable_firewall");
    boolean!(enable_night_mode, "enable_night_mode");
    boolean!(enable_quick_doze, "enable_quick_doze");
    boolean!(force_all_apps_standby, "force_all_apps_standby");
    boolean!(force_background_check, "force_background_check");
    let location = parser.get_int("location_mode",
        properties.get_int(&format!("location_mode{suffix}"), policy.location_mode)).map_err(PowerError::Construction)?;
    policy.location_mode = if (0..=4).contains(&location) { location } else {
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
            TAG, &format!("Invalid location mode: {location}")); 0
    };
    let sound = parser.get_int("soundtrigger_mode",
        properties.get_int(&format!("soundtrigger_mode{suffix}"), policy.sound_trigger_mode)).map_err(PowerError::Construction)?;
    policy.sound_trigger_mode = if (0..=2).contains(&sound) { sound } else {
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
            TAG, &format!("Invalid SoundTrigger mode: {sound}")); 0
    };
    Ok(policy)
}
