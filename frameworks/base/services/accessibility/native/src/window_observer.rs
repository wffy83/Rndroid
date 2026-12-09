// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityWindowManager's per-display projection of actual WMS windows.
use super::{AccessibilityWindowManager, State, UNDEFINED_WINDOW_ID};
use crate::window_manager::window_manager_local_service::{WindowInfo, WindowsForAccessibilityCallback};
use binder::SpIBinder;
use native_framework::{
    native_accessibility_manager::WindowAttributes,
    native_graphics_region_client::Region,
    native_handler_runtime::CallbackFailure,
    native_locale_list_client::LocaleList,
    native_system_clock_client::uptime_millis,
};
use std::sync::{Arc, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const DIFFERENCE: i32 = 0;
const TYPE_ACCESSIBILITY_OVERLAY: i32 = 4;
const WINDOW_ADDED: i32 = 1;
const WINDOW_REMOVED: i32 = 2;
const WINDOW_TITLE: i32 = 4;
const WINDOW_BOUNDS: i32 = 8;
const WINDOW_LAYER: i32 = 16;
const WINDOW_ACTIVE: i32 = 32;
const WINDOW_FOCUSED: i32 = 64;
const WINDOW_ACCESSIBILITY_FOCUSED: i32 = 128;
const WINDOW_PARENT: i32 = 256;
const WINDOW_CHILDREN: i32 = 512;
const WINDOW_PICTURE_IN_PICTURE: i32 = 1024;
const UNDEFINED_FOCUS_NODE: i64 = i32::MAX as i64;

pub(in crate::native_accessibility_service) enum WindowFocusEvent {
    WindowStateChanged,
    HoverEnter,
    AccessibilityFocused { node: i64 },
    AccessibilityFocusCleared { node: i64, moves_focus: bool },
}

pub(in crate::native_accessibility_service) struct WindowChange {
    pub(in crate::native_accessibility_service) display: i32,
    pub(in crate::native_accessibility_service) window: i32,
    pub(in crate::native_accessibility_service) changes: i32,
}

/// The original AccessibilityUserManager and AccessibilityEventSender operations on
/// AccessibilityManagerService. Each call runs under the shared reentrant monitor.
pub(in crate::native_accessibility_service) trait AccessibilityWindowEvents: Send + Sync {
    fn current_user_locked(&self) -> i32;
    fn send_windows_changed_locked(&self, change: WindowChange) -> Result<()>;
    fn post_clear_accessibility_focus_locked(&self, user: i32, window: i32) -> Result<()>;
}

struct SnapshotWindow {
    info: WindowInfo,
    attributes: Option<Arc<WindowAttributes>>,
}

impl SnapshotWindow {
    fn title(&self) -> Option<&[u16]> {
        self.attributes.as_ref().and_then(|attributes| attributes.title.as_deref())
    }

    fn changed_except_layer(&self, new: &Self) -> bool {
        let old = &self.info;
        let updated = &new.info;
        old.window_type != updated.window_type || old.focused != updated.focused
            || old.token != updated.token || old.parent_token != updated.parent_token
            || old.activity_token != updated.activity_token
            || !old.region_in_screen.equals_region(Some(&updated.region_in_screen))
            || old.child_tokens.as_ref().zip(updated.child_tokens.as_ref())
                .is_some_and(|(old, new)| old != new)
            || self.title() != new.title() || old.accessibility_id_of_anchor != updated.accessibility_id_of_anchor
            || old.in_picture_in_picture != updated.in_picture_in_picture
            || old.has_flag_watch_outside_touch != updated.has_flag_watch_outside_touch
            || old.display_id != updated.display_id || old.task_id != updated.task_id
            || old.transform.iter().zip(updated.transform.iter()).any(|(&old, &new)|
                old.to_bits() != new.to_bits() && !(old.is_nan() && new.is_nan()))
    }
}

struct Window {
    index: usize,
    id: i32,
    kind: i32,
    layer: i32,
    parent: Option<i32>,
    children: Vec<i32>,
    active: bool,
    accessibility_focused: bool,
    transition_time_millis: i64,
}

pub(in crate::native_accessibility_service) struct ReportedWindow {
    pub(in crate::native_accessibility_service) id: i32,
    pub(in crate::native_accessibility_service) kind: i32,
    pub(in crate::native_accessibility_service) layer: i32,
    pub(in crate::native_accessibility_service) display: i32,
    pub(in crate::native_accessibility_service) task: i32,
    pub(in crate::native_accessibility_service) parent: Option<i32>,
    pub(in crate::native_accessibility_service) children: Vec<i32>,
    pub(in crate::native_accessibility_service) title: Option<Vec<u16>>,
    pub(in crate::native_accessibility_service) locales: Option<LocaleList>,
    pub(in crate::native_accessibility_service) region: Region,
    pub(in crate::native_accessibility_service) anchor: i64,
    pub(in crate::native_accessibility_service) focused: bool,
    pub(in crate::native_accessibility_service) active: bool,
    pub(in crate::native_accessibility_service) accessibility_focused: bool,
    pub(in crate::native_accessibility_service) in_picture_in_picture: bool,
    pub(in crate::native_accessibility_service) transition_time_millis: i64,
}

#[derive(Default)]
struct Windows {
    snapshot: Vec<SnapshotWindow>,
    reported: Vec<Window>,
}

impl Windows {
    fn at(&self, id: i32) -> Option<&Window> {
        self.reported.iter().find(|window| window.id == id)
    }

    fn info(&self, window: &Window) -> &SnapshotWindow { &self.snapshot[window.index] }
}

pub(super) struct DisplayWindows {
    registration: Arc<()>,
    proxy: bool,
    proxy_focus: i32,
    windows: Option<Windows>,
}

pub(super) struct WindowFocus {
    top_display: i32,
    last_non_proxy_display: i32,
    top_window: i32,
    pub(super) active: i32,
    accessibility_display: i32,
    accessibility_window: i32,
    accessibility_node: i64,
    touch_in_progress: bool,
}

impl Default for WindowFocus {
    fn default() -> Self {
        Self { top_display: 0, last_non_proxy_display: 0, top_window: UNDEFINED_WINDOW_ID,
            active: UNDEFINED_WINDOW_ID, accessibility_display: -1,
            accessibility_window: UNDEFINED_WINDOW_ID, accessibility_node: UNDEFINED_FOCUS_NODE,
            touch_in_progress: false }
    }
}

impl DisplayWindows {
    fn new(registration: Arc<()>, proxy: bool) -> Self {
        Self { registration, proxy, proxy_focus: UNDEFINED_WINDOW_ID, windows: None }
    }
}

struct DisplayWindowsObserver {
    owner: Weak<AccessibilityWindowManager>,
    registration: Arc<()>,
    display: i32,
}

impl WindowsForAccessibilityCallback for DisplayWindowsObserver {
    fn on_windows_for_accessibility_changed(&self, force: bool, top_display: i32,
        top_token: SpIBinder, windows: Vec<WindowInfo>) -> Result<()> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let monitor = owner.monitor.enter();
        let user = owner.events.current_user_locked();
        let updates = {
            let mut state = owner.state.lock();
            let Some(display) = state.tracked_displays.get(&self.display)
                .filter(|display| Arc::ptr_eq(&display.registration, &self.registration)) else { return Ok(()); };
            let snapshot: Vec<_> = windows.into_iter().map(|info| {
                let attributes = state.find_window_id(user, &info.token)
                    .and_then(|id| state.attributes.get(&id)).cloned();
                SnapshotWindow { info, attributes }
            }).collect();
            let previous = display.windows.as_ref().map_or(&[][..], |windows| &windows.snapshot);
            if !force && display.windows.is_some()
                && previous.len() == snapshot.len() && previous.iter().zip(&snapshot)
                .all(|(old, new)| !old.changed_except_layer(new)) {
                return Ok(());
            }
            state.focus.top_display = top_display;
            if !state.tracked_displays.get(&top_display).is_some_and(|display| display.proxy) {
                state.focus.last_non_proxy_display = top_display;
            }
            state.project_windows(self.display, user, &top_token, snapshot)
        }?;
        owner.deliver_window_updates(user, updates)?;
        monitor.notify_all();
        Ok(())
    }
}

struct WindowUpdates {
    changes: Vec<WindowChange>,
    clear_focus: Option<i32>,
}

impl State {
    fn set_active_window(&mut self, id: i32) -> Vec<WindowChange> {
        if self.focus.active == id { return Vec::new(); }
        let mut changes = Vec::new();
        let old = std::mem::replace(&mut self.focus.active, id);
        if old != UNDEFINED_WINDOW_ID {
            if let Some((&display, _)) = self.tracked_displays.iter().find(|(_, observer)|
                observer.windows.as_ref().is_some_and(|windows| windows.at(old).is_some())) {
                changes.push(WindowChange { display, window: old, changes: WINDOW_ACTIVE });
            }
        }
        for (&display, observer) in &mut self.tracked_displays {
            let Some(windows) = &mut observer.windows else { continue; };
            for window in &mut windows.reported {
                window.active = window.id == id;
            }
            if windows.at(id).is_some() {
                changes.push(WindowChange { display, window: id, changes: WINDOW_ACTIVE });
            }
        }
        changes
    }

    fn project_windows(&mut self, display_id: i32, user: i32, top_token: &SpIBinder,
        snapshot: Vec<SnapshotWindow>) -> Result<WindowUpdates> {
        let display = &self.tracked_displays[&display_id];
        let old_windows = display.windows.as_ref();
        let count = snapshot.len();
        let mut reported = Vec::new();
        let top_display = self.focus.top_display == display_id;
        let focus_id = if display.proxy { display.proxy_focus } else { self.focus.accessibility_window };
        let manage_accessibility_focus = self.focus.accessibility_display == display_id
            || (display.proxy && focus_id != UNDEFINED_WINDOW_ID);
        let top_window = if top_display && count != 0 {
            self.find_window_id(user, top_token).unwrap_or(UNDEFINED_WINDOW_ID)
        } else { UNDEFINED_WINDOW_ID };
        let mut active = if top_display && !self.focus.touch_in_progress { UNDEFINED_WINDOW_ID }
            else { self.focus.active };
        let mut active_window_gone = true;
        let mut focused_window_gone = manage_accessibility_focus && focus_id != UNDEFINED_WINDOW_ID;
        for (index, window) in snapshot.iter().enumerate() {
            let info = &window.info;
            let Some(id) = self.find_window_id(user, &info.token)
                .filter(|&id| !self.is_embedded(user, id)) else { continue; };
            let transition_time_millis = old_windows
                .and_then(|old| old.at(id).map(|window| (old.info(window), window)))
                .filter(|(old, _)| old.info.region_in_screen.equals_region(Some(&info.region_in_screen)))
                .map_or_else(uptime_millis, |(_, old)| old.transition_time_millis);
            if info.focused && top_display {
                if !self.focus.touch_in_progress { active = id; }
                else if id == active { active_window_gone = false; }
            }
            let accessibility_focused = manage_accessibility_focus && id == focus_id;
            if accessibility_focused { focused_window_gone = false; }
            reported.push(Window { index, id, kind: window_kind(info.window_type),
                layer: count as i32 - 1 - info.layer, active: info.focused && top_display
                    && !self.focus.touch_in_progress, accessibility_focused, transition_time_millis,
                parent: info.parent_token.as_ref().and_then(|token| self.find_window_id(user, token)),
                children: info.child_tokens.iter().flatten()
                    .filter_map(|token| self.find_window_id(user, token)).collect(),
            });
        }
        if top_display {
            if count != 0 && self.focus.touch_in_progress && active_window_gone { active = top_window; }
            self.focus.top_window = top_window;
            self.focus.active = active;
        }
        let reported_count = reported.len() as i32;
        for (index, window) in reported.iter_mut().enumerate() {
            if reported_count != count as i32 { window.layer = reported_count - 1 - index as i32; }
            if top_display && window.id == active { window.active = true; }
        }
        let windows = Windows { snapshot, reported };
        let display = self.tracked_displays.get_mut(&display_id).expect("registered display");
        let retired = display.windows.replace(windows);
        let changes = window_changes(display_id, retired.as_ref(), display.windows.as_ref())?;
        Ok(WindowUpdates { changes, clear_focus: focused_window_gone.then_some(focus_id) })
    }
}

impl AccessibilityWindowManager {
    pub(in crate::native_accessibility_service) fn start_tracking_windows(self: &Arc<Self>,
        display: i32, proxy: bool) -> Result<()> {
        let _monitor = self.monitor.enter();
        let registration = Arc::new(());
        {
            let mut state = self.state.lock();
            if let Some(observer) = state.tracked_displays.get_mut(&display) {
                observer.proxy |= proxy;
                return Ok(());
            }
            // Initial WMS delivery can be synchronous.
            state.tracked_displays.insert(display, DisplayWindows::new(registration.clone(), proxy));
        }
        let callback = Arc::new(DisplayWindowsObserver { owner: Arc::downgrade(self),
            registration, display });
        let result = self.windows.set_windows_for_accessibility_callback(display, Some(callback));
        if result.is_err() { self.state.lock().tracked_displays.remove(&display); }
        result
    }

    pub(in crate::native_accessibility_service) fn stop_tracking_windows(&self, display: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        if !self.state.lock().tracked_displays.contains_key(&display) { return Ok(()); }
        let unregistered = self.windows.set_windows_for_accessibility_callback(display, None);
        let updates = {
            let mut state = self.state.lock();
            let Some(observer) = state.tracked_displays.remove(&display) else { return Ok(()); };
            if state.focus.top_display == display { state.focus.top_window = UNDEFINED_WINDOW_ID; }
            let focus = if observer.proxy { observer.proxy_focus } else { state.focus.accessibility_window };
            let clear_focus = (focus != UNDEFINED_WINDOW_ID
                && (observer.proxy || state.focus.accessibility_display == display)).then_some(focus);
            WindowUpdates { clear_focus, changes: window_changes(display, observer.windows.as_ref(), None)? }
        };
        // Keep the active window until its corresponding interaction connection is removed.
        let notified = self.deliver_window_updates(self.events.current_user_locked(), updates);
        unregistered.and(notified)
    }

    fn deliver_window_updates(&self, user: i32, updates: WindowUpdates) -> Result<()> {
        for change in updates.changes { self.events.send_windows_changed_locked(change)?; }
        if let Some(window) = updates.clear_focus {
            self.events.post_clear_accessibility_focus_locked(user, window)?;
        }
        Ok(())
    }

    pub(in crate::native_accessibility_service) fn set_window_attributes(&self, display: i32, id: i32,
        requested_user: i32, attributes: Option<WindowAttributes>) -> Result<()> {
        let should_compute = {
            let _monitor = self.monitor.enter();
            let user = self.security.resolve_calling_user_locked(super::Caller::capture(), requested_user,
                self.events.current_user_locked())?;
            let mut state = self.state.lock();
            if state.window(user, id).is_none() { return Ok(()); }
            match attributes {
                Some(attributes) => { state.attributes.insert(id, Arc::new(attributes)); }
                None => { state.attributes.remove(&id); }
            }
            let reported_id = state.resolve_parent_window_id(user, id);
            state.tracked_displays.values().filter_map(|display| display.windows.as_ref())
                .any(|windows| windows.at(reported_id).is_some())
        };
        if should_compute { self.windows.compute_windows_for_accessibility(display)?; }
        Ok(())
    }

    pub(in crate::native_accessibility_service) fn tracked_display_ids_locked(&self, include_proxy: bool,
        include_default: bool) -> Vec<i32> {
        self.state.lock().tracked_displays.iter().filter_map(|(&id, display)|
            (if display.proxy { include_proxy } else { include_default }).then_some(id)).collect()
    }

    pub(in crate::native_accessibility_service) fn windows_locked(&self, display: i32) -> Option<Vec<ReportedWindow>> {
        let state = self.state.lock();
        let windows = state.tracked_displays.get(&display)?.windows.as_ref()?;
        Some(windows.reported.iter().map(|window| report_window(windows, window)).collect())
    }

    pub(in crate::native_accessibility_service) fn window_locked(&self, user: i32, id: i32)
        -> Option<ReportedWindow> {
        let state = self.state.lock();
        let id = state.resolve_parent_window_id(user, id);
        state.tracked_displays.values().filter_map(|display| display.windows.as_ref())
            .find_map(|windows| windows.at(id).map(|window| report_window(windows, window)))
    }

    pub(in crate::native_accessibility_service) fn windows_ready_locked(&self, display: i32) -> bool {
        self.state.lock().tracked_displays.get(&display).is_none_or(|display| display.windows.is_some())
    }

    pub(in crate::native_accessibility_service) fn focused_window_id_locked(&self, focus: i32) -> i32 {
        let state = self.state.lock();
        match focus {
            1 => state.focus.top_window,
            2 => state.focus.accessibility_window,
            _ => UNDEFINED_WINDOW_ID,
        }
    }

    pub(in crate::native_accessibility_service) fn compute_partial_interactive_region_locked(&self,
        user: i32, window_id: i32, out_region: &mut Region) -> bool {
        let state = self.state.lock();
        let parent = state.resolve_parent_window_id(user, window_id);
        let Some((windows, target)) = state.tracked_displays.values().filter_map(|display| display.windows.as_ref())
            .find_map(|windows| windows.reported.iter().rposition(|window| window.id == parent)
                .map(|target| (windows, target))) else { return false; };
        out_region.set(&windows.info(&windows.reported[target]).info.region_in_screen);
        let mut changed = parent != window_id;
        for window in windows.reported[..target].iter().rev()
            .filter(|window| window.kind != TYPE_ACCESSIBILITY_OVERLAY) {
            changed |= out_region.op_region(&windows.info(window).info.region_in_screen, DIFFERENCE);
        }
        changed
    }

    pub(in crate::native_accessibility_service) fn outside_touch_windows_locked(&self, id: i32) -> Vec<i32> {
        let state = self.state.lock();
        let Some((windows, target)) = state.tracked_displays.values().filter_map(|display| display.windows.as_ref())
            .find_map(|windows| windows.at(id).map(|target| (windows, windows.info(target)))) else { return Vec::new(); };
        let mut observers: Vec<_> = windows.reported.iter().filter_map(|window| {
            let source = &windows.info(window).info;
            (source.layer < target.info.layer && source.has_flag_watch_outside_touch).then_some(window.id)
        }).collect();
        observers.sort_unstable();
        observers
    }

    pub(in crate::native_accessibility_service) fn window_transform_locked(&self, user: i32, id: i32)
        -> Option<([f32; 9], [f32; 3])> {
        let state = self.state.lock();
        let id = state.resolve_parent_window_id(user, id);
        state.tracked_displays.values().filter_map(|display| display.windows.as_ref())
            .find_map(|windows| windows.at(id).map(|window| {
                let raw = &windows.info(window).info;
                (raw.transform, raw.magnification)
            }))
    }

    pub(in crate::native_accessibility_service) fn reported_window_id_locked(&self, user: i32, id: i32)
        -> Option<i32> {
        let state = self.state.lock();
        let id = state.resolve_parent_window_id(user, id);
        state.tracked_displays.values().filter_map(|display| display.windows.as_ref())
            .any(|windows| windows.at(id).is_some()).then_some(id)
    }

    pub(in crate::native_accessibility_service) fn display_is_tracked_locked(&self, display: i32) -> bool {
        self.state.lock().tracked_displays.contains_key(&display)
    }

    pub(in crate::native_accessibility_service) fn picture_in_picture_window_locked(&self) -> Option<i32> {
        self.state.lock().tracked_displays.values().filter_map(|display| display.windows.as_ref())
            .find_map(|windows| windows.reported.iter().find_map(|window|
                windows.info(window).info.in_picture_in_picture.then_some(window.id)))
    }

    fn find_focused_window_id(&self, user: i32) -> Result<i32> {
        let token = self.windows.focused_window_token_from_window_states()?;
        Ok(token.and_then(|token| self.state.lock().find_window_id(user, &token)).unwrap_or(UNDEFINED_WINDOW_ID))
    }

    pub(in crate::native_accessibility_service) fn active_window_id(&self, user: i32) -> Result<i32> {
        let _monitor = self.monitor.enter();
        {
            let state = self.state.lock();
            if state.focus.active != UNDEFINED_WINDOW_ID || state.focus.touch_in_progress { return Ok(state.focus.active); }
        }
        let id = self.find_focused_window_id(user)?;
        self.state.lock().focus.active = id;
        Ok(id)
    }

    pub(in crate::native_accessibility_service) fn update_window_focus(&self, user: i32, id: i32,
        event: WindowFocusEvent) -> Result<()> {
        let _monitor = self.monitor.enter();
        match event {
            WindowFocusEvent::WindowStateChanged => {
                if self.state.lock().tracked_displays.is_empty() {
                    let focused = self.find_focused_window_id(user)?;
                    let mut state = self.state.lock();
                    state.focus.top_window = focused;
                    if id == focused { state.focus.active = id; }
                }
            }
            WindowFocusEvent::HoverEnter => {
                let changes = {
                    let mut state = self.state.lock();
                    if !state.focus.touch_in_progress { return Ok(()); }
                    state.set_active_window(id)
                };
                for change in changes { self.events.send_windows_changed_locked(change)?; }
            }
            WindowFocusEvent::AccessibilityFocused { node } => self.update_accessibility_focus(user, id, node)?,
            WindowFocusEvent::AccessibilityFocusCleared { node, moves_focus } => {
                let mut state = self.state.lock();
                if !moves_focus {
                    if let Some(observer) = state.tracked_displays.values_mut().find(|observer|
                        observer.proxy && observer.windows.as_ref().is_some_and(|windows| windows.at(id).is_some())) {
                        observer.proxy_focus = UNDEFINED_WINDOW_ID;
                        return Ok(());
                    }
                }
                if state.focus.accessibility_node == node { state.focus.accessibility_node = UNDEFINED_FOCUS_NODE; }
                if !moves_focus && state.focus.accessibility_node == UNDEFINED_FOCUS_NODE
                    && state.focus.accessibility_window == id {
                    state.focus.accessibility_window = UNDEFINED_WINDOW_ID;
                    state.focus.accessibility_display = -1;
                }
            }
        }
        Ok(())
    }

    fn update_accessibility_focus(&self, user: i32, id: i32, node: i64) -> Result<()> {
        let (previous, changes) = {
            let mut state = self.state.lock();
            if let Some((&display, observer)) = state.tracked_displays.iter_mut().find(|(_, observer)|
                observer.proxy && observer.windows.as_ref().is_some_and(|windows| windows.at(id).is_some())) {
                let windows = observer.windows.as_mut().expect("matched reported windows");
                for window in &mut windows.reported { window.accessibility_focused = window.id == id; }
                if observer.proxy_focus == id { return Ok(()); }
                let old = std::mem::replace(&mut observer.proxy_focus, id);
                let mut changes = Vec::new();
                if old != UNDEFINED_WINDOW_ID {
                    changes.push(WindowChange { display, window: old, changes: WINDOW_ACCESSIBILITY_FOCUSED });
                }
                changes.push(WindowChange { display, window: id, changes: WINDOW_ACCESSIBILITY_FOCUSED });
                (old, changes)
            } else {
                state.focus.accessibility_node = node;
                if state.focus.accessibility_window == id { return Ok(()); }
                let old = std::mem::replace(&mut state.focus.accessibility_window, id);
                let mut changes = Vec::new();
                if state.focus.accessibility_display != -1 && old != UNDEFINED_WINDOW_ID {
                    changes.push(WindowChange { display: state.focus.accessibility_display, window: old,
                        changes: WINDOW_ACCESSIBILITY_FOCUSED });
                }
                let mut focused_display = state.focus.accessibility_display;
                for (&display, observer) in &mut state.tracked_displays {
                    let Some(windows) = &mut observer.windows else { continue; };
                    for window in &mut windows.reported { window.accessibility_focused = window.id == id; }
                    if windows.at(id).is_some() {
                        focused_display = display;
                        changes.push(WindowChange { display, window: id, changes: WINDOW_ACCESSIBILITY_FOCUSED });
                    }
                }
                state.focus.accessibility_display = focused_display;
                (old, changes)
            }
        };
        if previous != UNDEFINED_WINDOW_ID { self.events.post_clear_accessibility_focus_locked(user, previous)?; }
        for change in changes { self.events.send_windows_changed_locked(change)?; }
        Ok(())
    }

    pub(in crate::native_accessibility_service) fn on_touch_interaction_start(&self) {
        let _monitor = self.monitor.enter();
        self.state.lock().focus.touch_in_progress = true;
    }

    pub(in crate::native_accessibility_service) fn on_touch_interaction_end(&self, user: i32) -> Result<()> {
        let _monitor = self.monitor.enter();
        let (previous, new, changes) = {
            let mut state = self.state.lock();
            state.focus.touch_in_progress = false;
            let old = state.focus.active;
            let focused = state.focus.top_window;
            (old, focused, state.set_active_window(focused))
        };
        for change in changes { self.events.send_windows_changed_locked(change)?; }
        let clear = {
            let state = self.state.lock();
            previous != new && state.focus.accessibility_window == previous && state.tracked_displays.is_empty()
        };
        if clear { self.events.post_clear_accessibility_focus_locked(user, previous)?; }
        Ok(())
    }
}

fn report_window(windows: &Windows, window: &Window) -> ReportedWindow {
    let entry = windows.info(window);
    let info = &entry.info;
    let mut region = Region::new();
    region.set(&info.region_in_screen);
    ReportedWindow { id: window.id, kind: window.kind, layer: window.layer, display: info.display_id,
        task: info.task_id, parent: window.parent, children: window.children.clone(),
        title: entry.title().map(<[u16]>::to_vec),
        locales: entry.attributes.as_ref().map(|attributes| attributes.locales.clone()),
        region, anchor: info.accessibility_id_of_anchor, focused: info.focused, active: window.active,
        accessibility_focused: window.accessibility_focused, in_picture_in_picture: info.in_picture_in_picture,
        transition_time_millis: window.transition_time_millis }
}

fn window_changes(display: i32, old: Option<&Windows>, new: Option<&Windows>) -> Result<Vec<WindowChange>> {
    let mut events = Vec::new();
    for window in old.into_iter().flat_map(|old| &old.reported) {
        if new.and_then(|new| new.at(window.id)).is_none() {
            events.push(WindowChange { display, window: window.id, changes: WINDOW_REMOVED });
        }
    }
    if let Some(new) = new {
        for window in &new.reported {
            let changes = if let Some((old, previous)) = old.and_then(|old| old.at(window.id).map(|window| (old, window))) {
                difference(window, new.info(window), previous, old.info(previous))?
            } else { WINDOW_ADDED };
            if changes != 0 { events.push(WindowChange { display, window: window.id, changes }); }
        }
    }
    Ok(events)
}

fn difference(new: &Window, info: &SnapshotWindow, old: &Window, previous: &SnapshotWindow) -> Result<i32> {
    if old.kind != new.kind {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Not same type.".encode_utf16().collect::<Vec<_>>())));
    }
    let mut changes = 0;
    for (changed, flag) in [
        (info.title() != previous.title(), WINDOW_TITLE),
        (!info.info.region_in_screen.equals_region(Some(&previous.info.region_in_screen)), WINDOW_BOUNDS),
        (new.layer != old.layer, WINDOW_LAYER),
        (new.active != old.active, WINDOW_ACTIVE),
        (info.info.focused != previous.info.focused, WINDOW_FOCUSED),
        (new.accessibility_focused != old.accessibility_focused, WINDOW_ACCESSIBILITY_FOCUSED),
        (new.parent != old.parent, WINDOW_PARENT),
        (new.children != old.children, WINDOW_CHILDREN),
        (info.info.in_picture_in_picture != previous.info.in_picture_in_picture, WINDOW_PICTURE_IN_PICTURE),
    ] {
        if changed { changes |= flag; }
    }
    Ok(changes)
}

/// AccessibilityWindowInfo.getType values for the named WindowManager.LayoutParams groups.
fn window_kind(kind: i32) -> i32 {
    match kind {
        1..=4 | 1000..=1003 | 1005 | 2002 | 2005 | 2007 | 2012 => 1,
        2011 => 2,
        2000 | 2001 | 2003 | 2006 | 2008..=2010 | 2017 | 2019 | 2020 | 2024 |
            2036 | 2038 | 2040 | 2041 => 3,
        2032 => TYPE_ACCESSIBILITY_OVERLAY,
        2034 => 5,
        2039 => 6,
        _ => -1,
    }
}
