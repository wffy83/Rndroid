// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ZenModeConditions.java
// Copyright (c) 2015, The Android Open Source Project

//! The original `ZenModeConditions` beside its retained ConditionProviders owner.
//!
//! Construction, initial callbacks and the two `evaluateConfig` passes remain on the
//! ZenModeHelper construction/read thread.  Provider Binder calls use the existing
//! ConditionProviderService Handler, not a replacement worker or copied registry.

use crate::native_condition_providers::{Callback, ServiceState, SystemProvider};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_notification_condition::Condition;
use native_framework::native_uri::StringUri;
use native_framework::native_zen_mode_config::config::RuleRef;
use super::ConfigEntry;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, Weak};

fn calendar_diag(message: impl FnOnce() -> String) {
    if native_framework::native_log_output::is_loggable("NativeCalendarDiag", 3) {
        let _ = native_framework::native_log_output::debug(
            native_framework::native_log_output::SYSTEM, "NativeCalendarDiag", &message());
    }
}

/// NMS's three concrete provider constructors. Each is evaluated only when the corresponding
/// captured ConditionProviders configuration enables it, in countdown/schedule/event order.
pub trait ProviderConstructors {
    /// Construct the system countdown provider only when enabled by ConditionProviders config.
    fn countdown(&self) -> Result<Arc<dyn SystemProvider>, CallbackFailure>;
    /// Construct the system schedule provider only when enabled by ConditionProviders config.
    fn schedule(&self) -> Result<Arc<dyn SystemProvider>, CallbackFailure>;
    /// Construct the system event provider only when enabled by ConditionProviders config.
    fn event(&self) -> Result<Arc<dyn SystemProvider>, CallbackFailure>;
}

/// Original ZenModeHelper actions reached from ConditionProviders callbacks, not another
/// config owner. The concrete helper retains its mConfig monitor and Binder calling identity.
pub(crate) trait ZenOwnerCallbacks: Send + Sync {
    fn on_provider_added(&self, component: &Utf16ComponentName) -> binder::Result<()>;
    fn on_condition_changed(&self, condition: Arc<Condition>) -> binder::Result<()>;
}

pub(crate) struct ZenModeConditions {
    providers: Weak<ServiceState>,
    owner: Weak<dyn ZenOwnerCallbacks>,
    // ArrayMap<Uri,ComponentName> under the original mSubscriptions monitor.
    subscriptions_monitor: ReentrantMutex<()>,
    subscriptions: Mutex<Vec<(StringUri, Utf16ComponentName)>>,
}

impl ZenModeConditions {
    /// Original constructor adds enabled system providers one by one, then installs the
    /// ConditionProviders callback; no callback is replayed for a provider added earlier.
    pub(crate) fn new(
        providers: Arc<ServiceState>,
        owner: Weak<dyn ZenOwnerCallbacks>,
        constructors: &dyn ProviderConstructors,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let conditions = Arc::new(Self {
            providers: Arc::downgrade(&providers),
            owner,
            subscriptions_monitor: ReentrantMutex::new(()),
            subscriptions: Mutex::new(Vec::new()),
        });
        if providers.is_system_provider_enabled("countdown") {
            providers
                .add_system_provider(constructors.countdown()?)
                .map_err(CallbackFailure::new)?;
        }
        if providers.is_system_provider_enabled("schedule") {
            providers
                .add_system_provider(constructors.schedule()?)
                .map_err(CallbackFailure::new)?;
        }
        let event_enabled = providers.is_system_provider_enabled("event");
        calendar_diag(|| format!("phase=event.construct.decision enabled={event_enabled}"));
        if event_enabled {
            providers
                .add_system_provider(constructors.event()?)
                .map_err(CallbackFailure::new)?;
        }
        providers.set_callback(Some(conditions.clone()));
        Ok(conditions)
    }

    /// `evaluateConfig`: clear a non-true manual rule, evaluate manual and every automatic
    /// rule whose component is non-null (even when `enabled=false`), then unsubscribe stale
    /// IDs only on the subscription-processing pass.
    pub(crate) fn evaluate_config(
        &self,
        config: &ConfigEntry,
        trigger: Option<&Utf16ComponentName>,
        process_subscriptions: bool,
    ) -> binder::Result<()> {
        calendar_diag(|| format!("phase=zen.evaluate.enter process_subscriptions={process_subscriptions}"));
        let providers = self.providers.upgrade().ok_or_else(|| {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("ConditionProviders released before Zen evaluation"),
            )
        })?;
        let clear_manual = config.manual_rule().as_ref().map_or(false, |shared| {
            let rule = shared.lock().unwrap_or_else(|e| e.into_inner());
            rule.condition
                .as_ref()
                .map_or(false, |condition| !matches!(condition.state(), 1 | 2))
        });
        if clear_manual {
            config.clear_manual_rule();
        }
        let mut current = Vec::new();
        if let Some(shared) = config.manual_rule() {
            self.evaluate_rule(&providers, &shared, &mut current, None,
                process_subscriptions)?;
        }
        for shared in config.automatic_rules() {
            let has_component = shared.lock().unwrap_or_else(|e| e.into_inner())
                .component.is_some();
            if has_component {
                self.evaluate_rule(
                    &providers,
                    &shared,
                    &mut current,
                    trigger,
                    process_subscriptions,
                )?;
                let mut rule = shared.lock().unwrap_or_else(|e| e.into_inner());
                if rule.snoozing
                    && rule.condition
                        .as_ref()
                        .map_or(true, |condition| !matches!(condition.state(), 1 | 2))
                {
                    rule.snoozing = false;
                }
            }
        }
        let _monitor = self.subscriptions_monitor.lock();
        if process_subscriptions {
            let count = self
                .subscriptions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .len();
            for index in (0..count).rev() {
                let entry = {
                    self.subscriptions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(index)
                        .cloned()
                };
                let Some((id, component)) = entry else { continue; };
                if !current.contains(&id) {
                    providers.unsubscribe_if_necessary(&component, &id)?;
                    self.subscriptions
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(index);
                }
            }
        }
        calendar_diag(|| format!("phase=zen.evaluate.return process_subscriptions={process_subscriptions} current_conditions={}", current.len()));
        Ok(())
    }

    fn evaluate_rule(
        &self,
        providers: &ServiceState,
        shared: &RuleRef,
        current: &mut Vec<StringUri>,
        trigger: Option<&Utf16ComponentName>,
        process_subscriptions: bool,
    ) -> binder::Result<()> {
        let id = shared.lock().unwrap_or_else(|e| e.into_inner()).condition_id.clone();
        let Some(id) = id else { return Ok(()); };
        if shared.lock().unwrap_or_else(|e| e.into_inner())
            .configuration_activity.is_some() {
            return Ok(());
        }
        let mut system = false;
        for provider in providers.system_providers() {
            if provider.is_valid_condition_id(&id) {
                let component = provider.component();
                let binder = provider.as_interface();
                providers.ensure_record_exists(&component, &id, Some(&binder))?;
                shared.lock().unwrap_or_else(|e| e.into_inner()).component = Some(component);
                system = true;
            }
        }
        if !system {
            let component = shared.lock().unwrap_or_else(|e| e.into_inner()).component.clone();
            if let Some(component) = component.as_ref() {
                if let Some(binder) = providers.find_provider(component) {
                    providers.ensure_record_exists(component, &id, Some(&binder))?;
                }
            }
        }
        let (component, enabler) = {
            let rule = shared.lock().unwrap_or_else(|e| e.into_inner());
            (rule.component.clone(), rule.enabler.clone())
        };
        if component.is_none() && enabler.is_none() {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                "ZenModeHelper",
                "No component found for automatic rule",
            );
            shared.lock().unwrap_or_else(|e| e.into_inner()).enabled = false;
            return Ok(());
        }
        if !current.contains(&id) {
            current.push(id.clone());
        }
        if process_subscriptions
            && (system || trigger.is_some() && trigger == component.as_ref())
        {
            if let Some(component) = component.as_ref() {
                if providers.subscribe_if_necessary(component, &id)? {
                    self.put_subscription(id.clone(), component.clone());
                } else {
                    shared.lock().unwrap_or_else(|e| e.into_inner()).condition = None;
                }
            }
        }
        let needs_condition = shared.lock().unwrap_or_else(|e| e.into_inner()).condition.is_none();
        if let Some(component) = component.as_ref().filter(|_| needs_condition) {
            let found = providers.find_condition(component, &id)
                .map(|condition| (*condition).clone());
            if let Some(found) = found {
                shared.lock().unwrap_or_else(|e| e.into_inner()).condition = Some(found);
            }
        }
        Ok(())
    }

    fn put_subscription(&self, id: StringUri, component: Utf16ComponentName) {
        let _monitor = self.subscriptions_monitor.lock();
        let mut state = self.subscriptions.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, old)) = state.iter_mut().find(|(stored, _)| *stored == id) {
            *old = component;
            return;
        }
        // Uri.hashCode is the hash of its retained string spelling. ArrayMap uses signed
        // hashes and preserves insertion order among colliding entries.
        let hash = |value: &StringUri| {
            value.as_utf16().iter().fold(0_i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
            })
        };
        let at = state
            .iter()
            .position(|(stored, _)| hash(stored) > hash(&id))
            .unwrap_or(state.len());
        state.insert(at, (id, component));
    }
}

impl Callback for ZenModeConditions {
    fn on_service_added(&self, component: &Utf16ComponentName) -> binder::Result<()> {
        if let Some(owner) = self.owner.upgrade() {
            owner.on_provider_added(component)
        } else {
            Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("ZenModeHelper owner released before provider callback"),
            ))
        }
    }
    fn on_condition_changed(&self, condition: Arc<Condition>) -> binder::Result<()> {
        if let Some(owner) = self.owner.upgrade() {
            owner.on_condition_changed(condition)
        } else {
            Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("ZenModeHelper owner released before condition callback"),
            ))
        }
    }
    fn on_boot_complete(&self) -> binder::Result<()> {
        Ok(())
    }
    fn on_user_switched(&self) -> binder::Result<()> {
        // ZenModeConditions.java106-108 is explicitly a noop. Keep this concrete callback;
        // the required ConditionProviders trait method must not supply a default success.
        Ok(())
    }
}
