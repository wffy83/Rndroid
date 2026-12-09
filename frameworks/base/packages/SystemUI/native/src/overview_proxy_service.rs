// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process-wide Quickstep binding and original Overview Binder ownership.
use crate::{
    concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable},
    navigation_mode_controller::{ModeChangedListener, NavigationModeController,
        RECENTS_COMPONENT_NAME, THREE_BUTTON},
    settings::{user_tracker::UserTracker, user_tracker_impl::{Callback as UserCallback, UserTrackerImpl}},
    screen_lifecycle::{ScreenLifecycle, ScreenObserver},
    sys_ui_state::{Callback as StateCallback, SysUiState},
    wakefulness_lifecycle::{WakefulnessLifecycle, WakefulnessObserver},
};
use binder::{binder_impl::BorrowedParcel,
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, SpIBinder, StatusCode, WpIBinder};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_binder_constructor_sdk::{BinderImplementation, TransactionMetadata, new_attached_rooted};
use native_bundle_object_client::Bundle;
use native_component_name_sdk::ComponentName;
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult, Context, ContextServiceCalls,
    IntentFilter, NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
    ReceiverRegistrationSpec, ServiceConnection, ServiceConnectionCallbacks, ServiceConnectionEvent};
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::{CallbackFailure, Handler};
use native_intent_sdk::Intent;
use native_system_resources_client::ResourceReadError;
use native_systemui_overview_wire::{
    OverviewEvent, SystemUiEvent, SYSTEM_UI_DESCRIPTOR, SYSTEM_UI_METHODS, EXTRA_SYSTEM_UI_PROXY,
    EXTRA_SUPPORTS_WINDOW_CORNERS, EXTRA_WINDOW_CORNER_RADIUS, EXTRA_UNLOCK_ANIMATION,
    EXTRA_UNFOLD_ANIMATION,
};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::MainValueFactory;
use native_wm_shell_sysui::shell_controller::{ShellController, ShellInterface};
use std::{rc::Rc, sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak}};

const NAME: &str = "OverviewProxyService";
const CONNECTION: &str = "com.android.systemui.recents.OverviewProxyService$1";
const QUICKSTEP: &str = "android.intent.action.QUICKSTEP_SERVICE";
const PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";
const BIND_AUTO_CREATE: i32 = 1;
const BIND_FOREGROUND_SERVICE_WHILE_AWAKE: i32 = 0x0200_0000;
const MATCH_SYSTEM_ONLY: i32 = 0x0010_0000;
const DEFERRED_CONNECTION_MS: i64 = 5000;
const MAX_BACKOFF_MS: i64 = 600_000;

/// The original dependency owners called during initialization and Binder callbacks.
/// The caller supplies their live capabilities when the normal graph creates Overview.
pub trait OverviewDependencies: Send + Sync {
    fn window_corner_radius(&self) -> Result<f32, CallbackFailure>;
    fn unlock_animation_controller(&self) -> Result<Option<SpIBinder>, CallbackFailure>;
    fn unfold_animation_forwarder(&self) -> Result<Option<SpIBinder>, CallbackFailure>;
    fn dispatch_navigation_bar_surface(&self, peer: &SpIBinder) -> Result<(), CallbackFailure>;
    fn update_system_ui_state_flags(&self) -> Result<(), CallbackFailure>;
    fn start_input_focus_transfer(&self) -> Result<(), CallbackFailure>;
    fn finish_input_focus_transfer(&self, cancel: bool) -> Result<(), CallbackFailure>;
    fn show_screen_pinning(&self, task_id: i32, allow_cancel: bool) -> Result<(), CallbackFailure>;
    fn inject_back_key_pair(&self) -> Result<(), CallbackFailure>;
}

/// Original OverviewProxyListener defaults for the selected notifications.
pub trait Listener: Send + Sync {
    fn on_connection_changed(&self, _connected: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_prioritized_rotation(&self, _rotation: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_overview_shown(&self, _from_home: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_toggle_recent_apps(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_home_rotation_enabled(&self, _enabled: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_taskbar_status_updated(&self, _visible: bool, _stashed: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn on_taskbar_autohide_suspend(&self, _suspend: bool) -> Result<(), CallbackFailure> { Ok(()) }
}

struct Peer {
    binder: SpIBinder,
    death: Option<DeathRecipient>,
    generation: u64,
}

#[derive(Default)]
struct Fields {
    enabled: bool,
    bound: bool,
    bound_user: Option<i32>,
    peer: Option<Peer>,
    system_ui_binder: Option<WpIBinder>,
    generation: u64,
    attempts: u32,
    nav_mode: i32,
    retry: Option<Weak<ExecutionToken>>,
    deferred: Option<Weak<ExecutionToken>>,
    receiver: Option<NativeBroadcastReceiverObject>,
    active_nav_bar_region: Option<native_graphics_region_sdk::Region>,
    input_focus_transfer: bool,
    switching: Option<Arc<CountDownLatch>>,
    listeners: Vec<Arc<dyn Listener>>,
    destroyed: bool,
}

pub struct OverviewProxyService {
    context: InwardApplicationContext,
    executor: Arc<ExecutorImpl>,
    shell: Arc<ShellController>,
    navigation_mode: Arc<NavigationModeController>,
    sys_ui_state: Arc<SysUiState>,
    screen: Arc<ScreenLifecycle>,
    wakefulness: Arc<WakefulnessLifecycle>,
    user_tracker: Arc<UserTrackerImpl>,
    dependencies: Arc<dyn OverviewDependencies>,
    quickstep: Intent,
    corner_radius: f32,
    supports_rounded_corners: bool,
    connection: OnceLock<ServiceConnection>,
    callbacks: Arc<Callbacks>,
    fields: Mutex<Fields>,
}

struct Callbacks(Weak<OverviewProxyService>);
struct ConnectionCallbacks(Weak<OverviewProxyService>);

impl OverviewProxyService {
    pub(crate) fn new(context: InwardApplicationContext, executor: Arc<ExecutorImpl>,
        handler: &Handler, values: MainValueFactory, shell: Arc<ShellController>,
        navigation_mode: Arc<NavigationModeController>, sys_ui_state: Arc<SysUiState>,
        screen: Arc<ScreenLifecycle>, wakefulness: Arc<WakefulnessLifecycle>,
        user_tracker: Arc<UserTrackerImpl>, dependencies: Arc<dyn OverviewDependencies>)
        -> Result<Arc<Self>, CallbackFailure> {
        let root = context.rooted()?;
        let base = Context::from_borrowed(root.as_abi());
        let resources = base.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let component = resources.text(RECENTS_COMPONENT_NAME)
            .map_err(ResourceReadError::into_callback_failure)?;
        let component = ComponentName::unflatten(Some(&component))?.ok_or_else(null_pointer_failure)?;
        let package = component.package_name()?;
        let quickstep = Intent::new_action(Some(&units(QUICKSTEP)))?;
        quickstep.set_package(Some(&package))?;
        let radius = dependencies.window_corner_radius()?;
        let supports = native_screen_decorations_utils_sdk::supports_rounded_corners_on_windows(&resources)?;
        let owner = Arc::new_cyclic(|same| Self {
            context, executor, shell, navigation_mode, sys_ui_state, screen, wakefulness, user_tracker, dependencies,
            quickstep, corner_radius: radius, supports_rounded_corners: supports,
            connection: OnceLock::new(), callbacks: Arc::new(Callbacks(same.clone())),
            fields: Mutex::new(Fields::default()),
        });
        let connection = ServiceConnection::new(values, Rc::new(ConnectionCallbacks(Arc::downgrade(&owner))))?;
        assert!(owner.connection.set(connection).is_ok());
        let initialized = (|| {
            owner.sys_ui_state.add_callback(owner.state_callback())?;
            let mode = owner.navigation_mode.add_listener(owner.mode_callback())?;
            owner.fields().nav_mode = mode;
            let receiver = NativeBroadcastReceiverObject::new_with_source(
                "com.android.systemui.recents.OverviewProxyService",
                Box::new(PackageReceiver(owner.callbacks.0.clone())), Some(&root.application_reference()));
            let mut filter = IntentFilter::default();
            filter.add_action(PACKAGE_ADDED);
            filter.add_action(PACKAGE_CHANGED);
            filter.add_data_scheme("package");
            filter.add_literal_scheme_specific_part(&String::from_utf16_lossy(&package));
            base.register_receiver_ignoring_sticky(&receiver,
                ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 },
                Some(handler), false).map_err(native_context_sdk::Error::into_callback_failure)?;
            owner.fields().receiver = Some(receiver);
            owner.user_tracker.add_callback(&owner.user_callback(), owner.executor.clone());
            owner.screen.add_observer(owner.screen_callback());
            owner.wakefulness.add_observer(owner.wakefulness_callback());
            owner.update_enabled_and_binding()
        })();
        if let Err(failure) = initialized {
            owner.destroy()?;
            return Err(failure);
        }
        Ok(owner)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state_callback(&self) -> Arc<dyn StateCallback> { self.callbacks.clone() }
    fn mode_callback(&self) -> Arc<dyn ModeChangedListener> { self.callbacks.clone() }
    fn user_callback(&self) -> Arc<dyn UserCallback> { self.callbacks.clone() }

    fn screen_callback(&self) -> Arc<dyn ScreenObserver> { self.callbacks.clone() }
    fn wakefulness_callback(&self) -> Arc<dyn WakefulnessObserver> { self.callbacks.clone() }

    fn update_enabled_and_binding(&self) -> Result<(), CallbackFailure> {
        let root = self.context.rooted()?;
        let base = Context::from_borrowed(root.as_abi());
        let user = self.user_tracker.user_id()?;
        let enabled = base.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?
            .resolves_service_as_user(&self.quickstep, MATCH_SYSTEM_ONLY, user)?;
        self.fields().enabled = enabled;
        self.connect_current_user()
    }

    fn connect_current_user(&self) -> Result<(), CallbackFailure> {
        self.disconnect()?;
        {
            let fields = self.fields();
            if !fields.enabled || fields.destroyed { return Ok(()); }
        }
        Self::cancel(self.fields().retry.take())?;
        let root = self.context.rooted()?;
        let base = Context::from_borrowed(root.as_abi());
        let result = base.bind_original_service_as_user(
            Some(&self.quickstep), self.connection.get(),
            BIND_AUTO_CREATE | BIND_FOREGROUND_SERVICE_WHILE_AWAKE, self.user_tracker.user_id()?);
        let bound = match result {
            Ok(bound) => bound,
            Err(failure) => {
                let status = native_binder_failure_sdk::callback_failure_to_status(failure.clone());
                if status.exception_code() != ExceptionCode::SECURITY { return Err(failure); }
                native_log_output::warning(native_log_output::MAIN, NAME, &format!("Unable to bind: {failure}"));
                false
            }
        };
        self.fields().bound = bound;
        if bound {
            let same = self.callbacks.0.clone();
            let work = Runnable::new(move || {
                if let Some(owner) = same.upgrade() {
                    owner.fields().deferred = None;
                    native_log_output::warning(native_log_output::MAIN, NAME, "Timed out waiting for the service connection");
                    owner.retry_with_backoff()?;
                }
                Ok(())
            });
            let delayed = self.executor.execute_delayed(work, DEFERRED_CONNECTION_MS)?;
            self.fields().deferred = Some(Arc::downgrade(&delayed));
        } else {
            self.retry_with_backoff()?;
        }
        Ok(())
    }

    fn retry_with_backoff(&self) -> Result<(), CallbackFailure> {
        let (delay, attempts) = {
            let fields = self.fields();
            if fields.destroyed || fields.retry.as_ref().and_then(Weak::upgrade).is_some() {
                return Ok(());
            }
            ((1000_i64 << fields.attempts.min(10)).min(MAX_BACKOFF_MS), fields.attempts)
        };
        let same = self.callbacks.0.clone();
        let work = Runnable::new(move || {
            if let Some(owner) = same.upgrade() {
                owner.fields().retry = None;
                owner.connect_current_user()?;
            }
            Ok(())
        });
        let token = self.executor.execute_delayed(work, delay)?;
        let mut fields = self.fields();
        fields.retry = Some(Arc::downgrade(&token));
        fields.attempts = attempts.saturating_add(1);
        native_log_output::warning(native_log_output::MAIN, NAME,
            &format!("Failed to connect on attempt {}, retrying in {delay} ms", fields.attempts));
        Ok(())
    }

    fn cancel(token: Option<Weak<ExecutionToken>>) -> Result<(), CallbackFailure> {
        if let Some(token) = token.and_then(|token| token.upgrade()) { token.run()?; }
        Ok(())
    }

    fn connected(&self, mut binder: SpIBinder) -> Result<(), CallbackFailure> {
        let generation = {
            let mut fields = self.fields();
            if fields.destroyed { return Ok(()); }
            fields.attempts = 0;
            fields.generation = fields.generation.wrapping_add(1);
            fields.generation
        };
        Self::cancel(self.fields().deferred.take())?;
        let death = if binder.is_remote() {
            let same = self.callbacks.0.clone();
            let mut death = DeathRecipient::new(move || {
                if let Some(owner) = same.upgrade() {
                    let same = same.clone();
                    if let Err(failure) = owner.executor.execute(Runnable::new(move || {
                        if let Some(owner) = same.upgrade() { owner.peer_died(generation)?; }
                        Ok(())
                    })) {
                        native_log_output::warning(native_log_output::MAIN, NAME, &format!("Unable to deliver binder death: {failure}"));
                    }
                }
            });
            if let Err(status) = binder.link_to_death(&mut death) {
                native_log_output::warning(native_log_output::MAIN, NAME, &format!("Lost connection to launcher: {status:?}"));
                self.disconnect()?;
                return self.retry_with_backoff();
            }
            Some(death)
        } else {
            None
        };
        let user = self.user_tracker.user_id()?;
        let retired = {
            let mut fields = self.fields();
            fields.bound_user = Some(user);
            fields.peer.replace(Peer { binder: binder.clone(), death, generation })
        };
        Self::unlink(retired);
        let parameters = Bundle::new();
        let proxy = self.system_ui_binder()?;
        parameters.put_binder(Some(EXTRA_SYSTEM_UI_PROXY), Some(&proxy))?;
        parameters.put_float(Some(EXTRA_WINDOW_CORNER_RADIUS), self.corner_radius)?;
        parameters.put_boolean(Some(EXTRA_SUPPORTS_WINDOW_CORNERS), self.supports_rounded_corners)?;
        let unlock = self.dependencies.unlock_animation_controller()?;
        parameters.put_binder(Some(EXTRA_UNLOCK_ANIMATION), unlock.as_ref())?;
        if let Some(forwarder) = self.dependencies.unfold_animation_forwarder()? {
            parameters.put_binder(Some(EXTRA_UNFOLD_ANIMATION), Some(&forwarder))?;
        }
        self.shell.create_external_interfaces(&parameters)?;
        if !self.send_to(&binder, OverviewEvent::Initialize(Some(parameters)))? {
            self.fields().bound_user = None;
        }
        self.dispatch_nav_button_bounds()?;
        self.dependencies.dispatch_navigation_bar_surface(&binder)?;
        self.dependencies.update_system_ui_state_flags()?;
        self.send(OverviewEvent::SystemUiState(self.sys_ui_state.flags()))?;
        self.notify(|callback| callback.on_connection_changed(true))?;
        let latch = self.fields().switching.take();
        if let Some(latch) = latch { latch.count_down(); }
        Ok(())
    }

    fn peer_died(&self, generation: u64) -> Result<(), CallbackFailure> {
        if self.fields().peer.as_ref().map(|peer| peer.generation) != Some(generation) {
            return Ok(());
        }
        self.connect_current_user()
    }

    fn disconnect(&self) -> Result<(), CallbackFailure> {
        let (was_bound, deferred, input_focus_transfer) = {
            let mut fields = self.fields();
            fields.bound_user = None;
            (fields.bound, fields.deferred.take(), std::mem::take(&mut fields.input_focus_transfer))
        };
        Self::cancel(deferred)?;
        if input_focus_transfer {
            self.dependencies.finish_input_focus_transfer(true)?;
        }
        if was_bound {
            let root = self.context.rooted()?;
            let base = Context::from_borrowed(root.as_abi());
            base.unbind_original_service(self.connection.get())?;
            self.fields().bound = false;
        }
        let retired = self.fields().peer.take();
        if retired.is_some() {
            Self::unlink(retired);
            self.notify(|callback| callback.on_connection_changed(false))?;
        }
        Ok(())
    }

    fn unlink(peer: Option<Peer>) {
        if let Some(Peer { mut binder, death: Some(mut death), .. }) = peer {
            let _ = binder.unlink_to_death(&mut death);
        }
    }

    pub fn on_active_nav_bar_region_changed(&self, region: Option<native_graphics_region_sdk::Region>)
        -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields().active_nav_bar_region, region);
        drop(old);
        self.dispatch_nav_button_bounds()
    }

    fn dispatch_nav_button_bounds(&self) -> Result<(), CallbackFailure> {
        let region = self.fields().active_nav_bar_region.clone();
        if region.is_some() {
            self.send(OverviewEvent::ActiveNavBarRegion(region))?;
        }
        Ok(())
    }

    pub fn enabled(&self) -> bool { self.fields().enabled }
    pub fn should_show_swipe_up_ui(&self) -> bool {
        let fields = self.fields();
        fields.enabled && fields.nav_mode != THREE_BUTTON
    }
    pub fn proxy(&self) -> Option<SpIBinder> {
        self.fields().peer.as_ref().map(|peer| peer.binder.clone())
    }

    pub fn send(&self, event: OverviewEvent) -> Result<bool, CallbackFailure> {
        let Some(peer) = self.proxy() else { return Ok(false); };
        self.send_to(&peer, event)
    }

    fn send_to(&self, peer: &SpIBinder, event: OverviewEvent) -> Result<bool, CallbackFailure> {
        match event.send(peer) {
            Ok(()) => Ok(true),
            Err(error) if error.remote_exception => {
                native_log_output::warning(native_log_output::MAIN, NAME,
                    &format!("Overview transaction {} failed: {}", event.transaction(), error.failure));
                Ok(false)
            }
            Err(error) => Err(error.failure),
        }
    }

    pub fn add_callback(&self, listener: Arc<dyn Listener>) -> Result<(), CallbackFailure> {
        let connected = {
            let mut fields = self.fields();
            if !fields.listeners.iter().any(|callback| Arc::ptr_eq(callback, &listener)) {
                fields.listeners.push(listener.clone());
            }
            fields.peer.is_some()
        };
        listener.on_connection_changed(connected)
    }

    pub fn remove_callback(&self, listener: &Arc<dyn Listener>) {
        let removed = {
            let mut fields = self.fields();
            fields.listeners.iter().position(|value| Arc::ptr_eq(value, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(removed);
    }

    fn notify(&self, invoke: impl Fn(&dyn Listener) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let listeners = self.fields().listeners.clone();
        for listener in listeners.into_iter().rev() { invoke(listener.as_ref())?; }
        Ok(())
    }

    pub fn notify_toggle_recents(&self) -> Result<(), CallbackFailure> {
        self.notify(|listener| listener.on_toggle_recent_apps())
    }

    fn system_ui_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        let mut fields = self.fields();
        if let Some(binder) = fields.system_ui_binder.as_ref().and_then(WpIBinder::promote) {
            return Ok(binder);
        }
        let root = self.context.rooted()?;
        let methods = SYSTEM_UI_METHODS.iter().map(|&(code, method_name, trace_name)|
            TransactionMetadata { code, method_name, trace_name }).collect::<Vec<_>>();
        let mut binder = new_attached_rooted(
            SystemUiBinder(self.callbacks.0.clone()), BinderFeatures::default(),
            &root.application_reference(), SYSTEM_UI_DESCRIPTOR,
            "com.android.systemui.recents.OverviewProxyService$SystemUiProxy", &methods)?;
        fields.system_ui_binder = Some(binder.downgrade());
        Ok(binder)
    }

    fn dispatch_system_ui(&self, event: SystemUiEvent) -> Result<(), CallbackFailure> {
        match event {
            SystemUiEvent::StartScreenPinning(task) => self.dependencies.show_screen_pinning(task, false),
            SystemUiEvent::OverviewShown { from_home } =>
                self.notify(|listener| listener.on_overview_shown(from_home)),
            SystemUiEvent::StatusBarMotion(event) => {
                let event = event.ok_or_else(null_pointer_failure)?;
                let result = event.borrowed().action_masked().and_then(|action| {
                    if action == 0 {
                        self.fields().input_focus_transfer = true;
                        self.dependencies.start_input_focus_transfer()
                    } else if matches!(action, 1 | 3) {
                        let started = std::mem::take(&mut self.fields().input_focus_transfer);
                        if started { self.dependencies.finish_input_focus_transfer(action == 3) } else { Ok(()) }
                    } else {
                        Ok(())
                    }
                });
                result.and(event.recycle())
            }
            SystemUiEvent::PrioritizedRotation(rotation) =>
                self.notify(|listener| listener.on_prioritized_rotation(rotation)),
            SystemUiEvent::BackPressed => self.dependencies.inject_back_key_pair(),
            SystemUiEvent::HomeRotationEnabled(enabled) => {
                let same = self.callbacks.0.clone();
                self.executor.execute(Runnable::new(move || {
                    if let Some(owner) = same.upgrade() {
                        owner.notify(|listener| listener.on_home_rotation_enabled(enabled))?;
                    }
                    Ok(())
                }))
            }
            SystemUiEvent::TaskbarStatus { visible, stashed } =>
                self.notify(|listener| listener.on_taskbar_status_updated(visible, stashed)),
            SystemUiEvent::TaskbarAutohideSuspend(suspend) =>
                self.notify(|listener| listener.on_taskbar_autohide_suspend(suspend)),
        }
    }

    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        let (receiver, retry, deferred, latch) = {
            let mut fields = self.fields();
            fields.destroyed = true;
            fields.enabled = false;
            (fields.receiver.take(), fields.retry.take(), fields.deferred.take(), fields.switching.take())
        };
        self.user_tracker.remove_callback(&self.user_callback());
        self.navigation_mode.remove_listener(&self.mode_callback());
        self.sys_ui_state.remove_callback(&self.state_callback());
        self.screen.remove_observer(&self.screen_callback());
        self.wakefulness.remove_observer(&self.wakefulness_callback());
        if let Some(latch) = latch { latch.count_down(); }
        Self::cancel(retry)?;
        Self::cancel(deferred)?;
        self.disconnect()?;
        if let Some(receiver) = receiver {
            let root = self.context.rooted()?;
            Context::from_borrowed(root.as_abi()).unregister_receiver(&receiver)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        Ok(())
    }
}

impl UserCallback for Callbacks {
    fn on_user_changing_with_latch(&self, _user: i32, _context: &Context, latch: &Arc<CountDownLatch>)
        -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            let mut fields = owner.fields();
            if !fields.destroyed {
                fields.attempts = 0;
                fields.switching = Some(latch.clone());
                drop(fields);
                return owner.connect_current_user();
            }
        }
        latch.count_down();
        Ok(())
    }
}

impl ModeChangedListener for Callbacks {
    fn on_navigation_mode_changed(&self, mode: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.fields().nav_mode = mode; }
        Ok(())
    }
}

impl StateCallback for Callbacks {
    fn on_system_ui_state_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.send(OverviewEvent::SystemUiState(flags))?; }
        Ok(())
    }
}

impl Callbacks {
    fn screen_event(&self, event: OverviewEvent) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            if owner.proxy().is_some() {
                owner.send(event)?;
            } else {
                native_log_output::warning(native_log_output::MAIN, NAME,
                    "Failed to get overview proxy for the screen lifecycle event");
            }
        }
        Ok(())
    }

    fn wakefulness_changed(&self, awake: bool, transitioning: bool) -> Result<(), CallbackFailure> {
        const AWAKE: i32 = 1 << 28;
        const WAKEFULNESS_TRANSITION: i32 = 1 << 29;
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        let root = owner.context.rooted()?;
        let display = Context::from_borrowed(root.as_abi()).display_id()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        owner.sys_ui_state.set_flag(AWAKE, awake)
            .set_flag(WAKEFULNESS_TRANSITION, transitioning).commit_update(display)
    }
}

impl ScreenObserver for Callbacks {
    fn on_screen_turning_on(&self) -> Result<(), CallbackFailure> {
        self.screen_event(OverviewEvent::ScreenTurningOn)
    }
    fn on_screen_turned_on(&self) -> Result<(), CallbackFailure> {
        self.screen_event(OverviewEvent::ScreenTurnedOn)
    }
    fn on_screen_turning_off(&self) -> Result<(), CallbackFailure> {
        self.screen_event(OverviewEvent::ScreenTurningOff)
    }
}

impl WakefulnessObserver for Callbacks {
    fn on_started_waking_up(&self) -> Result<(), CallbackFailure> {
        self.wakefulness_changed(true, true)
    }
    fn on_finished_waking_up(&self) -> Result<(), CallbackFailure> {
        self.wakefulness_changed(true, false)
    }
    fn on_started_going_to_sleep(&self) -> Result<(), CallbackFailure> {
        self.wakefulness_changed(false, true)
    }
    fn on_finished_going_to_sleep(&self) -> Result<(), CallbackFailure> {
        self.wakefulness_changed(false, false)
    }
}

struct PackageReceiver(Weak<OverviewProxyService>);
impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _source: &Reference) -> Result<(), ReceiverCallbackError> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        (|| {
            if delivery.intent.action.as_deref() == Some(PACKAGE_ADDED) {
                return owner.update_enabled_and_binding();
            }
            let Some(Some(changed)) = &delivery.intent.extra_changed_component_name_list else { return Ok(()); };
            let root = owner.context.rooted()?;
            let base = Context::from_borrowed(root.as_abi());
            let manager = base.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(null_pointer_failure)?;
            let intent = Intent::new_action(Some(&units(QUICKSTEP)))?;
            let services = manager.query_intent_services(Some(&intent), 0)?;
            let candidate = services.first().ok_or_else(null_pointer_failure)?.service_name()?;
            if changed.iter().flatten().any(|component| component.encode_utf16().eq(candidate.iter().copied())) {
                owner.update_enabled_and_binding()?;
            }
            Ok(())
        })().map_err(ReceiverCallbackError::Original)
    }
}

struct SystemUiBinder(Weak<OverviewProxyService>);
impl BinderImplementation for SystemUiBinder {
    fn on_transact(&self, code: u32, input: &BorrowedParcel<'_>, _output: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        let Some(event) = SystemUiEvent::read(code, input)? else {
            return Ok(Err(StatusCode::UNKNOWN_TRANSACTION));
        };
        let Some(owner) = self.0.upgrade() else { return Ok(Ok(())); };
        let caller = native_user_handle::get_user_id(native_framework_binder_client::calling_uid() as i32);
        if owner.fields().bound_user != Some(caller) {
            native_log_output::warning(native_log_output::MAIN, NAME, &format!("Rejecting ISystemUiProxy transaction {code} for user {caller}"));
            return Ok(Ok(()));
        }
        let _identity = native_framework_binder_client::BinderCallingIdentity::clear();
        let same = self.0.clone();
        let event = Mutex::new(Some(event));
        owner.executor.execute(Runnable::new(move || {
            let event = event.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let (Some(owner), Some(event)) = (same.upgrade(), event) {
                owner.dispatch_system_ui(event)?;
            }
            Ok(())
        }))?;
        Ok(Ok(()))
    }
}

impl ServiceConnectionCallbacks for ConnectionCallbacks {
    const CLASS_NAME: &'static str = CONNECTION;

    fn on_connection_event(&self, event: ServiceConnectionEvent) -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        match event {
            ServiceConnectionEvent::Connected(_, endpoint) => owner.connected(endpoint.ok_or_else(null_pointer_failure)?),
            ServiceConnectionEvent::Disconnected(_) => { owner.fields().bound_user = None; Ok(()) }
            ServiceConnectionEvent::BindingDied(_) | ServiceConnectionEvent::NullBinding(_) => {
                owner.fields().bound_user = None;
                owner.retry_with_backoff()
            }
        }
    }
}

fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
