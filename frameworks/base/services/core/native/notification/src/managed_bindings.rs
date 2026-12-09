// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ManagedServices binding operations and ServiceConnection callbacks. The subclass
//! supplies its original mMutex and removal/addition hooks; no second service authority exists.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{approvals::ApprovalState, ContextFields, ManagedServiceInfo, ServiceList};
use binder::{ExceptionCode, FromIBinder, Interface, SpIBinder, Status, Strong};
use native_framework::native_binder_death::failure::status_to_callback_failure as status_failure;
use native_framework::native_activity_thread_runtime::{BindServiceRequest, ContextUnbindError};
use native_framework::native_context_impl::{NativeServiceConnection, NativeServiceConnectionCallbacks};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, MessageOptions, TypedEventDispatcher};
use native_framework::native_intent::{ComponentName, Intent, Utf16ComponentName};
use native_framework::native_log_output::{error, verbose, warning, SYSTEM};
use native_framework::native_pending_intent_client::get_activity_immutable_action;
use parking_lot::ReentrantMutex;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

/// Native form of the existing ManagedServices subclass hooks and shared monitor. All field
/// access is brief; the original reentrant monitor, not a Rust field borrow, spans Context IPC.
pub trait BindingOwner: Send + Sync + Sized + 'static {
    /// Original subclass Binder interface (IConditionProvider on the current consumer path).
    type Interface: FromIBinder + ?Sized + 'static;
    /// Original inherited Context/configuration fields.
    fn fields(&self) -> &ContextFields;
    /// This instance's mApproved, not another permission authority.
    fn approvals(&self) -> &ApprovalState;
    /// The same reentrant mMutex that protects subclass records.
    fn monitor(&self) -> &ReentrantMutex<()>;
    /// Brief field access under mMutex; no Context call retains a mutable field borrow.
    fn with_services<R>(&self, f: impl FnOnce(&mut ServiceList<Self::Interface>) -> R) -> R;
    /// removeServiceLocked plus the subclass's onServiceRemovedLocked hook.
    fn remove_at_locked(&self, index: usize) -> Arc<ManagedServiceInfo<Self::Interface>>;
    /// binderDied delegates to original removeServiceImpl, without unbind/reconnect.
    fn remove_dead_service(&self, binder: &SpIBinder, user: i32);
    /// Original onServiceAdded, after releasing mMutex.
    fn on_service_added(&self, info: &Arc<ManagedServiceInfo<Self::Interface>>)
        -> binder::Result<()>;
    /// `getBindFlags`: Listener adds BIND_NOT_PERCEPTIBLE to the inherited flags; other
    /// subclasses retain the base value. The caller supplies this at the actual bind.
    fn get_bind_flags(&self) -> u64;
    /// Concrete `ensureFilters(ServiceInfo,userId)` runs after permission/autobind checks
    /// and before registerService. ConditionProviders' implementation is an explicit no-op.
    fn ensure_filters(&self, info: &native_framework::native_package_client::ServiceComponent,
        user: i32) -> binder::Result<()>;

    /// Original enabled-services membership under this same owner's mMutex.
    fn is_component_enabled_for_current_profiles(&self, component: &Utf16ComponentName) -> bool {
        let _monitor = self.monitor().lock();
        self.with_services(|state| state.is_enabled_component(component))
    }

    /// The single PACKAGE_CHANGED entry to the original installed-package rebind path.
    fn on_package_changed(self: &Arc<Self>, package: &[u16], uid: i32) -> Result<(), CallbackFailure> {
        let enabled = {
            let _monitor = self.monitor().lock();
            self.with_services(|state| state.is_enabled_package(package))
        };
        if enabled || self.approvals().is_package_allowed(package, uid / 100_000) {
            self.rebind_services(false, -1)?;
        }
        Ok(())
    }

    /// Original setComponentState: snoozing mutation precedes approval/bind and
    /// is not rolled back if the later operation fails.
    fn set_component_state(self: &Arc<Self>, component: &Utf16ComponentName, user: i32,
        enabled: bool) -> Result<(), CallbackFailure> {
        let fields = self.fields();
        {
            let mut snoozing = fields.snoozing.lock().unwrap_or_else(|e| e.into_inner());
            let previous = !snoozing.get(&user).map_or(false, |values| values.contains(component));
            if previous == enabled { return Ok(()); }
            if enabled {
                if let Some(values) = snoozing.get_mut(&user) {
                    values.retain(|value| value != component);
                    if values.is_empty() { snoozing.remove(&user); }
                }
            } else {
                add_unique(snoozing.entry(user).or_default(), component.clone());
            }
        }
        let tag = fields.config.tag.to_utf16_vec();
        let mut message = if enabled { "Enabling " } else { "Disabling " }.to_utf16_vec();
        message.extend("component ".encode_utf16());
        message.extend(component.flatten_to_short_utf16());
        native_framework::native_log_output::debug_nullable(SYSTEM, Some(&tag), Some(&message))?;
        let _monitor = self.monitor().lock();
        if enabled {
            if self.approvals().is_allowed(&component.flatten_utf16(), user)
                || self.approvals().is_allowed(component.package_utf16(), user) {
                self.register_service(component.clone(), user)?;
            } else {
                let mut message = component.java_to_string_utf16();
                message.extend(" no longer has permission to be bound".encode_utf16());
                native_framework::native_log_output::debug_nullable(SYSTEM, Some(&tag), Some(&message))?;
            }
        } else {
            self.disconnect_locked(component, user)?;
        }
        Ok(())
    }

    /// Original onUserSwitched: disconnect other users before force-rebinding the requested
    /// user. Assistant inherits this method, unlike its onUserUnlocked force override.
    fn on_user_switched(self: &Arc<Self>, user: i32) -> Result<(), CallbackFailure> {
        self.on_user_switched_inherited(user)
    }

    /// The original super.onUserSwitched body, also used by ConditionProviders' override
    /// before it invokes its actual mCallback. This does not dispatch back to the override.
    fn on_user_switched_inherited(self: &Arc<Self>, user: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields();
        if fields.debug {
            native_framework::native_log_output::debug(SYSTEM, fields.config.tag,
                &format!("onUserSwitched u={user}"));
        }
        self.unbind_other_user_services(user)?;
        self.rebind_services(true, user)
    }

    /// Original unbindOtherUserServices. Only connected, non-system, non-guest services enter
    /// the removal set; the original mMutex is released before each unregister operation.
    fn unbind_other_user_services(&self, current_user: i32) -> Result<(), CallbackFailure> {
        let timing = crate::native_timings_trace_and_slog::TimingsTraceAndSlog::new()?;
        timing.trace_begin(&format!("ManagedServices.unbindOtherUserServices_current{current_user}"))?;
        let unbind = {
            let _monitor = self.monitor().lock();
            self.with_services(|state| {
                let mut unbind = BTreeMap::<i32, Vec<Utf16ComponentName>>::new();
                for info in &state.services {
                    if !info.is_system && !state.is_guest(info) && info.user_id != current_user {
                        add_unique(unbind.entry(info.user_id).or_default(), info.component.clone());
                    }
                }
                for components in unbind.values_mut() { components.sort_by_key(component_hash); }
                unbind
            })
        };
        for (user, components) in unbind {
            for component in components {
                let fields = self.fields();
                verbose(SYSTEM, fields.config.tag, &format!("disabling {} for user {user}: {}",
                    fields.config.caption, text(&component)));
                let _monitor = self.monitor().lock();
                self.disconnect_locked(&component, user)?;
            }
        }
        // There is no original finally: an unregister error skips traceEnd and rebind.
        timing.trace_end()
    }

    /// Original ManagedServices.onUserUnlocked. Assistant overrides only the force argument;
    /// all owners retain their existing approvals, monitor and ServiceConnection callbacks.
    fn on_user_unlocked(self: &Arc<Self>, user: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields();
        if fields.debug {
            native_framework::native_log_output::debug(SYSTEM, fields.config.tag,
                &format!("onUserUnlocked u={user}"));
        }
        self.rebind_services(false, user)
    }

    /// Original rebindServices. Empty profile caches run this algorithm and clear enabled sets.
    fn rebind_services(self: &Arc<Self>, force: bool, user: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields();
        if fields.debug {
            native_framework::native_log_output::debug(SYSTEM, fields.config.tag,
                &format!("rebindServices {force} {user}"));
        }
        let mut users = fields.user_profiles.current_profile_ids();
        if user != -1 { users = vec![user]; }
        let (bind, unbind) = {
            let _monitor = self.monitor().lock();
            let allowed = self.approvals().allowed_components_by_user(&users, fields)
                .map_err(status_failure)?;
            self.with_services(|state| {
                state.enabled_components.clear();
                state.enabled_packages.clear();
                let mut bind = BTreeMap::new();
                for user in users {
                    let components = allowed.get(&user).cloned().unwrap_or_default();
                    let mut add = components.clone();
                    {
                        let snoozing = fields.snoozing.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(snoozed) = snoozing.get(&user) { add.retain(|c| !snoozed.contains(c)); }
                    }
                    // Original HashSet uses the number of approved values for its initial table,
                    // before removal of snoozed entries. Preserve ordinary bucket traversal.
                    let capacity = ((components.len() * 4 / 3 + 1).max(16)).next_power_of_two();
                    add.sort_by_key(|c| { let hash = component_hash(c) as u32;
                        (hash ^ (hash >> 16)) as usize & (capacity - 1) });
                    bind.insert(user, add);
                    for component in components {
                        add_unique(&mut state.enabled_packages, component.package_utf16().to_vec());
                        add_unique(&mut state.enabled_components, component);
                    }
                }
                let mut unbind = BTreeMap::<i32, Vec<Utf16ComponentName>>::new();
                // Guest listener infos retain their Assistant owner and connection. Rebind
                // must neither disconnect them nor unbind an Assistant-owned connection.
                for info in &state.services {
                    if info.is_system || state.is_guest(info) { continue; }
                    if let Some(allowed) = bind.get(&info.user_id) {
                        if force || !allowed.contains(&info.component) {
                            add_unique(unbind.entry(info.user_id).or_default(), info.component.clone());
                        }
                    }
                }
                state.enabled_components.sort_by_key(component_hash);
                state.enabled_packages.sort_by_key(|package| text_hash(package));
                for components in unbind.values_mut() { components.sort_by_key(component_hash); }
                (bind, unbind)
            })
        };
        for (user, components) in unbind {
            for component in components {
                verbose(SYSTEM, fields.config.tag, &format!("disabling {} for user {user}: {}", fields.config.caption, text(&component)));
                let _monitor = self.monitor().lock();
                self.disconnect_locked(&component, user)?;
            }
        }
        for (user, components) in bind {
            for component in components {
                let Some(info) = fields.service_info(&component, user).map_err(status_failure)? else {
                    warning(SYSTEM, fields.config.tag, &format!("Not binding {} service {}: service not found", fields.config.caption, text(&component)));
                    continue;
                };
                if info.permission.as_deref() != Some(fields.config.bind_permission) {
                    warning(SYSTEM, fields.config.tag, &format!("Not binding {} service {}: it does not require the permission {}",
                        fields.config.caption, text(&component), fields.config.bind_permission));
                    continue;
                }
                let autobind = info.metadata.iter().find(|value| value.name ==
                    "android.service.notification.default_autobind_listenerservice").map_or(true, |value| {
                    if value.kind == 1 { value.bits != 0 } else {
                        let value_type = match value.kind {
                            0 => "java.lang.String", 2 | 4 => "java.lang.Integer", 3 => "java.lang.Float", _ => "unknown",
                        };
                        warning(native_framework::native_log_output::MAIN, "Bundle", &format!("Key {} expected Boolean but value was a {value_type}.  The default value true was returned.", value.name));
                        warning(native_framework::native_log_output::MAIN, "Bundle", &format!("Attempt to cast generated internal exception:\n{}",
                            std::backtrace::Backtrace::force_capture()));
                        true
                    }
                });
                if !autobind && !self.is_bound_or_rebinding(&component, user) {
                    let mut snoozing = fields.snoozing.lock().unwrap_or_else(|e| e.into_inner());
                    native_framework::native_log_output::debug(SYSTEM, fields.config.tag, &format!("Not binding {} service {}: has META_DATA_DEFAULT_AUTOBIND = false", fields.config.caption, text(&component)));
                    add_unique(snoozing.entry(user).or_default(), component);
                    continue;
                }
                verbose(SYSTEM, fields.config.tag, &format!("enabling {} for {user}: {}", fields.config.caption, text(&component)));
                self.ensure_filters(&info, user).map_err(status_failure)?;
                self.register_service(component, user)?;
            }
        }
        Ok(())
    }

    /// Original membership query under the same reentrant monitor.
    fn is_bound_or_rebinding(&self, component: &Utf16ComponentName, user: i32) -> bool {
        let _monitor = self.monitor().lock();
        let key = (component.clone(), user);
        self.with_services(|state| state.bound.contains(&key) || state.rebinding.contains(&key))
    }

    /// Removes matching connections last to first; caller retains mMutex over unbind.
    fn disconnect_locked(&self, component: &Utf16ComponentName, user: i32)
        -> Result<(), CallbackFailure> {
        let count = self.with_services(|state| state.services.len());
        for index in (0..count).rev() {
            let matches = self.with_services(|state| state.services[index].component == *component
                && state.services[index].user_id == user);
            if !matches { continue; }
            let info = self.remove_at_locked(index);
            if let Some(connection) = &info.connection { self.unbind_locked(connection, &info.component, user)?; }
        }
        Ok(())
    }

    /// Only not-registered IllegalArgument is caught, before removing the original bound tag.
    fn unbind_locked(&self, connection: &NativeServiceConnection,
        component: &Utf16ComponentName, user: i32) -> Result<(), CallbackFailure> {
        let fields = self.fields();
        match fields.activity_thread.unbind_service_from_context(&fields.context, connection) {
            Ok(()) => {},
            Err(ContextUnbindError::IllegalArgument(message)) => {
                error(SYSTEM, fields.config.tag, &format!("{} {} could not be unbound: {message}", fields.config.caption, text(component)));
            },
            Err(error) => return Err(error.into_callback_failure()),
        }
        self.with_services(|state| state.bound.retain(|key| key != &(component.clone(), user)));
        Ok(())
    }

    /// Original registerServiceLocked, including partial state before and after the bind try.
    fn register_service(self: &Arc<Self>, component: Utf16ComponentName, user: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor().lock();
        let fields = self.fields();
        let key = (component.clone(), user);
        if !self.with_services(|state| {
            if state.bound.contains(&key) { false } else { state.bound.push(key.clone()); true }
        }) {
            verbose(SYSTEM, fields.config.tag, &format!("Not registering {} is already bound", text(&component)));
            return Ok(());
        }
        self.disconnect_locked(&component, user)?;
        let mut intent = Intent::with_action(fields.config.service_interface);
        // Candidates came from actual parsed ServiceInfo. XML values that cannot name a parsed
        // component are rejected by Package before this registration step, never lossy-decoded.
        intent.component = Some(ComponentName::new(String::from_utf16(component.package_utf16())
            .map_err(CallbackFailure::new)?,
            String::from_utf16(component.class_utf16()).map_err(CallbackFailure::new)?));
        intent.client_label = Some(fields.config.client_label as i32);
        // getPackageName is independent of LoadedApk's nullable data-directory fields.
        // Use the same Context's original PI preparation/error path before the bind try.
        let context = fields.context.for_application_attach();
        let pending = get_activity_immutable_action(&context, 0, Some(fields.config.settings_action))?;
        intent.client_intent = pending.as_ref().map(|pending| pending.as_binder());
        let manager = fields.context.package_manager().map_err(status_failure)?
            .ok_or_else(|| status_failure(Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("PackageManager is null"))))?;
        let (uid, target_sdk) = manager.service_application_identity(component.package_utf16())
            .map_err(status_failure)?.unwrap_or((-1, 1));
        let callbacks = Arc::new_cyclic(|weak| Connection::<Self> { owner: Arc::downgrade(self), this: weak.clone(),
            key: key.clone(), uid, target_sdk, service: Mutex::new(None) });
        let connection = NativeServiceConnection::new(callbacks);
        verbose(SYSTEM, fields.config.tag, &format!("binding: {intent}"));
        match fields.activity_thread.bind_service_from_context(&fields.context, &connection,
            BindServiceRequest { intent, user_id: user, flags: self.get_bind_flags(), instance_name: None }) {
            Ok(true) => Ok(()),
            Ok(false) => {
                self.with_services(|state| state.bound.retain(|value| value != &key));
                warning(SYSTEM, fields.config.tag, &format!("Unable to bind {} service: {} in user {user}", fields.config.caption, text(&component)));
                Ok(())
            },
            Err(failure) if failure.is_security() => {
                self.with_services(|state| state.bound.retain(|value| value != &key));
                error(SYSTEM, fields.config.tag, &format!("Unable to bind {} service: {}: {failure}", fields.config.caption, text(&component)));
                Ok(())
            },
            Err(failure) => Err(failure.into_callback_failure()),
        }
    }
}

struct Connection<O: BindingOwner> {
    owner: Weak<O>, this: Weak<Self>, key: (Utf16ComponentName, i32), uid: i32, target_sdk: i32,
    service: Mutex<Option<Strong<O::Interface>>>,
}
impl<O: BindingOwner> Connection<O> {
    fn connection(&self) -> NativeServiceConnection {
        NativeServiceConnection::new(self.this.upgrade().expect("live ServiceConnection callback"))
    }
}
impl<O: BindingOwner> NativeServiceConnectionCallbacks for Connection<O> {
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder) -> Result<(), String> {
        self.on_service_connected_typed(component, endpoint).map_err(|error| error.to_string())
    }
    fn on_service_connected_typed(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let fields = owner.fields();
        verbose(SYSTEM, fields.config.tag, &format!("{} {} service connected: {component}", self.key.1, fields.config.caption));
        let info = {
            let _monitor = owner.monitor().lock();
            owner.with_services(|state| state.rebinding.retain(|key| key != &self.key));
            let service = <O::Interface as FromIBinder>::try_from(endpoint.clone())
                .map_err(|error| status_failure(Status::from(error)))?;
            *self.service.lock().unwrap_or_else(|e| e.into_inner()) = Some(service.clone());
            let weak_enabled = Arc::downgrade(&owner);
            let enabled_query: Arc<dyn Fn(&Utf16ComponentName) -> bool + Send + Sync> =
                Arc::new(move |component| weak_enabled.upgrade().map_or(false,
                    |owner| owner.with_services(|state| state.is_enabled_component(component))));
            let weak = Arc::downgrade(&owner);
            owner.with_services(|state| state.register_locked(service, to_utf16(component), self.key.1,
                self.uid, self.target_sdk, false, Some(self.connection()), Some(enabled_query), move |info| {
                    if let Some(owner) = weak.upgrade() { owner.remove_dead_service(&info.service.as_binder(), info.user_id); }
                })).map_err(|error| status_failure(Status::from(error)))?
        };
        if let Some(info) = info { owner.on_service_added(&info).map_err(status_failure)?; }
        else { error(SYSTEM, fields.config.tag, "Failed to linkToDeath, already dead"); }
        Ok(())
    }
    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        if let Some(owner) = self.owner.upgrade() {
            verbose(SYSTEM, owner.fields().config.tag, &format!("{} {} connection lost: {component}", self.key.1, owner.fields().config.caption));
        }
        Ok(())
    }
    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.on_binding_died_typed(component).map_err(|error| error.to_string())
    }
    fn on_binding_died_typed(&self, component: &ComponentName) -> Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let fields = owner.fields();
        warning(SYSTEM, fields.config.tag, &format!("{} {} binding died: {component}", self.key.1, fields.config.caption));
        let _monitor = owner.monitor().lock();
        owner.unbind_locked(&self.connection(), &to_utf16(component), self.key.1)?;
        if owner.with_services(|state| {
            if state.rebinding.contains(&self.key) { false } else { state.rebinding.push(self.key.clone()); true }
        }) {
            let options = MessageOptions { callback_token: Some(CallbackToken::new()), ..Default::default() };
            let _ = fields.handler.typed(Arc::new(RebindDispatcher)).send_delayed(
                Rebind { owner: owner.clone(), component: to_utf16(component), user: self.key.1 }, 10000, options);
        } else {
            verbose(SYSTEM, fields.config.tag, &format!("{} not rebinding in user {} as a previous rebind attempt was made: {component}", fields.config.caption, self.key.1));
        }
        Ok(())
    }
    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        self.on_null_binding_typed(component).map_err(|error| error.to_string())
    }
    fn on_null_binding_typed(&self, component: &ComponentName) -> Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let fields = owner.fields();
        verbose(SYSTEM, fields.config.tag, &format!("onNullBinding() called with: name = [{component}]"));
        // Deliberately not the helper: original onNullBinding does not remove mServicesBound.
        fields.activity_thread.unbind_service_from_context(&fields.context, &self.connection())
            .map_err(ContextUnbindError::into_callback_failure)
    }
}
struct Rebind<O: BindingOwner> { owner: Arc<O>, component: Utf16ComponentName, user: i32 }
struct RebindDispatcher;
impl<O: BindingOwner> TypedEventDispatcher<Rebind<O>> for RebindDispatcher {
    fn dispatch(&self, event: Rebind<O>) { self.try_dispatch(event).expect("Runtime uses try_dispatch"); }
    fn try_dispatch(&self, event: Rebind<O>) -> Result<(), CallbackFailure> {
        if event.owner.approvals().is_allowed(event.component.package_utf16(), event.user)
            || event.owner.approvals().is_allowed(&event.component.flatten_utf16(), event.user) {
            event.owner.register_service(event.component, event.user)?;
        }
        Ok(())
    }
}
fn add_unique<T: PartialEq>(values: &mut Vec<T>, value: T) { if !values.contains(&value) { values.push(value); } }
fn component_hash(c: &Utf16ComponentName) -> i32 {
    text_hash(c.package_utf16()).wrapping_add(text_hash(c.class_utf16()))
}
fn text_hash(v: &[u16]) -> i32 { v.iter().fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(*c))) }
fn to_utf16(c: &ComponentName) -> Utf16ComponentName {
    Utf16ComponentName::from_utf16(c.package_name().to_utf16_vec(), c.class_name().to_utf16_vec())
}
fn text(c: &Utf16ComponentName) -> String { format!("ComponentInfo{{{}}}", String::from_utf16_lossy(&c.flatten_utf16())) }
