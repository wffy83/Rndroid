// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ServiceConfigAccessorImpl / ConfigurationInternal initial-value and change projection.
//! The owner retains the selected Context, Settings holder, DeviceConfig source and listener list;
//! no copied authority or process-global configuration table is introduced.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, NativeContentObserverTransport,
};
use super::NativeTimeDetectorSettingsClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigListenerRegistration, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

use crate::time_detector_service::{lock, Failure};

const SYSTEM_TIME: &str = "system_time";
const LOWER_BOUND_KEY: &str = "time_detector_lower_bound_millis_override";
const ORIGIN_KEY: &str = "time_detector_origin_priorities_override";
const FEATURE_TELEPHONY: &str = "android.hardware.telephony";
const DISALLOW_CONFIG_DATE_TIME: &str = "no_config_date_time";
const TELEPHONY: i32 = 1;
const MANUAL: i32 = 2;
const NETWORK: i32 = 3;
const GNSS: i32 = 4;
const EXTERNAL: i32 = 5;
const DEFAULT_ORIGINS: [i32; 2] = [TELEPHONY, NETWORK];

/// The fields built by API-34 ConfigurationInternal.Builder on every current-user read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ConfigurationInternal {
    pub(super) user_id: i32,
    pub(super) user_config_allowed: bool,
    pub(super) auto_detection_supported: bool,
    pub(super) auto_detection_enabled_setting: bool,
    pub(super) system_clock_update_threshold_millis: i32,
    pub(super) system_clock_confidence_threshold_millis: i32,
    pub(super) auto_suggestion_lower_bound_millis: i64,
    pub(super) manual_suggestion_lower_bound_millis: i64,
    pub(super) suggestion_upper_bound_millis: i64,
    pub(super) origin_priorities: Vec<i32>,
}

impl ConfigurationInternal {
    pub(super) fn auto_detection_enabled_behavior(&self) -> bool {
        self.auto_detection_supported && self.auto_detection_enabled_setting
    }
}

type ChangeListener = dyn Fn() -> Result<(), native_framework::native_handler_runtime::CallbackFailure> + Send + Sync;

/// Process-shared ServerFlags singleton. The DeviceConfig namespace listener is registered only
/// once with the original Context main executor; per-consumer key filters stay in this owner.
pub(super) struct ServerFlags {
    device_config: SystemServerDeviceConfig,
    listeners: Mutex<Vec<(Arc<ChangeListener>, Vec<&'static str>)>>,
    _registration: Mutex<Option<NativeDeviceConfigListenerRegistration>>,
}

static SERVER_FLAGS: Mutex<Option<Arc<ServerFlags>>> = Mutex::new(None);
static SERVER_FLAGS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);

impl ServerFlags {
    fn get_instance(
        context: &NativeApplicationContext,
        device_config: SystemServerDeviceConfig,
    ) -> Result<Arc<Self>, Failure> {
        // Java's synchronized static accessor is reentrant. Keep that monitor through the
        // registration call, but never hold the Rust slot mutex across an external callback.
        let _monitor = SERVER_FLAGS_MONITOR.enter();
        if let Some(flags) = &*lock(&SERVER_FLAGS) {
            return Ok(Arc::clone(flags));
        }
        let flags = Arc::new(Self {
            device_config,
            listeners: Mutex::new(Vec::new()),
            _registration: Mutex::new(None),
        });
        let callback: Arc<
            dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync,
        > = {
            let flags = Arc::clone(&flags);
            Arc::new(move |properties| flags.properties_changed(&properties))
        };
        let registration = flags.device_config.register_handler_namespace_listener(
            SYSTEM_TIME,
            HandlerExecutor::new(&context.main_thread_handler()?),
            callback,
        )?;
        *lock(&flags._registration) = Some(registration);
        *lock(&SERVER_FLAGS) = Some(Arc::clone(&flags));
        Ok(flags)
    }

    fn add_listener(&self, listener: Arc<ChangeListener>, keys: Vec<&'static str>) {
        let mut listeners = lock(&self.listeners);
        if let Some(previous) = listeners
            .iter_mut()
            .find(|(old, _)| Arc::as_ptr(old).cast::<()>() == Arc::as_ptr(&listener).cast::<()>())
        {
            previous.1 = keys;
        } else {
            listeners.push((listener, keys));
        }
    }

    fn properties_changed(
        &self,
        properties: &NativeDeviceConfigProperties,
    ) -> Result<(), CallbackFailure> {
        let listeners: Vec<_> = lock(&self.listeners)
            .iter()
            .filter(|(_, keys)| {
                keys.iter()
                    .any(|key| properties.properties.contains_key(*key))
            })
            .map(|(listener, _)| Arc::clone(listener))
            .collect();
        for listener in listeners {
            listener()?;
        }
        Ok(())
    }

    fn get_optional_string(&self, key: &str) -> Result<Option<String>, Failure> {
        Ok(self.device_config.get_string(SYSTEM_TIME, key)?)
    }
}

/// Original singleton accessor object. The entry-path constructor registers user, Settings and
/// server-flag sources before the strategy reads its first ConfigurationInternal.
pub(super) struct Accessor {
    pub(super) context: NativeApplicationContext,
    pub(super) settings: NativeTimeDetectorSettingsClient,
    pub(super) server_flags: Arc<ServerFlags>,
    pub(super) update_threshold_millis: i32,
    pub(super) listeners: Mutex<Vec<Arc<ChangeListener>>>,
    pub(super) config_priority_cache: Mutex<Option<(Vec<Option<String>>, Option<Vec<i32>>)>>,
    pub(super) flags_priority_cache: Mutex<Option<(Option<Vec<Option<String>>>, Option<Vec<i32>>)>>,
    pub(super) user_manager: native_framework::native_context_impl::NativeContextUserManager,
    pub(super) _observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    pub(super) _observer_registration: Mutex<Option<ContentObserverRegistration>>,
    pub(super) _user_receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

impl Accessor {
    pub(super) fn new(
        context: NativeApplicationContext,
        settings: NativeTimeDetectorSettingsClient,
        device_config: SystemServerDeviceConfig,
    ) -> Result<Arc<Self>, Failure> {
        // Java constructor order: getContentResolver, getSystemService(UserManager),
        // ServerFlags.getInstance, suppliers, SystemProperties, then listener registrations.
        let _resolver = context
            .content_resolver()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
        let user_manager = context
            .user_manager()?
            .ok_or_else(|| crate::time_detector_service::missing("TimeDetector UserManager is null"))?;
        let server_flags = ServerFlags::get_instance(&context, device_config)?;
        let update_threshold_millis =
            native_framework::native_system_properties::get_int("ro.sys.time_detector_update_diff", 2_000)?;
        Ok(Arc::new(Self {
            context,
            settings,
            server_flags,
            update_threshold_millis,
            listeners: Mutex::new(Vec::new()),
            config_priority_cache: Mutex::new(None),
            flags_priority_cache: Mutex::new(None),
            user_manager,
            _observer: Mutex::new(None),
            _observer_registration: Mutex::new(None),
            _user_receiver: Mutex::new(None),
        }))
    }

    /// Completes ServiceConfigAccessorImpl's original constructor registrations, before any
    /// Strategy/Environment creation. The anonymous receiver retains this accessor as Java does.
    pub(super) fn register_sources(
        self: &Arc<Self>,
        thread: &NativeSystemActivityThread,
    ) -> Result<(), Failure> {
        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(UserSwitched {
            accessor: Arc::clone(self),
        }));
        let receiver =
            thread.broadcast_receiver_in_context(&self.context, &receiver_object, None)?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.USER_SWITCHED");
        receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: self.context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id_for_object(
                "com.android.server.timedetector.ServiceConfigAccessorImpl$1",
                receiver_object.identity_hash_code(),
            )),
            required_permission: None,
            user_id: -1,
            flags: 0,
        })?;
        *lock(&self._user_receiver) = Some(receiver);

        let main_handler = self.context.main_thread_handler()?;
        let accessor = Arc::clone(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(),
            HandlerExecutor::new(&main_handler),
            Arc::new(move |_| accessor.changed_on_main_thread()),
        )
        .map_err(|error| error.into_callback_failure())?;
        *lock(&self._observer) = Some(Arc::clone(&observer));
        let registration = self.settings.register_auto_time_observer(
            native_framework::native_content_adapter::framework_content_service()?,
            observer,
            self.context.user_id() as i32,
            self.context
                .application_target_sdk()
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?,
        )?;
        *lock(&self._observer_registration) = registration;

        let accessor = Arc::clone(self);
        self.server_flags.add_listener(
            Arc::new(move || accessor.changed_on_main_thread()),
            vec![LOWER_BOUND_KEY, ORIGIN_KEY],
        );
        Ok(())
    }

    pub(super) fn add_listener(&self, listener: Arc<ChangeListener>) {
        lock(&self.listeners).push(listener);
    }

    /// Copy under the accessor monitor; deliver callbacks after releasing it, in registration
    /// order, as handleConfigurationInternalChangeOnMainThread does.
    pub(super) fn changed_on_main_thread(
        &self,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let listeners = lock(&self.listeners).clone();
        for listener in listeners {
            listener()?;
        }
        Ok(())
    }

    pub(super) fn current_user_configuration(&self) -> Result<ConfigurationInternal, Failure> {
        let current_user = ActivityManagerInternal::get()
            .ok_or_else(|| crate::time_detector_service::missing("TimeDetector ActivityManagerInternal is null"))?
            .current_user_id();
        self.configuration_for_user(current_user)
    }

    pub(super) fn configuration_for_user(
        &self,
        user_id: i32,
    ) -> Result<ConfigurationInternal, Failure> {
        // Builder's setter arguments are evaluated in exactly this source order.
        let user_config_allowed = !self
            .user_manager
            .has_user_restriction_for_user(DISALLOW_CONFIG_DATE_TIME, user_id)?;
        let support_origins = self.origin_priorities()?;
        let auto_detection_supported =
            support_origins
                .iter()
                .try_fold(false, |supported, origin| {
                    if supported || matches!(*origin, NETWORK | GNSS | EXTERNAL) {
                        Ok::<bool, Failure>(true)
                    } else if *origin == TELEPHONY {
                        Ok(self
                            .context
                            .package_manager()?
                            .ok_or_else(|| crate::time_detector_service::missing("TimeDetector PackageManager is null"))?
                            .has_system_feature(Some(FEATURE_TELEPHONY), 0)?)
                    } else {
                        Ok(false)
                    }
                })?;
        let auto_detection_enabled_setting = self.settings.get_auto_time_enabled()?;
        let auto_suggestion_lower_bound_millis = self.auto_suggestion_lower_bound()?;
        let has_32_bit_abis = !native_framework::native_runtime_abi::boot_runtime_abi_facts()?
            .supported_32_bit_abis()
            .is_empty();
        let suggestion_upper_bound_millis = if has_32_bit_abis {
            i32::MAX as i64 * 1_000
        } else {
            i64::MAX
        };
        // Builder.setOriginPriorities() evaluates its argument separately, after the upper
        // bound; the supplier may observe a changed DeviceConfig/resource value on this read.
        let origin_priorities = self.origin_priorities()?;
        Ok(ConfigurationInternal {
            user_id,
            user_config_allowed,
            auto_detection_supported,
            auto_detection_enabled_setting,
            system_clock_update_threshold_millis: self.update_threshold_millis,
            system_clock_confidence_threshold_millis: 1_000,
            auto_suggestion_lower_bound_millis,
            manual_suggestion_lower_bound_millis: 1_415_491_200_000,
            suggestion_upper_bound_millis,
            origin_priorities,
        })
    }

    fn auto_suggestion_lower_bound(&self) -> Result<i64, Failure> {
        if let Some(value) = self.server_flags.get_optional_string(LOWER_BOUND_KEY)? {
            if let Ok(value) = value.parse::<i64>() {
                return Ok(value);
            }
        }
        Ok(native_framework::native_environment_root::last_modified()?.max(native_framework::native_build_time::time()?))
    }

    fn origin_priorities(&self) -> Result<Vec<i32>, Failure> {
        let flag = self.server_flags.get_optional_string(ORIGIN_KEY)?;
        let flag_values = flag.map(|value| {
            if value == "_[]_" {
                Vec::new()
            } else {
                let mut values: Vec<Option<String>> =
                    value.split(',').map(|part| Some(part.to_owned())).collect();
                while values.len() > 1
                    && matches!(values.last(), Some(Some(part)) if part.is_empty())
                {
                    values.pop();
                }
                values
            }
        });
        if let Some(values) = self.cached_origins(&self.flags_priority_cache, flag_values)? {
            return Ok(values);
        }
        let values = self
            .context
            .context_resources()?
            .ok_or_else(native_framework::native_context_sdk::null_pointer_failure)?
            .string_array_classified(crate::time_detector_service::r::CONFIG_AUTOTIMESOURCESPRIORITY)?;
        if let Some(values) = self.cached_config_origins(values)? {
            return Ok(values);
        }
        Ok(DEFAULT_ORIGINS.to_vec())
    }

    fn cached_origins(
        &self,
        cache: &Mutex<Option<(Option<Vec<Option<String>>>, Option<Vec<i32>>)>>,
        values: Option<Vec<Option<String>>>,
    ) -> Result<Option<Vec<i32>>, Failure> {
        let mut cache = lock(cache);
        if let Some((previous, parsed)) = &*cache {
            if *previous == values {
                return Ok(parsed.clone());
            }
        }
        let parsed = values.as_ref().and_then(|values| parse_origins(values));
        *cache = Some((values, parsed.clone()));
        Ok(parsed)
    }

    fn cached_config_origins(
        &self,
        values: Vec<Option<String>>,
    ) -> Result<Option<Vec<i32>>, Failure> {
        let mut cache = lock(&self.config_priority_cache);
        if let Some((previous, parsed)) = &*cache {
            if *previous == values {
                return Ok(parsed.clone());
            }
        }
        let parsed = parse_origins(&values);
        *cache = Some((values, parsed.clone()));
        Ok(parsed)
    }
}

struct UserSwitched {
    accessor: Arc<Accessor>,
}
impl NativeBroadcastReceiver for UserSwitched {
    fn on_receive(
        &mut self,
        _delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        self.accessor
            .changed_on_main_thread()
            .map_err(ReceiverCallbackError::from)
    }
}

fn parse_origins(values: &[Option<String>]) -> Option<Vec<i32>> {
    values
        .iter()
        .map(|value| {
            let value = value.as_deref()?.trim_matches(|ch| ch <= '\u{20}');
            Some(match value {
                "telephony" => TELEPHONY,
                "manual" => MANUAL,
                "network" => NETWORK,
                "gnss" => GNSS,
                "external" => EXTERNAL,
                _ => return None,
            })
        })
        .collect()
}
