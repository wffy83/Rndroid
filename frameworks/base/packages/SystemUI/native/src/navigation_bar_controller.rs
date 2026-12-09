// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavigationBarController.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationBarController's original per-display creation and retirement.
use crate::{
    command_queue::{CommandCallback, CommandQueue},
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    configuration_controller::{ConfigurationControllerImpl, ConfigurationListener},
    nav_bar_helper::{DisplayEvent, DisplayState},
    navigation_bar_lifecycle::{DisplayBindings, NavigationBar},
    navigation_bar_view::ButtonState,
    navigation_bar_inflater_view::GESTURAL_MODE,
    navigation_button_effects::NavigationButtonCallbacks,
    navigation_mode_controller::{ModeChangedListener, NavigationModeController},
    settings::display_tracker::{DisplayTracker, DisplayValues},
};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::{Context, Error};
use native_display_client::Display;
use native_handler_runtime::CallbackFailure;
use native_status_bar_icon_sdk::registration::RegisterStatusBarResult;
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{MainLocalBinding, MainLocalValue, MainValueFactory};
use native_window_manager_service_sdk::get_window_manager_service;
use std::{cell::{Cell, OnceCell, RefCell}, rc::Rc,
    sync::{Arc, atomic::{AtomicBool, Ordering}}};

/// Original NavigationBarComponent factory's per-display provider result.
pub(crate) struct WindowProviders {
    pub policy: Rc<dyn crate::navigation_bar_lifecycle::NavigationBarPolicy>,
    pub button_callbacks: Option<Rc<dyn NavigationButtonCallbacks>>,
}

pub(crate) trait NavigationBarComponentFactory {
    fn providers(&self, display_id: i32, context: &Context) -> Result<WindowProviders, CallbackFailure>;
}

/// Taskbar lifecycle remains owned by the injected TaskbarDelegate.
pub(crate) trait TaskbarDelegate {
    fn hidden_navbar_window_flag(&self) -> Result<bool, CallbackFailure>;
    fn is_initialized(&self) -> bool;
    fn init(&self, display: i32) -> Result<(), CallbackFailure>;
    fn destroy(&self) -> Result<(), CallbackFailure>;
    fn set_toggling_navbar_taskbar(&self, toggling: bool) -> Result<(), CallbackFailure>;
    fn on_configuration_changed(&self, configuration: &Configuration) -> Result<(), CallbackFailure>;
}

pub(super) type CreateBar = dyn Fn(
    DisplayBindings, Option<&RegisterStatusBarResult>, Option<ButtonState>,
) -> Result<NavigationBar, CallbackFailure>;

struct Fields {
    application: InwardApplicationContext,
    display_tracker: Arc<DisplayTracker>,
    factory: Rc<dyn NavigationBarComponentFactory>,
    taskbar: Option<Rc<dyn TaskbarDelegate>>,
    create: Box<CreateBar>,
    bars: RefCell<DisplayValues<Rc<NavigationBar>>>,
    main: Arc<ExecutorImpl>,
    display_state: OnceCell<DisplayState>,
    large_screen: Cell<bool>,
    last_configuration: RefCell<Option<Configuration>>,
    mode: Cell<i32>,
}

impl Fields {
    fn with_context<T>(&self, body: impl FnOnce(&Context) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let root = self.application.rooted()?;
        body(&Context::from_borrowed(root.as_abi()))
    }

    fn configuration(&self) -> Result<Configuration, CallbackFailure> {
        self.with_context(|context| {
            context.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                .ok_or_else(null_pointer_failure)?.configuration()
        })
    }

    fn has_navigation_bar(&self, display: i32) -> Result<bool, CallbackFailure> {
        let manager = get_window_manager_service()?.ok_or_else(null_pointer_failure)?;
        match manager.has_navigation_bar(display) {
            Ok(value) => Ok(value),
            Err(failure) if failure.remote_exception => {
                native_log_output::warning_record(native_log_output::MAIN, "NavigationBarController",
                    "Cannot get WindowManager.");
                Ok(false)
            }
            Err(failure) => Err(failure.original),
        }
    }

    fn display_state(&self) -> Result<&DisplayState, CallbackFailure> {
        self.display_state.get().ok_or_else(null_pointer_failure)
    }

    fn on_display_event(&self, event: DisplayEvent) -> Result<(), CallbackFailure> {
        self.display_state()?.update(event);
        let bars: Vec<_> = self.bars.borrow().iter().map(|(_, bar)| bar.clone()).collect();
        for bar in bars {
            bar.on_display_event(event)?;
        }
        Ok(())
    }

    fn initialize_taskbar(&self) -> Result<bool, CallbackFailure> {
        let Some(taskbar) = &self.taskbar else { return Ok(false); };
        let display = self.display_tracker.default_display_id();
        let enabled = (self.large_screen.get() || taskbar.hidden_navbar_window_flag()?)
            && self.has_navigation_bar(display)?;
        if enabled {
            taskbar.set_toggling_navbar_taskbar(self.bars.borrow().get(display).is_some())?;
            self.remove(display)?;
            taskbar.init(display)?;
            taskbar.set_toggling_navbar_taskbar(false)?;
        } else {
            taskbar.destroy()?;
        }
        Ok(enabled)
    }

    fn create_bars(&self, include_default: bool, result: Option<&RegisterStatusBarResult>)
        -> Result<(), CallbackFailure> {
        let should_create_default = include_default && !self.initialize_taskbar()?;
        let default = self.display_tracker.default_display_id();
        for display in self.display_tracker.all_displays()? {
            if should_create_default || display.id() != default {
                self.create_bar(&display, result, None)?;
            }
        }
        Ok(())
    }

    fn create_bar(&self, display: &Display, result: Option<&RegisterStatusBarResult>,
        saved: Option<ButtonState>) -> Result<(), CallbackFailure> {
        let id = display.id();
        let default = self.display_tracker.default_display_id();
        if !self.has_navigation_bar(id)? || id == default && self.initialize_taskbar()? {
            return Ok(());
        }
        if self.bars.borrow().get(id).is_some() {
            return Ok(());
        }
        let new_bar = self.with_context(|base| {
            let context = if id == default { None } else {
                Some(base.create_display_context(Some(display)).map_err(Error::into_callback_failure)?)
            };
            let providers = self.factory.providers(id, context.as_ref().unwrap_or(base))?;
            (self.create)(DisplayBindings {
                display: id,
                default_display: default,
                context,
                policy: providers.policy,
                buttons: providers.button_callbacks,
                main: self.main.clone(),
            }, result, saved)
        })?;
        let first = self.bars.borrow().is_empty();
        let new_bar = Rc::new(new_bar);
        self.bars.borrow_mut().insert(id, new_bar.clone());
        let ready = (|| {
            let state = self.display_state()?;
            if first {
                state.start()?;
            }
            for event in state.initial() {
                new_bar.on_display_event(event)?;
            }
            Ok(())
        })();
        if let Err(failure) = ready {
            if let Err(cleanup) = self.remove(id) {
                native_log_output::warning_record(native_log_output::MAIN, "NavigationBarController",
                    &format!("Navigation bar cleanup after watcher registration failed: {cleanup}"));
            }
            return Err(failure);
        }
        Ok(())
    }

    fn remove(&self, display: i32) -> Result<(), CallbackFailure> {
        let bar = self.bars.borrow().get(display).cloned();
        if let Some(bar) = bar {
            bar.destroy()?;
            let retired = self.bars.borrow_mut().remove(display);
            drop(retired);
            if self.bars.borrow().is_empty() {
                self.display_state()?.stop()?;
            }
        }
        Ok(())
    }

    fn display_ready(&self, display: i32) -> Result<(), CallbackFailure> {
        let target = self.display_tracker.display(display)?;
        self.large_screen.set(self.configuration()?.smallest_screen_width_dp()? >= 600);
        if let Some(target) = target {
            self.create_bar(&target, None, None)?;
        }
        Ok(())
    }

    fn on_config_changed(&self, configuration: &Configuration) -> Result<(), CallbackFailure> {
        // InterestingConfigChanges uses the current Resources, rather than the
        // callback's possibly overridden Configuration in a specific observer.
        let config = self.configuration()?;
        let large = config.smallest_screen_width_dp()? >= 600;
        let large_changed = self.large_screen.replace(large) != large;
        let previous = self.last_configuration.borrow().clone();
        let recreated = match previous {
            Some(previous) => previous.density_dpi()? != config.density_dpi()?
                || previous.diff(&config)? & (0x4000_0000 | 0x0000_0200) != 0,
            None => true,
        };
        let old = self.last_configuration.replace(Some(config.copy_of()?));
        drop(old);
        if let Some(taskbar) = self.taskbar.as_ref().filter(|taskbar| taskbar.is_initialized()) {
            taskbar.on_configuration_changed(configuration)?;
        }
        if large_changed {
            if self.initialize_taskbar()? { return Ok(()); }
            let default = self.display_tracker.default_display_id();
            if self.bars.borrow().get(default).is_none() {
                if let Some(display) = self.display_tracker.display(default)? {
                    self.create_bar(&display, None, None)?;
                }
            }
        }
        let bars: Vec<_> = self.bars.borrow().iter().map(|(id, bar)| (*id, bar.clone())).collect();
        for (id, bar) in bars {
            if recreated {
                let saved = bar.button_state()?;
                self.remove(id)?;
                if let Some(display) = self.display_tracker.display(id)? {
                    self.create_bar(&display, None, Some(saved))?;
                }
            } else {
                bar.reposition()?;
            }
        }
        Ok(())
    }

    fn update_accessibility_button_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        const USER_CURRENT: i32 = -2;
        const NAVIGATION_BAR: i32 = 0;
        const GESTURE: i32 = 2;
        const NAME: &str = "accessibility_button_mode";
        self.with_context(|context| {
            let resolver = context.content_resolver().map_err(Error::into_callback_failure)?.resolver_client();
            let setting = native_settings_app_sdk::secure_int_for_user(&resolver, NAME, NAVIGATION_BAR, USER_CURRENT)?;
            let next = match (mode == GESTURAL_MODE, setting) {
                (true, NAVIGATION_BAR) => GESTURE,
                (false, GESTURE) => NAVIGATION_BAR,
                _ => return Ok(()),
            };
            native_settings_app_sdk::secure_put_int_for_user(&resolver, NAME, next, USER_CURRENT)?;
            Ok(())
        })
    }

    fn apply_navigation_mode(&self, old_mode: i32) -> Result<(), CallbackFailure> {
        if old_mode != self.mode.get() && !self.initialize_taskbar()? {
            let display = self.display_tracker.default_display_id();
            if self.bars.borrow().get(display).is_none() {
                if let Some(display) = self.display_tracker.display(display)? {
                    self.create_bar(&display, None, None)?;
                }
            }
        }
        let bars: Vec<_> = self.bars.borrow().iter().map(|(_, bar)| bar.clone()).collect();
        for bar in bars {
            bar.refresh_navigation_mode()?;
        }
        Ok(())
    }
}

struct Callbacks {
    owner: MainLocalBinding<Fields>,
    main: Arc<ExecutorImpl>,
    active: Arc<AtomicBool>,
}
impl Callbacks {
    fn call(&self, body: impl FnOnce(&Fields) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        self.owner.with(body)
    }
}

impl ModeChangedListener for Callbacks {
    fn on_navigation_mode_changed(&self, mode: i32) -> Result<(), CallbackFailure> {
        self.call(|fields| {
            let old_mode = fields.mode.replace(mode);
            if old_mode == mode { return Ok(()); }
            fields.update_accessibility_button_mode(mode)?;
            let owner = self.owner.clone();
            let active = self.active.clone();
            self.main.execute(Runnable::new(move || {
                if !active.load(Ordering::Relaxed) { return Ok(()); }
                owner.with(|fields| fields.apply_navigation_mode(old_mode))
            }))
        })
    }
}

impl CommandCallback for Callbacks {
    fn on_display_removed(&self, display: i32) -> Result<(), CallbackFailure> {
        self.call(|fields| fields.remove(display))
    }

    fn on_display_ready(&self, display: i32) -> Result<(), CallbackFailure> {
        self.call(|fields| fields.display_ready(display))
    }
}

impl ConfigurationListener for Callbacks {
    fn on_config_changed(&self, configuration: &Configuration) -> Result<(), CallbackFailure> {
        self.call(|fields| fields.on_config_changed(configuration))
    }
}

/// Same scoped NavigationBarController held by CentralSurfaces and its original consumers.
/// The callbacks hold only the same controller's weak MAIN binding.
pub(crate) struct NavigationBarController {
    fields: MainLocalValue<Fields>,
    callbacks: Arc<Callbacks>,
    command: Arc<CommandQueue>,
    configuration: Arc<ConfigurationControllerImpl>,
    modes: Arc<NavigationModeController>,
}

impl NavigationBarController {
    pub(crate) fn new(
        application: InwardApplicationContext,
        display_tracker: Arc<DisplayTracker>,
        command: Arc<CommandQueue>,
        configuration: Arc<ConfigurationControllerImpl>,
        modes: Arc<NavigationModeController>,
        main: Arc<ExecutorImpl>,
        values: MainValueFactory,
        factory: Rc<dyn NavigationBarComponentFactory>,
        taskbar: Option<Rc<dyn TaskbarDelegate>>,
        create: Box<CreateBar>,
    ) -> Result<Self, CallbackFailure> {
        let source = application.source_binding().clone();
        let default_display = display_tracker.default_display_id();
        let fields = Fields { application, display_tracker, factory, taskbar, create,
            bars: RefCell::new(DisplayValues::new()), main: main.clone(), display_state: OnceCell::new(),
            large_screen: Cell::new(false), last_configuration: RefCell::new(None), mode: Cell::new(0) };
        let fields = values.create_typed(Rc::new(fields))?;
        let callbacks = Arc::new(Callbacks { owner: fields.weak_binding(), main,
            active: Arc::new(AtomicBool::new(true)) });
        let events = callbacks.clone();
        fields.with(|fields| {
            let state = DisplayState::new(default_display, fields.main.clone(), source, Arc::new(move |event| {
                if !events.active.load(Ordering::Acquire) {
                    return Ok(());
                }
                events.call(|fields| fields.on_display_event(event))
            }));
            assert!(fields.display_state.set(state).is_ok());
            Ok(())
        })?;
        let controller = Self { fields, callbacks, command, configuration, modes };
        if let Err(failure) = controller.register() {
            if let Err(cleanup) = controller.destroy() {
                native_log_output::warning_record(native_log_output::MAIN, "NavigationBarController",
                    &format!("Registration cleanup failed: {cleanup}"));
            }
            return Err(failure);
        }
        Ok(controller)
    }

    fn register(&self) -> Result<(), CallbackFailure> {
        self.command.add_callback(self.callbacks.clone())?;
        self.configuration.add_callback(self.callbacks.clone())?;
        self.fields.with(|fields| {
            let configuration = fields.configuration()?;
            fields.large_screen.set(configuration.smallest_screen_width_dp()? >= 600);
            fields.last_configuration.replace(Some(configuration.copy_of()?));
            fields.mode.set(self.modes.add_listener(self.callbacks.clone())?);
            Ok(())
        })
    }

    pub(crate) fn create_navigation_bars(&self, include_default: bool,
        result: Option<&RegisterStatusBarResult>) -> Result<(), CallbackFailure> {
        self.fields.with(|fields| fields.create_bars(include_default, result))
    }

    pub(crate) fn destroy(&self) -> Result<(), CallbackFailure> {
        self.callbacks.active.store(false, Ordering::Relaxed);
        let command: Arc<dyn CommandCallback> = self.callbacks.clone();
        let configuration: Arc<dyn ConfigurationListener> = self.callbacks.clone();
        self.command.remove_callback(&command);
        self.configuration.remove_callback(&configuration);
        let mode: Arc<dyn ModeChangedListener> = self.callbacks.clone();
        self.modes.remove_listener(&mode);
        self.fields.with(|fields| {
            let ids: Vec<_> = fields.bars.borrow().iter().map(|(id, _)| *id).collect();
            let mut failure = None;
            for id in ids {
                if let Err(error) = fields.remove(id) {
                    if failure.is_none() { failure = Some(error); }
                }
            }
            let watchers = fields.display_state()?.stop();
            let taskbar = fields.taskbar.as_ref().map_or(Ok(()), |taskbar| taskbar.destroy());
            failure.map_or(Ok(()), Err).and(watchers).and(taskbar)
        })
    }
}
