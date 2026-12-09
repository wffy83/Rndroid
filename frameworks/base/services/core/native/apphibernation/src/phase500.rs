// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationService.onBootPhase(PHASE_SYSTEM_SERVICES_READY) in original call order.
//! This is not a second DeviceConfig/StatsManager owner: the caller supplies the retained
//! Context, its constructor-cached UserManager, the shared DeviceConfig and one executor.

use crate::native_app_hibernation_service::stats_executor::AppHibernationPullExecutor;
use crate::native_app_hibernation_service::stats_pull::{AppHibernationStatsPullCallback, PullStateSource,
    GLOBAL_HIBERNATED_APPS, USER_LEVEL_HIBERNATED_APPS};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextUserManager};
use native_device_config_read::{NativeDeviceConfigListenerRegistration,
    NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_framework::native_stats_manager::{StatsPullAtomCallback, StatsPullExecutor};
use super::executor::ScheduledPool;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const NAMESPACE: &str = "app_hibernation";
const ENABLED_KEY: &str = "app_hibernation_enabled";
static SERVICE_ENABLED: AtomicBool = AtomicBool::new(false);

pub(in crate::native_app_hibernation_service) fn is_service_enabled() -> bool {
    SERVICE_ENABLED.load(Ordering::Relaxed)
}

#[derive(Debug)]
pub(in crate::native_app_hibernation_service) enum Phase500Error {
    DeviceConfig(binder::Status),
    Context(binder::Status),
    PullRegistration(native_framework::native_stats_manager::Error),
}

/// The process-wide DeviceConfig table retains the listener until explicit removal. This
/// handle also preserves its identity in the service, rather than registering an anonymous
/// listener that could be replaced at the next phase call.
pub(in crate::native_app_hibernation_service) struct Phase500Registration {
    _listener: Arc<dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync>,
    _device_config_registration: NativeDeviceConfigListenerRegistration,
}

/// Original phase 500: initial DeviceConfig read, main-executor listener, Context-cached
/// StatsManager lookup, then user and global pull registrations using the same callback and
/// the service's same single-thread scheduled executor. If a later call fails, earlier effects
/// remain published; the original does not roll them back.
pub(in crate::native_app_hibernation_service) fn register(
    context: &NativeApplicationContext,
    user_manager: Option<Arc<NativeContextUserManager>>,
    device_config: SystemServerDeviceConfig,
    main_executor: HandlerExecutor,
    scheduled_executor: ScheduledPool,
    state: Arc<dyn PullStateSource>,
) -> Result<Phase500Registration, Phase500Error> {
    let enabled = device_config.get_boolean_snapshot(NAMESPACE, ENABLED_KEY, true)
        .map_err(Phase500Error::DeviceConfig)?.value;
    SERVICE_ENABLED.store(enabled, Ordering::Relaxed);

    let listener_config = device_config.clone();
    let listener: Arc<dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync> =
        Arc::new(move |properties| {
            if properties.properties.contains_key(ENABLED_KEY) {
                let enabled = listener_config.get_boolean_snapshot(NAMESPACE, ENABLED_KEY, true)
                    .map_err(CallbackFailure::new)?.value;
                SERVICE_ENABLED.store(enabled, Ordering::Relaxed);
                native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                    &format!("App hibernation changed to enabled={enabled}"));
            }
            Ok(())
        });
    let registration = device_config.register_handler_namespace_listener(
        NAMESPACE, main_executor, Arc::clone(&listener))
        .map_err(Phase500Error::DeviceConfig)?;

    let stats_manager = context.stats_manager().map_err(Phase500Error::Context)?;
    let users = user_manager.map(|value| value as Arc<dyn crate::native_app_hibernation_service::stats_pull::PullUserSource>);
    let callback: Arc<dyn StatsPullAtomCallback> =
        AppHibernationStatsPullCallback::new(users, state);
    let executor: Arc<dyn StatsPullExecutor> =
        AppHibernationPullExecutor::new(scheduled_executor);
    stats_manager.set_pull_atom_callback_queued(USER_LEVEL_HIBERNATED_APPS, None,
        Arc::clone(&executor), Arc::clone(&callback))
        .map_err(Phase500Error::PullRegistration)?;
    stats_manager.set_pull_atom_callback_queued(GLOBAL_HIBERNATED_APPS, None,
        executor, callback).map_err(Phase500Error::PullRegistration)?;
    Ok(Phase500Registration { _listener: listener,
        _device_config_registration: registration })
}
