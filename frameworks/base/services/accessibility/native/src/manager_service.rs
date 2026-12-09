// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityManagerService's original client, window and event entry points.
use super::{
    security_policy::{AccessibilitySecurityPolicy, Caller},
    window_manager::{AccessibilityWindowManager, window_observer::{
        AccessibilityWindowEvents, WindowChange, WindowFocusEvent,
    }},
};
use crate::window_manager::window_manager_local_service::WindowManagerInternal;
use binder::{Interface, SpIBinder, binder_impl::{Binder, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}};
use native_framework::{
    native_activity_thread_runtime::NativeSystemActivityThread,
    native_accessibility_manager::AccessibilityEvent,
    native_binder_process::BinderCallingIdentity,
    native_context_impl::NativeApplicationContext,
    native_content_settings_client::NativeSettingsIntClient,
    native_binder_death::{failure::status_to_callback_failure, is_remote_aidl_exception_status, proxy},
    native_handler_runtime::{CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler},
    native_editor_info::EditorInfo,
    native_intent::ComponentName,
    native_remote_callback_list::RemoteCallbackList,
    native_system_clock_client::uptime_millis,
};
use native_monitor_client::Monitor;
use parking_lot::Mutex;
use std::{collections::BTreeMap, sync::{Arc, LazyLock, Weak, atomic::{AtomicI32, Ordering}}};

#[path = "service_events.rs"]
pub(super) mod service_events;
#[path = "manager_binder.rs"]
mod manager_binder;
#[path = "ui_automation.rs"]
mod ui_automation;
#[path = "installed_services.rs"]
mod installed_services;
#[path = "ordinary_services.rs"]
mod ordinary_services;
use installed_services::InstalledAccessibilityService;
use ordinary_services::OrdinaryService;
use service_events::ServiceEvents;
use ui_automation::Automation;

type Result<T> = std::result::Result<T, CallbackFailure>;
const UNDEFINED_WINDOW_ID: i32 = -1;
const PIP_REPLACER_WINDOW_ID: i32 = -3;
const WINDOW_STATE_CHANGED: i32 = 0x0000_0020;
const WINDOW_CONTENT_CHANGED: i32 = 0x0000_0800;
const WINDOWS_CHANGED: i32 = 0x0040_0000;
const ACCESSIBILITY_FOCUSED: i32 = 0x0000_8000;
const ACCESSIBILITY_FOCUS_CLEARED: i32 = 0x0001_0000;
const HOVER_ENTER: i32 = 0x0000_0080;
const KEEP_SOURCE: i32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004 | 0x0000_0008 | 0x0000_0010
    | WINDOW_STATE_CHANGED | HOVER_ENTER | 0x0000_0100 | WINDOW_CONTENT_CHANGED | 0x0000_1000
    | 0x0000_2000 | ACCESSIBILITY_FOCUSED | ACCESSIBILITY_FOCUS_CLEARED | 0x0002_0000
    | WINDOWS_CHANGED | 0x0400_0000;
const ACTION_ACCESSIBILITY_FOCUS: i32 = 0x40;
const WINDOW_STATE_CHANGED_TIMEOUT_MS: u64 = 500;
static INTERACTION_DESCRIPTOR: LazyLock<Vec<u16>> = LazyLock::new(||
    "android.view.accessibility.IAccessibilityInteractionConnection".encode_utf16().collect());
static CLIENT_DESCRIPTOR: LazyLock<Vec<u16>> = LazyLock::new(||
    "android.view.accessibility.IAccessibilityManagerClient".encode_utf16().collect());
pub(crate) const LOCAL_SERVICE: &str = "com.android.server.AccessibilityManagerInternal";

pub(crate) enum ImeCommand {
    Bind,
    Unbind,
    Start { connection: Option<SpIBinder>, editor: Option<Arc<EditorInfo>>, restarting: bool },
    CreateSessions(Vec<i32>),
    SetSessionsEnabled { sessions: Vec<(i32, Option<SpIBinder>)>, enabled: bool },
}

#[derive(Default)]
struct ImeState {
    input_bound: bool,
    session_requested: bool,
    connection: Option<SpIBinder>,
    editor: Option<Arc<EditorInfo>>,
    restarting: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ClientAppearance {
    pub(super) focus_width: i32,
    pub(super) focus_color: i32,
}

struct Client {
    packages: Vec<Vec<u16>>,
    last_relevant_event_types: AtomicI32,
}

struct UserState {
    clients: Arc<RemoteCallbackList>,
    connections: Vec<OrdinaryService>,
    enabled_services: Vec<ComponentName>,
    installed_services: Vec<Arc<InstalledAccessibilityService>>,
    touch_exploration: bool,
    high_text_contrast: bool,
    audio_description: bool,
    appearance: ClientAppearance,
    interactive_timeout: i32,
    non_interactive_timeout: i32,
}

impl UserState {
    fn new(appearance: ClientAppearance) -> Self {
        Self { clients: RemoteCallbackList::new(), connections: Vec::new(),
            enabled_services: Vec::new(), installed_services: Vec::new(),
            touch_exploration: false, high_text_contrast: false, audio_description: false,
            appearance, interactive_timeout: 0, non_interactive_timeout: 0 }
    }

    fn client_state(&self, automation: bool, trace_state: i32) -> i32 {
        let enabled = automation || self.connections.iter().any(OrdinaryService::is_handling_events);
        trace_state | i32::from(enabled)
            | if enabled && self.touch_exploration { 0x1a } else { 0 }
            | if self.high_text_contrast { 0x4 } else { 0 }
            | if self.audio_description { 0x1000 } else { 0 }
    }

    fn relevant_events(&self, automation: Option<&ServiceEvents>, packages: &[Vec<u16>]) -> i32 {
        self.bound_services().map(Arc::as_ref).chain(automation)
            .fold(0, |mask, service| mask | service.relevant_event_types(packages))
    }

    fn bound_services(&self) -> impl DoubleEndedIterator<Item = &Arc<ServiceEvents>> {
        self.connections.iter().filter_map(OrdinaryService::events)
    }
}

struct State {
    current_user: i32,
    users: BTreeMap<i32, UserState>,
    focus_defaults: ClientAppearance,
    automation: Option<Automation>,
    services_ready: bool,
    trace_state: i32,
    pending: BTreeMap<u64, AccessibilityEvent>,
    next_pending: u64,
    ime: ImeState,
}

impl State {
    fn automation_events(&self) -> Option<&Arc<ServiceEvents>> {
        self.automation.as_ref()?.events.as_ref()
    }

    fn suppress_services(&self) -> bool {
        self.automation.as_ref().is_some_and(Automation::suppresses_services)
    }

    fn user(&mut self, user: i32) -> &mut UserState {
        self.users.entry(user).or_insert_with(|| UserState::new(ClientAppearance {
            focus_width: self.focus_defaults.focus_width, focus_color: self.focus_defaults.focus_color,
        }))
    }
}

pub(crate) struct AccessibilityManagerService {
    monitor: Arc<Monitor>,
    security: Arc<AccessibilitySecurityPolicy>,
    windows: Arc<AccessibilityWindowManager>,
    wm: Arc<WindowManagerInternal>,
    context: NativeApplicationContext,
    thread: Arc<NativeSystemActivityThread>,
    settings: NativeSettingsIntClient,
    global_clients: Arc<RemoteCallbackList>,
    state: Mutex<State>,
    handler: TypedHandler<Message>,
}

enum Message {
    SendEvent(AccessibilityEvent, i32),
    PendingWindow(u64),
    ClearFocus { user: i32, window: i32 },
    UpdateClients { user: i32, state_changed: bool, timeout_changed: bool, appearance_changed: bool },
    Ime(ImeCommand),
    ConnectAutomation(i32),
    InitializeService { user: i32, id: i32 },
}

struct Owner(Weak<AccessibilityManagerService>);

impl TypedEventDispatcher<Message> for Owner {
    fn dispatch(&self, message: Message) {
        self.try_dispatch(message).expect("AccessibilityManagerService MainHandler dispatch");
    }

    fn try_dispatch(&self, message: Message) -> Result<()> {
        self.0.upgrade().map_or(Ok(()), |service| service.run(message))
    }
}

impl AccessibilityWindowEvents for Owner {
    fn current_user_locked(&self) -> i32 {
        // A callback only reaches this method while its real service root is alive.
        self.0.upgrade().expect("AccessibilityManagerService window event owner").state.lock().current_user
    }

    fn send_windows_changed_locked(&self, change: WindowChange) -> Result<()> {
        let Some(service) = self.0.upgrade() else { return Ok(()); };
        service.send_windows_changed_locked(change)
    }

    fn post_clear_accessibility_focus_locked(&self, user: i32, window: i32) -> Result<()> {
        self.0.upgrade().map_or(Ok(()), |service| service.post(Message::ClearFocus { user, window }, 0))
    }
}

impl AccessibilityManagerService {
    pub(super) fn new(wm: Arc<WindowManagerInternal>, context: NativeApplicationContext,
        thread: Arc<NativeSystemActivityThread>, settings: NativeSettingsIntClient,
        main: &Handler, security: Arc<AccessibilitySecurityPolicy>,
        focus_defaults: ClientAppearance) -> Arc<Self> {
        let monitor = Arc::new(Monitor::new());
        Arc::new_cyclic(|owner| {
            let owner = Arc::new(Owner(owner.clone()));
            let windows = AccessibilityWindowManager::new(monitor.clone(), wm.clone(), security.clone(), owner.clone());
            Self { monitor, security, windows, wm, context, thread, settings,
                global_clients: RemoteCallbackList::new(),
                handler: main.create_handler(false, false).typed(owner),
                state: Mutex::new(State { current_user: 0, users: BTreeMap::new(), automation: None, services_ready: false,
                    trace_state: 0, focus_defaults, pending: BTreeMap::new(), next_pending: 0,
                    ime: ImeState::default() }) }
        })
    }

    pub(super) fn create_binder(self: &Arc<Self>) -> SpIBinder {
        Binder::new(manager_binder::ManagerBinder(self.clone())).as_binder()
    }

    pub(super) fn publish_local_service(self: &Arc<Self>) -> Result<()> {
        if native_framework::native_local_services::add_typed_service(LOCAL_SERVICE, self.clone()) == 0 {
            Ok(())
        } else {
            Err(native_throwable_sdk::illegal_state_message(Some(
                &"Overriding service registration".encode_utf16().collect::<Vec<_>>())))
        }
    }

    pub(super) fn current_user(&self) -> i32 { self.state.lock().current_user }

    pub(crate) fn attach_device_policy(owner: Arc<crate::native_device_policy_service::NativeDevicePolicySystemServerComposition>) {
        if let Some(service) = native_framework::native_local_services::get_typed_service(LOCAL_SERVICE)
            .and_then(|service| service.downcast::<Self>().ok()) {
            service.security.attach_device_policy(owner);
        }
    }

    pub(super) fn profile_parent(&self, user: i32) -> i32 {
        self.security.user_profile_parent(user)
    }

    pub(super) fn refresh_settings(self: &Arc<Self>, user: i32, enabled_services: Option<&str>,
        touch_exploration: bool, high_text_contrast: bool, audio_description: bool,
        interactive_timeout: i32, non_interactive_timeout: i32,
    ) -> Result<()> {
        let _monitor = self.monitor.enter();
        let (state_changed, timeout_changed) = {
            let mut state = self.state.lock();
            if user != state.current_user { return Ok(()); }
            let automation = state.automation.is_some();
            let trace = state.trace_state;
            let entry = state.user(user);
            let previous = entry.client_state(automation, trace);
            let timeout_changed = (interactive_timeout, non_interactive_timeout)
                != (entry.interactive_timeout, entry.non_interactive_timeout);
            let mut selected = Vec::new();
            for component in enabled_services.into_iter().flat_map(|value| value.split(':'))
                .filter_map(ComponentName::unflatten) {
                if !selected.contains(&component) { selected.push(component); }
            }
            entry.enabled_services = selected;
            entry.touch_exploration = touch_exploration;
            entry.high_text_contrast = high_text_contrast;
            entry.audio_description = audio_description;
            entry.interactive_timeout = interactive_timeout;
            entry.non_interactive_timeout = non_interactive_timeout;
            (previous != entry.client_state(automation, trace), timeout_changed)
        };
        let bindings_changed = self.reconcile_service_bindings(user)?;
        if bindings_changed { self.service_connections_changed(user)?; }
        let state_changed = state_changed && !bindings_changed;
        if state_changed || timeout_changed {
            self.post(Message::UpdateClients { user, state_changed, timeout_changed, appearance_changed: false }, 0)?;
        }
        Ok(())
    }

    pub(super) fn switch_user(&self, user: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        if self.current_user() == user { return Ok(()); }
        for display in self.windows.tracked_display_ids_locked(false, true) { self.windows.stop_tracking_windows(display)?; }
        let retired = {
            let mut state = self.state.lock();
            let old_user = state.current_user;
            state.current_user = user;
            let entry = state.user(old_user);
            std::mem::take(&mut entry.connections)
        };
        self.release_bindings(retired)?;
        self.update_window_tracking_locked()?;
        self.post(Message::UpdateClients { user, state_changed: true,
            timeout_changed: true, appearance_changed: true }, 0)
    }

    pub(super) fn remove_user(&self, user: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let retired = self.state.lock().users.remove(&user);
        if let Some(entry) = retired {
            entry.clients.kill().map_err(status_to_callback_failure)?;
            self.release_bindings(entry.connections)?;
        }
        Ok(())
    }

    pub(crate) fn schedule_ime(&self, command: ImeCommand) -> Result<()> {
        self.post(Message::Ime(command), 0)
    }

    fn dump(&self, mut output: &std::fs::File) -> std::io::Result<()> {
        use std::io::Write;
        let caller = Caller::capture();
        if let Err(error) = self.security.enforce_calling_permission(caller, "android.permission.DUMP", "dump") {
            return writeln!(output, "Permission Denial: {error}");
        }
        let _monitor = self.monitor.enter();
        let (current, clients, bound, enabled, installed, ime_bound, ime_requested, timeout) = {
            let mut state = self.state.lock();
            let current = state.current_user;
            let (ime_bound, ime_requested) = (state.ime.input_bound, state.ime.session_requested);
            let user = state.user(current);
            (current, user.clients.clone(), user.bound_services().count(), user.enabled_services.len(), user.installed_services.clone(),
                ime_bound, ime_requested, (user.interactive_timeout, user.non_interactive_timeout))
        };
        writeln!(output, "ACCESSIBILITY MANAGER (dumpsys accessibility)")?;
        writeln!(output, "Current user: {current}")?;
        writeln!(output, "Bound services: {bound}")?;
        writeln!(output, "Enabled components in Settings: {enabled}")?;
        writeln!(output, "Installed accessibility services: {}", installed.len())?;
        for service in installed {
            write!(output, "  {} uid={} ", service.component.flatten_to_short_string(), service.resolve.service.uid)?;
            service.config.dump_manifest_config(&mut output)?;
        }
        writeln!(output, "Input bound: {ime_bound}, session requested: {ime_requested}")?;
        writeln!(output, "Recommended timeouts (interactive, non-interactive): {timeout:?}")?;
        writeln!(output, "Global clients: {}", self.global_clients.registered_callback_count())?;
        writeln!(output, "Current user clients: {}", clients.registered_callback_count())?;
        let displays = self.windows.tracked_display_ids_locked(true, true);
        writeln!(output, "Tracked displays: {displays:?}")
    }

    fn add_client(&self, client: Option<SpIBinder>, requested: i32) -> Result<i64> {
        let _monitor = self.monitor.enter();
        let caller = Caller::capture();
        let current = self.state.lock().current_user;
        let user = self.security.resolve_calling_user_locked(caller, requested, current)?;
        let packages = self.security.packages_for_client(caller)?;
        let (list, flags, relevant) = {
            let mut state = self.state.lock();
            let automation = state.automation_events().cloned();
            let automation_running = state.automation.is_some();
            let suppress = state.suppress_services();
            let trace_state = state.trace_state;
            let user_state = state.user(user);
            let callbacks = if caller.interacts_across_users(requested) { &self.global_clients } else { &user_state.clients };
            let relevant = if suppress {
                automation.as_ref().map_or(0, |service| service.relevant_event_types(&packages))
            } else {
                user_state.relevant_events(automation.as_deref(), &packages)
            };
            (callbacks.clone(), if user == current { user_state.client_state(automation_running, trace_state) }
                else { 0 }, relevant)
        };
        let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        list.register_with_cookie(client, Some(Arc::new(Client { packages,
            last_relevant_event_types: AtomicI32::new(relevant) })))
            .map_err(status_to_callback_failure)?;
        Ok(int_pair(flags, relevant))
    }

    fn remove_client(&self, client: Option<&SpIBinder>, requested: i32) -> Result<bool> {
        let _monitor = self.monitor.enter();
        let caller = Caller::capture();
        let current = self.state.lock().current_user;
        let user = self.security.resolve_calling_user_locked(caller, requested, current)?;
        let callbacks = self.state.lock().user(user).clients.clone();
        let list = if caller.interacts_across_users(requested) { &self.global_clients } else { &callbacks };
        let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        list.unregister(client).map_err(status_to_callback_failure)
    }

    fn recommended_timeout(&self) -> i64 {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock();
        let current = state.current_user;
        let user = state.user(current);
        int_pair(user.interactive_timeout, user.non_interactive_timeout)
    }

    fn focus_appearance(&self) -> ClientAppearance {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock();
        let current = state.current_user;
        let appearance = &state.user(current).appearance;
        ClientAppearance { focus_width: appearance.focus_width, focus_color: appearance.focus_color }
    }

    fn window_token(&self, id: i32, requested: i32) -> Result<Option<SpIBinder>> {
        let caller = Caller::capture();
        self.security.enforce_calling_permission(caller, "android.permission.RETRIEVE_WINDOW_TOKEN", "getWindowToken")?;
        let _monitor = self.monitor.enter();
        let current = self.state.lock().current_user;
        let user = self.security.resolve_calling_user_locked(caller, requested, current)?;
        if current != user { return Ok(None); }
        Ok(self.windows.reported_window_id_locked(user, id)
            .and_then(|id| self.windows.token_locked(requested, id)))
    }

    fn window_id(&self, token: Option<&SpIBinder>) -> Result<i32> {
        let _monitor = self.monitor.enter();
        if !Caller::capture().is_system_app_id() {
            return Err(native_throwable_sdk::security_message(Some(
                &"Only SYSTEM can call getAccessibilityWindowId".encode_utf16().collect::<Vec<_>>())));
        }
        let current = self.state.lock().current_user;
        Ok(token.and_then(|token| self.windows.find_window_id_locked(current, token))
            .unwrap_or(UNDEFINED_WINDOW_ID))
    }

    fn interrupt(&self, requested: i32) -> Result<()> {
        let services = {
            let _monitor = self.monitor.enter();
            let caller = Caller::capture();
            let current = self.state.lock().current_user;
            let user = self.security.resolve_calling_user_locked(caller, requested, current)?;
            if current != user { return Ok(()); }
            self.state.lock().user(current).bound_services().cloned().collect::<Vec<_>>()
        };
        for service in services { service.interrupt()?; }
        Ok(())
    }

    fn can_dispatch(&self, caller: Caller, user: i32, event: &AccessibilityEvent) -> Result<bool> {
        match event.event_type() {
            WINDOW_STATE_CHANGED | WINDOWS_CHANGED | 0x40 | 0x4000 | HOVER_ENTER | 0x100
            | 0x200 | 0x400 | 0x40000 | 0x80000 | 0x100000 | 0x200000 | 0x1000000 => return Ok(true),
            _ => {}
        }
        self.can_retrieve_window(caller, user, event.window_id())
    }

    fn can_retrieve_window(&self, caller: Caller, user: i32, id: i32) -> Result<bool> {
        if caller.is_system() { return Ok(true); }
        if caller.is_shell() {
            let _identity = BinderCallingIdentity::clear();
            let Some(owner_user) = self.windows.owner_user_id_locked(user, id)? else { return Ok(false); };
            if self.security.shell_has_debugging_restriction(owner_user) { return Ok(false); }
        }
        let parent = self.windows.resolve_parent_window_id_locked(user, id);
        Ok(parent == self.windows.active_window_id(user)? || self.windows.reported_window_id_locked(user, id).is_some())
    }

    fn send_event(&self, mut event: AccessibilityEvent, requested: i32) -> Result<()> {
        let resolved_user = {
            let _monitor = self.monitor.enter();
            if event.window_id() == PIP_REPLACER_WINDOW_ID {
                if let Some(window) = self.windows.picture_in_picture_window_locked() { event.set_window_id(window); }
            }
            let caller = Caller::capture();
            let current = self.state.lock().current_user;
            let user = self.security.resolve_calling_user_locked(caller, requested, current)?;
            let package = self.security.resolve_valid_reported_package_locked(event.reported_package()?, caller, user)?;
            if event.is_sealed() {
                let message = "Cannot perform this action on a sealed instance.".encode_utf16().collect::<Vec<_>>();
                return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
            }
            event.set_reported_package(package);
            if current != user || !self.can_dispatch(caller, user, &event)? { return Ok(()); }
            let focus_event = match event.event_type() {
                WINDOW_STATE_CHANGED => Some(WindowFocusEvent::WindowStateChanged),
                HOVER_ENTER => Some(WindowFocusEvent::HoverEnter),
                ACCESSIBILITY_FOCUSED => Some(WindowFocusEvent::AccessibilityFocused { node: event.source_node_id() }),
                ACCESSIBILITY_FOCUS_CLEARED => Some(WindowFocusEvent::AccessibilityFocusCleared {
                    node: event.source_node_id(), moves_focus: event.action() == ACTION_ACCESSIBILITY_FOCUS }),
                _ => None,
            };
            if let Some(focus) = focus_event { self.windows.update_window_focus(user, event.window_id(), focus)?; }
            if event.event_type() & KEEP_SOURCE == 0 { event.clear_source(); }
            user
        };
        let recompute = {
            let _monitor = self.monitor.enter();
            if event.window_id() != UNDEFINED_WINDOW_ID && event.display_id() == -1 {
                event.set_display_id(self.windows.display_id_for_id_locked(resolved_user, event.window_id())?);
            }
            event.event_type() == WINDOW_STATE_CHANGED && event.display_id() != -1
                && self.windows.display_is_tracked_locked(event.display_id())
        };
        if recompute { self.wm.compute_windows_for_accessibility(event.display_id())?; }
        let _monitor = self.monitor.enter();
        if recompute && self.windows.reported_window_id_locked(resolved_user, event.window_id()).is_none() {
            let id = {
                let mut state = self.state.lock();
                let id = state.next_pending;
                state.next_pending += 1;
                state.pending.insert(id, event);
                id
            };
            let result = self.post(Message::PendingWindow(id), WINDOW_STATE_CHANGED_TIMEOUT_MS);
            if result.is_err() { self.state.lock().pending.remove(&id); }
            return result;
        }
        self.dispatch_event_locked(&event)
    }

    fn post(&self, event: Message, delay: u64) -> Result<()> {
        self.handler.send_delayed(event, delay, MessageOptions::default()).map_err(CallbackFailure::new)
    }

    fn dispatch_event_locked(&self, event: &AccessibilityEvent) -> Result<()> {
        let (services, automation) = {
            let mut state = self.state.lock();
            let current = state.current_user;
            let services = if state.suppress_services() { Vec::new() }
                else { state.user(current).bound_services().cloned().collect::<Vec<_>>() };
            (services, state.automation_events().cloned())
        };
        for default in [false, true] {
            for service in services.iter().filter(|service| service.is_default() == default) {
                service.enqueue(event)?;
            }
        }
        if let Some(automation) = automation { automation.enqueue(event)?; }
        Ok(())
    }

    fn send_windows_changed_locked(&self, change: WindowChange) -> Result<()> {
        if change.changes == 1 { // WINDOWS_CHANGE_ADDED
            let pending = self.state.lock().pending.iter().rev().filter_map(|(&id, event)|
                (event.window_id() == change.window).then_some(id)).collect::<Vec<_>>();
            for id in pending {
                let event = self.state.lock().pending.remove(&id);
                if let Some(event) = event { self.dispatch_event_locked(&event)?; }
            }
        }
        let mut event = AccessibilityEvent::windows_changed(change.display, change.window, change.changes);
        event.set_event_time(uptime_millis());
        let user = self.state.lock().current_user;
        self.post(Message::SendEvent(event, user), 0)
    }

    fn run(self: &Arc<Self>, message: Message) -> Result<()> {
        match message {
            Message::SendEvent(event, user) => self.send_event(event, user),
            Message::PendingWindow(id) => {
                let _monitor = self.monitor.enter();
                let event = self.state.lock().pending.remove(&id);
                if let Some(event) = event { self.dispatch_event_locked(&event)?; }
                Ok(())
            }
            Message::ClearFocus { user, window } => {
                let connection = {
                    let _monitor = self.monitor.enter();
                    self.windows.connection_locked(user, window)
                };
                let Some(connection) = connection else { return Ok(()); };
                let result = proxy::transact_with_descriptor_typed(&connection.remote, &INTERACTION_DESCRIPTOR,
                    FIRST_CALL_TRANSACTION + 6, FLAG_ONEWAY, false, |_| Ok(()));
                match result {
                    Err(error) if is_remote_aidl_exception_status(&error) => {
                        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                            "AccessibilityWindowManager", &error.to_string());
                        Ok(())
                    }
                    result => result.map(|_| ()).map_err(status_to_callback_failure),
                }
            }
            Message::UpdateClients { user, state_changed, timeout_changed, appearance_changed } =>
                self.update_clients(user, state_changed, timeout_changed, appearance_changed),
            Message::Ime(command) => self.run_ime(command),
            Message::ConnectAutomation(id) => self.connect_automation(id),
            Message::InitializeService { user, id } => self.initialize_service(user, id),
        }
    }

    fn run_ime(&self, command: ImeCommand) -> Result<()> {
        let _monitor = self.monitor.enter();
        let services = {
            let mut state = self.state.lock();
            match &command {
                ImeCommand::Bind => state.ime.input_bound = true,
                ImeCommand::Unbind => state.ime.input_bound = false,
                ImeCommand::Start { connection, editor, restarting } => {
                    state.ime.connection = connection.clone();
                    state.ime.editor = editor.clone();
                    state.ime.restarting = *restarting;
                }
                ImeCommand::CreateSessions(_) => state.ime.session_requested = true,
                ImeCommand::SetSessionsEnabled { .. } => {}
            }
            let user = state.current_user;
            state.user(user).bound_services().cloned().collect::<Vec<_>>()
        };
        for service in services.iter().rev() { service.schedule_ime(&command)?; }
        Ok(())
    }

    fn set_window_tracking_locked(&self, observe: bool, valid_displays: &[i32]) -> Result<()> {
        let obsolete = self.windows.tracked_display_ids_locked(false, true);
        for display in obsolete {
            if !observe || !valid_displays.contains(&display) { self.windows.stop_tracking_windows(display)?; }
        }
        if observe {
            for &display in valid_displays { self.windows.start_tracking_windows(display, false)?; }
        }
        Ok(())
    }

    fn update_clients(&self, user: i32, state_changed: bool, timeout_changed: bool, appearance_changed: bool)
        -> Result<()> {
        let (clients, flags, timeout, appearance, services, automation) = {
            let _monitor = self.monitor.enter();
            let mut state = self.state.lock();
            if state.current_user != user { return Ok(()); }
            let automation = state.automation_events().cloned();
            let automation_running = state.automation.is_some();
            let suppress = state.suppress_services();
            let trace = state.trace_state;
            let user = state.user(user);
            (user.clients.clone(), user.client_state(automation_running, trace),
                int_pair(user.interactive_timeout, user.non_interactive_timeout), user.appearance,
                if suppress { Vec::new() } else { user.bound_services().cloned().collect::<Vec<_>>() }, automation)
        };
        for list in [&self.global_clients, &clients] {
            let snapshot = list.begin_broadcast_typed().map_err(CallbackFailure::new)?;
            for (index, target) in snapshot.callbacks().iter().enumerate() {
                let client = snapshot.cookie(index).and_then(|cookie| cookie.downcast_ref::<Client>())
                    .expect("AccessibilityManagerService RemoteCallbackList cookie");
                if state_changed { send_client(target, 0, |mut parcel| parcel.write(&flags).map_err(Into::into))?; }
                if timeout_changed { send_client(target, 1, |mut parcel| parcel.write(&timeout).map_err(Into::into))?; }
                let relevant = services.iter().map(Arc::as_ref).chain(automation.as_deref())
                    .fold(0, |mask, service| mask | service.relevant_event_types(&client.packages));
                if client.last_relevant_event_types.swap(relevant, Ordering::Relaxed) != relevant {
                    send_client(target, 2, |mut parcel| parcel.write(&relevant).map_err(Into::into))?;
                }
                if appearance_changed {
                    send_client(target, 3, |mut parcel| {
                        parcel.write(&appearance.focus_width)?;
                        parcel.write(&appearance.focus_color).map_err(Into::into)
                    })?;
                }
            }
        }
        Ok(())
    }
}

fn send_client<F>(client: &SpIBinder, offset: u32, arguments: F) -> Result<()>
where F: FnOnce(binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()> {
    match proxy::transact_with_descriptor_typed(client, &CLIENT_DESCRIPTOR, FIRST_CALL_TRANSACTION + offset,
        FLAG_ONEWAY, false, arguments) {
        Err(error) if is_remote_aidl_exception_status(&error) => Ok(()),
        result => result.map(|_| ()).map_err(status_to_callback_failure),
    }
}

fn int_pair(first: i32, second: i32) -> i64 {
    (i64::from(first) << 32) | i64::from(second as u32)
}
