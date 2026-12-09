// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DreamController's service binding, callbacks and timeouts on DreamManager's FgThread.

use super::{DreamManagerService, Result};
use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY},
    DeathRecipient, IBinder, SpIBinder};
use native_framework::native_activity_thread_runtime::{
    BindServiceRequest, NativeServiceConnection, NativeServiceConnectionCallbacks, SendBroadcastRequest,
};
use native_framework::native_broadcast_options::{BroadcastOptions, Snapshot};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPowerManager};
use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use native_framework::native_intent::{ComponentName, Intent};
use native_framework::native_log_output::{info, warning, SYSTEM};
use native_framework::native_power_manager_client::PowerWakeLock;
use native_utf16::EncodeUtf16 as _;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, Weak};

const TAG: &str = "DreamController";
const CONNECTION_TIMEOUT_MS: u64 = 5_000;
const FINISH_TIMEOUT_MS: u64 = 5_000;
const WAKE_LOCK_TIMEOUT_MS: u64 = 10_000;
const BIND_AUTO_CREATE: u64 = 0x0000_0001;
const BIND_FOREGROUND_SERVICE: u64 = 0x0400_0000;
const FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS: u32 = 0x0080_0000;
static GROUP: Lazy<(String, String)> =
    Lazy::new(|| (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string()));

pub(super) fn status(error: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(error)
}

type Action = Box<dyn FnOnce() -> std::result::Result<(), CallbackFailure> + Send>;
struct Dispatch;
impl TypedEventDispatcher<Action> for Dispatch {
    fn dispatch(&self, action: Action) { self.try_dispatch(action).expect("DreamController dispatch"); }
    fn try_dispatch(&self, action: Action) -> std::result::Result<(), CallbackFailure> { action() }
}

pub(super) struct DreamRequest {
    pub token: SpIBinder,
    pub name: ComponentName,
    pub user: i32,
    pub reason: String,
    pub wake_lock: Arc<PowerWakeLock>,
}

struct DreamConnection {
    manager: Weak<DreamManagerService>,
    token: SpIBinder,
}
impl NativeServiceConnectionCallbacks for DreamConnection {
    fn on_service_connected(&self, _name: &ComponentName, service: &SpIBinder)
        -> std::result::Result<(), String> {
        if let Some(manager) = self.manager.upgrade() {
            let service = service.clone();
            let token = self.token.clone();
            let next = manager.clone();
            manager.controller.post(0, None, move || next.controller.connected(&next, &token, service))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    fn on_service_disconnected(&self, _name: &ComponentName) -> std::result::Result<(), String> {
        if let Some(manager) = self.manager.upgrade() {
            let token = self.token.clone();
            let next = manager.clone();
            manager.controller.post(0, None, move || next.controller.disconnected(&next, &token, "service disconnected"))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    fn on_binding_died(&self, _name: &ComponentName) -> std::result::Result<(), String> { Ok(()) }
    fn on_null_binding(&self, _name: &ComponentName) -> std::result::Result<(), String> { Ok(()) }
}

struct DreamStarted {
    manager: Weak<DreamManagerService>,
    token: SpIBinder,
}
impl native_framework::OnResultListener for DreamStarted {
    fn on_result(&self, _result: Option<native_framework::native_bundle_object_client::Bundle>)
        -> std::result::Result<(), CallbackFailure> {
        if let Some(manager) = self.manager.upgrade() {
            let token = self.token.clone();
            let control = manager.clone();
            manager.controller.post(0, None, move || control.controller.complete_attachment(&control, &token))?;
        }
        Ok(())
    }
}

struct BoundDream {
    request: DreamRequest,
    connection: NativeServiceConnection,
    bound: bool,
    connected: bool,
    service: Option<SpIBinder>,
    death: Option<DeathRecipient>,
    wake_lock_held: bool,
    connection_timeout: CallbackToken,
    finish_timeout: CallbackToken,
    wake_lock_timeout: CallbackToken,
    started_elapsed: u64,
    wake_reason: Option<String>,
}

#[derive(Default)]
struct ControllerState {
    current: Option<BoundDream>,
    previous: Vec<BoundDream>,
    sent_started: bool,
}

pub(super) struct DreamController {
    context: NativeApplicationContext,
    pub(super) handler: Handler,
    pub(super) listener: Mutex<Weak<DreamManagerService>>,
    state: Mutex<ControllerState>,
    power_manager: Option<NativeContextPowerManager>,
    _activity_task_manager: native_framework::native_context_impl::NativeContextActivityTaskManager,
    started: Intent,
    stopped: Intent,
    dreaming_options: Snapshot,
    close_shade: Intent,
    close_shade_options: Snapshot,
    reset_timeout_on_unexpected_exit: bool,
}

impl DreamController {
    pub(super) fn new(context: NativeApplicationContext, handler: Handler) -> Result<Self> {
        let mut started = Intent::with_action("android.intent.action.DREAMING_STARTED");
        started.flags = 0x40000000 | 0x10000000;
        let mut stopped = Intent::with_action("android.intent.action.DREAMING_STOPPED");
        stopped.flags = started.flags;
        let mut options = BroadcastOptions::make_basic();
        options.set_delivery_group_policy(1).set_delivery_group_matching_key(&GROUP.0, &GROUP.1)
            .set_deferral_policy(2);
        let dreaming_options = options.snapshot()?;
        let activity_task_manager = context.activity_task_manager()?;
        let power_manager = context.power_manager()?;
        let mut close_shade = Intent::with_action("android.intent.action.CLOSE_SYSTEM_DIALOGS");
        close_shade.flags = 0x10000000;
        close_shade.extra_reason = Some(Some("dream".to_owned()));
        let mut options = BroadcastOptions::make_basic();
        options.set_delivery_group_policy(1)
            .set_delivery_group_matching_key("android.intent.action.CLOSE_SYSTEM_DIALOGS", "dream")
            .set_deferral_policy(2);
        let close_shade_options = options.snapshot()?;
        let reset_timeout_on_unexpected_exit = context.context_boolean_classified(
            super::r::CONFIG_RESETSCREENTIMEOUTONUNEXPECTEDDREAMEXIT)?;
        Ok(Self { context, handler, listener: Mutex::new(Weak::new()),
            state: Mutex::new(ControllerState::default()), power_manager, _activity_task_manager: activity_task_manager, started, stopped,
            dreaming_options, close_shade, close_shade_options, reset_timeout_on_unexpected_exit })
    }

    pub(super) fn post(&self, delay: u64, token: Option<CallbackToken>,
        action: impl FnOnce() -> std::result::Result<(), CallbackFailure> + Send + 'static)
        -> std::result::Result<bool, CallbackFailure> {
        let queue = self.handler.typed(Arc::new(Dispatch));
        match queue.send_delayed(Box::new(action), delay, MessageOptions {
            callback_token: token, ..MessageOptions::default()
        }) {
            Ok(()) => Ok(true),
            Err(HandlerError::QueueClosed) => Ok(false),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn broadcast(&self, manager: &DreamManagerService, intent: &Intent, options: &Snapshot)
        -> std::result::Result<(), CallbackFailure> {
        self.context.content_resolver().map_err(|error| CallbackFailure::from_boxed(error.into()))?;
        manager.system_thread.send_broadcast(SendBroadcastRequest {
            calling_package: self.context.package_name(),
            calling_feature_id: self.context.attribution_tag().map(str::to_owned),
            intent: intent.clone(), owner_payload: Vec::new(), resolved_type: None,
            required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options: options.clone().into(),
            result_to: None, initial_result: Default::default(), ordered: false, sticky: false,
            user_id: -1, broadcast_allow_list: None, timeout_exempt: false, share_identity: false,
        }).map(|_| ()).map_err(CallbackFailure::new)
    }

    pub(super) fn start(&self, manager: &Arc<DreamManagerService>, request: DreamRequest)
        -> std::result::Result<(), CallbackFailure> {
        self.broadcast(manager, &self.close_shade, &self.close_shade_options)?;
        info(SYSTEM, TAG, &format!("Starting dream: name={}, userId={}, reason='{}'",
            request.name, request.user, request.reason));
        let token = request.token.clone();
        let connection = manager.system_thread.service_connection(Arc::new(DreamConnection {
            manager: Arc::downgrade(manager), token: token.clone(),
        }));
        let connection_timeout = CallbackToken::new();
        let wake_lock_timeout = CallbackToken::new();
        request.wake_lock.acquire().map_err(status)?;
        let name = request.name.clone();
        let user = request.user;
        let previous = super::lock(&self.state).current.replace(BoundDream {
            request, connection: connection.clone(), bound: false, connected: false,
            service: None, death: None, wake_lock_held: true, connection_timeout,
            finish_timeout: CallbackToken::new(), wake_lock_timeout,
            started_elapsed: native_framework::native_handler_runtime::elapsed_realtime_millis(),
            wake_reason: None,
        });
        if let Some(previous) = previous {
            if previous.request.name == name {
                self.retire(manager, previous, "restarting same dream")?;
            } else {
                super::lock(&self.state).previous.push(previous);
            }
        }
        let owner = manager.clone();
        let lock_token = token.clone();
        if !self.post(WAKE_LOCK_TIMEOUT_MS, Some(wake_lock_timeout), move ||
            owner.controller.release_wake_lock(&lock_token))? {
            self.stop(manager, true, "handler closed")?;
            return Ok(());
        }
        log_dozing_visibility(1)?;
        let mut intent = Intent::with_action("android.service.dreams.DreamService");
        intent.flags = FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS;
        intent.component = Some(name);
        let request = BindServiceRequest {
            intent, user_id: user, flags: BIND_AUTO_CREATE | BIND_FOREGROUND_SERVICE,
            instance_name: None,
        };
        match manager.system_thread.bind_service_from_context(&self.context, &connection, request) {
            Ok(true) => {
                if let Some(dream) = super::lock(&self.state).current.as_mut() { dream.bound = true; }
                let owner = manager.clone();
                self.post(CONNECTION_TIMEOUT_MS, Some(connection_timeout), move || {
                    let timed_out = super::lock(&owner.controller.state).current.as_ref()
                        .is_some_and(|dream| dream.request.token == token && dream.bound && !dream.connected);
                    if timed_out {
                        warning(SYSTEM, TAG, "Bound dream did not connect in the time allotted");
                        owner.controller.stop(&owner, true, "slow to connect")?;
                    }
                    Ok(())
                })?;
                Ok(())
            }
            Ok(false) => self.stop(manager, true, "bindService failed"),
            Err(error) if error.is_security() => {
                warning(SYSTEM, TAG, &format!("Unable to bind dream service: {error}"));
                self.stop(manager, true, "unable to bind service: SecExp.")
            }
            Err(error) => Err(error.into_callback_failure()),
        }
    }

    fn connected(&self, manager: &Arc<DreamManagerService>, token: &SpIBinder, mut service: SpIBinder)
        -> std::result::Result<(), CallbackFailure> {
        {
            let mut state = super::lock(&self.state);
            let Some(dream) = state.current.as_mut().filter(|dream| dream.request.token == *token) else {
                drop(state);
                return self.release_wake_lock(token);
            };
            dream.connected = true;
            if dream.service.is_some() { return Ok(()); }
        }
        let callback = native_framework::native_remote_callback::new_original(Arc::new(DreamStarted {
            manager: Arc::downgrade(manager), token: token.clone(),
        })).map_err(CallbackFailure::new)?;
        let death_manager = Arc::downgrade(manager);
        let death_token = token.clone();
        let mut death = DeathRecipient::new(move || {
            if let Some(owner) = death_manager.upgrade() {
                let token = death_token.clone();
                let next = owner.clone();
                if let Err(failure) = owner.controller.post(0, None, move ||
                    next.controller.disconnected(&next, &token, "binder died")) {
                    warning(SYSTEM, TAG, &failure.to_string());
                }
            }
        });
        if service.link_to_death(&mut death).is_err() {
            return self.stop(manager, true, "attach failed");
        }
        let callback = callback.as_binder();
        let attached = dream_transaction(&service, 0, |mut data| {
            data.write(token).map_err(CallbackFailure::new)?;
            data.write(&true).map_err(CallbackFailure::new)?;
            data.write(&false).map_err(CallbackFailure::new)?;
            data.write(&callback).map_err(CallbackFailure::new)
        })?;
        if !attached {
            let _ = service.unlink_to_death(&mut death);
            return self.stop(manager, true, "attach failed");
        }
        let send_started = {
            let mut state = super::lock(&self.state);
            let dream = state.current.as_mut().expect("Dream attach is serialized on FgThread");
            dream.service = Some(service);
            dream.death = Some(death);
            !state.sent_started
        };
        if send_started {
            self.broadcast(manager, &self.started, &self.dreaming_options)?;
            manager.report_dreaming_started()?;
            super::lock(&self.state).sent_started = true;
        }
        Ok(())
    }

    fn complete_attachment(&self, manager: &Arc<DreamManagerService>, token: &SpIBinder)
        -> std::result::Result<(), CallbackFailure> {
        if super::lock(&self.state).current.as_ref().is_some_and(|dream| dream.request.token == *token) {
            self.stop_previous(manager)?;
        }
        self.release_wake_lock(token)
    }

    fn disconnected(&self, manager: &Arc<DreamManagerService>, token: &SpIBinder, reason: &str)
        -> std::result::Result<(), CallbackFailure> {
        let is_current = {
            let mut state = super::lock(&self.state);
            if let Some(dream) = state.current.as_mut().filter(|dream| dream.request.token == *token) {
                dream.service = None;
                true
            } else {
                if let Some(dream) = state.previous.iter_mut().find(|dream| dream.request.token == *token) {
                    dream.service = None;
                }
                false
            }
        };
        if is_current {
            if self.reset_timeout_on_unexpected_exit {
                self.power_manager.as_ref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                    .user_activity_with_event(native_framework::native_handler_runtime::uptime_millis() as i64, 0, 1)
                    .map_err(status)?;
            }
            self.stop(manager, true, reason)?;
        }
        Ok(())
    }

    fn release_wake_lock(&self, token: &SpIBinder) -> std::result::Result<(), CallbackFailure> {
        let release = {
            let mut state = super::lock(&self.state);
            let dream = if state.current.as_ref().is_some_and(|dream| dream.request.token == *token) {
                state.current.as_mut()
            } else {
                state.previous.iter_mut().find(|dream| dream.request.token == *token)
            };
            dream.filter(|dream| dream.wake_lock_held).map(|dream| {
                dream.wake_lock_held = false;
                (dream.request.wake_lock.clone(), dream.wake_lock_timeout)
            })
        };
        if let Some((wake_lock, callback)) = release {
            wake_lock.release().map_err(status)?;
            self.handler.remove_callbacks(callback, None);
        }
        Ok(())
    }

    pub(super) fn stop(&self, manager: &Arc<DreamManagerService>, immediate: bool, reason: &str)
        -> std::result::Result<(), CallbackFailure> {
        self.stop_previous(manager)?;
        if !immediate {
            let wake = {
                let mut state = super::lock(&self.state);
                let Some(dream) = state.current.as_mut() else { return Ok(()); };
                if dream.wake_reason.is_some() { return Ok(()); }
                dream.service.clone().map(|service| {
                    dream.wake_reason = Some(reason.to_owned());
                    (service, dream.finish_timeout)
                })
            };
            if let Some((service, callback)) = wake {
                if dream_transaction(&service, 2, |_| Ok(()))? {
                    let owner = manager.clone();
                    self.post(FINISH_TIMEOUT_MS, Some(callback), move || {
                        warning(SYSTEM, TAG, "Stubborn dream did not finish itself in the time allotted");
                        owner.controller.stop(&owner, true, "slow to finish")
                    })?;
                    return Ok(());
                }
            }
        }
        let current = super::lock(&self.state).current.take();
        if let Some(dream) = current {
            let token = dream.request.token.clone();
            self.retire(manager, dream, reason)?;
            let sent = std::mem::take(&mut super::lock(&self.state).sent_started);
            if sent { self.broadcast(manager, &self.stopped, &self.dreaming_options)?; }
            manager.remove_dream_root_tasks()?;
            manager.controller_stopped(&token)?;
        }
        Ok(())
    }

    fn stop_previous(&self, manager: &Arc<DreamManagerService>) -> std::result::Result<(), CallbackFailure> {
        while let Some(dream) = {
            let mut state = super::lock(&self.state);
            (!state.previous.is_empty()).then(|| state.previous.remove(0))
        } {
            self.retire(manager, dream, "stop previous dream")?;
        }
        Ok(())
    }

    fn retire(&self, manager: &DreamManagerService, mut dream: BoundDream, reason: &str)
        -> std::result::Result<(), CallbackFailure> {
        info(SYSTEM, TAG, &format!("Stopping dream: name={}, userId={}, reason='{}'",
            dream.request.name, dream.request.user, reason));
        log_dozing_visibility(2)?;
        let duration = native_framework::native_handler_runtime::elapsed_realtime_millis()
            .saturating_sub(dream.started_elapsed) / 60_000;
        native_framework::native_metrics_logger_client::MetricsLogger::histogram("dozing_minutes", duration as i32)
            .map_err(metrics_failure)?;
        self.handler.remove_callbacks(dream.connection_timeout, None);
        self.handler.remove_callbacks(dream.finish_timeout, None);
        self.handler.remove_callbacks(dream.wake_lock_timeout, None);
        let result = (|| {
            if let Some(mut service) = dream.service.take() {
                let _ = dream_transaction(&service, 1, |_| Ok(()))?;
                if let Some(mut death) = dream.death.take() { let _ = service.unlink_to_death(&mut death); }
            }
            if dream.bound {
                manager.system_thread.unbind_service_from_context(&self.context, &dream.connection)
                    .map_err(|error| error.into_callback_failure())?;
            }
            Ok(())
        })();
        let release = if dream.wake_lock_held { dream.request.wake_lock.release().map_err(status) }
            else { Ok(()) };
        result.and(release)
    }
}

fn dream_transaction(service: &SpIBinder, offset: u32,
    write: impl FnOnce(BorrowedParcel<'_>) -> std::result::Result<(), CallbackFailure>)
    -> std::result::Result<bool, CallbackFailure> {
    let descriptor = "android.service.dreams.IDreamService".to_utf16_vec();
    match native_framework::native_binder_failure_sdk::transact_with_descriptor(service, &descriptor,
        FIRST_CALL_TRANSACTION + offset, FLAG_ONEWAY, false, write) {
        Ok(_) => Ok(true),
        Err(error) if error.remote_exception => Ok(false),
        Err(error) => Err(error.failure),
    }
}

fn metrics_failure(error: native_framework::native_metrics_logger_client::MetricsLogError) -> CallbackFailure {
    unsafe { CallbackFailure::from_uncaught(native_framework::native_metrics_logger_client::into_uncaught(error)) }
}
fn log_dozing_visibility(event_type: i32) -> std::result::Result<(), CallbackFailure> {
    use native_framework::native_metrics_logger_client::{LogMaker, MetricsLogger};
    let mut log = LogMaker::new(223); // MetricsEvent.DOZING
    log.set_type(event_type);
    MetricsLogger::action(&mut log).map_err(metrics_failure)
}
