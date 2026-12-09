// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ConditionProviders.java
// Copyright (c) 2014, The Android Open Source Project

//! ConditionProviders' service/record/callback fields and their original operations.
//! Construction uses the original Context/Handler/User/config inputs. Concrete providers and
//! NMS wiring remain separate work; constructing this owner does not publish notification readiness.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{ExceptionCode, SpIBinder, Status, Strong};
use native_condition_provider_aidl::aidl::android::service::notification::IConditionProvider::IConditionProvider;
use native_framework::native_intent::Utf16ComponentName;
use crate::native_managed_services::{ManagedServiceInfo, ServiceList};
use crate::native_managed_services::approvals::{ApprovalLevel, ApprovalState};
use native_framework::native_notification_condition::Condition;
use native_framework::native_uri::StringUri;
use std::sync::{Arc, Mutex};

/// Constructor errors retain the inherited Context/UserManager Binder status separately from
/// PropConfig's current resource/property readout; neither is mislabeled as an XML fallback.
#[derive(Debug)]
pub enum InitError {
    /// ManagedServices' Handler or Context UserManager construction failure.
    Inherited(binder::Status),
    /// The existing PropConfig resource/property boundary rejected its input.
    PropConfig(String),
}
impl std::fmt::Display for InitError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inherited(status) => write!(out, "ConditionProviders inherited initialization: {status:?}"),
            Self::PropConfig(message) => out.write_str(message),
        }
    }
}
impl std::error::Error for InitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Inherited(status) => Some(status), Self::PropConfig(_) => None }
    }
}

mod ids { include!(concat!(env!("OUT_DIR"), "/condition_provider_resource_ids.rs")); }
mod prop_config;

/// The original typed ManagedServiceInfo, not a copied provider registry entry.
pub type ServiceInfo = ManagedServiceInfo<dyn IConditionProvider>;

/// ZenModeConditions' original callbacks, invoked without the ConditionProviders mMutex.
pub trait Callback: Send + Sync {
    /// Runs after provider.onConnected, without an initial synthetic replay on setCallback.
    fn on_service_added(&self, component: &Utf16ComponentName) -> binder::Result<()>;
    /// Runs after all incoming condition records have been updated under mMutex.
    fn on_condition_changed(&self, condition: Arc<Condition>) -> binder::Result<()>;
    /// `ZenModeConditions.onBootComplete` is a no-op in API 34, but the original callback is
    /// still made after all registered system providers run their boot-complete hook.
    fn on_boot_complete(&self) -> binder::Result<()>;
    /// Original ConditionProviders.onUserSwitched notifies this same callback after super,
    /// even when the inherited managed-service binding set is empty.
    fn on_user_switched(&self) -> binder::Result<()>;
}

/// The three original in-process system providers.  Each retains its own
/// ConditionProviderService Binder/Handler; ConditionProviders stores those same instances,
/// not their path names or a duplicate condition table.
pub trait SystemProvider: Send + Sync {
    /// One object identity hash assigned by the concrete provider at construction, not a
    /// Binder handle, trait vtable or address-derived surrogate.
    fn identity_hash_code(&self) -> i32;
    /// Original system provider component.
    fn component(&self) -> Utf16ComponentName;
    /// Delegates the original condition-ID parser without normalizing the URI.
    fn is_valid_condition_id(&self, id: &StringUri) -> bool;
    /// Assigns the NMS Context after the provider enters the original ArraySet.
    fn attach_base(&self, context: native_framework::native_context_impl::NativeApplicationContext);
    /// Returns this provider's stable ConditionProviderService Binder.
    fn as_interface(&self) -> Strong<dyn IConditionProvider>;
    /// Invoked from ConditionProviders' apps-can-start phase in ArraySet order.
    fn on_boot_complete(&self) -> binder::Result<()>;
}

struct Record {
    id: StringUri,
    component: Utf16ComponentName,
    condition: Option<Arc<Condition>>,
    info: Option<Arc<ServiceInfo>>,
    subscribed: bool,
}
struct Locked {
    services: ServiceList<dyn IConditionProvider>,
    records: Vec<Record>,
}
impl Locked {
    fn check_token_binder(&self, token: Option<&SpIBinder>) -> binder::Result<Arc<ServiceInfo>> {
        let token = token.ok_or_else(|| Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some("condition provider must not be null")))?;
        self.services.services().iter().find(|info| info.service.as_binder() == *token).cloned()
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::SECURITY,
                Some("Disallowed call from unknown condition provider: android.service.notification.IConditionProvider")))
    }
    fn check_token(&self, provider: Option<&Strong<dyn IConditionProvider>>) -> binder::Result<Arc<ServiceInfo>> {
        // `as_binder` belongs to the retained interface object reached through Strong's
        // Deref, not to Strong itself. The same Binder identity is checked below.
        let binder = provider.map(|interface| interface.as_binder());
        self.check_token_binder(binder.as_ref())
    }
    fn record(&mut self, component: &Utf16ComponentName, id: &StringUri) -> &mut Record {
        let index = self.records.iter().position(|r| r.component == *component && r.id == *id)
            .unwrap_or_else(|| {
                self.records.push(Record { component: component.clone(), id: id.clone(),
                    condition: None, info: None, subscribed: false });
                self.records.len() - 1
            });
        &mut self.records[index]
    }
}

/// The original ConditionProviders mMutex protects both inherited mServices and mRecords.
/// Callback storage is separate; no callback runs while its storage lock is held.
pub struct ServiceState {
    inherited: crate::native_managed_services::ContextFields,
    system_provider_names: Vec<String>,
    mutex: Mutex<Locked>,
    callback: Mutex<Option<Arc<dyn Callback>>>,
    system_providers: Mutex<Vec<Arc<dyn SystemProvider>>>,
    approvals: ApprovalState,
    // Original Java mMutex is reentrant. Field guards do not survive Context/Binder calls.
    monitor: parking_lot::ReentrantMutex<()>,
}
impl ServiceState {
    /// Original ManagedServices and ConditionProviders construction, without creating providers
    /// or querying profiles before NMS's later updateCache call.
    pub fn new(context: native_framework::native_context_impl::NativeApplicationContext,
        user_profiles: Arc<crate::native_managed_services::UserProfiles>,
        package_manager: Option<native_framework::native_package_client::NativePackageClient>,
        activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>) -> Result<Arc<Self>, InitError> {
        let inherited = crate::native_managed_services::ContextFields::new(context, user_profiles,
            package_manager, crate::native_managed_services::Config {
                tag: "ConditionProviders",
                caption: "condition provider",
                service_interface: "android.service.notification.ConditionProviderService",
                secure_setting: None,
                secondary_setting: Some("enabled_notification_listeners"),
                xml_tag: "dnd_apps",
                bind_permission: "android.permission.BIND_CONDITION_PROVIDER_SERVICE",
                settings_action: "android.settings.ACTION_CONDITION_PROVIDER_SETTINGS",
                client_label: ids::CONDITION_PROVIDER_SERVICE_BINDING_LABEL,
            }, activity_thread).map_err(InitError::Inherited)?;
        let values = prop_config::string_array(&inherited.context, "system.condition.providers",
            ids::CONFIG_SYSTEM_CONDITION_PROVIDERS).map_err(InitError::PropConfig)?;
        // safeSet ignores null, not empty strings. Preserve ArraySet's signed Java hash order
        // and first-insertion order among collisions, without a second configuration cache.
        let mut system_provider_names = Vec::new();
        for value in values.into_iter().flatten() {
            if !system_provider_names.contains(&value) { system_provider_names.push(value); }
        }
        system_provider_names.sort_by_key(|value| value.encode_utf16()
            .fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))));
        Ok(Arc::new(Self { inherited, system_provider_names,
            mutex: Mutex::new(Locked { services: ServiceList::new("ConditionProviders"),
            records: Vec::new() }), callback: Mutex::new(None),
            system_providers: Mutex::new(Vec::new()),
            approvals: ApprovalState::new(ApprovalLevel::Package), monitor: parking_lot::ReentrantMutex::new(()) }))
    }
    /// Original captured provider-name set from PropConfig, not a live reread.
    pub fn is_system_provider_enabled(&self, path: &str) -> bool {
        self.system_provider_names.iter().any(|value| value == path)
    }
    /// Same `ArraySet<SystemConditionProviderService>` instances and its signed identity-hash
    /// order. Concrete provider construction is the ZenModeConditions constructor's job.
    pub fn system_providers(&self) -> Vec<Arc<dyn SystemProvider>> {
        self.system_providers.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Original `addSystemProvider`: retain the provider before attachBase and Binder
    /// registration. A later failure does not silently remove its already-added instance.
    pub fn add_system_provider(self: &Arc<Self>, provider: Arc<dyn SystemProvider>)
        -> binder::Result<()> {
        {
            let mut providers = self.system_providers.lock().unwrap_or_else(|e| e.into_inner());
            // Java's ArraySet uses this provider object's identity. A trait-object
            // vtable is not part of that identity and may differ for one allocation.
            let provider_object = Arc::as_ptr(&provider) as *const ();
            if !providers.iter().any(|existing|
                Arc::as_ptr(existing) as *const () == provider_object) {
                let hash = provider.identity_hash_code();
                let at = providers.iter().position(|existing|
                    existing.identity_hash_code() > hash).unwrap_or(providers.len());
                providers.insert(at, provider.clone());
            }
        }
        provider.attach_base(self.inherited.context.clone());
        self.register_system_service(provider.as_interface(), provider.component(), 0, 1000)
    }

    /// ConditionProviders.onBootPhaseAppsCanStart, after inherited managed-service phase work.
    /// A caller must invoke this only from NMS's original phase-600 position.
    pub fn on_system_providers_boot_complete(&self) -> binder::Result<()> {
        for provider in self.system_providers() { provider.on_boot_complete()?; }
        if let Some(callback) = self.callback() { callback.on_boot_complete()?; }
        Ok(())
    }
    /// Original inherited references for policy and binding operations.
    pub fn context_fields(&self) -> &crate::native_managed_services::ContextFields { &self.inherited }
    /// Inherited ManagedServices fields, not another permission authority or copied policy.
    pub fn approvals(&self) -> &ApprovalState { &self.approvals }

    /// Original readXml on NMS's shared parser, including the actual rebind tail.
    pub fn read_policy_xml<R: native_framework::native_xml::PullReader>(self: &Arc<Self>, root: &R::Element,
        reader: &mut R, restore_user: Option<i32>,
        allowed: Option<&dyn Fn(&[u16], i32, Option<&str>) -> Result<bool, crate::native_managed_services::PolicyReadError>>)
        -> Result<(), crate::native_managed_services::PolicyReadError> {
        self.inherited.read_xml(root, reader, &self.approvals, restore_user, allowed, &PolicyHooks(self))
    }

    /// Runs the inherited bind/unbind algorithm with this owner's original record hooks.
    pub fn rebind_services(self: &Arc<Self>, force: bool, user: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        crate::native_managed_services::BindingOwner::rebind_services(self, force, user)
    }

    /// Inherited ManagedServices.setPackageOrComponentEnabled for NMS's default DND-package
    /// grant. The original approval mutation and subsequent rebind are one ordered call;
    /// NMS owns the preceding permission predicate and following broadcast/policy save.
    pub fn set_package_or_component_enabled(self: &Arc<Self>, value: &[u16], user: i32,
        primary: bool, enabled: bool, user_set: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "ConditionProviders",
            &format!("{} condition provider {} (userSet: {})",
                if enabled { " Allowing" } else { "Disallowing" },
                String::from_utf16_lossy(value), user_set));
        self.approvals.set_package_or_component_enabled(value, user, primary, enabled, user_set);
        self.rebind_services(false, user)
    }

    /// Original loadDefaultsFromConfig. Resource failures propagate; empty items are skipped,
    /// values are not trimmed, and existing defaults are retained.
    pub fn load_defaults_from_config(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let value = self.inherited.context
            .system_context_string(ids::CONFIG_DEFAULTDNDACCESSPACKAGES)
            .map_err(|message| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, message)))?;
        for item in value.split(':').filter(|item| !item.is_empty()) {
            self.approvals.add_default(&item.to_utf16_vec());
        }
        Ok(())
    }

    /// Inherited ManagedServices.migrateToXml for dnd_apps. ConditionProviders has no
    /// primary Secure setting, but its secondary setting is enabled_notification_listeners.
    /// Read that setting for every UserManager.getUsers entry before NMS schedules its save;
    /// unlike readXml, migration does not rebind services or reflect back to Settings.
    pub fn migrate_to_xml(
        &self,
        settings: &native_framework::native_content_settings_client::NativeSettingsIntClient,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let manager = self.inherited.user_manager.as_ref().ok_or_else(|| {
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                "UserManager is null",
            ))
        })?;
        for user in manager.users().map_err(native_framework::native_handler_runtime::CallbackFailure::new)? {
            let approved = settings.secure_string_for_user(
                "enabled_notification_listeners",
                user.id,
            )?;
            let units = approved.map(|value| value.to_utf16_vec());
            self.approvals.add_approved_list(units.as_deref(), user.id, false, None);
        }
        Ok(())
    }

    /// The ordinary (not backup) dnd_apps section of ManagedServices.writeXml, using this
    /// instance's package defaults and original no-op extra-attribute/tag hooks. NMS owns the
    /// surrounding shared file, other owners' sections, AtomicFile and backup notification.
    /// No Settings reflection is performed: ConditionProviders inherits false for that hook.
    pub fn write_policy_xml(&self, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        out.start_tag("dnd_apps")?;
        out.attribute_int("version", 4)?;
        self.approvals.write_defaults(out, true)?;
        self.approvals.write_listings(out, None, |_, _| Ok(()), |_, _, _| Ok(()))?;
        out.end_tag("dnd_apps")
    }
    /// Stores the callback without replaying prior service additions.
    pub fn set_callback(&self, callback: Option<Arc<dyn Callback>>) {
        let previous = std::mem::replace(
            &mut *self.callback.lock().unwrap_or_else(|e| e.into_inner()), callback);
        // Native callback resource destruction must not execute under the storage lock.
        drop(previous);
    }
    fn callback(&self) -> Option<Arc<dyn Callback>> {
        self.callback.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Called at registerSystemService after the original addSystemProvider/attachBase steps.
    /// Binder callbacks and error handling retain the caller's identity and original thread.
    pub fn register_system_service(self: &Arc<Self>, provider: Strong<dyn IConditionProvider>,
        component: Utf16ComponentName, user_id: i32, uid: i32) -> binder::Result<()> {
        let weak = Arc::downgrade(self);
        let info = {
            let _monitor = self.monitor.lock();
            self.mutex.lock().unwrap_or_else(|e| e.into_inner()).services
            .register_system_locked(provider, component, user_id, uid, move |info| {
                if let Some(owner) = weak.upgrade() {
                    owner.remove_service(&info.service.as_binder(), info.user_id);
                }
            }).map_err(Status::from)?
        };
        let Some(info) = info else { return Ok(()); };
        self.service_added(&info)
    }

    fn service_added(&self, info: &ServiceInfo) -> binder::Result<()> {
        // The list lock is released before this call. Local providers synchronously enqueue H.
        if let Err(error) = info.service.r#onConnected() {
            if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) { return Err(error); }
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                &format!("can't connect to service {}: {error}", component_text(&info.component)));
        }
        // Read the current callback only after onConnected, not at registration entry.
        if let Some(callback) = self.callback() { callback.on_service_added(&info.component)?; }
        Ok(())
    }

    /// Original binderDied/removeServiceImpl: remove records by component under the same mutex,
    /// without user filtering, service unbind, reconnect or synthesized condition callbacks.
    pub fn remove_service(&self, binder: &SpIBinder, user_id: i32) {
        let _monitor = self.monitor.lock();
        let mut state = self.mutex.lock().unwrap_or_else(|e| e.into_inner());
        let Locked { services, records } = &mut *state;
        services.remove_service_locked(binder, user_id, |info| {
            records.retain(|record| record.component != info.component);
        });
    }

    /// Preserves the first same-Binder token lookup and the original null/security distinction.
    pub fn check_service_token(&self, provider: Option<&Strong<dyn IConditionProvider>>)
        -> binder::Result<Arc<ServiceInfo>> {
        let _monitor = self.monitor.lock();
        self.mutex.lock().unwrap_or_else(|e| e.into_inner()).check_token(provider)
    }
    /// The AIDL `IConditionProvider` argument is compared only by `asBinder()` in Java.
    /// A raw Binder from the Native transport must reach this identity check without a new
    /// NDK descriptor-association transaction or an earlier BAD_TYPE error.
    pub fn check_service_token_binder(&self, provider: Option<&SpIBinder>)
        -> binder::Result<Arc<ServiceInfo>> {
        let _monitor = self.monitor.lock();
        self.mutex.lock().unwrap_or_else(|e| e.into_inner()).check_token_binder(provider)
    }

    /// Creates the record before token validation, preserving the partial state on failure.
    pub fn ensure_record_exists(&self, component: &Utf16ComponentName, id: &StringUri,
        provider: Option<&Strong<dyn IConditionProvider>>) -> binder::Result<()> {
        let _monitor = self.monitor.lock();
        let mut state = self.mutex.lock().unwrap_or_else(|e| e.into_inner());
        if state.record(component, id).info.is_none() {
            let info = state.check_token(provider)?;
            state.record(component, id).info = Some(info);
        }
        Ok(())
    }

    /// Finds the first same-component service in original insertion order, across users.
    pub fn find_provider(&self, component: &Utf16ComponentName) -> Option<Strong<dyn IConditionProvider>> {
        let _monitor = self.monitor.lock();
        self.mutex.lock().unwrap_or_else(|e| e.into_inner()).services.services().iter()
            .find(|info| info.component == *component).map(|info| info.service.clone())
    }
    /// Returns the existing immutable Condition, without creating a record or empty fallback.
    pub fn find_condition(&self, component: &Utf16ComponentName, id: &StringUri) -> Option<Arc<Condition>> {
        let _monitor = self.monitor.lock();
        self.mutex.lock().unwrap_or_else(|e| e.into_inner()).records.iter()
            .find(|r| r.component == *component && r.id == *id).and_then(|r| r.condition.clone())
    }

    /// `subscribeIfNecessary` holds the original reentrant `mMutex` through the Binder call.
    /// A missing record or provider is a false result, not an invented condition; only the
    /// original checked RemoteException is caught, leaving `subscribed` false for a retry.
    pub fn subscribe_if_necessary(&self, component: &Utf16ComponentName,
        id: &StringUri) -> binder::Result<bool> {
        let _monitor = self.monitor.lock();
        let provider = {
            let state = self.mutex.lock().unwrap_or_else(|e| e.into_inner());
            let Some(record) = state.records.iter().find(|record|
                record.component == *component && record.id == *id) else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                    "Unable to subscribe to missing condition record");
                return Ok(false);
            };
            if record.subscribed { return Ok(true); }
            record.info.as_ref().map(|info| info.service.clone())
        };
        let Some(provider) = provider else { return Ok(false); };
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, "ConditionProviders",
            "Subscribing to condition provider");
        match provider.r#onSubscribe(Some(id.as_utf16())) {
            Ok(()) => {
                if let Some(record) = self.mutex.lock().unwrap_or_else(|e| e.into_inner())
                    .records.iter_mut().find(|record|
                        record.component == *component && record.id == *id) {
                    record.subscribed = true;
                }
                Ok(true)
            }
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                    &format!("Error subscribing to condition provider: {status:?}"));
                Ok(false)
            }
            Err(status) => Err(status),
        }
    }

    /// `unsubscribeIfNecessary` mirrors the original asymmetry: after a provider call is
    /// attempted it clears `subscribed` even when a checked RemoteException was caught; with
    /// no provider it retains the old flag.  Unknown records are only warned and ignored.
    pub fn unsubscribe_if_necessary(&self, component: &Utf16ComponentName,
        id: &StringUri) -> binder::Result<()> {
        let _monitor = self.monitor.lock();
        let provider = {
            let state = self.mutex.lock().unwrap_or_else(|e| e.into_inner());
            let Some(record) = state.records.iter().find(|record|
                record.component == *component && record.id == *id) else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                    "Unable to unsubscribe from missing condition record");
                return Ok(());
            };
            if !record.subscribed { return Ok(()); }
            record.info.as_ref().map(|info| info.service.clone())
        };
        let Some(provider) = provider else { return Ok(()); };
        match provider.r#onUnsubscribe(Some(id.as_utf16())) {
            Ok(()) => {},
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                    &format!("Error unsubscribing from condition provider: {status:?}"));
            }
            Err(status) => return Err(status),
        }
        if let Some(record) = self.mutex.lock().unwrap_or_else(|e| e.into_inner())
            .records.iter_mut().find(|record|
                record.component == *component && record.id == *id) {
            record.subscribed = false;
        }
        Ok(())
    }

    /// No extra URI-authority validation: AOSP filters nulls/duplicate IDs here, not ownership.
    /// NMS performs the real caller/token checks before supplying ManagedServiceInfo.
    pub fn notify_conditions(&self, package: Option<&str>, info: Arc<ServiceInfo>,
        input: Option<Vec<Option<Condition>>>) -> binder::Result<()> {
        // System/phone/root callers may pass a null package through NMS's caller check.
        // Java String concatenation in getValidConditions then prints "null" in diagnostics.
        let package = package.unwrap_or("null");
        let valid = {
            let _monitor = self.monitor.lock();
            let mut state = self.mutex.lock().unwrap_or_else(|e| e.into_inner());
            let Some(input) = input else { return Ok(()); };
            let count = input.len();
            let mut valid: Vec<Arc<Condition>> = Vec::with_capacity(count);
            for condition in input {
                let Some(condition) = condition else {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                        &format!("Ignoring null condition from {package}"));
                    continue;
                };
                if valid.iter().any(|c| c.id() == condition.id()) {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ConditionProviders",
                        &format!("Ignoring condition from {package} for duplicate id: {}",
                            String::from_utf16_lossy(condition.id().as_utf16())));
                } else { valid.push(Arc::new(condition)); }
            }
            // No filtering means return the original input order. Otherwise ArrayMap's signed
            // Uri/String hash order applies, stable within collisions (first duplicate wins).
            if valid.len() != count {
                valid.sort_by_key(|c| c.id().as_utf16().iter().fold(0_i32,
                    |hash, u| hash.wrapping_mul(31).wrapping_add(i32::from(*u))));
            }
            for condition in &valid {
                let record = state.record(&info.component, condition.id());
                record.info = Some(info.clone());
                record.condition = Some(condition.clone());
            }
            valid
        };
        for condition in valid {
            if let Some(callback) = self.callback() { callback.on_condition_changed(condition)?; }
        }
        Ok(())
    }
}

impl crate::native_managed_services::BindingOwner for ServiceState {
    type Interface = dyn IConditionProvider;
    fn on_user_switched(self: &Arc<Self>, user: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        crate::native_managed_services::BindingOwner::on_user_switched_inherited(self, user)?;
        // Re-read mCallback after all inherited unbind/rebind callbacks have completed.
        // callback() clones the same Arc and drops its storage loan before the invocation.
        if let Some(callback) = self.callback() {
            callback.on_user_switched().map_err(
                native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }
    fn fields(&self) -> &crate::native_managed_services::ContextFields { &self.inherited }
    fn approvals(&self) -> &ApprovalState { &self.approvals }
    fn monitor(&self) -> &parking_lot::ReentrantMutex<()> { &self.monitor }
    fn with_services<R>(&self, f: impl FnOnce(&mut ServiceList<Self::Interface>) -> R) -> R {
        let _monitor = self.monitor.lock();
        f(&mut self.mutex.lock().unwrap_or_else(|e| e.into_inner()).services)
    }
    fn remove_at_locked(&self, index: usize) -> Arc<ServiceInfo> {
        let _monitor = self.monitor.lock();
        let mut state = self.mutex.lock().unwrap_or_else(|e| e.into_inner());
        let info = state.services.remove_at_locked(index);
        state.records.retain(|record| record.component != info.component);
        info
    }
    fn remove_dead_service(&self, binder: &SpIBinder, user: i32) { self.remove_service(binder, user); }
    fn on_service_added(&self, info: &Arc<ServiceInfo>) -> binder::Result<()> { self.service_added(info) }
    fn get_bind_flags(&self) -> u64 { 0x0500_0001 }
    fn ensure_filters(&self, _: &native_framework::native_package_client::ServiceComponent,
        _: i32) -> binder::Result<()> { Ok(()) }
}

// Borrow the actual subclass for its existing XML hooks; no independent policy state or owner.
struct PolicyHooks<'a>(&'a Arc<ServiceState>);
impl std::ops::Deref for PolicyHooks<'_> {
    type Target = ServiceState;
    fn deref(&self) -> &Self::Target { self.0 }
}
impl<E: native_framework::native_xml::TypedElement> crate::native_managed_services::XmlHooks<E> for PolicyHooks<'_> {
    fn required_permission(&self) -> Option<&str> { None }
    fn read_extra_attributes(&self, _: &E, _: i32) -> Result<(), crate::native_managed_services::PolicyReadError> { Ok(()) }
    fn read_extra_tag<R: native_framework::native_xml::PullReader<Element = E>>(&self, _: &E, _: &mut R)
        -> Result<(), crate::native_managed_services::PolicyReadError> { Ok(()) }
    fn add_approved_list(&self, approvals: &ApprovalState, approved: Option<&[u16]>,
        user: i32, primary: bool, user_set: Option<&[u16]>) {
        approvals.add_approved_list(approved, user, primary, user_set);
    }
    fn upgrade_user_set(&self) -> Result<(), crate::native_managed_services::PolicyReadError> { Ok(()) }
    fn load_defaults_from_config(&self) -> Result<(), crate::native_managed_services::PolicyReadError> {
        self.0.load_defaults_from_config()
            .map_err(crate::native_managed_services::PolicyReadError::Runtime)
    }
    fn rebind_services(&self, force: bool, user: i32) -> Result<(), crate::native_managed_services::PolicyReadError> {
        ServiceState::rebind_services(self.0, force, user).map_err(crate::native_managed_services::PolicyReadError::Runtime)
    }
}

fn component_text(component: &Utf16ComponentName) -> String {
    format!("ComponentInfo{{{}}}", String::from_utf16_lossy(&component.flatten_utf16()))
}
