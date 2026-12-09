// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityServiceConnection's Context registration and live client lifetime.
use super::{AccessibilityManagerService, Caller, Message, Result, ServiceEvents,
    installed_services::InstalledAccessibilityService,
    ui_automation::{ServiceInfo, TYPE_ACCESSIBILITY_OVERLAY, connection, display_ids, next_connection_id, send_init}};
use binder::SpIBinder;
use native_framework::{
    native_activity_thread_runtime::{BindServiceRequest, NativeServiceConnection,
        NativeServiceConnectionCallbacks},
    native_binder_death::{BinderDeathRecipient, failure::status_to_callback_failure, is_remote_aidl_exception_status},
    native_binder_process::BinderCallingIdentity,
    native_framework_binder::new_plain_token,
    native_intent::{ComponentName, Intent},
    native_log_output::{self as log, SYSTEM},
    native_pending_intent_client::get_activity_immutable_action,
};
use std::{collections::BTreeMap, sync::{Arc, Weak}};

const BIND_AUTO_CREATE: u64 = 1;
const BIND_INCLUDE_CAPABILITIES: u64 = 0x0000_1000;
const BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS: u64 = 0x0010_0000;
const BIND_FOREGROUND_SERVICE_WHILE_AWAKE: u64 = 0x0200_0000;
const ACCESSIBILITY_BINDING_LABEL: i32 = 0x0104_00d6;

pub(super) struct OrdinaryService {
    pub(super) id: i32,
    pub(super) installed: Arc<InstalledAccessibilityService>,
    pub(super) info: ServiceInfo,
    pub(super) attribution_tag: Option<String>,
    dispatcher: NativeServiceConnection,
    binding: bool,
    live: Option<Client>,
}

struct Client {
    endpoint: SpIBinder,
    death: BinderDeathRecipient,
    events: Arc<ServiceEvents>,
    overlays: BTreeMap<i32, SpIBinder>,
}

impl Drop for Client {
    fn drop(&mut self) { self.death.retire_registration(&self.endpoint); }
}

impl OrdinaryService {
    pub(super) fn is_handling_events(&self) -> bool { self.binding || self.live.is_some() }

    pub(super) fn events(&self) -> Option<&Arc<ServiceEvents>> {
        self.live.as_ref().map(|client| &client.events)
    }

    pub(super) fn info_and_events(&mut self) -> Option<(&mut ServiceInfo, &Arc<ServiceEvents>)> {
        Some((&mut self.info, &self.live.as_ref()?.events))
    }
}

struct Callbacks {
    manager: Weak<AccessibilityManagerService>,
    user: i32,
    id: i32,
}

impl NativeServiceConnectionCallbacks for Callbacks {
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> std::result::Result<(), String> {
        self.on_service_connected_typed(component, endpoint).map_err(|error| error.to_string())
    }

    fn on_service_disconnected(&self, component: &ComponentName) -> std::result::Result<(), String> {
        self.on_service_disconnected_typed(component).map_err(|error| error.to_string())
    }

    fn on_binding_died(&self, component: &ComponentName) -> std::result::Result<(), String> {
        self.on_binding_died_typed(component).map_err(|error| error.to_string())
    }

    fn on_null_binding(&self, _: &ComponentName) -> std::result::Result<(), String> { Ok(()) }

    fn on_service_connected_typed(&self, component: &ComponentName, endpoint: &SpIBinder) -> Result<()> {
        self.manager.upgrade().map_or(Ok(()), |manager|
            manager.service_connected(self.user, self.id, component, endpoint))
    }

    fn on_service_disconnected_typed(&self, _: &ComponentName) -> Result<()> {
        self.manager.upgrade().map_or(Ok(()), |manager| manager.service_disconnected(self.user, self.id, None))
    }

    fn on_binding_died_typed(&self, _: &ComponentName) -> Result<()> {
        self.manager.upgrade().map_or(Ok(()), |manager| manager.binding_died(self.user, self.id))
    }
}

impl AccessibilityManagerService {
    pub(in crate::native_accessibility_service) fn start_service_binding(self: &Arc<Self>) -> Result<()> {
        let _monitor = self.monitor.enter();
        self.state.lock().services_ready = true;
        let user = self.current_user();
        self.reconcile_service_bindings(user)?;
        self.service_connections_changed(user)
    }

    pub(super) fn reconcile_service_bindings(self: &Arc<Self>, user: i32) -> Result<bool> {
        let (enabled, mut desired) = {
            let mut state = self.state.lock();
            if !state.services_ready || state.current_user != user { return Ok(false); }
            let suppress = state.suppress_services();
            let entry = state.user(user);
            let enabled = entry.enabled_services.clone();
            let desired = if suppress { Vec::new() } else {
                entry.installed_services.iter().filter(|service| enabled.contains(&service.component))
                    .cloned().collect()
            };
            (enabled, desired)
        };
        if !desired.is_empty() && !self.security.user_unlocking_or_unlocked(user)? {
            desired.retain(|service| service.resolve.directBootAware);
        }
        let mut denied = Vec::new();
        for candidate in &desired {
            if !self.security.can_enable_service(&self.context, user, &candidate.resolve)? {
                denied.push(candidate.component.clone());
            }
        }
        if !denied.is_empty() {
            let remaining: Vec<_> = enabled.into_iter().filter(|name| !denied.contains(name)).collect();
            self.persist_enabled_services(user, remaining)?;
            desired.retain(|service| !denied.contains(&service.component));
        }

        let retired = {
            let mut state = self.state.lock();
            let entry = state.user(user);
            let retired: Vec<_> = entry.connections.extract_if(.., |registered| {
                !desired.iter().any(|candidate| registered.installed.component == candidate.component
                    && registered.installed.resolve.service.uid == candidate.resolve.service.uid)
            }).collect();
            desired.retain(|candidate| !entry.connections.iter().any(|registered|
                registered.installed.component == candidate.component));
            retired
        };
        let mut changed = !retired.is_empty();
        self.release_bindings(retired)?;
        for candidate in desired { changed |= self.bind_service(user, candidate)?; }
        Ok(changed)
    }

    pub(super) fn disable_registered_service(self: &Arc<Self>, user: i32, id: i32) -> Result<()> {
        let remaining = {
            let mut state = self.state.lock();
            let entry = state.user(user);
            let Some(service) = entry.connections.iter().find(|service| service.id == id && service.live.is_some())
                else { return Ok(()); };
            entry.enabled_services.iter().filter(|name| **name != service.installed.component).cloned().collect()
        };
        self.persist_enabled_services(user, remaining)?;
        if self.reconcile_service_bindings(user)? { self.service_connections_changed(user)?; }
        Ok(())
    }

    fn persist_enabled_services(&self, user: i32, enabled: Vec<ComponentName>) -> Result<()> {
        let text = enabled.iter().map(ComponentName::flatten_to_short_string).collect::<Vec<_>>().join(":");
        self.state.lock().user(user).enabled_services = enabled;
        let _identity = BinderCallingIdentity::clear();
        self.settings.secure_put_string_for_user("enabled_accessibility_services", Some(&text), user)?;
        Ok(())
    }

    fn bind_service(self: &Arc<Self>, user: i32, installed: Arc<InstalledAccessibilityService>) -> Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        let intent = Intent {
            component: Some(installed.component.clone()),
            client_label: Some(ACCESSIBILITY_BINDING_LABEL),
            client_intent: get_activity_immutable_action(&self.context.for_application_attach(), 0,
                Some("android.settings.ACCESSIBILITY_SETTINGS"))?.map(|intent| intent.as_binder()),
            ..Default::default()
        };
        let id = next_connection_id();
        let dispatcher = NativeServiceConnection::new(Arc::new(Callbacks { manager: Arc::downgrade(self), user, id }));
        self.state.lock().user(user).connections.push(OrdinaryService {
            id, info: installed.config.clone(), installed, dispatcher: dispatcher.clone(),
            binding: true, live: None, attribution_tag: None,
        });
        let result = self.thread.bind_service_from_context_with_handler(&self.context, self.handler.handler(),
            &dispatcher, BindServiceRequest { intent, user_id: user, instance_name: None,
                flags: BIND_AUTO_CREATE | BIND_INCLUDE_CAPABILITIES | BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS
                    | BIND_FOREGROUND_SERVICE_WHILE_AWAKE });
        if matches!(result, Ok(true)) { return Ok(true); }
        let retired = self.remove_service_binding(user, id);
        let cleanup = self.release_bindings(retired.into_iter());
        result.map_err(|error| error.into_callback_failure()).and(cleanup.map(|_| false))
    }

    fn remove_service_binding(&self, user: i32, id: i32) -> Option<OrdinaryService> {
        let mut state = self.state.lock();
        let services = &mut state.users.get_mut(&user)?.connections;
        let index = services.iter().position(|service| service.id == id)?;
        Some(services.remove(index))
    }

    fn service_connected(self: &Arc<Self>, user: i32, id: i32, component: &ComponentName,
        endpoint: &SpIBinder) -> Result<()> {
        let _monitor = self.monitor.enter();
        let (config, retired) = {
            let mut state = self.state.lock();
            if state.current_user != user || state.suppress_services() { return Ok(()); }
            let entry = state.user(user);
            if !entry.enabled_services.contains(component) { return Ok(()); }
            let Some(service) = entry.connections.iter_mut()
                .find(|service| service.id == id && &service.installed.component == component)
                else { return Ok(()); };
            if service.live.as_ref().is_some_and(|client| client.endpoint == *endpoint) { return Ok(()); }
            (service.info.event_config(), service.live.take())
        };
        if let Some(client) = retired { self.release_client(id, client)?; }
        let owner = Arc::downgrade(self);
        let registered = endpoint.clone();
        let death = BinderDeathRecipient::new_fallible(move |target|
            owner.upgrade().map_or(Ok(()), |owner|
                owner.service_disconnected(user, id, Some(target.as_ref().unwrap_or(&registered)))));
        if let Err(error) = death.link(endpoint) {
            let status = error.link_exception_status();
            if !is_remote_aidl_exception_status(&status) { return Err(status_to_callback_failure(status)); }
            log::warning_record(SYSTEM, "AccessibilityServiceConnection", &status.to_string());
            return self.service_disconnected(user, id, None);
        }
        let owner = Arc::downgrade(self);
        let events = ServiceEvents::new(id, self.monitor.clone(), self.handler.handler(), endpoint.clone(), config,
            Arc::new(move || owner.upgrade().map_or(Ok(false), |owner| owner.check_connection_access(id))));
        let mut client = Client { endpoint: endpoint.clone(), death, events, overlays: BTreeMap::new() };
        let tokens: Result<()> = (|| {
            let _identity = BinderCallingIdentity::clear();
            for display in display_ids()? {
                let token = new_plain_token()?;
                self.wm.add_window_token(&token, TYPE_ACCESSIBILITY_OVERLAY, display, None)?;
                client.overlays.insert(display, token);
            }
            Ok(())
        })();
        if tokens.is_err() { return tokens.and(self.release_client(id, client)); }
        {
            let mut state = self.state.lock();
            let connections = &mut state.user(user).connections;
            let index = connections.iter().position(|service| service.id == id)
                .expect("binding retained by AccessibilityManagerService monitor");
            let mut service = connections.remove(index);
            service.binding = false;
            service.info.set_crashed(false);
            service.live = Some(client);
            // AccessibilityUserState adds the live service in connection completion order.
            connections.push(service);
        }
        self.service_connections_changed(user)?;
        self.post(Message::InitializeService { user, id }, 0)
    }

    pub(super) fn initialize_service(self: &Arc<Self>, user: i32, id: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let (endpoint, overlay) = {
            let state = self.state.lock();
            let Some(client) = state.users.get(&user).and_then(|entry| entry.connections.iter()
                .find(|service| service.id == id)).and_then(|service| service.live.as_ref()) else { return Ok(()); };
            (client.endpoint.clone(), client.overlays.get(&0).cloned())
        };
        let connection = connection::create_binder(self, id);
        match send_init(&endpoint, Some(&connection), id, overlay.as_ref()) {
            Err(error) if is_remote_aidl_exception_status(&error) => self.service_disconnected(user, id, Some(&endpoint)),
            result => result.map_err(status_to_callback_failure),
        }
    }

    fn service_disconnected(&self, user: i32, id: i32, endpoint: Option<&SpIBinder>) -> Result<()> {
        let _monitor = self.monitor.enter();
        let client = {
            let mut state = self.state.lock();
            let Some(service) = state.users.get_mut(&user).and_then(|entry| entry.connections.iter_mut()
                .find(|service| service.id == id)) else { return Ok(()); };
            if endpoint.is_some_and(|endpoint| service.live.as_ref().is_none_or(|client| &client.endpoint != endpoint)) {
                return Ok(());
            }
            service.binding = false;
            service.info.set_crashed(true);
            service.attribution_tag = None;
            service.live.take()
        };
        let released = client.map_or(Ok(()), |client| self.release_client(id, client));
        released.and(self.service_connections_changed(user))
    }

    fn binding_died(self: &Arc<Self>, user: i32, id: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        if let Some(service) = self.remove_service_binding(user, id) {
            self.release_bindings([service])?;
            self.refresh_installed_services(user)?;
            self.reconcile_service_bindings(user)?;
            self.service_connections_changed(user)?;
        }
        Ok(())
    }

    fn release_client(&self, id: i32, mut client: Client) -> Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let mut result = client.events.disconnect();
        for (display, token) in std::mem::take(&mut client.overlays) {
            result = result.and(self.wm.remove_window_token(&token, true, false, display));
        }
        let reset = match send_init(&client.endpoint, None, id, None) {
            Err(error) if is_remote_aidl_exception_status(&error) => Ok(()),
            result => result.map_err(status_to_callback_failure),
        };
        result.and(reset)
    }

    pub(super) fn release_bindings(&self, retired: impl IntoIterator<Item = OrdinaryService>) -> Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let mut result = Ok(());
        for mut service in retired {
            let unbound = self.thread.unbind_service_from_context(&self.context, &service.dispatcher)
                .map_err(|error| error.into_callback_failure());
            result = result.and(unbound);
            if let Some(client) = service.live.take() { result = result.and(self.release_client(service.id, client)); }
        }
        result
    }

    pub(super) fn service_connections_changed(&self, user: i32) -> Result<()> {
        let enabled = {
            let mut state = self.state.lock();
            if user != state.current_user { return Ok(()); }
            state.automation.is_some()
                || state.user(user).connections.iter().any(OrdinaryService::is_handling_events)
        };
        let _identity = BinderCallingIdentity::clear();
        self.update_window_tracking_locked()?;
        let enabled = i32::from(enabled);
        if self.settings.secure_for_user("accessibility_enabled", 0, user)? != enabled {
            self.settings.secure_put_int_for_user("accessibility_enabled", enabled, user)?;
        }
        self.post(Message::UpdateClients { user, state_changed: true, timeout_changed: false, appearance_changed: false }, 0)
    }

    pub(super) fn check_connection_access(&self, id: i32) -> Result<bool> {
        let caller = Caller::capture();
        let (installed, tag) = {
            let state = self.state.lock();
            if state.automation.as_ref().is_some_and(|automation| automation.live_id() == Some(id)) {
                return Ok(true);
            }
            let user = state.current_user;
            let Some(service) = state.users.get(&user).and_then(|entry| entry.connections.iter()
                .find(|service| service.id == id && service.live.is_some())) else { return Ok(false); };
            (service.installed.clone(), service.attribution_tag.clone())
        };
        self.security.check_service_access(&self.context, caller, &installed.resolve, tag.as_deref())
    }
}
