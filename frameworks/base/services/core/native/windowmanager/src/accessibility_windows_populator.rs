// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! AccessibilityWindowsPopulator's original listener, Handler, and window snapshots.

use super::{accessibility_controller::AccessibilityController, wms_instance::WindowManagerService,
    display_area::MagnificationContainer};
use native_framework::native_graphics_matrix_client::Matrix;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_window_infos_listener_client::{DisplaySnapshot, InputWindowSnapshot,
    WindowInfosListener, WindowInfosSnapshot, WindowInfosUpdateRef};
use parking_lot::Mutex;
use std::{io, sync::{Arc, Weak}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const NOTIFY_CHANGED: i32 = 1;
const NOTIFY_STABLE: i32 = 2;
const NOTIFY_TIMEOUT: i32 = 3;
const STABLE_DELAY_MILLIS: u64 = 35;
const MAX_DELAY_MILLIS: u64 = 450;
const NO_MAGNIFICATION: [f32; 3] = [1.0, 0.0, 0.0];

/// An actual input window and the transformation of its corresponding WMS WindowState.
pub(in crate::window_manager) struct VisibleWindow {
    pub(in crate::window_manager) input: InputWindowSnapshot,
    pub(in crate::window_manager) magnifiable_transform: Option<[f32; 9]>,
}

#[derive(Default)]
struct State {
    epoch: u64,
    registered: bool,
    displays: DisplayEntries<Arc<DisplaySnapshot>>,
    windows: DisplayEntries<Arc<[VisibleWindow]>>,
    magnification: DisplayEntries<Magnification>,
}

// The original SparseArray keys are display IDs. Keep their order without
// allocating tree nodes for the few active displays in a window snapshot.
struct DisplayEntries<T>(Vec<(i32, T)>);

impl<T> Default for DisplayEntries<T> {
    fn default() -> Self { Self(Vec::new()) }
}

impl<T> DisplayEntries<T> {
    fn index(&self, display: i32) -> std::result::Result<usize, usize> {
        self.0.binary_search_by_key(&display, |&(id, _)| id)
    }

    fn get(&self, display: i32) -> Option<&T> {
        self.index(display).ok().map(|index| &self.0[index].1)
    }

    fn insert(&mut self, display: i32, value: T) {
        match self.index(display) {
            Ok(index) => self.0[index].1 = value,
            Err(index) => self.0.insert(index, (display, value)),
        }
    }
}

struct Magnification {
    current: [f32; 3],
    previous: Option<[f32; 3]>,
    observed: [f32; 3],
}

pub(in crate::window_manager) struct AccessibilityWindowsPopulator {
    listener: WindowInfosListener,
    service: Weak<WindowManagerService>,
    state: Mutex<State>,
    handler: TypedHandler<Event>,
}

struct Update { epoch: u64, snapshot: WindowInfosSnapshot }

enum Event {
    Update(Update),
    Notify { epoch: u64, changed: Option<Vec<i32>> },
}

struct Dispatch {
    populator: Weak<AccessibilityWindowsPopulator>,
    controller: Weak<AccessibilityController>,
}

impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) {
        self.try_dispatch(event).expect("AccessibilityWindowsPopulator Handler dispatch");
    }

    fn try_dispatch(&self, event: Event) -> Result<()> {
        let Some(populator) = self.populator.upgrade() else { return Ok(()); };
        match event {
            Event::Update(update) => {
                let Some(service) = populator.service.upgrade() else { return Ok(()); };
                service.global_lock_for_animator()?.with_lock(|| populator.receive_locked(&service, update))
            }
            Event::Notify { epoch, changed } => {
                let Some(controller) = self.controller.upgrade() else { return Ok(()); };
                populator.notify_windows_changed(&controller, epoch, changed)
            }
        }
    }
}

impl AccessibilityWindowsPopulator {
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, controller: &Arc<AccessibilityController>,
        wms_handler: &Handler)
        -> std::result::Result<Arc<Self>, io::Error> {
        // This slot holds only the Java listener's weak back-reference. SurfaceFlinger
        // can retain the listener during delivery without keeping WMS alive.
        let weak = Arc::new(std::sync::OnceLock::<Weak<Self>>::new());
        let callback_owner = weak.clone();
        let listener = WindowInfosListener::new(Arc::new(move |update| {
            let Some(owner) = callback_owner.get().and_then(Weak::upgrade) else { return Ok(()); };
            owner.on_window_infos_changed(update)
        }))?;
        Ok(Arc::new_cyclic(|owner| {
            let _ = weak.set(owner.clone());
            Self { listener, service: Arc::downgrade(service), state: Mutex::new(State::default()),
                handler: wms_handler.create_handler(false, false).typed(Arc::new(Dispatch {
                    populator: owner.clone(), controller: Arc::downgrade(controller),
                })) }
        }))
    }

    /// The original first/last WindowsForAccessibilityObserver owns the subscription.
    /// Initialization and removal run in the same WMS lock as the observer change.
    pub(in crate::window_manager) fn set_windows_notification(&self, enabled: bool) -> Result<()> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(|| {
            let epoch = {
                let mut state = self.state.lock();
                if state.registered == enabled { return Ok(()); }
                state.epoch = state.epoch.wrapping_add(1);
                state.registered = enabled;
                state.epoch
            };
            if !enabled {
                let result = self.listener.unregister();
                let cleanup = self.release_resources();
                return result.and(cleanup);
            }
            match self.listener.register() {
                Ok(snapshot) => {
                    if let Err(error) = self.receive_locked(&service, Update { epoch, snapshot }) {
                        let _ = self.listener.unregister();
                        let _ = self.release_resources();
                        return Err(error);
                    }
                    Ok(())
                }
                Err(error) => {
                    let _ = self.release_resources();
                    Err(error)
                }
            }
        })
    }

    /// Current input windows in SurfaceFlinger layer order for this display.
    pub(in crate::window_manager) fn visible_windows(&self, display: i32)
        -> (Option<Arc<DisplaySnapshot>>, Option<Arc<[VisibleWindow]>>, [f32; 3]) {
        let state = self.state.lock();
        (state.displays.get(display).cloned(), state.windows.get(display).cloned(),
            state.magnification.get(display).map_or(NO_MAGNIFICATION, |spec| spec.observed))
    }

    pub(super) fn set_magnification_spec(&self, display: i32, values: [f32; 3]) {
        let mut state = self.state.lock();
        match state.magnification.index(display) {
            Ok(index) => {
                let spec = &mut state.magnification.0[index].1;
                if spec.current != values { spec.previous = Some(std::mem::replace(&mut spec.current, values)); }
            }
            Err(index) if values != NO_MAGNIFICATION => {
                state.magnification.0.insert(index, (display, Magnification {
                    current: values, previous: None, observed: NO_MAGNIFICATION,
                }));
            }
            _ => {},
        }
    }

    fn on_window_infos_changed(&self, update: WindowInfosUpdateRef<'_>) -> Result<()> {
        let epoch = {
            let state = self.state.lock();
            if !state.registered { return Ok(()); }
            state.epoch
        };
        self.handler.send(Event::Update(Update { epoch, snapshot: update.snapshot() }), MessageOptions::default())
            .map_err(CallbackFailure::new)
    }

    fn receive_locked(&self, service: &WindowManagerService, update: Update) -> Result<()> {
        {
            let state = self.state.lock();
            if !state.registered || state.epoch != update.epoch { return Ok(()); }
        }
        let mut grouped = DisplayEntries::<Vec<VisibleWindow>>::default();
        let mut scratch = None;
        for input in update.snapshot.windows {
            let [left, top, right, bottom] = input.frame;
            if !input.visible || input.cloned || input.touchable_rects.is_empty()
                || left == right || top == bottom {
                continue;
            }
            let mut magnifiable_transform = None;
            if let Some(window) = input.token.as_ref().and_then(|token| service.window_for_client_token_locked(token)) {
                if window.window.should_magnify()? {
                    let mut values = [0.0; 9];
                    let matrix = scratch.get_or_insert_with(Matrix::new);
                    window.window.transformation_matrix(&mut values, matrix)?;
                    magnifiable_transform = Some(values);
                }
            }
            let display_id = input.display_id;
            let window = VisibleWindow { input, magnifiable_transform };
            match grouped.index(display_id) {
                Ok(index) => grouped.0[index].1.push(window),
                Err(index) => grouped.0.insert(index, (display_id, vec![window])),
            }
        }
        let windows = DisplayEntries(grouped.0.into_iter()
            .map(|(id, windows)| (id, Arc::from(windows))).collect());
        let mut displays = DisplayEntries::default();
        for display in update.snapshot.displays {
            displays.insert(display.id, Arc::new(display));
        }
        let (old_windows, old_displays, changed) = {
            let mut state = self.state.lock();
            for (display, windows) in &windows.0 {
                if let Ok(index) = state.magnification.index(*display) {
                    let spec = &mut state.magnification.0[index].1;
                    update_observed_magnification(spec, windows);
                    if spec.previous.is_none() && spec.current == NO_MAGNIFICATION {
                        state.magnification.0.remove(index);
                    }
                }
            }
            let changed: Vec<_> = windows.0.iter().filter_map(|(display, windows)| {
                let unchanged = state.windows.get(*display).is_some_and(|old| old.len() == windows.len()
                    && old.iter().zip(windows.iter()).all(|(old, new)| old.input.token == new.input.token));
                (!unchanged).then_some(*display)
            }).collect();
            (std::mem::replace(&mut state.windows, windows), std::mem::replace(&mut state.displays, displays), changed)
        };
        drop((old_windows, old_displays));
        let handler = self.handler.handler();
        if !handler.has_messages(NOTIFY_TIMEOUT, None) {
            self.post_notification(update.epoch, None, NOTIFY_TIMEOUT, MAX_DELAY_MILLIS)?;
        }
        if changed.is_empty() {
            handler.remove_messages(NOTIFY_STABLE);
            self.post_notification(update.epoch, None, NOTIFY_STABLE, STABLE_DELAY_MILLIS)?;
        } else if !handler.has_messages(NOTIFY_CHANGED, None) {
            self.post_notification(update.epoch, Some(changed), NOTIFY_CHANGED, 0)?;
        }
        Ok(())
    }

    fn post_notification(&self, epoch: u64, changed: Option<Vec<i32>>, what: i32, delay: u64)
        -> Result<()> {
        self.handler.send_delayed(Event::Notify { epoch, changed }, delay,
            MessageOptions { what, ..MessageOptions::default() }).map_err(CallbackFailure::new)
    }

    fn notify_windows_changed(&self, controller: &AccessibilityController, epoch: u64,
        changed: Option<Vec<i32>>) -> Result<()> {
        let displays = {
            let state = self.state.lock();
            if !state.registered || state.epoch != epoch { return Ok(()); }
            self.handler.handler().remove_messages(NOTIFY_TIMEOUT);
            changed.unwrap_or_else(|| state.windows.0.iter().map(|(display, _)| *display).collect())
        };
        for display in displays { controller.perform_compute_changed_windows(display, false)?; }
        Ok(())
    }

    fn release_resources(&self) -> Result<()> {
        let retired = {
            let mut state = self.state.lock();
            let epoch = state.epoch.wrapping_add(1);
            std::mem::replace(&mut *state, State { epoch, ..State::default() })
        };
        drop(retired);
        self.handler.handler().remove_callbacks_and_messages(None).map(|_| ()).map_err(CallbackFailure::new)
    }
}

fn update_observed_magnification(spec: &mut Magnification, windows: &[VisibleWindow]) {
    let Some(previous) = spec.previous else { spec.observed = spec.current; return; };
    let Some((window, transform)) = windows.iter().rev().find_map(|window|
        window.magnifiable_transform.as_ref().map(|transform| (window, transform))) else { return; };
    let distance = |values: [f32; 3]| {
        let [scale, x, y] = values;
        let mut input = Matrix::new();
        input.set_values(&window.input.transform);
        let mut local = Matrix::new();
        local.set_values(&[scale, 0.0, x, 0.0, scale, y, 0.0, 0.0, 1.0]);
        input.pre_concat(&local);
        local.set_values(transform);
        input.pre_concat(&local);
        let mut residual = [0.0; 9];
        input.get_values(&mut residual);
        ((1.0 - residual[0]).abs(), residual[2].abs() + residual[5].abs())
    };
    let current_distance = distance(spec.current);
    let previous_distance = distance(previous);
    let current_is_closer = current_distance.0.total_cmp(&previous_distance.0)
        .then_with(|| current_distance.1.total_cmp(&previous_distance.1)).is_lt();
    if current_is_closer {
        spec.observed = spec.current;
        spec.previous = None;
    } else {
        spec.observed = previous;
    }
}
