// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedController create/constructor and synchronous ShellInit.
//! Input/token-map SDK counterparts are paired with this whole startup group;
//! the final Root/Application/Factory consumer is delivered separately.
use crate::{
    background_window_manager::BackgroundWindowManager,
    display_change_controller::OnDisplayChangingListener,
    display_controller::{DisplayController, OnDisplaysChangedListener},
    display_layout::DisplayLayout,
    handler_executor::{HandlerExecutor, Runnable},
    one_handed_accessibility_util::OneHandedAccessibilityUtil,
    one_handed_animation_controller::OneHandedAnimationController,
    one_handed_display_area_organizer::OneHandedDisplayAreaOrganizer,
    one_handed_settings_util::OneHandedSettingsUtil,
    one_handed_state::{OneHandedState, STATE_ACTIVE, STATE_ENTERING, STATE_EXITING, STATE_NONE},
    one_handed_timeout_handler::{OneHandedTimeoutHandler, TimeoutListener},
    one_handed_touch_handler::{OneHandedTouchEventCallback, OneHandedTouchHandler},
    one_handed_transition_callback::{OneHandedTransitionCallback, TransitionBounds},
    one_handed_tutorial_handler::OneHandedTutorialHandler,
    one_handed_ui_event_logger::OneHandedUiEventLogger,
    shell_command_handler::ShellCommandHandler,
    shell_controller::{
        ConfigurationChangeListener, KeyguardChangeListener, ShellController, UserChangeListener,
    },
    shell_init::ShellInit,
    task_stack_listener_impl::{TaskStackListenerCallback, TaskStackListenerImpl},
};
use native_accessibility_manager_client::{AccessibilityManager, StateListener};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_content_sdk::{ContentResolver, NativeContentObserverTransport};
use native_context_sdk::Context;
use native_display_change_sdk::{DisplayAreaInfo, WindowContainerTransaction};
use native_handler_runtime::{CallbackFailure, Handler};
use native_ui_event_logger_sdk::UiEventLogger;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TAG: &str = "OneHandedController";
// Existing bionic libc interface (unistd.h:192), not a new owner/API bridge.
// UserHandle.myUserId -> Process.myUid -> Os.getuid uses this same kernel UID.
extern "C" {
    fn getuid() -> u32;
}
/// Original nullable OneHandedEventCallback supplied by a real Shell consumer.
pub trait OneHandedEventCallback: Send + Sync {
    /// Invoked through the original main Executor on notification expansion.
    fn notify_expand_notification(&self) -> Result<(), CallbackFailure>;
}
struct Fields {
    enabled: bool,
    swipe_enabled: bool,
    shortcut_enabled: bool,
    task_change_to_exit: bool,
    locked_disabled: bool,
    keyguard_showing: bool,
    user: i32,
    offset_fraction: f32,
    event_callback: Option<Arc<dyn OneHandedEventCallback>>,
}
struct Observers {
    activated: Arc<NativeContentObserverTransport>,
    enabled: Arc<NativeContentObserverTransport>,
    swipe: Arc<NativeContentObserverTransport>,
    shortcut: Arc<NativeContentObserverTransport>,
}
struct ControllerCallbacks {
    owner: Weak<OneHandedController>,
}
// A listener retained by DisplayController must retain its original enclosing
// controller even when synchronous initial replay throws before later roots
// are registered. It delegates to the SAME inward callback allocation. Only
// the external registration owns this binding; the controller caches it weakly.
struct RegisteredDisplayCallbacks {
    callbacks: Arc<ControllerCallbacks>,
    _controller: Arc<OneHandedController>,
}
// The Framework AccessibilityManager's original static map is an external
// strong root, unlike this controller's own inward final-listener field.
// Frame retains this SAME controller/enclosing APP for the registration and
// for every typed Handler message referencing that same listener dispatcher.
struct AccessibilityRegistrationRoot {
    _controller: Arc<OneHandedController>,
    _application: SharedReference,
}
// API: M:android.view.accessibility.AccessibilityManager#addAccessibilityStateChangeListener(android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener)
unsafe extern "C" fn retain_accessibility_registration(value: *const std::ffi::c_void) {
    Arc::increment_strong_count(value.cast::<AccessibilityRegistrationRoot>());
}
// API: M:android.view.accessibility.AccessibilityManager#addAccessibilityStateChangeListener(android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener)
unsafe extern "C" fn release_accessibility_registration(value: *const std::ffi::c_void) {
    drop(Arc::from_raw(value.cast::<AccessibilityRegistrationRoot>()));
}
struct OneHandedImpl {
    _controller: Weak<OneHandedController>,
}
/// Internal graph projection of the SAME final OneHandedImpl/controller. Its
/// residency must not pin Application back through Initializer/WMComponent.
pub struct OneHandedResident {
    implementation: Arc<OneHandedImpl>,
    _controller: Arc<OneHandedController>,
}
impl OneHandedResident {
    /// Original implementation identity, never an alternate controller state.
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.implementation) as usize
    }
}
/// Original escaped OneHanded interface with the same implementation and owner.
/// Future public operations are not represented by successful empty methods.
pub struct OneHanded {
    implementation: Arc<OneHandedImpl>,
    _controller: Arc<OneHandedController>,
    // The loaded Application source outlives same-owner field release callbacks.
    _source: native_application_abi::SharedReference,
}
impl OneHanded {
    /// Stable identity of the original final mImpl allocation across getters.
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.implementation) as usize
    }
}
/// Same original controller; inward fields avoid cycles while the original
/// AccessibilityManager static registration strongly retains this same owner
/// and Application. Every accepted callback retains that same source.
pub struct OneHandedController {
    context: InwardApplicationContext,
    command: Weak<ShellCommandHandler>,
    shell: Weak<ShellController>,
    display: Weak<DisplayController>,
    organizer: Arc<OneHandedDisplayAreaOrganizer>,
    touch: Arc<OneHandedTouchHandler>,
    tutorial: Arc<OneHandedTutorialHandler>,
    settings: Arc<OneHandedSettingsUtil>,
    _accessibility_util: Arc<OneHandedAccessibilityUtil>,
    timeout: Arc<OneHandedTimeoutHandler>,
    state: Arc<OneHandedState>,
    logger: Arc<OneHandedUiEventLogger>,
    task_stack: Weak<TaskStackListenerImpl>,
    executor: Arc<HandlerExecutor>,
    handler: Handler,
    accessibility: OnceCell<AccessibilityManager>,
    observers: OnceCell<Observers>,
    accessibility_listener: OnceCell<StateListener>,
    callbacks: Arc<ControllerCallbacks>,
    display_registration: Mutex<Weak<RegisteredDisplayCallbacks>>,
    fields: Mutex<Fields>,
    source: SourceBinding,
    implementation: Arc<OneHandedImpl>,
    outward: Mutex<Weak<OneHanded>>,
}
impl OneHandedController {
    /// Component-resident binding of the original inner interface. No external
    /// API conversion is available on this inward view.
    pub fn as_resident(self: &Arc<Self>) -> Arc<OneHandedResident> {
        Arc::new(OneHandedResident {
            implementation: self.implementation.clone(),
            _controller: self.clone(),
        })
    }
    /// Original asOneHanded returns the same final mImpl. Only an actual escaped
    /// view acquires the strong Application/code lease; its cache is weak.
    pub fn as_one_handed(self: &Arc<Self>) -> Result<Arc<OneHanded>, CallbackFailure> {
        let source = self.source.rooted_shared().ok_or_else(retired)?;
        let mut cache = lock(&self.outward);
        if let Some(value) = cache.upgrade() {
            return Ok(value);
        }
        let value = Arc::new(OneHanded {
            implementation: self.implementation.clone(),
            _controller: self.clone(),
            _source: source,
        });
        *cache = Arc::downgrade(&value);
        Ok(value)
    }
    /// Original create evaluates its helper/owner constructions before
    /// the support-property filter in WMShellBaseModule. No feature is forced off.
    #[allow(clippy::too_many_arguments)] // Original twelve business arguments plus the existing source.
    pub fn create(
        context: InwardApplicationContext,
        init: &ShellInit,
        command: &Arc<ShellCommandHandler>,
        shell: &Arc<ShellController>,
        window_manager: native_context_sdk::WindowManager,
        display: &Arc<DisplayController>,
        layout: &DisplayLayout,
        task_stack: &Arc<TaskStackListenerImpl>,
        jank_monitor: native_interaction_jank_monitor_sdk::InteractionJankMonitor,
        ui_logger: UiEventLogger,
        executor: Arc<HandlerExecutor>,
        handler: Handler,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let settings = OneHandedSettingsUtil::new();
        let accessibility = OneHandedAccessibilityUtil::new(&context)?;
        let timeout = OneHandedTimeoutHandler::new(executor.clone(), source.clone());
        let state = OneHandedState::new();
        let background = BackgroundWindowManager::new(context.clone())?;
        let tutorial =
            OneHandedTutorialHandler::new(context.clone(), &settings, window_manager, background)?;
        let rooted = context.rooted()?;
        let animation =
            OneHandedAnimationController::new(&Context::from_borrowed(rooted.as_abi()))?;
        drop(rooted);
        let touch = OneHandedTouchHandler::new(timeout.clone(), executor.clone(), source.clone())?;
        let organizer = OneHandedDisplayAreaOrganizer::new(
            context.clone(),
            layout,
            settings.clone(),
            animation,
            tutorial.clone(),
            jank_monitor,
            executor.clone(),
            source.clone(),
        )?;
        let logger = OneHandedUiEventLogger::new(ui_logger);
        Self::new(
            context,
            init,
            command,
            shell,
            display,
            organizer,
            touch,
            tutorial,
            settings,
            accessibility,
            timeout,
            state,
            logger,
            task_stack,
            executor,
            handler,
            source,
        )
    }
    #[allow(clippy::too_many_arguments)] // Original constructor values, without replacing providers.
    fn new(
        context: InwardApplicationContext,
        init: &ShellInit,
        command: &Arc<ShellCommandHandler>,
        shell: &Arc<ShellController>,
        display: &Arc<DisplayController>,
        organizer: Arc<OneHandedDisplayAreaOrganizer>,
        touch: Arc<OneHandedTouchHandler>,
        tutorial: Arc<OneHandedTutorialHandler>,
        settings: Arc<OneHandedSettingsUtil>,
        accessibility_util: Arc<OneHandedAccessibilityUtil>,
        timeout: Arc<OneHandedTimeoutHandler>,
        state: Arc<OneHandedState>,
        logger: Arc<OneHandedUiEventLogger>,
        task_stack: &Arc<TaskStackListenerImpl>,
        executor: Arc<HandlerExecutor>,
        handler: Handler,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same| Self {
            context,
            command: Arc::downgrade(command),
            shell: Arc::downgrade(shell),
            display: Arc::downgrade(display),
            organizer,
            touch,
            tutorial,
            settings,
            _accessibility_util: accessibility_util,
            timeout,
            state,
            logger,
            task_stack: Arc::downgrade(task_stack),
            executor,
            handler,
            source,
            callbacks: Arc::new(ControllerCallbacks {
                owner: same.clone(),
            }),
            display_registration: Mutex::new(Weak::new()),
            implementation: Arc::new(OneHandedImpl {
                _controller: same.clone(),
            }),
            outward: Mutex::new(Weak::new()),
            accessibility: OnceCell::new(),
            observers: OnceCell::new(),
            accessibility_listener: OnceCell::new(),
            fields: Mutex::new(Fields {
                enabled: false,
                swipe_enabled: false,
                shortcut_enabled: false,
                task_change_to_exit: false,
                locked_disabled: false,
                keyguard_showing: false,
                user: 0,
                offset_fraction: 0.0,
                event_callback: None,
            }),
        });
        {
            let context = owner.context.rooted()?;
            let view = Context::from_borrowed(context.as_abi());
            let manager = AccessibilityManager::get_instance_from_context(view.as_abi())?;
            assert!(
                owner.accessibility.set(manager).is_ok(),
                "original manager assignment"
            );
            let fraction = owner.settings.translation_fraction(&view)?;
            let percentage = native_system_properties_read_sdk::get_int(
                "persist.debug.one_handed_offset_percentage",
                native_java_math_sdk::round_float(fraction * 100.0),
            )?;
            lock(&owner.fields).user = unsafe { getuid() as i32 / 100_000 };
            lock(&owner.fields).offset_fraction = percentage as f32 / 100.0;
            let resolver = view
                .content_resolver()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let enabled = owner.settings.enabled(&resolver, owner.user())?;
            lock(&owner.fields).enabled = enabled;
            let swipe = owner
                .settings
                .swipe_to_notification(&resolver, owner.user())?;
            lock(&owner.fields).swipe_enabled = swipe;
            let observers = Observers {
                activated: owner.observer(Change::Activated)?,
                enabled: owner.observer(Change::Enabled)?,
                swipe: owner.observer(Change::Swipe)?,
                shortcut: owner.observer(Change::Shortcut)?,
            };
            assert!(
                owner.observers.set(observers).is_ok(),
                "original four final observers"
            );
            let callbacks = Arc::downgrade(&owner);
            let listener = StateListener::new(move |enabled| {
                callbacks
                    .upgrade()
                    .ok_or_else(retired)?
                    .accessibility_changed(enabled)
            });
            assert!(
                owner.accessibility_listener.set(listener).is_ok(),
                "original final listener"
            );
            let same = owner.clone();
            init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?;
        }
        Ok(owner)
    }
    fn observer(
        self: &Arc<Self>,
        change: Change,
    ) -> Result<Arc<NativeContentObserverTransport>, CallbackFailure> {
        let same = Arc::downgrade(self);
        NativeContentObserverTransport::new_fallible_handler_rooted(
            self.handler.clone(),
            Arc::new(move || {
                let owner = same.upgrade().ok_or_else(retired)?;
                Ok(Arc::new(move |_payload| {
                    owner
                        .changed(change)
                }))
            }),
            self.source.reference(),
        )
        .map_err(native_context_sdk::Error::into_callback_failure)
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.invoke(|| {
            self.command
                .upgrade()
                .ok_or_else(retired)?
                .add_dump_callback(
                    Arc::new(move |_writer, _prefix| {
                        Err(
                            unpaired("OneHanded diagnostic dump readout is not migrated"),
                        )
                    }),
                    TAG,
                )?;
            self.display
                .upgrade()
                .ok_or_else(retired)?
                .add_display_window_listener(self.registered_display_callback())?;
            self.display
                .upgrade()
                .ok_or_else(retired)?
                .add_display_changing_controller(self.clone());
            self.touch
                .register_touch_event_listener(Some(self.callbacks.clone()));
            self.organizer
                .register_transition_callback(Some(self.touch.clone()));
            self.organizer
                .register_transition_callback(Some(self.tutorial.clone()));
            self.organizer
                .register_transition_callback(Some(self.callbacks.clone()));
            if lock(&self.fields).task_change_to_exit {
                self.task_stack
                    .upgrade()
                    .ok_or_else(retired)?
                    .add_listener(self.callbacks.clone())?;
            }
            self.register_setting_observers(self.user())?;
            self.timeout
                .register_timeout_listener(Some(self.callbacks.clone()));
            self.update_settings()?;
            let rooted = self.context.rooted()?;
            let id = Context::from_borrowed(rooted.as_abi())
                .display_id()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            self.update_display_layout(id)?;
            let manager = self
                .accessibility
                .get()
                .expect("constructor manager");
            let _ = manager.add_accessibility_state_change_listener(
                self.accessibility_listener
                    .get()
                    .expect("constructor listener"),
                &self.accessibility_registration_root()?,
                &self.source,
            );
            self.state.add_s_listeners(Some(self.tutorial.clone()));
            let shell = self.shell.upgrade().ok_or_else(retired)?;
            shell.add_configuration_change_listener(self.clone());
            shell.add_keyguard_change_listener(self.clone());
            shell.add_user_change_listener(self.clone());
            shell.add_external_interface(
                "extra_shell_one_handed",
                Arc::new(|| {
                    Err(
                        unpaired("IOneHanded external-interface creation is not migrated"),
                    )
                }),
                TAG,
            )
        })
    }
    fn resolver(&self) -> Result<ContentResolver, CallbackFailure> {
        let context = self.context.rooted()?;
        Context::from_borrowed(context.as_abi())
            .content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    fn user(&self) -> i32 {
        lock(&self.fields).user
    }
    fn register_setting_observers(&self, user: i32) -> Result<(), CallbackFailure> {
        let observers = self
            .observers
            .get()
            .expect("original final observer fields");
        for (key, observer) in [
            ("one_handed_mode_activated", &observers.activated),
            ("one_handed_mode_enabled", &observers.enabled),
            ("swipe_bottom_to_notification_enabled", &observers.swipe),
            ("accessibility_button_targets", &observers.shortcut),
            ("accessibility_shortcut_target_service", &observers.shortcut),
        ] {
            self.settings.register_key_observer(
                key,
                Some(&self.resolver()?),
                observer.clone(),
                user,
            )?;
        }
        Ok(())
    }
    fn unregister_setting_observers(&self) -> Result<(), CallbackFailure> {
        let observers = self
            .observers
            .get()
            .expect("original final observer fields");
        for observer in [&observers.enabled, &observers.swipe, &observers.shortcut] {
            self.settings
                .unregister_key_observer(Some(&self.resolver()?), observer)?;
        }
        Ok(())
    }
    fn update_settings(&self) -> Result<(), CallbackFailure> {
        self.set_enabled(self.settings.enabled(&self.resolver()?, self.user())?)?;
        self.timeout
            .set_timeout(self.settings.timeout(&self.resolver()?, self.user())?)?;
        let taps = self
            .settings
            .taps_app_to_exit(&self.resolver()?, self.user())?;
        let stack = self.task_stack.upgrade().ok_or_else(retired)?;
        let callback: Arc<dyn TaskStackListenerCallback> = self.callbacks.clone();
        if taps {
            stack.add_listener(callback)?;
        } else {
            stack.remove_listener(&callback)?;
        }
        lock(&self.fields).task_change_to_exit = taps;
        let swipe = self
            .settings
            .swipe_to_notification(&self.resolver()?, self.user())?;
        lock(&self.fields).swipe_enabled = swipe;
        self.shortcut_changed()
    }
    fn set_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        lock(&self.fields).enabled = enabled;
        self.update_one_handed_enabled()
    }
    fn update_one_handed_enabled(&self) -> Result<(), CallbackFailure> {
        if self.state.state() == STATE_ENTERING || self.state.state() == STATE_ACTIVE {
            let callbacks = self.callbacks.clone();
            self.executor.execute(Runnable::new(move || {
                callbacks.owner.upgrade().ok_or_else(retired)?.stop(1)
            }))?;
        }
        let notify = {
            let fields = lock(&self.fields);
            fields.enabled && !fields.swipe_enabled
        };
        if notify {
            self.notify_shortcut_state(self.state.state())?;
        }
        let enabled = lock(&self.fields).enabled;
        self.touch.on_one_handed_enabled(enabled)?;
        if !lock(&self.fields).enabled {
            return self.organizer.unregister_organizer();
        }
        if self.organizer.token_map_is_empty()? {
            self.organizer.register_organizer(3)?;
        }
        Ok(())
    }
    fn update_display_layout(&self, id: i32) -> Result<(), CallbackFailure> {
        let layout = self
            .display
            .upgrade()
            .ok_or_else(retired)?
            .get_display_layout(id);
        let Some(layout) = layout else {
            let _ = native_log_output::warning(native_log_output::SYSTEM, TAG, "Failed to get new DisplayLayout.");
            return Ok(());
        };
        self.organizer.set_display_layout(&layout)?;
        self.tutorial.on_display_changed(&layout);
        Ok(())
    }
    fn shortcut_changed(&self) -> Result<(), CallbackFailure> {
        let shortcut = self
            .settings
            .shortcut_enabled(&self.resolver()?, self.user())?;
        lock(&self.fields).shortcut_enabled = shortcut;
        self.logger
            .write_event(if lock(&self.fields).shortcut_enabled {
                20
            } else {
                21
            });
        Ok(())
    }
    fn notify_shortcut_state(&self, state: i32) -> Result<(), CallbackFailure> {
        if !lock(&self.fields).shortcut_enabled {
            return Ok(());
        }
        let _ = self.settings.set_activated(
            &self.resolver()?,
            i32::from(state == STATE_ACTIVE),
            self.user(),
        )?;
        Ok(())
    }
    fn changed(&self, change: Change) -> Result<(), CallbackFailure> {
        self.invoke(|| match change {
            Change::Enabled => {
                let enabled = self.settings.enabled(&self.resolver()?, self.user())?;
                self.logger.write_event(if enabled { 8 } else { 9 });
                self.set_enabled(enabled)
            }
            Change::Swipe => {
                let enabled = self
                    .settings
                    .swipe_to_notification(&self.resolver()?, self.user())?;
                lock(&self.fields).swipe_enabled = enabled;
                self.notify_shortcut_state(self.state.state())?;
                self.logger.write_event(if enabled { 18 } else { 19 });
                Ok(())
            }
            Change::Shortcut => self.shortcut_changed(),
            Change::Activated => self.activated_changed(),
        })
    }
    fn activated_changed(&self) -> Result<(), CallbackFailure> {
        if !lock(&self.fields).shortcut_enabled {
            let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                "Shortcut not enabled, skip onActivatedActionChanged()");
            return Ok(());
        }
        if !lock(&self.fields).enabled {
            let success = self.settings.set_enabled(&self.resolver()?, 1, self.user())?;
            let _ = native_log_output::debug(native_log_output::SYSTEM, TAG,
                &format!("Auto enabled One-handed mode by shortcut trigger, success={success}"));
        }
        if lock(&self.fields).swipe_enabled {
            let callback = { lock(&self.fields).event_callback.clone() };
            if callback.is_some() {
                let callbacks = self.callbacks.clone();
                self.executor.execute(Runnable::new(move || {
                    let owner = callbacks.owner.upgrade().ok_or_else(retired)?;
                    let callback = { lock(&owner.fields).event_callback.clone() }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    callback.notify_expand_notification()
                }))?;
            }
            return Ok(());
        }
        let activated = self.state.state() == STATE_ACTIVE;
        let request = self.settings.activated(&self.resolver()?, self.user())?;
        if activated ^ request {
            if request {
                return Err(unpaired("OneHanded start announcement/offset transition is not migrated"));
            }
            return self.stop(1);
        }
        Ok(())
    }
    /// Original nullable callback assignment; no callback is invented at startup.
    pub fn register_event_callback(&self, callback: Option<Arc<dyn OneHandedEventCallback>>) {
        let previous = std::mem::replace(&mut lock(&self.fields).event_callback, callback);
        drop(previous);
    }
    fn accessibility_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.invoke(|| {
            let timeout = self.settings.timeout(&self.resolver()?, self.user())?;
            let timeout = if enabled {
                self.accessibility
                    .get()
                    .expect("constructor manager")
                    .recommended_timeout_millis(timeout.wrapping_mul(1000), 4)
                    / 1000
            } else {
                timeout
            };
            self.timeout.set_timeout(timeout)
        })
    }
    fn stop(&self, _event: i32) -> Result<(), CallbackFailure> {
        self.invoke(|| {
            if self.state.is_transitioning() || self.state.state() == STATE_NONE {
                return Ok(());
            }
            self.state.set_state(STATE_EXITING)?;
            Err(unpaired(
                "OneHanded announcement/offset transition is not migrated",
            ))
        })
    }
    /// Original direct callback registration used by the PiP/Bubble same-owner ctor graph.
    pub fn register_transition_callback(
        &self,
        callback: Option<Arc<dyn OneHandedTransitionCallback>>,
    ) {
        self.organizer.register_transition_callback(callback);
    }
    /// Original locked-disabled value, not the support-property filter.
    pub fn is_locked_disabled(&self) -> bool {
        lock(&self.fields).locked_disabled
    }
    /// Original actual context/user-specific enabled setting last committed by this owner.
    pub fn is_one_handed_enabled(&self) -> bool {
        lock(&self.fields).enabled
    }
    /// Original fractional offset after the actual resource/property reads.
    pub fn offset_fraction(&self) -> f32 {
        lock(&self.fields).offset_fraction
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(retired)
    }
    fn registered_display_callback(self: &Arc<Self>) -> Arc<dyn OnDisplaysChangedListener> {
        let mut cache = lock(&self.display_registration);
        if let Some(listener) = cache.upgrade() {
            return listener;
        }
        let listener = Arc::new(RegisteredDisplayCallbacks {
            callbacks: self.callbacks.clone(),
            _controller: self.clone(),
        });
        *cache = Arc::downgrade(&listener);
        listener
    }
    fn accessibility_registration_root(self: &Arc<Self>) -> Result<SharedReference, CallbackFailure> {
        let application = self.source.rooted_shared().ok_or_else(retired)?;
        Ok(unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(AccessibilityRegistrationRoot {
                _controller: self.clone(), _application: application,
            })).cast(),
            retain_accessibility_registration,
            release_accessibility_registration,
        )) })
    }
    fn invoke<T>(
        &self,
        body: impl FnOnce() -> Result<T, CallbackFailure>,
    ) -> Result<T, CallbackFailure> {
        body()
    }
}
#[derive(Clone, Copy)]
enum Change {
    Activated,
    Enabled,
    Swipe,
    Shortcut,
}
impl OnDisplaysChangedListener for ControllerCallbacks {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        if id != 0 {
            return Ok(());
        }
        let owner = self.owner.upgrade().ok_or_else(retired)?;
        owner.invoke(|| owner.update_display_layout(id))
    }
    fn on_display_configuration_changed(
        &self,
        id: i32,
        _configuration: Option<&Configuration>,
    ) -> Result<(), CallbackFailure> {
        self.on_display_added(id)
    }
}
impl OnDisplaysChangedListener for RegisteredDisplayCallbacks {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        self.callbacks.on_display_added(id)
    }
    fn on_display_configuration_changed(&self, id: i32,
        configuration: Option<&Configuration>) -> Result<(), CallbackFailure> {
        self.callbacks.on_display_configuration_changed(id, configuration)
    }
}
impl OneHandedTransitionCallback for ControllerCallbacks {
    fn on_start_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(retired)?;
        owner.invoke(|| {
            owner.state.set_state(STATE_ACTIVE)?;
            owner.notify_shortcut_state(STATE_ACTIVE)
        })
    }
    fn on_stop_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(retired)?;
        owner.invoke(|| {
            owner.state.set_state(STATE_NONE)?;
            owner.notify_shortcut_state(STATE_NONE)
        })
    }
}
impl OneHandedTouchEventCallback for ControllerCallbacks {
    fn on_stop(&self) -> Result<(), CallbackFailure> {
        self.owner.upgrade().ok_or_else(retired)?.stop(2)
    }
}
impl TimeoutListener for ControllerCallbacks {
    fn on_timeout(&self, _seconds: i32) -> Result<(), CallbackFailure> {
        self.owner.upgrade().ok_or_else(retired)?.stop(6)
    }
}
impl TaskStackListenerCallback for ControllerCallbacks {
    fn on_task_created(
        &self,
        _id: i32,
        _component: Option<&Reference>,
    ) -> Result<(), CallbackFailure> {
        self.owner.upgrade().ok_or_else(retired)?.stop(5)
    }
    fn on_task_moved_to_front_id(&self, _id: i32) -> Result<(), CallbackFailure> {
        self.owner.upgrade().ok_or_else(retired)?.stop(5)
    }
}
impl KeyguardChangeListener for OneHandedController {
    fn on_keyguard_visibility_changed(
        &self,
        visible: bool,
        _occluded: bool,
        _animating: bool,
    ) -> Result<(), CallbackFailure> {
        lock(&self.fields).keyguard_showing = visible;
        self.stop(1)
    }
}
impl ConfigurationChangeListener for OneHandedController {
    fn on_configuration_changed(
        &self,
        configuration: &Configuration,
    ) -> Result<(), CallbackFailure> {
        if !lock(&self.fields).enabled || configuration.orientation() == 2 {
            return Ok(());
        }
        self.invoke(|| self.tutorial.on_configuration_changed())
    }
}
impl UserChangeListener for OneHandedController {
    fn on_user_changed(&self, user: i32, _context: &Context) -> Result<(), CallbackFailure> {
        self.invoke(|| {
            self.unregister_setting_observers()?;
            lock(&self.fields).user = user;
            self.register_setting_observers(user)?;
            self.update_settings()?;
            self.update_one_handed_enabled()
        })
    }
}
impl OnDisplayChangingListener for OneHandedController {
    fn on_display_change(
        &self,
        _id: i32,
        _from: i32,
        to: i32,
        _info: Option<&DisplayAreaInfo>,
        _transaction: &WindowContainerTransaction,
    ) -> Result<(), CallbackFailure> {
        self.invoke(|| {
            if !self.settings.enabled(&self.resolver()?, self.user())?
                || self
                    .settings
                    .swipe_to_notification(&self.resolver()?, self.user())?
            {
                return Ok(());
            }
            if self.state.state() == STATE_ACTIVE {
                self.logger.write_event(4);
            }
            if self.organizer.display_layout().rotation() == to {
                return Ok(());
            }
            Err(unpaired(
                "OneHanded rotateTo/finishOffset API pair is not migrated",
            ))
        })
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original OneHanded enclosing Application/controller retired",
    ))
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        format!("NativeDiagnostic: {message}"),
    ))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
