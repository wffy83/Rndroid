// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The event path of the original bound accessibility service connection.
use super::{ImeCommand, Result, WINDOW_CONTENT_CHANGED, WINDOW_STATE_CHANGED};
use binder::{SpIBinder, Status};
use binder::binder_impl::{FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_framework::{
    native_accessibility_manager::AccessibilityEvent,
    native_binder_death::{failure::status_to_callback_failure, is_remote_aidl_exception_status, proxy},
    native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler},
    native_editor_info::EditorInfo,
};
use native_monitor_client::Monitor;
use parking_lot::Mutex;
use std::{collections::BTreeMap, sync::{Arc, LazyLock, Weak}};

static DESCRIPTOR: LazyLock<Vec<u16>> = LazyLock::new(||
    "android.accessibilityservice.IAccessibilityServiceClient".encode_utf16().collect());
const CACHE_CRITICAL_EVENTS: i32 = 0x0000_0001 | 0x0000_0004 | 0x0000_0008 | 0x0000_0010
    | WINDOW_STATE_CHANGED | WINDOW_CONTENT_CHANGED | 0x0000_1000 | 0x0000_2000
    | 0x0000_8000 | 0x0001_0000 | 0x0040_0000;

/// AppOps check on the admitted service's actual ResolveInfo/attribution.
pub(in crate::native_accessibility_service) type CheckAccess = Arc<dyn Fn() -> Result<bool> + Send + Sync>;
/// Original AccessibilityCallback constructor supplied when the service is admitted with IME APIs.
pub(in crate::native_accessibility_service) type ImeSessionCallback = Arc<dyn Fn() -> Result<SpIBinder> + Send + Sync>;

pub(in crate::native_accessibility_service) struct EventConfig {
    pub(in crate::native_accessibility_service) event_types: i32,
    pub(in crate::native_accessibility_service) package_names: Vec<Vec<u16>>,
    pub(in crate::native_accessibility_service) timeout: u64,
    pub(in crate::native_accessibility_service) is_tool: bool,
    pub(in crate::native_accessibility_service) include_not_important: bool,
    pub(in crate::native_accessibility_service) uses_cache: bool,
    pub(in crate::native_accessibility_service) can_retrieve: bool,
    pub(in crate::native_accessibility_service) retrieve_interactive_windows: bool,
    pub(in crate::native_accessibility_service) default_service: bool,
    pub(in crate::native_accessibility_service) ime_session_callback: Option<ImeSessionCallback>,
}

struct State {
    client: Option<SpIBinder>,
    config: EventConfig,
    pending: BTreeMap<i32, AccessibilityEvent>,
}

pub(in crate::native_accessibility_service) struct ServiceEvents {
    id: i32,
    monitor: Arc<Monitor>,
    state: Mutex<State>,
    check_access: CheckAccess,
    handler: TypedHandler<Delivery>,
    invocation: TypedHandler<ImeInvocation>,
}

enum Delivery {
    Immediate { event: AccessibilityEvent, wants_event: bool },
    Pending { event_type: i32, wants_event: bool },
}
struct Dispatch(Weak<ServiceEvents>);
enum ImeInvocation {
    Create(SpIBinder),
    Enable { session: SpIBinder, enabled: bool },
    Bind,
    Unbind,
    Start { connection: Option<SpIBinder>, editor: Option<Arc<EditorInfo>>, restarting: bool },
}
impl TypedEventDispatcher<Delivery> for Dispatch {
    fn dispatch(&self, event: Delivery) {
        self.try_dispatch(event).expect("AccessibilityService event dispatch");
    }

    fn try_dispatch(&self, event: Delivery) -> Result<()> {
        if let Some(connection) = self.0.upgrade() { connection.deliver(event)?; }
        Ok(())
    }
}

impl TypedEventDispatcher<ImeInvocation> for Dispatch {
    fn dispatch(&self, command: ImeInvocation) {
        self.try_dispatch(command).expect("AccessibilityService IME invocation");
    }
    fn try_dispatch(&self, command: ImeInvocation) -> Result<()> {
        self.0.upgrade().map_or(Ok(()), |owner| owner.invoke_ime(command))
    }
}

impl ServiceEvents {
    pub(in crate::native_accessibility_service) fn new(id: i32, monitor: Arc<Monitor>, main: &Handler,
        client: SpIBinder, config: EventConfig, check_access: CheckAccess) -> Arc<Self> {
        Arc::new_cyclic(|owner| Self { id, monitor, check_access,
            state: Mutex::new(State { client: Some(client), config, pending: BTreeMap::new() }),
            handler: main.create_handler(false, false).typed(Arc::new(Dispatch(owner.clone()))),
            invocation: main.create_handler(false, false).typed(Arc::new(Dispatch(owner.clone()))),
        })
    }

    pub(in crate::native_accessibility_service) fn update_config(&self, config: EventConfig) {
        let _guard = self.monitor.enter();
        self.state.lock().config = config;
    }

    pub(in crate::native_accessibility_service) fn disconnect(&self) -> Result<()> {
        let _guard = self.monitor.enter();
        let (client, pending) = {
            let mut state = self.state.lock();
            (state.client.take(), std::mem::take(&mut state.pending))
        };
        self.handler.handler().remove_callbacks_and_messages(None).map_err(CallbackFailure::new)?;
        self.invocation.handler().remove_callbacks_and_messages(None).map_err(CallbackFailure::new)?;
        drop((client, pending));
        Ok(())
    }

    pub(super) fn is_default(&self) -> bool { self.state.lock().config.default_service }

    pub(super) fn observes_windows(&self) -> bool {
        let state = self.state.lock();
        state.client.is_some() && state.config.can_retrieve && state.config.retrieve_interactive_windows
    }

    pub(super) fn relevant_event_types(&self, packages: &[Vec<u16>]) -> i32 {
        let state = self.state.lock();
        let config = &state.config;
        if state.client.is_none() || (!config.package_names.is_empty()
            && !packages.iter().any(|name| config.package_names.contains(name))) {
            return 0;
        }
        config.event_types | if config.uses_cache { CACHE_CRITICAL_EVENTS } else { WINDOW_STATE_CHANGED }
    }

    pub(super) fn enqueue(&self, event: &AccessibilityEvent) -> Result<()> {
        let _guard = self.monitor.enter();
        let kind = event.event_type();
        let package = event.reported_package()?;
        let (wants_event, required_for_cache, timeout) = {
            let state = self.state.lock();
            let config = &state.config;
            if state.client.is_none() { return Ok(()); }
            let wants = config.event_types != 0 && config.event_types & kind == kind
                && (event.window_id() == -1 || event.is_important() || config.include_not_important)
                && (!event.is_data_sensitive() || config.is_tool)
                && (config.package_names.is_empty() || package.as_ref()
                    .is_some_and(|package| config.package_names.contains(package)));
            (wants, config.uses_cache && CACHE_CRITICAL_EVENTS & kind != 0, config.timeout)
        };
        if !(wants_event || required_for_cache) || !(self.check_access)()? { return Ok(()); }
        let coalesced = timeout > 0 && kind != WINDOW_CONTENT_CHANGED;
        let delivery = if coalesced {
            let previous = self.state.lock().pending.insert(kind, event.clone());
            if previous.is_some() { self.handler.handler().remove_messages(kind); }
            Delivery::Pending { event_type: kind, wants_event }
        } else { Delivery::Immediate { event: event.clone(), wants_event } };
        let result = self.handler.send_delayed(delivery, timeout,
            MessageOptions { what: kind, ..MessageOptions::default() });
        if result.is_err() && coalesced { self.state.lock().pending.remove(&kind); }
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn deliver(&self, delivery: Delivery) -> Result<()> {
        let (target, event, wants_event) = {
            let _guard = self.monitor.enter();
            let mut state = self.state.lock();
            let Some(target) = state.client.clone() else { return Ok(()); };
            let (mut event, wants_event) = match delivery {
                Delivery::Immediate { event, wants_event } => (event, wants_event),
                Delivery::Pending { event_type, wants_event } => {
                    let Some(event) = state.pending.remove(&event_type) else { return Ok(()); };
                    (event, wants_event)
                }
            };
            event.seal_for_service(state.config.can_retrieve.then_some(self.id));
            (target, event, wants_event)
        };
        let result = proxy::transact_with_descriptor_typed(&target, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 1, FLAG_ONEWAY, false, |mut data| {
                data.write(&1_i32)?;
                event.write_to_parcel(&mut data, 0)
                    .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                data.write(&i32::from(wants_event)).map_err(Status::from)
            });
        ignore_remote(result.map(|_| ()))
    }

    pub(super) fn interrupt(&self) -> Result<()> {
        let target = self.state.lock().client.clone();
        if let Some(target) = target {
            ignore_remote(proxy::transact_with_descriptor_typed(&target, &DESCRIPTOR,
                FIRST_CALL_TRANSACTION + 2, FLAG_ONEWAY, false, |_| Ok(())).map(|_| ()))?;
        }
        Ok(())
    }

    pub(super) fn schedule_ime(&self, command: &ImeCommand) -> Result<()> {
        let callback = self.state.lock().config.ime_session_callback.clone();
        let Some(callback) = callback else { return Ok(()); };
        let invocation = match command {
            ImeCommand::Bind => ImeInvocation::Bind,
            ImeCommand::Unbind => ImeInvocation::Unbind,
            ImeCommand::Start { connection, editor, restarting } => ImeInvocation::Start {
                connection: connection.clone(), editor: editor.clone(), restarting: *restarting },
            ImeCommand::CreateSessions(ignore) => {
                if ignore.contains(&self.id) { return Ok(()); }
                ImeInvocation::Create(callback()?)
            }
            ImeCommand::SetSessionsEnabled { sessions, enabled } => {
                let Some(session) = sessions.iter().find(|(id, _)| *id == self.id)
                    .and_then(|(_, session)| session.clone()) else { return Ok(()); };
                ImeInvocation::Enable { session, enabled: *enabled }
            }
        };
        match self.invocation.send(invocation, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn invoke_ime(&self, command: ImeInvocation) -> Result<()> {
        let target = {
            let _monitor = self.monitor.enter();
            self.state.lock().client.clone()
        };
        let Some(target) = target else { return Ok(()); };
        let offset = match &command {
            ImeInvocation::Create(_) => 16,
            ImeInvocation::Enable { .. } => 17,
            ImeInvocation::Bind => 18,
            ImeInvocation::Unbind => 19,
            ImeInvocation::Start { .. } => 20,
        };
        let response = proxy::transact_with_descriptor_typed(&target, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + offset, FLAG_ONEWAY, false, |mut data| match command {
                ImeInvocation::Create(callback) => proxy::write_strong_binder(&mut data, Some(&callback)),
                ImeInvocation::Enable { session, enabled } => {
                    proxy::write_strong_binder(&mut data, Some(&session))?;
                    data.write(&i32::from(enabled)).map_err(Status::from)
                }
                ImeInvocation::Bind | ImeInvocation::Unbind => Ok(()),
                ImeInvocation::Start { connection, editor, restarting } => {
                    proxy::write_strong_binder(&mut data, connection.as_ref())?;
                    data.write(&i32::from(editor.is_some()))?;
                    if let Some(editor) = editor {
                        editor.write_to_parcel(&mut data, 0)
                            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                    }
                    data.write(&i32::from(restarting)).map_err(Status::from)
                }
            });
        ignore_remote(response.map(|_| ()))
    }
}

fn ignore_remote(result: binder::Result<()>) -> Result<()> {
    match result {
        Err(error) if is_remote_aidl_exception_status(&error) => {
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                "AccessibilityServiceConnection", &error.to_string());
            Ok(())
        }
        result => result.map_err(status_to_callback_failure),
    }
}
