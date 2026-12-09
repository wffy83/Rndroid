// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Registration, client lifetime and overlay windows of the original UiAutomationManager.
use super::{AccessibilityManagerService, Message, Result, ServiceEvents, service_events::EventConfig};
use binder::{SpIBinder, binder_impl::{FIRST_CALL_TRANSACTION, FLAG_ONEWAY}};
use native_framework::{
    native_binder_death::{BinderDeathRecipient, failure::status_to_callback_failure,
        is_remote_aidl_exception_status, proxy},
    native_binder_process::BinderCallingIdentity,
    native_display_manager_global::global_instance,
    native_framework_binder::new_plain_token,
    native_log_output::{self as log, SYSTEM},
};
use std::{collections::BTreeMap, sync::{Arc, LazyLock, atomic::{AtomicI32, Ordering}}};

#[path = "automation_connection.rs"]
pub(super) mod connection;
pub(super) use connection::ServiceInfo;

const DONT_SUPPRESS: i32 = 1;
const DONT_USE_ACCESSIBILITY: i32 = 2;
pub(super) const TYPE_ACCESSIBILITY_OVERLAY: i32 = 2032;
static CLIENT_DESCRIPTOR: LazyLock<Vec<u16>> = LazyLock::new(||
    "android.accessibilityservice.IAccessibilityServiceClient".encode_utf16().collect());
pub(super) fn next_connection_id() -> i32 {
    static NEXT_CONNECTION_ID: AtomicI32 = AtomicI32::new(0);
    NEXT_CONNECTION_ID.fetch_add(1, Ordering::Relaxed)
}

pub(super) struct Automation {
    id: i32,
    flags: i32,
    owner: SpIBinder,
    owner_death: BinderDeathRecipient,
    client: Option<(SpIBinder, BinderDeathRecipient)>,
    info: ServiceInfo,
    pub(super) events: Option<Arc<ServiceEvents>>,
    overlay_tokens: BTreeMap<i32, SpIBinder>,
}

impl Automation {
    pub(super) fn suppresses_services(&self) -> bool { self.flags & DONT_SUPPRESS == 0 }
    pub(super) fn live_id(&self) -> Option<i32> { self.events.as_ref().map(|_| self.id) }
}

impl Drop for Automation {
    fn drop(&mut self) {
        self.owner_death.retire_registration(&self.owner);
        if let Some((client, death)) = &self.client {
            death.retire_registration(client);
        }
    }
}

impl AccessibilityManagerService {
    pub(super) fn register_automation(self: &Arc<Self>, owner: Option<SpIBinder>, client: Option<SpIBinder>,
        info: Option<ServiceInfo>, flags: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.state.lock().automation.as_ref().is_some_and(|session| session.client.is_some()) {
            return Err(illegal_state("UiAutomationService already registered"));
        }
        let owner = owner.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let enabled = flags & DONT_USE_ACCESSIBILITY == 0;
        let client = if enabled {
            Some(client.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
        } else { None };
        let id = next_connection_id();
        let owner_death = self.automation_death(id);
        if !link(&owner_death, &owner)? { return Ok(()); }
        let mut session = Automation { id, flags, owner, owner_death, client: None, info,
            events: None, overlay_tokens: BTreeMap::new() };
        session.info.set_automation_component();
        if let Some(client) = client {
            let death = self.automation_death(id);
            if !link(&death, &client)? { return Ok(()); }
            // Original AccessibilitySecurityPolicy bypasses AppOps for the UiAutomation
            // connection because its synthetic ServiceInfo has no ResolveInfo.
            session.events = Some(ServiceEvents::new(id, self.monitor.clone(), self.handler.handler(),
                client.clone(), session.info.event_config(), Arc::new(|| Ok(true))));
            session.client = Some((client, death));
        }

        let mut retired = self.state.lock().automation.replace(session);
        if let Some(retired) = retired.as_mut() { self.release_automation(retired)?; }
        if let Err(original) = self.add_automation_locked(id, enabled) {
            self.destroy_automation(Some(id))?;
            return Err(original);
        }
        Ok(())
    }

    fn add_automation_locked(self: &Arc<Self>, id: i32, enabled: bool) -> Result<()> {
        if enabled {
            let _identity = BinderCallingIdentity::clear();
            for display in display_ids()? {
                let token = new_plain_token()?;
                self.wm.add_window_token(&token, TYPE_ACCESSIBILITY_OVERLAY, display, None)?;
                self.state.lock().automation.as_mut().expect("registered UiAutomation")
                    .overlay_tokens.insert(display, token);
            }
            self.post(Message::ConnectAutomation(id), 0)?;
        }
        self.automation_changed_locked()
    }

    fn automation_death(self: &Arc<Self>, id: i32) -> BinderDeathRecipient {
        let owner = Arc::downgrade(self);
        BinderDeathRecipient::new_fallible(move |_| {
            owner.upgrade().map_or(Ok(()), |owner| owner.destroy_automation(Some(id)))
        })
    }

    pub(super) fn unregister_automation(self: &Arc<Self>, client: Option<&SpIBinder>) -> Result<()> {
        let _monitor = self.monitor.enter();
        let allowed = self.state.lock().automation.as_ref().is_some_and(|session|
            session.flags & DONT_USE_ACCESSIBILITY != 0
                || session.client.as_ref().is_some_and(|(registered, _)| Some(registered) == client));
        if !allowed { return Err(illegal_state("UiAutomationService not registered")); }
        self.destroy_automation(None)
    }

    fn destroy_automation(self: &Arc<Self>, id: Option<i32>) -> Result<()> {
        let _monitor = self.monitor.enter();
        let retired = {
            let mut state = self.state.lock();
            if id.is_some_and(|id| state.automation.as_ref().is_none_or(|session| session.id != id)) {
                return Ok(());
            }
            state.automation.take()
        };
        let Some(mut retired) = retired else { return Ok(()); };
        let released = self.release_automation(&mut retired);
        let updated = self.automation_changed_locked();
        released.and(updated)
    }

    fn release_automation(&self, session: &mut Automation) -> Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let mut first = session.events.take().map_or(Ok(()), |events| events.disconnect());
        for (display, token) in std::mem::take(&mut session.overlay_tokens) {
            first = first.and(self.wm.remove_window_token(&token, true, false, display));
        }
        if let Some((client, _)) = &session.client {
            let reset = send_init(client, None, session.id, None);
            if let Err(error) = &reset {
                if is_remote_aidl_exception_status(error) { return first; }
            }
            first = first.and(reset.map_err(status_to_callback_failure));
        }
        first
    }

    pub(super) fn connect_automation(self: &Arc<Self>, id: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let (client, overlay) = {
            let state = self.state.lock();
            let Some(session) = state.automation.as_ref().filter(|session| session.id == id)
                else { return Ok(()); };
            let Some((client, _)) = &session.client else { return Ok(()); };
            (client.clone(), session.overlay_tokens.get(&0).cloned())
        };
        let connection = connection::create_binder(self, id);
        match send_init(&client, Some(&connection), id, overlay.as_ref()) {
            Err(error) if is_remote_aidl_exception_status(&error) => {
                log::warning_record(SYSTEM, "UiAutomationManager", &error.to_string());
                self.destroy_automation(Some(id))
            }
            result => result.map_err(status_to_callback_failure),
        }
    }

    fn automation_changed_locked(self: &Arc<Self>) -> Result<()> {
        let user = self.current_user();
        self.reconcile_service_bindings(user)?;
        self.service_connections_changed(user)
    }

    pub(super) fn update_window_tracking_locked(&self) -> Result<()> {
        let observe = {
            let mut state = self.state.lock();
            let user = state.current_user;
            state.automation_events().is_some_and(|events| events.observes_windows())
                || (!state.suppress_services()
                    && state.user(user).bound_services().any(|events| events.observes_windows()))
        };
        let displays = if observe {
            let _identity = BinderCallingIdentity::clear();
            display_ids()?
        } else { Vec::new() };
        self.set_window_tracking_locked(observe, &displays)
    }
}

pub(super) fn display_ids() -> Result<Vec<i32>> {
    global_instance()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_ids()
}

fn link(death: &BinderDeathRecipient, target: &SpIBinder) -> Result<bool> {
    match death.link(target) {
        Ok(()) => Ok(true),
        Err(error) => {
            let status = error.link_exception_status();
            if !is_remote_aidl_exception_status(&status) { return Err(status_to_callback_failure(status)); }
            log::warning_record(SYSTEM, "UiAutomationManager", &status.to_string());
            Ok(false)
        }
    }
}

pub(super) fn send_init(client: &SpIBinder, connection: Option<&SpIBinder>, id: i32, token: Option<&SpIBinder>)
    -> binder::Result<()> {
    proxy::transact_with_descriptor_typed(client, &CLIENT_DESCRIPTOR, FIRST_CALL_TRANSACTION,
        FLAG_ONEWAY, false, |mut data| {
            proxy::write_strong_binder(&mut data, connection)?;
            data.write(&id)?;
            proxy::write_strong_binder(&mut data, token)
        }).map(|_| ())
}

fn illegal_state(message: &str) -> native_framework::native_handler_runtime::CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
