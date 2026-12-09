// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DreamManagerService's original construction/publication and Power listener consumer.
//! Phase 600 and the ambient dream's application binding use the original shared clients.
#![allow(missing_docs)]
mod controller;
mod binder_service;
#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease;
#[cfg(not(native_services_image))]
type ActivityTaskManagerLocalServiceLease = LocalService;
pub use binder_service::{awaken_from_binder, is_dreaming_from_binder};
pub(crate) mod internal;
mod local_service;
mod boot;
use binder::{binder_impl::Binder, Interface};
use native_framework::native_ambient_display_configuration::AmbientDisplayConfiguration;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPowerManager, NativeContextUserManager};
use self::internal::DreamListener;
use native_framework::native_handler_runtime::Handler;
#[cfg(not(native_services_image))]
use native_framework::native_local_services::LocalService;
use native_monitor_client::Monitor;
use crate::native_system_service::SystemService;
use std::sync::{Arc, Mutex, MutexGuard};
pub(in crate::native_dream_manager_service) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub(in crate::native_dream_manager_service) fn error(message: &str) -> Box<dyn std::error::Error + Send + Sync> { message.to_owned().into() }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
mod r { include!(concat!(env!("OUT_DIR"), "/dream_constructor_resource_ids.rs")); }
struct DreamRecord {
    token: binder::SpIBinder,
    name: native_framework::native_intent::ComponentName,
    user: i32,
    preview: bool,
    waking: bool,
    dozing: bool,
}
#[derive(Default)]
struct State {
    current: Option<DreamRecord>,
    system_component: Option<native_framework::native_intent::ComponentName>,
    listeners: Vec<Arc<DreamListener>>,
    is_charging: bool,
    is_docked: bool,
    dreams_enabled: bool,
    when_to_dream: i32,
}
#[allow(dead_code)]
struct DreamManagerService {
    context: NativeApplicationContext,
    monitor: Monitor,
    state: Mutex<State>,
    handler: Handler,
    controller: controller::DreamController,
    power: Option<NativeContextPowerManager>,
    power_internal: Option<crate::native_power::PowerManagerInternal>,
    atm_internal: Option<ActivityTaskManagerLocalServiceLease>,
    user: Option<NativeContextUserManager>,
    doze_lock: Mutex<native_framework::native_power_manager_client::PowerWakeLock>,
    doze_config: AmbientDisplayConfiguration,
    loggable_dream_prefixes: Vec<Option<String>>,
    ambient_component: Option<native_framework::native_intent::ComponentName>,
    dock_user_only: bool,
    dismiss_on_activity: bool,
    enabled_default: bool,
    charge_default: bool,
    dock_default: bool,
    settings_handler: Handler,
    system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    settings: native_framework::native_content_settings_client::NativeSettingsIntClient,
    boot_registrations: Mutex<boot::BootRegistrations>,
    keep_when_unplugging_default: bool,
    disabled_by_ambient_suppression: bool,
}
impl DreamManagerService {
    fn new(context: NativeApplicationContext,
        system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
        settings: native_framework::native_content_settings_client::NativeSettingsIntClient) -> Result<Arc<Self>> {
        let monitor = Monitor::new();
        let handler = crate::native_fg_thread::FgThread::process_shared()?.queue().create_handler(true, false);
        let controller = controller::DreamController::new(context.clone(), handler.clone())?;
        let power = context.power_manager()?;
        let power_internal = crate::native_power::PowerManagerInternal::get();
        #[cfg(native_services_image)]
        let atm_internal = ActivityTaskManagerLocalServiceLease::get();
        #[cfg(not(native_services_image))]
        let atm_internal = LocalService::get("com.android.server.wm.ActivityTaskManagerInternal");
        let user = context.user_manager()?;
        let doze_lock = power.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("DreamManagerService PowerManager is null")))?
            .new_wake_lock(64, "dream:doze")?;
        let doze_config = AmbientDisplayConfiguration::new(context.clone())?;
        // UiEventLoggerImpl has no constructor state/effects. DreamUiEventLoggerImpl retains
        // this actual resource array; no logging or new stats authority is initialized here.
        let loggable_dream_prefixes = context.system_context_string_array(r::CONFIG_LOGGABLE_DREAM_PREFIXES)?;
        let adc = AmbientDisplayConfiguration::new(context.clone())?;
        let ambient_component = native_framework::native_intent::ComponentName::unflatten(&adc.ambient_display_component()?);
        let dock_user_only = context.context_boolean_classified(r::CONFIG_DREAMSONLYENABLEDFORDOCKUSER)?;
        let dismiss_on_activity = context.context_boolean_classified(r::CONFIG_DISMISSDREAMONACTIVITYSTART)?;
        let enabled_default = context.context_boolean_classified(r::CONFIG_DREAMSENABLEDBYDEFAULT)?;
        let charge_default = context.context_boolean_classified(r::CONFIG_DREAMSACTIVATEDONSLEEPBYDEFAULT)?;
        let dock_default = context.context_boolean_classified(r::CONFIG_DREAMSACTIVATEDONDOCKBYDEFAULT)?;
        let settings_handler = handler.clone(); // new SettingsObserver retains this SAME Handler.
        let keep_when_unplugging_default = context.context_boolean_classified(r::CONFIG_KEEPDREAMINGWHENUNPLUGGING)?;
        let disabled_by_ambient_suppression = context.context_boolean_classified(r::CONFIG_DREAMSDISABLEDBYAMBIENTMODESUPPRESSIONCONFIG)?;
        let owner = Arc::new(Self { context, monitor, state: Mutex::new(State::default()), handler,
            controller, power, power_internal, atm_internal, user, doze_lock: Mutex::new(doze_lock),
            doze_config, loggable_dream_prefixes, ambient_component, dock_user_only, dismiss_on_activity,
            enabled_default, charge_default, dock_default, settings_handler, keep_when_unplugging_default,
            disabled_by_ambient_suppression, system_thread, settings,
            boot_registrations: Mutex::new(boot::BootRegistrations::default()) });
        *lock(&owner.controller.listener) = Arc::downgrade(&owner);
        Ok(owner)
    }
    fn register_listener(&self, listener: DreamListener) -> Result<()> {
        let listener = Arc::new(listener);
        lock(&self.state).listeners.push(listener.clone());
        // Original registration does NOT take mLock. It adds first and then synchronously
        // initializes this listener; a callback failure does not roll registration back.
        let keep = self.keep_when_unplugging_default && lock(&self.state).system_component.is_none();
        listener.keep_changed(keep)?;
        Ok(())
    }
    fn unregister_listener(&self, listener: &DreamListener) {
        let removed = {
            let mut state = lock(&self.state);
            let index = state.listeners.iter().position(|value| value.same_listener(listener));
            index.map(|index| state.listeners.remove(index))
        };
        drop(removed);
    }
    fn is_dreaming(&self, include_preview: bool) -> bool {
        let _lock = self.monitor.enter();
        lock(&self.state).current.as_ref().map_or(false, |dream| !dream.waking && (include_preview || !dream.preview))
    }
    fn doze_component_for_user(&self, user: i32)
        -> std::result::Result<Option<native_framework::native_intent::ComponentName>,
            native_framework::native_handler_runtime::CallbackFailure> {
        if !self.doze_config.enabled(user, &self.settings)? { return Ok(None); }
        let component = self.doze_config.ambient_display_component()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
        Ok(native_framework::native_intent::ComponentName::unflatten(&component))
    }

    fn validated_doze_component_for_user(&self, user: i32)
        -> std::result::Result<Option<native_framework::native_intent::ComponentName>,
            native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_log_output::{warning, SYSTEM};
        use native_framework::native_throwable_sdk::{has_catch_membership, null_pointer_failure, CatchMembership};
        const MATCH_DEBUG_TRIAGED_MISSING: i64 = 0x1000_0000;
        const LOLLIPOP: i32 = 21;
        const BIND_DREAM_SERVICE: &str = "android.permission.BIND_DREAM_SERVICE";

        let Some(component) = self.doze_component_for_user(user)? else { return Ok(None); };
        // The user selects the ambient-display setting. ServiceInfo is resolved
        // through DreamManager's Context, preserving that PackageManager's user.
        let package_manager = self.context.package_manager().map_err(boot::binder_failure)?
            .ok_or_else(null_pointer_failure)?;
        let info = match package_manager.service_info_facts(&component, MATCH_DEBUG_TRIAGED_MISSING) {
            Ok(info) => info.service,
            Err(error) if has_catch_membership(&error, CatchMembership::NameNotFound) => {
                warning(SYSTEM, "DreamManagerService", &format!("Dream {component} does not exist"));
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        if info.targetSdkVersion >= LOLLIPOP && info.permission.as_deref() != Some(BIND_DREAM_SERVICE) {
            warning(SYSTEM, "DreamManagerService", &format!(
                "Dream {component} is not available because its manifest is missing the \
                 {BIND_DREAM_SERVICE} permission on the dream service declaration."));
            return Ok(None);
        }
        Ok(Some(component))
    }

    fn start_dream(self: &Arc<Self>, doze: bool, reason: &str) -> Result<()> {
        let user = native_framework::native_activity_manager_framework_client::current_user_id()
            .map_err(boot::binder_failure)?;
        let _monitor = self.monitor.enter();
        if !doze {
            return Err(error("DreamManagerService configured screen-saver selection is unfinished"));
        }
        let Some(name) = self.validated_doze_component_for_user(user)? else { return Ok(()); };
        if lock(&self.state).current.as_ref().is_some_and(|dream|
            !dream.waking && !dream.preview && dream.user == user && dream.name == name) {
            return Ok(());
        }
        let previous_dozing = lock(&self.state).current.as_ref()
            .filter(|dream| dream.dozing).map(|dream| dream.token.clone());
        if let Some(previous) = previous_dozing {
            self.stop_dozing(&previous)?;
        }
        let token = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
        lock(&self.state).current = Some(DreamRecord {
            token: token.clone(), name: name.clone(), user, preview: false, waking: false, dozing: false,
        });
        let wake_lock = Arc::new(self.power.as_ref()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .new_wake_lock(1, "dream:dream").map_err(controller::status)?);
        wake_lock.acquire().map_err(controller::status)?;
        let request = controller::DreamRequest {
            token, name, user, reason: reason.to_owned(), wake_lock: wake_lock.clone(),
        };
        let owner = Arc::clone(self);
        let wrapper_lock = wake_lock.clone();
        let posted = self.controller.post(0, None, move || {
            let result = owner.publish_active_dream(Some(request.name.clone()))
                .and_then(|()| owner.controller.start(&owner, request));
            let release = wrapper_lock.release().map_err(controller::status);
            result.and(release)
        });
        if !matches!(posted, Ok(true)) { wake_lock.release().map_err(controller::status)?; }
        posted.map(|_| ()).map_err(Into::into)
    }
    fn stop_dream(&self, immediate: bool, reason: &str) -> Result<()> {
        let _lock = self.monitor.enter();
        {
            let mut state = lock(&self.state);
            let Some(dream) = state.current.as_mut() else { return Ok(()); };
            if !immediate && dream.waking { return Ok(()); }
            if !immediate { dream.waking = true; }
        }
        if immediate { self.cleanup_dream()?; }
        if let Some(owner) = lock(&self.controller.listener).upgrade() {
            let reason = reason.to_owned();
            self.controller.post(0, None, move || owner.controller.stop(&owner, immediate, &reason))?;
        }
        Ok(())
    }

    fn finish_self(&self, token: &binder::SpIBinder, immediate: bool) -> Result<()> {
        let _monitor = self.monitor.enter();
        if lock(&self.state).current.as_ref().is_some_and(|dream| dream.token == *token) {
            self.stop_dream(immediate, "finished self")?;
        }
        Ok(())
    }

    fn start_dozing(&self, token: &binder::SpIBinder, display_state: i32, brightness: i32)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.enter();
        let already_dozing = {
            let state = lock(&self.state);
            let Some(dream) = state.current.as_ref().filter(|dream| dream.token == *token) else {
                return Ok(());
            };
            dream.dozing
        };
        let power = self.power_internal.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        power.set_doze_override_from_dream_manager(display_state, brightness)?;
        if !already_dozing {
            lock(&self.state).current.as_mut().expect("Dream current under mLock").dozing = true;
            lock(&self.doze_lock).acquire().map_err(controller::status)?;
        }
        Ok(())
    }

    fn stop_dozing(&self, token: &binder::SpIBinder)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.enter();
        {
            let mut state = lock(&self.state);
            let Some(dream) = state.current.as_mut().filter(|dream| dream.token == *token && dream.dozing) else {
                return Ok(());
            };
            dream.dozing = false;
        }
        lock(&self.doze_lock).release().map_err(controller::status)?;
        self.power_internal.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .set_doze_override_from_dream_manager(0, -1)
    }

    fn report_dream_state(&self, dreaming: bool)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(owner) = lock(&self.controller.listener).upgrade() {
            self.controller.post(0, None, move || {
                let listeners = lock(&owner.state).listeners.clone();
                for listener in listeners {
                    if dreaming { listener.dreaming_started()?; }
                    else { listener.dreaming_stopped()?; }
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn report_dreaming_started(&self)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.report_dream_state(true)
    }

    fn cleanup_dream(&self)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(owner) = lock(&self.controller.listener).upgrade() {
            self.controller.post(0, None, move || owner.publish_active_dream(None))?;
        }
        if lock(&self.state).current.take().is_some_and(|dream| dream.dozing) {
            lock(&self.doze_lock).release().map_err(controller::status)?;
        }
        Ok(())
    }

    fn controller_stopped(&self, token: &binder::SpIBinder)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            if lock(&self.state).current.as_ref().is_some_and(|dream| dream.token == *token) {
                self.cleanup_dream()?;
            }
        }
        self.report_dream_state(false)
    }

    fn publish_active_dream(&self, name: Option<native_framework::native_intent::ComponentName>)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.atm_internal.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .notify_active_dream_changed(name)?;
        Ok(())
    }

    fn remove_dream_root_tasks(&self)
        -> std::result::Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.atm_internal.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .remove_dream_root_tasks()
    }
}
pub struct DreamLifecycle { owner: Arc<DreamManagerService> }
impl DreamLifecycle {
    pub fn new(context: NativeApplicationContext,
        system_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
        settings: native_framework::native_content_settings_client::NativeSettingsIntClient) -> Result<Self> {
        Ok(Self { owner: DreamManagerService::new(context, system_thread, settings)? })
    }
}
impl SystemService for DreamLifecycle {
    fn name(&self) -> &'static str { "com.android.server.dreams.DreamManagerService" }
    fn on_start(&self) -> std::result::Result<(), String> {
        // Binder then LocalService, both retaining the exact constructed owner. No second
        // listener cache or synthesized Power-facing authority is published.
        let binder = Binder::new(binder_service::DreamBinder(self.owner.clone()));
        native_framework::native_framework_service_manager::add_service("dreams", binder.as_binder()).map_err(|e| e.to_string())?;
        local_service::publish(self.owner.clone()).map_err(|e| e.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        if phase == 600 { self.owner.on_phase_600().map_err(|error| error.to_string())?; }
        Ok(())
    }
    fn on_boot_phase_typed(&self, phase: i32)
        -> std::result::Result<(), crate::native_system_service::SystemServicePhaseFailure> {
        if phase != 600 { return Ok(()); }
        self.owner.on_phase_600().map_err(|error| {
            let error = match error.downcast::<boot::BootDiagnostic>() {
                Ok(diagnostic) => return crate::native_system_service::SystemServicePhaseFailure::Diagnostic(diagnostic.0),
                Err(error) => error,
            };
            // Preserve the producer's shared exception lease. Other structured owner errors
            // remain retained as their actual objects, without inventing a Throwable readout.
            let failure = match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
                Ok(failure) => *failure,
                Err(error) => match error.downcast::<binder::Status>() {
                    Ok(status) => boot::binder_failure(*status),
                    Err(error) => native_framework::native_handler_runtime::CallbackFailure::from_boxed(error),
                },
            };
            crate::native_system_service::SystemServicePhaseFailure::Original(failure)
        })
    }
}
