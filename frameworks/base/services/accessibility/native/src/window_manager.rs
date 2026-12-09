// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityWindowManager's registration and window identity state.
use super::security_policy::{AccessibilitySecurityPolicy, Caller};
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
#[path = "window_observer.rs"]
pub(super) mod window_observer;
use window_observer::{AccessibilityWindowEvents, DisplayWindows, WindowFocus};
use binder::SpIBinder;
use native_framework::{
    native_accessibility_manager::WindowAttributes,
    native_binder_death::{failure::status_to_callback_failure, BinderDeathRecipient},
    native_handler_runtime::CallbackFailure,
};
use native_monitor_client::Monitor;
use parking_lot::Mutex;
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::{AtomicI32, Ordering}},
};

type Result<T> = std::result::Result<T, CallbackFailure>;
const UNDEFINED_WINDOW_ID: i32 = -1;
static NEXT_WINDOW_ID: AtomicI32 = AtomicI32::new(0);

#[derive(Clone, Copy)]
enum UserScope { Global, User(i32) }

#[derive(Clone)]
pub(super) struct InteractionConnection {
    pub(super) remote: SpIBinder,
    pub(super) uid: i32,
    pub(super) package: Option<Vec<u16>>,
}

struct RegisteredWindow {
    token: SpIBinder,
    leash: SpIBinder,
    connection: InteractionConnection,
    death: BinderDeathRecipient,
}

impl Drop for RegisteredWindow {
    fn drop(&mut self) { self.death.retire_registration(&self.connection.remote); }
}

struct State {
    global: BTreeMap<i32, RegisteredWindow>,
    users: BTreeMap<i32, BTreeMap<i32, RegisteredWindow>>,
    host_by_embedded: Vec<(SpIBinder, SpIBinder)>,
    tracked_displays: BTreeMap<i32, DisplayWindows>,
    attributes: BTreeMap<i32, Arc<WindowAttributes>>,
    focus: WindowFocus,
}

impl State {
    fn window(&self, user: i32, id: i32) -> Option<&RegisteredWindow> {
        self.global.get(&id).or_else(|| self.users.get(&user)?.get(&id))
    }

    fn remove(&mut self, scope: UserScope, id: i32) -> Option<RegisteredWindow> {
        match scope {
            UserScope::Global => self.global.remove(&id),
            UserScope::User(user) => self.users.get_mut(&user)?.remove(&id),
        }
    }

    fn find_window_id(&self, user: i32, token: &SpIBinder) -> Option<i32> {
        self.global.iter().chain(self.users.get(&user).into_iter().flatten())
            .find_map(|(id, window)| (&window.token == token).then_some(*id))
    }

    fn is_embedded(&self, user: i32, id: i32) -> bool {
        self.window(user, id).is_some_and(|window|
            self.host_by_embedded.iter().any(|(embedded, _)| embedded == &window.leash))
    }

    fn resolve_parent_window_id(&self, user: i32, id: i32) -> i32 {
        let Some(window) = self.window(user, id) else { return id; };
        let mut token = &window.leash;
        let mut seen = Vec::new();
        while let Some((_, host)) = self.host_by_embedded.iter().find(|(embedded, _)| embedded == token) {
            if seen.contains(&host) { return id; }
            seen.push(token);
            token = host;
        }
        // The leash table is global and indexOfValue resolves the first registered ID.
        self.global.iter().chain(self.users.values().flatten())
            .filter_map(|(id, window)| (&window.leash == token).then_some(*id))
            .min().unwrap_or(id)
    }

    fn disassociate(&mut self, token: &SpIBinder) {
        self.host_by_embedded.retain(|(embedded, host)| embedded != token && host != token);
    }
}

pub(super) struct AccessibilityWindowManager {
    monitor: Arc<Monitor>,
    state: Mutex<State>,
    windows: Arc<WindowManagerInternal>,
    security: Arc<AccessibilitySecurityPolicy>,
    events: Arc<dyn AccessibilityWindowEvents>,
}

impl AccessibilityWindowManager {
    pub(super) fn new(monitor: Arc<Monitor>, windows: Arc<WindowManagerInternal>,
        security: Arc<AccessibilitySecurityPolicy>, events: Arc<dyn AccessibilityWindowEvents>) -> Arc<Self> {
        Arc::new(Self { monitor, windows, security, events, state: Mutex::new(State {
            global: BTreeMap::new(), users: BTreeMap::new(),
            host_by_embedded: Vec::new(), tracked_displays: BTreeMap::new(), attributes: BTreeMap::new(),
            focus: WindowFocus::default(),
        }) })
    }

    pub(super) fn add_interaction_connection(self: &Arc<Self>, token: SpIBinder, leash: SpIBinder,
        remote: SpIBinder, package: Option<Vec<u16>>, requested_user: i32,
    ) -> Result<i32> {
        let display = self.windows.display_id_for_window(&token)?;
        let caller = Caller::capture();
        let (scope, id, recompute) = {
            let _guard = self.monitor.enter();
            let user = self.security.resolve_calling_user_locked(caller, requested_user,
                self.events.current_user_locked())?;
            let connection = InteractionConnection { remote, uid: caller.uid_for_user(user),
                package: self.security.resolve_valid_reported_package_locked(package, caller, user)? };
            let scope = if caller.interacts_across_users(requested_user) { UserScope::Global }
                else { UserScope::User(user) };
            let id = NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed);
            let owner = Arc::downgrade(self);
            let death = BinderDeathRecipient::new_fallible(move |_| {
                let Some(owner) = owner.upgrade() else { return Ok(()); };
                let _guard = owner.monitor.enter();
                owner.retire_connection_locked(scope, id)
            });
            death.link(&connection.remote).map_err(|error|
                status_to_callback_failure(error.original_link_exception_status()))?;
            let window = RegisteredWindow { token: token.clone(), leash, connection, death };
            let mut state = self.state.lock();
            match scope {
                UserScope::Global => { state.global.insert(id, window); }
                UserScope::User(user) => { state.users.entry(user).or_default().insert(id, window); }
            }
            (scope, id, state.tracked_displays.contains_key(&display))
        };
        if recompute { self.windows.compute_windows_for_accessibility(display)?; }
        // A death callback can retire the registration during the synchronous recompute.
        // Serialize the metadata write with retirement so a dead connection's ID cannot return.
        let _guard = self.monitor.enter();
        let still_registered = {
            let state = self.state.lock();
            match scope {
                UserScope::Global => state.global.contains_key(&id),
                UserScope::User(user) => state.users.get(&user).is_some_and(|windows| windows.contains_key(&id)),
            }
        };
        if still_registered { self.windows.set_accessibility_id_to_surface_metadata(&token, id)?; }
        Ok(id)
    }

    pub(super) fn remove_interaction_connection(&self, token: &SpIBinder) -> Result<()> {
        let caller = Caller::capture();
        let _guard = self.monitor.enter();
        self.security.resolve_calling_user_locked(caller, caller.user(), self.events.current_user_locked())?;
        let id_for_token = |windows: &BTreeMap<i32, RegisteredWindow>| {
            windows.iter().find_map(|(id, window)| (&window.token == token).then_some(*id))
        };
        let found = {
            let state = self.state.lock();
            id_for_token(&state.global).map(|id| (UserScope::Global, id)).or_else(||
                state.users.iter().find_map(|(user, windows)|
                    id_for_token(windows).map(|id| (UserScope::User(*user), id))))
        };
        if let Some((scope, id)) = found { self.retire_connection_locked(scope, id)?; }
        Ok(())
    }

    fn retire_connection_locked(&self, scope: UserScope, id: i32) -> Result<()> {
        let Some(window) = self.state.lock().remove(scope, id) else { return Ok(()); };
        let unlink = window.death.unlink(&window.connection.remote)
            .map_err(|error| status_to_callback_failure(error.original_link_exception_status()));
        {
            let mut state = self.state.lock();
            if state.tracked_displays.is_empty() && id >= 0 && state.focus.active == id {
                state.focus.active = UNDEFINED_WINDOW_ID;
            }
            state.disassociate(&window.leash);
            state.attributes.remove(&id);
        }
        let metadata = self.windows.set_accessibility_id_to_surface_metadata(&window.token, UNDEFINED_WINDOW_ID);
        unlink.and(metadata)
    }

    pub(super) fn connection_locked(&self, user: i32, id: i32) -> Option<InteractionConnection> {
        self.state.lock().window(user, id).map(|window| window.connection.clone())
    }

    pub(super) fn token_locked(&self, user: i32, id: i32) -> Option<SpIBinder> {
        self.state.lock().window(user, id).map(|window| window.token.clone())
    }

    pub(super) fn display_id_for_id_locked(&self, user: i32, id: i32) -> Result<i32> {
        match self.token_locked(user, id) {
            Some(token) => self.windows.display_id_for_window(&token),
            None => Ok(-1),
        }
    }

    pub(super) fn owner_user_id_locked(&self, user: i32, id: i32) -> Result<Option<i32>> {
        match self.token_locked(user, id) {
            Some(token) => self.windows.window_owner_user_id(&token),
            None => Ok(None),
        }
    }

    pub(super) fn find_window_id_locked(&self, user: i32, token: &SpIBinder) -> Option<i32> {
        self.state.lock().find_window_id(user, token)
    }

    pub(super) fn associate_embedded_hierarchy_locked(&self, host: SpIBinder, embedded: SpIBinder) {
        let mut state = self.state.lock();
        if let Some((_, current)) = state.host_by_embedded.iter_mut().find(|(key, _)| key == &embedded) {
            *current = host;
        } else {
            state.host_by_embedded.push((embedded, host));
        }
    }

    pub(super) fn disassociate_embedded_hierarchy_locked(&self, token: &SpIBinder) {
        self.state.lock().disassociate(token);
    }

    pub(super) fn resolve_parent_window_id_locked(&self, user: i32, id: i32) -> i32 {
        self.state.lock().resolve_parent_window_id(user, id)
    }

}
