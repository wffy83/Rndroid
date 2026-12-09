// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/HandwritingInitiator.java
// Copyright (C) 2021 The Android Open Source Project

//! HandwritingInitiator's original object and constructor, not a handwriting
//! readiness/policy substitute. Event consumers use these same member fields.
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_manager::InputMethodManager;
use crate::native_view::View;
use crate::native_view_configuration::ViewConfiguration;
use std::sync::{Arc, Mutex, Weak};

/// Same Root-owned HandwritingInitiator and its original constructor state.
// The original stylus/editing event consumers are not paired by construction.
// Retain all their fields and actual IMM/View roots; do not invent reads to
// turn constructor delivery into handwriting-event support.
#[allow(dead_code)]
pub struct HandwritingInitiator {
    handwriting_slop: i32,
    handwriting_timeout_millis: i64,
    imm: Option<Arc<InputMethodManager>>,
    fields: Mutex<Fields>,
}
#[allow(dead_code)] // Original event state, not a second tracker or default result.
struct Fields {
    state: Option<State>,
    handwriting_areas: HandwritingAreaTracker,
    connected_view: Option<Weak<View>>,
    connection_count: i32,
    cached_hover_target: Option<Weak<View>>,
    show_hover_icon_for_connected_view: bool,
}
#[allow(dead_code)] // Original live list retained for its later event consumer.
struct HandwritingAreaTracker { view_infos: Vec<HandwritableViewInfo> }
#[allow(dead_code)] // Preserve the original weak View and nullable area/dirty state.
struct HandwritableViewInfo {
    view: Weak<View>,
    handwriting_area: Option<crate::native_rect::Rect>,
    is_dirty: bool,
}
#[allow(dead_code)] // Original stylus event state; no replay at construction.
struct State {
    should_init_handwriting: bool,
    has_initiated_handwriting: bool,
    has_prepared_handwriting_delegation: bool,
    exceed_handwriting_slop: bool,
    stylus_pointer_id: i32,
    stylus_down_time_millis: i64,
    stylus_down_x: f32,
    stylus_down_y: f32,
}
impl HandwritingInitiator {
    /// Original Root pointer-entry state machine. Finger gestures take its
    /// actual tool/state gates; no IMM call or invented handled result occurs.
    pub fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent)
        -> Result<bool, CallbackFailure> {
        let action = event.action_masked();
        match action {
            0 | 5 => {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = None;
                let point = event.point(event.action_index())?;
                if !matches!(point.tool_type, 2 | 4) { return Ok(false); }
                let state = State { should_init_handwriting: true, has_initiated_handwriting: false,
                    has_prepared_handwriting_delegation: false, exceed_handwriting_slop: false,
                    stylus_pointer_id: point.id, stylus_down_time_millis: event.event_time(),
                    stylus_down_x: point.x, stylus_down_y: point.y };
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state = Some(state);
            }
            6 | 3 | 1 => {
                let pointer = if action == 6 { Some(event.point(event.action_index())?.id) } else { None };
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(pointer) = pointer {
                    if fields.state.as_ref().map_or(true, |state| state.stylus_pointer_id != pointer) {
                        return Ok(false);
                    }
                }
                if let Some(state) = fields.state.as_mut() {
                    state.should_init_handwriting = false;
                    if !state.has_initiated_handwriting && !state.has_prepared_handwriting_delegation {
                        fields.show_hover_icon_for_connected_view = true;
                    }
                }
            }
            2 => {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(state) = fields.state.as_mut() else { return Ok(false); };
                if !state.should_init_handwriting || state.exceed_handwriting_slop {
                    return Ok(state.has_initiated_handwriting || state.has_prepared_handwriting_delegation);
                }
                if event.event_time().wrapping_sub(state.stylus_down_time_millis) > self.handwriting_timeout_millis {
                    state.should_init_handwriting = false;
                    return Ok(state.has_initiated_handwriting || state.has_prepared_handwriting_delegation);
                }
                let mut index = -1;
                for candidate in 0..event.pointer_count() {
                    if event.point(candidate)?.id == state.stylus_pointer_id { index = candidate; break; }
                }
                let point = event.point(index)?;
                let dx = point.x - state.stylus_down_x;
                let dy = point.y - state.stylus_down_y;
                let squared_slop = self.handwriting_slop.wrapping_mul(self.handwriting_slop) as f32;
                if dx * dx + dy * dy > squared_slop {
                    state.exceed_handwriting_slop = true;
                    drop(fields);
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "HandwritingInitiator stylus candidate/delegation/InputConnection path is not paired")));
                }
                return Ok(state.has_initiated_handwriting || state.has_prepared_handwriting_delegation);
            }
            _ => {}
        }
        Ok(false)
    }
    /// Original delegate-focus identity gate. The connected View is a weak
    /// field, not a fabricated null or a different View/IMM instance.
    /// # Safety
    /// Original Root UI owner and whole delegate View/component through CF.
    pub unsafe fn on_delegate_view_focused(&self, view: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure> {
        let connected = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .connected_view.as_ref().and_then(Weak::upgrade);
        if connected.as_ref().map_or(false, |connected| Arc::ptr_eq(connected, view.view())) {
            // Real connected-view/InputConnection admission is not issued by
            // this finite component. Do not fake successful acceptance or hide
            // the hover icon before its actual IMM delegation succeeds.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "HandwritingInitiator actual tryAcceptStylusHandwritingDelegation is not paired")));
        }
        Ok(())
    }
    /// Original updateHandwritingAreasForView performs only live weak-View
    /// validity/removal/dirty writes here; event compute remains a separate consumer.
    pub fn update_handwriting_areas_for_view(&self, view: &crate::native_view::ViewReference) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut index = 0; let mut found = false;
        while index < fields.handwriting_areas.view_infos.len() {
            let current = fields.handwriting_areas.view_infos[index].view.upgrade();
            let active = current.as_ref().map_or(false, |view|
                view.is_attached_to_window() && view.is_aggregated_visible() && view.is_auto_handwriting_enabled());
            // Original still compares/marks this same info after iterator.remove.
            let same = current.as_ref().map_or(false, |current| Arc::ptr_eq(current, view.view()));
            if same { found = true; fields.handwriting_areas.view_infos[index].is_dirty = true; }
            if !active { fields.handwriting_areas.view_infos.remove(index); }
            else { index += 1; }
        }
        if !found && view.view().is_attached_to_window() && view.view().is_aggregated_visible()
            && view.view().is_auto_handwriting_enabled() {
            fields.handwriting_areas.view_infos.push(HandwritableViewInfo { view: Arc::downgrade(view.view()),
                handwriting_area: None, is_dirty: true });
        }
    }

    /// Original connection notification for this same View on its Root's input owner.
    pub fn on_input_connection_created(&self, view: &crate::native_view::ViewReference) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !view.view().is_auto_handwriting_enabled() {
            fields.connected_view = None;
            fields.connection_count = 0;
            return Ok(());
        }
        if fields.connected_view.as_ref().is_some_and(|connected| connected.ptr_eq(&Arc::downgrade(view.view()))) {
            fields.connection_count = fields.connection_count.wrapping_add(1);
            return Ok(());
        }
        fields.connected_view = Some(Arc::downgrade(view.view()));
        fields.connection_count = 1;
        fields.show_hover_icon_for_connected_view = true;
        if fields.state.as_ref().is_some_and(|state| state.should_init_handwriting) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "HandwritingInitiator pending stylus start for the actual connected View")));
        }
        Ok(())
    }

    /// Original HandwritingInitiator connection count retirement for the same View.
    pub fn on_input_connection_closed(&self, view: &crate::native_view::ViewReference) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(connected) = fields.connected_view.as_ref().and_then(Weak::upgrade) else { return; };
        if Arc::ptr_eq(&connected, view.view()) {
            fields.connection_count = fields.connection_count.wrapping_sub(1);
            if fields.connection_count != 0 { return; }
        }
        fields.connected_view = None;
        fields.connection_count = 0;
    }
    /// Original constructor permits a nullable IMM despite its Java annotation.
    /// The actual ViewConfiguration getter precedes the current AT CoreSettings
    /// lookup, which must not be replaced by a hard-coded 500ms value.
    pub fn new(configuration: &ViewConfiguration, imm: Option<Arc<InputMethodManager>>,
        long_press_timeout: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        let fields = Fields { state: None,
            handwriting_areas: HandwritingAreaTracker { view_infos: Vec::new() },
            connected_view: None, connection_count: 0, cached_hover_target: None,
            show_hover_icon_for_connected_view: true };
        let handwriting_slop = configuration.scaled_handwriting_slop();
        let handwriting_timeout_millis = i64::from(long_press_timeout()?);
        Ok(Self { handwriting_slop, handwriting_timeout_millis, imm,
            fields: Mutex::new(fields) })
    }
}
