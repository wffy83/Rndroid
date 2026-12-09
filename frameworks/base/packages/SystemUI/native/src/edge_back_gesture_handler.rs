// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/gestural/EdgeBackGestureHandler.java
// Copyright (C) 2020 The Android Open Source Project

//! EdgeBackGestureHandler's original per-display input monitor and WM exclusion listener.
use crate::back_panel_controller::{BackPanelController, Gesture};
use crate::concurrency::executor_impl::{ExecutorImpl, Runnable};
use crate::navigation_bar::EdgeInsets;
use crate::sys_ui_state::SysUiState;
use native_application_abi::SharedReference;
use native_application_client::InwardApplicationContext;
use native_choreographer_client::Choreographer;
use native_context_sdk::{Context, Error};
use native_graphics_region_sdk::{Region, RegionIterator};
use native_handler_runtime::CallbackFailure;
use native_input_event_receiver_sdk::{Event, InputEventHandler, InputEventReceiver};
use native_input_manager_global_client::InputManagerGlobal;
use native_input_monitor_sdk::InputMonitor;
use native_key_event_client::KeyEvent;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_gesture_exclusion_listener_sdk::{GestureExclusionCallbacks, Listener};
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk::null_pointer_failure;
use native_view_configuration_client::ViewConfiguration;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

const ACTION_DOWN: i32 = 0;
const ACTION_UP: i32 = 1;
const ACTION_MOVE: i32 = 2;
const ACTION_CANCEL: i32 = 3;
const ACTION_POINTER_DOWN: i32 = 5;
const SOURCE_TOUCHSCREEN: i32 = 0x1002;
const KEYCODE_BACK: i32 = 4;
const SOURCE_KEYBOARD: i32 = 0x101;
const FLAG_FROM_SYSTEM: i32 = 0x8;
const FLAG_VIRTUAL_HARD_KEY: i32 = 0x40;

#[derive(Clone, Copy)]
struct GestureConfiguration {
    size: [i32; 2],
    edges: [i32; 2],
    system_insets: [i32; 2],
    bottom_height: f32,
    slop: f32,
    long_press_timeout: i64,
    force_buttons: bool,
}

impl GestureConfiguration {
    fn read(display: &Context, user: &Context) -> Result<Self> {
        let resource = user.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let dimension = |name: &str, package: &str| -> Result<f32> {
            let id = resource.named_identifier(name, "dimen", package).map_err(ResourceReadError::into_callback_failure)?;
            resource.dimension_float(id).map_err(ResourceReadError::into_callback_failure)
        };
        let scope = display.window_manager().map_err(Error::into_callback_failure)?;
        let metrics = scope.current_window_metrics().map_err(Error::into_callback_failure)?;
        let bounds = metrics.bounds().map_err(Error::into_callback_failure)?;
        let cutout = metrics.window_insets().map_err(Error::into_callback_failure)?
            .display_cutout().map_err(Error::into_callback_failure)?;
        let insets = cutout.as_ref().map(|cutout| cutout.safe_insets()).transpose()
            .map_err(Error::into_callback_failure)?.unwrap_or([0; 4]);
        let view = ViewConfiguration::get(&display.constructor_context()?)?;
        let resolver = user.content_resolver().map_err(Error::into_callback_failure)?;
        let settings = native_settings_app_sdk::NativeAppContextSettingsClient::from_resolver_client(
            resolver.resolver_client(), user.registration_user_id()).map_err(|error| error.into_callback_failure())?;
        let scale = |key| -> Result<f32> {
            Ok(settings.secure_string(key).map_err(|error| error.into_callback_failure())?
                .and_then(|value| value.parse::<f32>().ok()).unwrap_or(1.0))
        };
        let width = dimension("config_backGestureInset", "android")?;
        let edges = [
            (width * scale("back_gesture_inset_scale_left")?) as i32,
            (width * scale("back_gesture_inset_scale_right")?) as i32,
        ];
        let bottom_height = dimension("navigation_bar_gesture_height", "android")?;
        let long_press_timeout = ViewConfiguration::long_press_timeout()?;
        let timeout = native_system_properties_read_sdk::get_int("gestures.back_timeout", 250)?;
        Ok(Self {
            size: [bounds.width(), bounds.height()], edges,
            system_insets: [insets[0], insets[2]], bottom_height,
            long_press_timeout: i64::from(timeout).min(i64::from(long_press_timeout)),
            slop: view.scaled_touch_slop()? as f32 * 0.75,
            force_buttons: settings.secure_int("user_setup_complete", 0)
                .map_err(|error| error.into_callback_failure())? == 0,
        })
    }

    fn edge(self, x: f32, y: f32) -> Option<bool> {
        if y >= self.size[1] as f32 - self.bottom_height || y < 0.0 { return None; }
        let left = self.edges[0] + self.system_insets[0];
        let right = self.edges[1] + self.system_insets[1];
        if x >= 0.0 && x < left as f32 { Some(true) }
        else if x < self.size[0] as f32 && x >= (self.size[0] - right) as f32 { Some(false) }
        else { None }
    }
}

struct ActiveInput {
    receiver: InputEventReceiver,
    monitor: InputMonitor,
}

struct Swipe {
    origin: [f32; 2],
    captured: bool,
    gesture: Gesture,
}

#[derive(Default)]
struct State {
    configuration: Option<GestureConfiguration>,
    input: Option<ActiveInput>,
    panel: Option<Arc<BackPanelController>>,
    listener_registered: bool,
    swipe: Option<Swipe>,
    excluded: Vec<[i32; 4]>,
    transient: bool,
}

pub(crate) struct EdgeBackGestureHandler {
    same: Weak<Self>,
    application: InwardApplicationContext,
    display_context: Option<Context>,
    main: Arc<ExecutorImpl>,
    display: i32,
    sys_ui_state: Arc<SysUiState>,
    listener: Listener,
    state: Arc<Mutex<State>>,
}

struct InputBinding(Weak<EdgeBackGestureHandler>);
struct ExclusionBinding {
    state: Weak<Mutex<State>>,
    main: Weak<ExecutorImpl>,
    application: InwardApplicationContext,
    display: i32,
}

impl EdgeBackGestureHandler {
    pub(crate) fn new(application: InwardApplicationContext, main: Arc<ExecutorImpl>,
        display: i32, display_context: Option<Context>, sys_ui_state: Arc<SysUiState>) -> Result<Arc<Self>> {
        let state = Arc::new(Mutex::new(State::default()));
        let binding = ExclusionBinding {
            state: Arc::downgrade(&state), main: Arc::downgrade(&main), application: application.clone(), display,
        };
        let listener = Listener::new(binding, application.source_binding())?;
        Ok(Arc::new_cyclic(|same| Self {
            same: same.clone(), application, display_context, main, display, sys_ui_state, listener, state,
        }))
    }

    fn with_display<T>(&self, body: impl FnOnce(&Context) -> Result<T>) -> Result<T> {
        let application = self.application.rooted()?;
        let default_context = Context::from(&application);
        body(self.display_context.as_ref().unwrap_or(&default_context))
    }

    pub(crate) unsafe fn update(&self, gestural: bool, display: &Context, user: &Context) -> Result {
        if !gestural { return unsafe { self.stop() }; }
        let configuration = GestureConfiguration::read(display, user)?;
        let previous = {
            let mut state = lock(&self.state);
            state.configuration = Some(configuration);
            state.panel.clone()
        };
        if let Some(panel) = previous {
            return panel.refresh(display, configuration.size);
        }
        match self.listener.register(self.display) {
            Ok(()) => lock(&self.state).listener_registered = true,
            Err(failure) if failure.remote_exception => {
                native_log_output::warning_record(native_log_output::MAIN, "EdgeBackGestureHandler",
                    &format!("Failed to register gesture exclusion: {}", failure.original));
            }
            Err(failure) => return Err(failure.original),
        }
        let creation = (|| {
            let manager = InputManagerGlobal::get_instance_original()?.ok_or_else(null_pointer_failure)?;
            let name: Vec<u16> = "edge-swipe".encode_utf16().collect();
            let monitor = manager.monitor_gesture_input(Some(&name), self.display)?.ok_or_else(null_pointer_failure)?;
            let receiver = (|| {
                let channel = monitor.input_channel()?;
                let choreographer = Choreographer::get_instance()?;
                InputEventReceiver::new_batched(&channel, &self.main.queue(), &choreographer,
                    InputBinding(self.same.clone()), self.application.source_binding())
            })();
            match receiver {
                Ok(receiver) => Ok(ActiveInput { receiver, monitor }),
                Err(failure) => {
                    let _ = monitor.dispose();
                    Err(failure)
                }
            }
        })();
        let ready = creation.and_then(|input| {
            lock(&self.state).input = Some(input);
            let panel = unsafe { BackPanelController::attach(display, self.display, configuration.size, self.main.clone()) }?;
            lock(&self.state).panel = Some(panel);
            Ok(())
        });
        match ready {
            Ok(()) => Ok(()),
            Err(failure) => {
                let _ = unsafe { self.stop() };
                Err(failure)
            }
        }
    }

    pub(crate) fn insets(&self, mut insets: EdgeInsets) -> EdgeInsets {
        let state = lock(&self.state);
        if let Some(configuration) = state.configuration {
            insets.widths = configuration.edges;
            insets.button_forced_visible = configuration.force_buttons;
            insets.handling_gestures = state.input.is_some() && !configuration.force_buttons;
        }
        insets
    }

    pub(crate) fn set_transient(&self, transient: bool) {
        lock(&self.state).transient = transient;
    }

    pub(crate) unsafe fn stop(&self) -> Result {
        let (retired, panel, swipe, registered) = {
            let mut state = lock(&self.state);
            state.configuration = None;
            state.excluded.clear();
            (state.input.take(), state.panel.take(), state.swipe.take(),
                std::mem::take(&mut state.listener_registered))
        };
        drop(swipe);
        let input = retired.map_or(Ok(()), |retired| {
            let receiver = retired.receiver.dispose();
            let monitor = retired.monitor.dispose();
            receiver.and(monitor)
        });
        let window = panel.map_or(Ok(()), |panel| panel.detach(self.with_display(|context|
            context.window_manager().map_err(Error::into_callback_failure))));
        if !registered { return input.and(window); }
        let unregister = match self.listener.unregister(self.display) {
            Ok(()) => Ok(()),
            Err(failure) if failure.remote_exception => {
                native_log_output::warning_record(native_log_output::MAIN, "EdgeBackGestureHandler",
                    &format!("Failed to unregister gesture exclusion: {}", failure.original));
                Ok(())
            }
            Err(failure) => Err(failure.original),
        };
        input.and(window).and(unregister)
    }

    fn back_disabled(&self) -> Result<bool> {
        let mut flags = self.sys_ui_state.flags();
        const BOUNCER_DIALOG_VOICE: i32 = (1 << 3) | (1 << 15) | (1 << 25);
        const NAV_BAR_HIDDEN: i32 = 1 << 1;
        if flags & BOUNCER_DIALOG_VOICE != 0 { return Ok(false); }
        if flags & (1 << 17) != 0 { flags &= !NAV_BAR_HIDDEN; }
        let allow_shade = native_system_properties_read_sdk::get_boolean(
            "persist.wm.debug.shade_allow_back_gesture", false)?;
        let disabled = NAV_BAR_HIDDEN | (1 << 6) | if allow_shade { 0 } else { 1 << 2 };
        Ok(flags & disabled != 0)
    }

    fn on_motion(&self, receiver: &InputEventReceiver, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        if event.source()? & SOURCE_TOUCHSCREEN != SOURCE_TOUCHSCREEN { return Ok(false); }
        let action = event.action_masked()?;
        if action == ACTION_DOWN {
            receiver.set_batching_enabled(false)?;
            let point = [event.x(0)?, event.y(0)?];
            let disabled = self.back_disabled()?;
            let (previous, panel, edge) = {
                let mut state = lock(&self.state);
                let edge = state.configuration.filter(|config| !config.force_buttons && !disabled)
                    .and_then(|config| config.edge(point[0], point[1]))
                    .filter(|_| state.transient || !state.excluded.iter().any(|bounds| contains(*bounds, point)));
                (state.swipe.take(), state.panel.clone(), edge)
            };
            drop(previous);
            if let Some((panel, left)) = panel.zip(edge) {
                let gesture = panel.begin(event, point, left)?;
                lock(&self.state).swipe = Some(Swipe { origin: point, captured: false, gesture });
            }
            return Ok(false);
        }
        let Some((((mut swipe, configuration), monitor), panel)) = ({
            let mut state = lock(&self.state);
            let swipe = state.swipe.take();
            let configuration = state.configuration;
            let monitor = state.input.as_ref().map(|input| input.monitor.clone());
            swipe.zip(configuration).zip(monitor).zip(state.panel.clone())
        }) else { return Ok(false); };
        match action {
            ACTION_MOVE => {
                let dx = event.x(0)? - swipe.origin[0];
                let dy = event.y(0)? - swipe.origin[1];
                if !swipe.captured {
                    if event.event_time()?.saturating_sub(event.down_time()?) > configuration.long_press_timeout
                        || dy.abs() > dx.abs() && dy.abs() > configuration.slop {
                        panel.cancel()?;
                        return Ok(false);
                    }
                    if dx.abs() > dy.abs() && dx.abs() > configuration.slop {
                        monitor.pilfer_pointers()?;
                        receiver.set_batching_enabled(true)?;
                        swipe.captured = true;
                    }
                }
                panel.move_gesture(&mut swipe.gesture, event, || self.with_display(|context|
                    panel.relayout_for_gesture(context)))?;
            }
            ACTION_UP => {
                receiver.set_batching_enabled(true)?;
                let commit = unsafe { panel.finish(swipe.gesture, event) }?;
                if commit && swipe.captured { self.send_back()?; }
                return Ok(swipe.captured);
            }
            ACTION_CANCEL => {
                receiver.set_batching_enabled(true)?;
                panel.cancel()?;
                return Ok(swipe.captured);
            }
            ACTION_POINTER_DOWN if !swipe.captured => {
                panel.cancel()?;
                return Ok(false);
            }
            _ => swipe.gesture.add(event)?,
        }
        let captured = swipe.captured;
        lock(&self.state).swipe = Some(swipe);
        Ok(captured)
    }

    fn send_back(&self) -> Result {
        let manager = InputManagerGlobal::get_instance_original()?.ok_or_else(null_pointer_failure)?;
        for action in [ACTION_DOWN, ACTION_UP] {
            let now = native_handler_runtime::uptime_millis() as i64;
            let event = KeyEvent::new(now, now, action, KEYCODE_BACK, 0, 0, -1, 0,
                FLAG_FROM_SYSTEM | FLAG_VIRTUAL_HARD_KEY, SOURCE_KEYBOARD);
            event.set_display_id(self.display)?;
            let _ = manager.inject_key_event(&event, 0)?;
        }
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn contains([left, top, right, bottom]: [i32; 4], [x, y]: [f32; 2]) -> bool {
    left <= x as i32 && (x as i32) < right && top <= y as i32 && (y as i32) < bottom
}

impl GestureExclusionCallbacks for ExclusionBinding {
    fn rooted_source(&self) -> Result<SharedReference> {
        self.application.rooted().map(|application| application.shared_application_reference())
    }

    fn on_changed(&self, display: i32, excluded: Option<&Region>, _unrestricted: Option<&Region>) -> Result {
        if self.display != display { return Ok(()); }
        let Some(main) = self.main.upgrade() else { return Ok(()); };
        let mut bounds = Vec::new();
        if let Some(region) = excluded {
            let iterator = RegionIterator::new(Some(region))?;
            let mut rectangle = [0; 4];
            while iterator.next(&mut rectangle)? {
                bounds.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                bounds.push(rectangle);
            }
        }
        let state = self.state.clone();
        main.execute(Runnable::new(move || {
            if let Some(state) = state.upgrade() {
                let mut fields = lock(&state);
                if fields.configuration.is_some() { fields.excluded.clone_from(&bounds); }
            }
            Ok(())
        }))
    }
}

impl InputEventHandler for InputBinding {
    fn callback_source(&self) -> Option<SharedReference> {
        let owner = self.0.upgrade()?;
        let application = owner.application.rooted().ok()?;
        Some(application.shared_application_reference())
    }

    fn on_input_event(&self, receiver: &InputEventReceiver, event: Event<'_>) -> Result {
        let outcome = match (self.0.upgrade(), event.original_motion()) {
            (Some(owner), Some(motion)) => owner.on_motion(receiver, motion),
            _ => Ok(false),
        };
        let finished = event.finish(matches!(outcome, Ok(true)));
        outcome.map(drop).and(finished)
    }
}
