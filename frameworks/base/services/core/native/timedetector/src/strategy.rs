// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-reached TimeDetectorStrategyImpl / EnvironmentImpl state and config callbacks.
//! Suggestion inputs are separate original methods; the reached startup has no suggestion producer.

use crate::time_detector_service::config::{Accessor, ConfigurationInternal};
use crate::time_detector_service::{lock, missing, Failure};
use crate::native_alarm::NativeAlarmManagerInternal;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_monitor_client::Monitor;
use native_framework::native_power_manager_client::PowerWakeLock;
use std::sync::{Arc, Mutex};

pub(super) struct Environment {
    pub(super) handler: Handler,
    pub(super) accessor: Arc<Accessor>,
    _wake_lock: PowerWakeLock,
    _alarm: Arc<NativeAlarmManagerInternal>,
}

impl Environment {
    fn new(
        context: &NativeApplicationContext,
        handler: Handler,
        accessor: Arc<Accessor>,
    ) -> Result<Self, Failure> {
        let power = context
            .power_manager()?
            .ok_or_else(|| missing("TimeDetector PowerManager is null"))?;
        let wake_lock = power.new_wake_lock(1, "time_detector")?;
        let alarm = NativeAlarmManagerInternal::get()
            .ok_or_else(|| missing("TimeDetector AlarmManagerInternal is null"))?;
        Ok(Self {
            handler,
            accessor,
            _wake_lock: wake_lock,
            _alarm: alarm,
        })
    }
}

struct Suggestions {
    telephony: Vec<(i32, i64)>,
    network: Option<(i64, i64)>,
    gnss: Option<(i64, i64)>,
    external: Option<(i64, i64)>,
}

/// The original strategy monitor serializes the current config and suggestion histories.
pub(super) struct Strategy {
    pub(super) environment: Environment,
    monitor: Monitor,
    current_config: Mutex<Option<ConfigurationInternal>>,
    suggestions: Mutex<Suggestions>,
    last_auto_system_clock_time_set: Mutex<Option<(i64, i64)>>,
}

impl Strategy {
    pub(super) fn create(
        context: &NativeApplicationContext,
        handler: Handler,
        accessor: Arc<Accessor>,
    ) -> Result<Arc<Self>, Failure> {
        let environment = Environment::new(context, handler, accessor.clone())?;
        let strategy = Arc::new(Self {
            environment,
            monitor: Monitor::new(),
            current_config: Mutex::new(None),
            suggestions: Mutex::new(Suggestions {
                telephony: Vec::new(),
                network: None,
                gnss: None,
                external: None,
            }),
            last_auto_system_clock_time_set: Mutex::new(None),
        });
        // EnvironmentImpl wraps the accessor listener in one FgThread Handler.post. The
        // accessor listener is retained by its original process-lifetime singleton.
        let _monitor = strategy.monitor.enter();
        let listener = Arc::clone(&strategy);
        accessor.add_listener(Arc::new(move || {
            let owner = Arc::clone(&listener);
            match HandlerExecutor::new(&owner.environment.handler)
                .execute_fallible(move || owner.configuration_changed())
            {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        }));
        *lock(&strategy.current_config) = Some(accessor.current_user_configuration()?);
        Ok(Arc::clone(&strategy))
    }

    fn configuration_changed(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let new_config = self
            .environment
            .accessor
            .current_user_configuration()
            .map_err(CallbackFailure::from_boxed)?;
        let old_config = lock(&self.current_config).replace(new_config.clone());
        crate::native_system_clock_time::add_debug_log_entry(&format!(
            "handleConfigurationInternalChanged: oldConfiguration={old_config:?}, newConfiguration={new_config:?}"));
        if new_config.auto_detection_enabled_behavior() {
            self.detect_from_current_suggestions(&new_config)?;
        } else {
            *lock(&self.last_auto_system_clock_time_set) = None;
        }
        Ok(())
    }

    fn detect_from_current_suggestions(
        &self,
        config: &ConfigurationInternal,
    ) -> Result<(), CallbackFailure> {
        let suggestions = lock(&self.suggestions);
        for origin in &config.origin_priorities {
            let present = match *origin {
                1 => !suggestions.telephony.is_empty(),
                3 => suggestions.network.is_some(),
                4 => suggestions.gnss.is_some(),
                5 => suggestions.external.is_some(),
                _ => false,
            };
            if present {
                // Suggestion producers and setSystemClock policy are not reached by the current
                // TimeDetector→BestClock startup path. Never claim an inserted suggestion was
                // handled by this constructor-only projection.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "TimeDetector strategy nonempty suggestion selection is unfinished",
                )));
            }
        }
        Ok(())
    }

    pub(super) fn latest_network_suggestion(&self) -> Option<(i64, i64)> {
        let _monitor = self.monitor.enter();
        lock(&self.suggestions).network
    }
}
