// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original KeyguardServiceDelegate: same UiH binding, state replay and drawn callback.
use crate::native_phone_window_manager::{resources, WindowManagerFuncs};
use super::keyguard_service_wrapper::KeyguardServiceWrapper;
use binder::{BinderFeatures, Interface, SpIBinder};
use native_framework::native_activity_thread_runtime::{
    NativeSystemActivityThread, BindServiceRequest, NativeServiceConnection,
    NativeServiceConnectionCallbacks,
};
use native_framework::native_content_runtime::USER_NULL;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use native_framework::native_intent::{ComponentName, Intent};
use native_framework::native_keyguard_client::{
    BnKeyguardDrawnCallback, BnKeyguardExitCallback, IKeyguardDrawnCallback, IKeyguardExitCallback,
    KeyguardCallFailure,
};
use crate::native_dream_manager_service::internal::{
    DreamListener, DreamManagerInternal, DreamManagerStateListener,
};
use std::{any::Any, io, sync::{Arc, Mutex, MutexGuard, Weak}};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn retired(message: &str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message))
}
struct KeyguardState {
    showing: bool, input_restricted: bool, occluded: bool, secure: bool,
    dreaming: bool, system_is_ready: bool, device_has_keyguard: bool, enabled: bool,
    // Original sleep-state diagnostic field; dump's reader is not paired in this boot prefix.
    #[allow(dead_code)]
    off_reason: i32,
    current_user: i32, boot_completed: bool,
    screen_state: i32, interactive_state: i32,
}
impl KeyguardState {
    fn new() -> Self {
        Self { showing: true, input_restricted: false, occluded: false, secure: true,
            dreaming: false, system_is_ready: false, device_has_keyguard: true,
            enabled: true, off_reason: 0, current_user: USER_NULL, boot_completed: false,
            screen_state: 0, interactive_state: 0 }
    }
    fn reset(&mut self) {
        // Original reset deliberately does NOT reset dreaming/readiness/boot or screen states.
        self.showing = true; self.occluded = false; self.secure = true;
        self.device_has_keyguard = true; self.enabled = true; self.current_user = USER_NULL;
    }
}
/// Original anonymous StateCallback. Resident inward WMS edge is weak; escaping callback
/// and queued sources separately retain this same enclosing component.
#[derive(Clone)]
pub(super) struct StateCallback {
    pub(super) funcs: Weak<dyn WindowManagerFuncs>,
}
impl StateCallback {
    pub(super) fn on_trusted_changed(&self) -> Result<(), CallbackFailure> {
        self.funcs.upgrade().ok_or_else(|| retired("WMS retired before trusted callback"))?
            .notify_keyguard_trusted_changed()
    }
    pub(super) fn on_showing_changed(&self) -> Result<(), CallbackFailure> {
        self.funcs.upgrade().ok_or_else(|| retired("WMS retired before showing callback"))?
            .on_keyguard_showing_and_not_occluded_changed()
    }
}
/// The actual Policy listener supplied for this onScreenTurningOn invocation.
pub(super) trait DrawnListener: Send + Sync {
    fn on_drawn(&self) -> Result<(), CallbackFailure>;
}
struct KeyguardShowDelegate {
    _owner: Arc<KeyguardServiceDelegate>,
    _enclosing: Arc<dyn WindowManagerFuncs>,
    listener: Option<Arc<dyn DrawnListener>>,
}

struct KeyguardExitDelegate(Box<dyn Fn(bool) -> Result<(), CallbackFailure> + Send + Sync>);
impl Interface for KeyguardExitDelegate {}
impl IKeyguardExitCallback for KeyguardExitDelegate {
    fn on_keyguard_exit_result(&self, success: bool) -> Result<(), KeyguardCallFailure> {
        (self.0)(success).map_err(KeyguardCallFailure::local)
    }
}
impl Interface for KeyguardShowDelegate {}
impl IKeyguardDrawnCallback for KeyguardShowDelegate {
    fn on_drawn(&self) -> Result<(), KeyguardCallFailure> {
        match &self.listener {
            Some(listener) => listener.on_drawn().map_err(KeyguardCallFailure::local),
            None => Ok(()),
        }
    }
}
struct DreamListenerCallback { owner: Weak<KeyguardServiceDelegate> }
impl DreamManagerStateListener for DreamListenerCallback {
    fn on_dreaming_started(&self) -> Result<(), CallbackFailure> {
        self.owner.upgrade().ok_or_else(|| retired("Keyguard retired during dream callback"))?
            .on_dreaming_started()
    }
    fn on_dreaming_stopped(&self) -> Result<(), CallbackFailure> {
        self.owner.upgrade().ok_or_else(|| retired("Keyguard retired during dream callback"))?
            .on_dreaming_stopped()
    }
}
struct DelegateSource {
    _delegate: Arc<KeyguardServiceDelegate>,
    _enclosing: Arc<dyn WindowManagerFuncs>,
}
struct Connection { owner: Weak<KeyguardServiceDelegate> }
impl Connection {
    fn owner(&self) -> Result<Arc<KeyguardServiceDelegate>, CallbackFailure> {
        self.owner.upgrade().ok_or_else(|| retired("Keyguard delegate retired during ServiceConnection"))
    }
}
impl NativeServiceConnectionCallbacks for Connection {
    fn retain_owner_for_dispatch(&self) -> Result<Option<Arc<dyn Any + Send + Sync>>, CallbackFailure> {
        let owner = self.owner()?;
        Ok(Some(owner.source()?))
    }
    // These legacy diagnostic methods are not used by LoadedApk's Android dispatch.
    // All actual ServiceDispatcher readers invoke the typed methods below, retaining CF.
    fn on_service_connected(&self, name: &ComponentName, endpoint: &SpIBinder) -> Result<(), String> {
        self.on_service_connected_typed(name, endpoint).map_err(|error| error.to_string())
    }
    fn on_service_disconnected(&self, name: &ComponentName) -> Result<(), String> {
        self.on_service_disconnected_typed(name).map_err(|error| error.to_string())
    }
    // Original ServiceConnection defaults; neither callback fabricates bindService(false).
    fn on_binding_died(&self, _: &ComponentName) -> Result<(), String> { Ok(()) }
    fn on_null_binding(&self, _: &ComponentName) -> Result<(), String> { Ok(()) }
    fn on_service_connected_typed(&self, _: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), CallbackFailure> { self.owner()?.connected(endpoint) }
    fn on_service_disconnected_typed(&self, _: &ComponentName)
        -> Result<(), CallbackFailure> { self.owner()?.disconnected() }
}
struct DisconnectedTask { source: Arc<DelegateSource> }
impl TypedEventDispatcher<()> for DisconnectedTask {
    fn dispatch(&self, event: ()) {
        if let Err(original) = self.try_dispatch(event) { std::panic::panic_any(original); }
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let _source = &self.source;
        let atm = native_framework::native_activity_task_manager_framework::ActivityTaskManager::get_service()
            .map_err(native_framework::native_activity_task_manager_framework::GetServiceError::into_callback_failure)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        match atm.set_lock_screen_shown(true, false) {
            Ok(()) => Ok(()),
            // Original Runnable catches RemoteException only. Local Runtime/Error escapes UiH.
            Err(original) if original.remote_exception => Ok(()),
            Err(original) => Err(original.failure),
        }
    }
}
/// The one delegate retained by the original PhoneWindowManager, never a substitute service.
pub(super) struct KeyguardServiceDelegate {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    handler: Handler,
    state: Mutex<KeyguardState>,
    keyguard_service: Mutex<Option<Arc<KeyguardServiceWrapper>>>,
    callback: StateCallback,
    connection: NativeServiceConnection,
    dream_manager_state_listener: DreamListener,
    drawn_listener_when_connect: Mutex<Option<Arc<dyn DrawnListener>>>,
}
impl KeyguardServiceDelegate {
    fn service(&self) -> Option<Arc<KeyguardServiceWrapper>> { lock(&self.keyguard_service).clone() }
    fn source(self: &Arc<Self>) -> Result<Arc<DelegateSource>, CallbackFailure> {
        let enclosing = self.callback.funcs.upgrade()
            .ok_or_else(|| retired("WMS retired before Keyguard outward source"))?;
        Ok(Arc::new(DelegateSource { _delegate: Arc::clone(self), _enclosing: enclosing }))
    }
    fn drawn(self: &Arc<Self>, listener: Option<Arc<dyn DrawnListener>>)
        -> Result<binder::Strong<dyn IKeyguardDrawnCallback>, CallbackFailure> {
        let enclosing = self.callback.funcs.upgrade()
            .ok_or_else(|| retired("WMS retired before Keyguard drawn callback"))?;
        Ok(BnKeyguardDrawnCallback::new_binder(KeyguardShowDelegate {
            _owner: Arc::clone(self), _enclosing: enclosing, listener,
        }, BinderFeatures::default()))
    }
    pub(super) fn new(context: NativeApplicationContext, ui_handler: Handler,
        activity_thread: Arc<NativeSystemActivityThread>, funcs: Weak<dyn WindowManagerFuncs>) -> Arc<Self> {
        Arc::new_cyclic(|owner| Self {
            context, activity_thread, handler: ui_handler,
            state: Mutex::new(KeyguardState::new()), keyguard_service: Mutex::new(None),
            callback: StateCallback { funcs },
            connection: NativeServiceConnection::new(Arc::new(Connection { owner: owner.clone() })),
            dream_manager_state_listener: DreamListener::new(Arc::new(DreamListenerCallback {
                owner: owner.clone(),
            })),
            drawn_listener_when_connect: Mutex::new(None),
        })
    }
    pub(super) fn bind_service(self: &Arc<Self>, context: &NativeApplicationContext)
        -> Result<(), CallbackFailure> {
        let application = context.application_context()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let application = application.actual_application()?;
        let resources = application.application_resources()?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let component = ComponentName::unflatten(&resources.string(
            resources::CONFIG_KEYGUARDCOMPONENT).map_err(
                native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?);
        let mut intent = Intent::default();
        intent.add_flags(0x00000100); // Original FLAG_DEBUG_TRIAGED_MISSING.
        intent.component = component.clone();
        let bound = self.activity_thread.bind_service_from_context_with_handler(
            context, &self.handler, &self.connection, BindServiceRequest {
                intent, user_id: 0, flags: 1, instance_name: None,
            }).map_err(native_framework::native_activity_thread_runtime::ContextBindError::into_callback_failure)?;
        if !bound {
            let name = component.as_ref().map_or_else(|| "null".to_owned(),
                |component| format!("ComponentInfo{{{}/{}}}", component.package_name(), component.class_name()));
            native_framework::native_log_output::verbose(0, "KeyguardServiceDelegate",
                &format!("*** Keyguard: can't bind to {name}"));
            lock(&self.state).showing = false;
            lock(&self.state).secure = false;
            lock(&self.state).device_has_keyguard = false;
        }
        // Lookup/registration is AFTER the real bind result, including false.
        let dreams = DreamManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let source: Arc<dyn Any + Send + Sync> = self.source()?;
        dreams.register(&self.dream_manager_state_listener.with_registration_source(source))
    }
    fn connected(self: &Arc<Self>, endpoint: &SpIBinder) -> Result<(), CallbackFailure> {
        let service = native_framework::native_keyguard_client::service_from_binder(endpoint.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let wrapper = KeyguardServiceWrapper::new(&self.context, service, self.callback.funcs.clone())?;
        // Wrapper constructor/addStateMonitorCallback finishes before mKeyguardService is assigned.
        let previous = lock(&self.keyguard_service).replace(Arc::clone(&wrapper));
        drop(previous);
        if lock(&self.state).system_is_ready {
            wrapper.on_system_ready()?;
            let user = lock(&self.state).current_user;
            if user != USER_NULL { wrapper.set_current_user(user)?; }
            let interactive = lock(&self.state).interactive_state;
            if interactive == 2 || interactive == 1 { wrapper.on_started_waking_up(0, false)?; }
            if lock(&self.state).interactive_state == 2 { wrapper.on_finished_waking_up()?; }
            let screen = lock(&self.state).screen_state;
            if screen == 2 || screen == 1 {
                let listener = lock(&self.drawn_listener_when_connect).clone();
                wrapper.on_screen_turning_on(self.drawn(listener)?)?;
            }
            if lock(&self.state).screen_state == 2 { wrapper.on_screen_turned_on()?; }
            let retired_listener = lock(&self.drawn_listener_when_connect).take();
            drop(retired_listener);
        }
        if lock(&self.state).boot_completed { wrapper.on_boot_completed()?; }
        let occluded = lock(&self.state).occluded;
        if occluded { wrapper.set_occluded(occluded, false)?; }
        let enabled = lock(&self.state).enabled;
        if !enabled { wrapper.set_keyguard_enabled(enabled)?; }
        if lock(&self.state).dreaming { wrapper.on_dreaming_started()?; }
        Ok(())
    }
    fn disconnected(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let old = lock(&self.keyguard_service).take();
        drop(old);
        lock(&self.state).reset();
        let task = Arc::new(DisconnectedTask { source: self.source()? });
        match self.handler.typed(task).send((), MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post(false) is ignored.
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(super) fn is_secure(&self, user: i32) -> Result<bool, CallbackFailure> {
        if let Some(service) = self.service() { let secure = service.is_secure(user)?; lock(&self.state).secure = secure; }
        Ok(lock(&self.state).secure)
    }
    pub(super) fn is_secure_for_current_user(&self) -> Result<bool, CallbackFailure> {
        if let Some(service) = self.service() {
            let secure = service.is_secure(service.current_user())?;
            lock(&self.state).secure = secure;
        }
        Ok(lock(&self.state).secure)
    }
    pub(super) fn is_showing(&self) -> bool {
        if let Some(service) = self.service() { let showing = service.is_showing(); lock(&self.state).showing = showing; }
        lock(&self.state).showing
    }
    pub(super) fn is_trusted(&self) -> bool { self.service().map_or(false, |service| service.is_trusted()) }
    pub(super) fn has_keyguard(&self) -> bool { lock(&self.state).device_has_keyguard }
    pub(super) fn is_input_restricted(&self) -> bool {
        if let Some(service) = self.service() { let restricted = service.is_input_restricted(); lock(&self.state).input_restricted = restricted; }
        lock(&self.state).input_restricted
    }
    pub(super) fn is_occluded(&self) -> bool { lock(&self.state).occluded }
    pub(super) fn set_occluded(&self, value: bool, notify: bool) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service().filter(|_| notify) {
            use native_framework::native_event_log_client::EventItem;
            let _ = native_framework::native_event_log_client::write_event_array(31008, Some(&[
                EventItem::Int32(i32::from(value)), EventItem::Int32(0), EventItem::Int32(0),
                EventItem::String("setOccluded"),
            ]));
            service.set_occluded(value, false)?;
        }
        lock(&self.state).occluded = value;
        Ok(())
    }
    pub(super) fn dismiss_for_activity(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.dismiss_for_activity()?; }
        Ok(())
    }
    pub(super) fn verify_unlock(&self, result: impl Fn(bool) -> Result<(), CallbackFailure> + Send + Sync + 'static)
        -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() {
            let callback = BnKeyguardExitCallback::new_binder(KeyguardExitDelegate(Box::new(result)),
                BinderFeatures::default());
            service.verify_unlock(callback)?;
        }
        Ok(())
    }
    pub(super) fn on_dreaming_started(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_dreaming_started()?; }
        lock(&self.state).dreaming = true; Ok(())
    }
    pub(super) fn on_dreaming_stopped(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_dreaming_stopped()?; }
        lock(&self.state).dreaming = false; Ok(())
    }
    pub(super) fn on_started_waking_up(&self, reason: i32, camera: bool) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_started_waking_up(reason, camera)?; }
        lock(&self.state).interactive_state = 1; Ok(())
    }
    pub(super) fn on_finished_waking_up(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_finished_waking_up()?; }
        lock(&self.state).interactive_state = 2; Ok(())
    }
    // Original screen-off lifecycle: its Policy caller is outside this boot prefix.
    #[allow(dead_code)]
    pub(super) fn on_screen_turning_off(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_screen_turning_off()?; }
        lock(&self.state).screen_state = 3; Ok(())
    }
    // Original screen-off lifecycle: its Policy caller is outside this boot prefix.
    #[allow(dead_code)]
    pub(super) fn on_screen_turned_off(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_screen_turned_off()?; }
        lock(&self.state).screen_state = 0; Ok(())
    }
    pub(super) fn on_screen_turning_on(self: &Arc<Self>, listener: Arc<dyn DrawnListener>)
        -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_screen_turning_on(self.drawn(Some(listener))?)?; }
        else {
            native_framework::native_log_output::warning(3, "KeyguardServiceDelegate",
                "onScreenTurningOn(): no keyguard service!");
            *lock(&self.drawn_listener_when_connect) = Some(listener);
        }
        lock(&self.state).screen_state = 1; Ok(())
    }
    pub(super) fn on_screen_turned_on(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_screen_turned_on()?; }
        lock(&self.state).screen_state = 2; Ok(())
    }
    // Original sleep lifecycle and off-reason state remain pending their Policy caller.
    #[allow(dead_code)]
    pub(super) fn on_started_going_to_sleep(&self, reason: i32) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_started_going_to_sleep(reason)?; }
        lock(&self.state).off_reason = match reason { 1 => 1, 2 | 9 => 3, _ => 2 };
        lock(&self.state).interactive_state = 3; Ok(())
    }
    // Original sleep lifecycle remains pending its Policy caller.
    #[allow(dead_code)]
    pub(super) fn on_finished_going_to_sleep(&self, reason: i32, camera: bool) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_finished_going_to_sleep(reason, camera)?; }
        lock(&self.state).interactive_state = 0; Ok(())
    }
    // Same enable control used by Policy and by reconnect replay.
    pub(super) fn set_keyguard_enabled(&self, value: bool) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.set_keyguard_enabled(value)?; }
        lock(&self.state).enabled = value; Ok(())
    }
    pub(super) fn on_system_ready(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_system_ready()?; }
        else { lock(&self.state).system_is_ready = true; }
        Ok(())
    }
    pub(super) fn do_keyguard_timeout(&self, options: Option<&native_framework::native_bundle_object::BundleReference>)
        -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.do_keyguard_timeout(options)?; }
        Ok(())
    }

    pub(super) fn start_keyguard_exit_animation(&self, start_time: i64) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.start_keyguard_exit_animation(start_time)?; }
        Ok(())
    }
    // Original user-switch control remains pending its outer Policy caller; reconnect replay is separate.
    #[allow(dead_code)]
    pub(super) fn set_current_user(&self, user: i32) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.set_current_user(user)?; }
        lock(&self.state).current_user = user; Ok(())
    }
    // Original user-switch lifecycle remains pending its outer Policy caller.
    #[allow(dead_code)]
    pub(super) fn set_switching_user(&self, value: bool) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.set_switching_user(value)?; } Ok(())
    }
    pub(super) fn on_boot_completed(&self) -> Result<(), CallbackFailure> {
        if let Some(service) = self.service() { service.on_boot_completed()?; }
        lock(&self.state).boot_completed = true; Ok(())
    }
}
