// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original InsetsSourceConsumer object. Controller and State remain the same
//! allocations; a source/control replacement never creates another visibility authority.
use crate::native_insets_controller::{InsetsController, ANIMATION_TYPE_NONE};
use native_handler_runtime::CallbackFailure;
use crate::native_insets_source_client::InsetsSource;
use crate::native_insets_source_control::InsetsSourceControl;
use crate::native_rect::Rect;
use crate::native_surface_control_client::Transaction;
use std::sync::{Arc, Mutex, Weak};

pub(in crate::native_insets_controller) const ANIMATION_STATE_NONE: i32 = 0;
pub(in crate::native_insets_controller) const ANIMATION_STATE_SHOW: i32 = 1;
pub(in crate::native_insets_controller) const ANIMATION_STATE_HIDE: i32 = 2;

pub(in crate::native_insets_controller) struct Fields {
    pub(in crate::native_insets_controller) animation_state: i32,
    pub(in crate::native_insets_controller) id: i32,
    pub(in crate::native_insets_controller) control: Option<Arc<InsetsSourceControl>>,
    pub(in crate::native_insets_controller) has_window_focus: bool,
    pub(in crate::native_insets_controller) has_view_focus_when_window_focus_gain: bool,
    pub(in crate::native_insets_controller) pending_frame: Option<Rect>,
    pub(in crate::native_insets_controller) pending_visible_frame: Option<Rect>,
}

/// Same base object retained by the Controller's SparseArray. The IME subclass
/// owns this superclass rather than copying its State/control/focus fields.
pub(in crate::native_insets_controller) struct InsetsSourceConsumer {
    pub(in crate::native_insets_controller) controller: Weak<InsetsController>,
    pub(in crate::native_insets_controller) source_type: i32,
    pub(in crate::native_insets_controller) fields: Mutex<Fields>,
}

impl InsetsSourceConsumer {
    pub(in crate::native_insets_controller) fn new(id: i32, source_type: i32, controller: Weak<InsetsController>) -> Self {
        Self { controller, source_type, fields: Mutex::new(Fields {
            animation_state: ANIMATION_STATE_NONE, id, control: None,
            has_window_focus: false, has_view_focus_when_window_focus_gain: false,
            pending_frame: None, pending_visible_frame: None,
        }) }
    }

    // Every active call is made with its same Controller/Root outward lease.
    // This private reverse edge cannot extend a Controller -> consumer -> Controller cycle.
    pub(in crate::native_insets_controller) fn controller(&self) -> Arc<InsetsController> {
        self.controller.upgrade().expect("active same Root/InsetsController lease")
    }
    pub(in crate::native_insets_controller) fn id(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id
    }
    pub(in crate::native_insets_controller) fn set_id(&self, id: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id = id;
    }
    pub(in crate::native_insets_controller) fn control(&self) -> Option<Arc<InsetsSourceControl>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).control.clone()
    }
    pub(in crate::native_insets_controller) fn has_view_focus_when_window_focus_gain(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .has_view_focus_when_window_focus_gain
    }
    pub(in crate::native_insets_controller) fn is_show_requested(&self) -> bool {
        self.controller().requested_visible_types() & self.source_type != 0
    }

    /// Base body, with virtual subclass operations supplied by the actual consumer.
    /// All callbacks execute outside short Rust field guards, on the original owner.
    pub(in crate::native_insets_controller) fn set_control(&self, actual: &crate::native_insets_controller::Consumer,
        control: Option<Arc<InsetsSourceControl>>, show_types: &mut i32, hide_types: &mut i32)
        -> Result<bool, CallbackFailure> {
        let previous = self.control();
        let equal = match (&previous, &control) {
            (None, None) => true,
            (Some(previous), Some(control)) => Arc::ptr_eq(previous, control)
                || previous.equals(control)?,
            _ => false,
        };
        if equal {
            if let Some(previous) = &previous {
                if !control.as_ref().map_or(false, |control| Arc::ptr_eq(previous, control)) {
                    // Release precedes assignment on this Objects.equals path. If release
                    // fails, the original field still contains the previous control.
                    previous.release(|leash| leash.release())?;
                    let replaced = std::mem::replace(&mut self.fields.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).control, control);
                    drop(replaced);
                }
            }
            return Ok(false);
        }

        let last_control = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).control, control.clone());
        let controller = self.controller();
        if control.is_none() {
            controller.notify_control_revoked(actual)?;
            // The server/local sources are independently read after revocation callbacks.
            let id = self.id();
            let local_source = controller.source(id);
            let server_source = controller.last_dispatched_source(id);
            let local_visible = local_source.as_ref().map_or(false, |source| unsafe {
                crate::native_insets_source::source_is_visible(source.as_handle())
            });
            let server_visible = server_source.as_ref().map_or(false, |source| unsafe {
                crate::native_insets_source::source_is_visible(source.as_handle())
            });
            if let Some(source) = &local_source {
                unsafe { crate::native_insets_source::source_set_visible(source.as_handle(), server_visible) };
            }
            if local_visible != server_visible { controller.notify_visibility_changed()?; }
        } else {
            let control = control.as_ref().expect("same non-null branch local");
            let requested_visible = actual.is_requested_visible_awaiting_control();
            let old_leash = last_control.as_ref().and_then(|control| control.leash());
            let new_leash = control.leash();
            if new_leash.as_ref().map_or(false, |new_leash|
                old_leash.as_ref().map_or(true, |old_leash| !new_leash.is_same_surface(old_leash)))
                && requested_visible != control.initially_visible() {
                if requested_visible { *show_types |= self.source_type; }
                else { *hide_types |= self.source_type; }
            } else {
                if actual.apply_local_visibility_override()? {
                    controller.notify_visibility_changed()?;
                }
                if controller.animation_type(self.source_type) == ANIMATION_TYPE_NONE {
                    self.apply_requested_visibility_to_control(actual)?;
                }
                if !requested_visible && last_control.is_none() { actual.remove_surface()?; }
            }
        }
        // Not a finally: earlier failures preserve the original changed-field prefix.
        if let Some(last_control) = last_control { last_control.release(|leash| leash.release())?; }
        Ok(true)
    }

    pub(in crate::native_insets_controller) fn on_animation_state_changed(&self, actual: &crate::native_insets_controller::Consumer, running: bool)
        -> Result<bool, CallbackFailure> {
        let mut insets_changed = false;
        let pending = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (!running).then_some((fields.pending_frame, fields.pending_visible_frame))
        };
        if let Some((Some(frame), visible_frame)) = pending {
            if let Some(source) = self.controller().source(self.id()) {
                source.set_frame(frame.left, frame.top, frame.right, frame.bottom);
                unsafe { crate::native_insets_source::source_set_visible_frame(source.as_handle(),
                    visible_frame.map(|frame| [frame.left, frame.top, frame.right, frame.bottom])) };
                insets_changed = true;
            }
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.pending_frame = None;
            fields.pending_visible_frame = None;
        }
        let show_requested = self.is_show_requested();
        let cancelled_for_new_animation = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let cancelled = if !running && show_requested {
                fields.animation_state == ANIMATION_STATE_HIDE
            } else { fields.animation_state == ANIMATION_STATE_SHOW };
            fields.animation_state = if running {
                if show_requested { ANIMATION_STATE_SHOW } else { ANIMATION_STATE_HIDE }
            } else { ANIMATION_STATE_NONE };
            cancelled
        };
        if !cancelled_for_new_animation { insets_changed |= actual.apply_local_visibility_override()?; }
        Ok(insets_changed)
    }

    pub(in crate::native_insets_controller) fn on_window_focus_gained(&self, has_view_focus: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.has_window_focus = true;
        fields.has_view_focus_when_window_focus_gain = has_view_focus;
    }
    pub(in crate::native_insets_controller) fn on_window_focus_lost(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_window_focus = false;
    }
    pub(in crate::native_insets_controller) fn apply_local_visibility_override(&self) -> bool {
        let controller = self.controller();
        let Some(source) = controller.source(self.id()) else { return false; };
        let requested_visible = controller.requested_visible_types() & self.source_type != 0;
        if self.control().is_none() { return false; }
        if unsafe { crate::native_insets_source::source_is_visible(source.as_handle()) } == requested_visible {
            return false;
        }
        unsafe { crate::native_insets_source::source_set_visible(source.as_handle(), requested_visible) };
        true
    }

    pub(in crate::native_insets_controller) fn update_source(&self, new_source: InsetsSource, animation_type: i32) {
        let controller = self.controller();
        let source = controller.source(self.id());
        if source.as_ref().map_or(true, |source| animation_type == ANIMATION_TYPE_NONE
            || unsafe { crate::native_insets_source::source_frame(source.as_handle()) }
                == unsafe { crate::native_insets_source::source_frame(new_source.as_handle()) }) {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.pending_frame = None;
            fields.pending_visible_frame = None;
            drop(fields);
            controller.add_source(new_source);
            return;
        }
        let source = source.expect("checked live source local");
        let new_source = new_source.copy();
        let rect = |frame: [i32; 4]| Rect {
            left: frame[0], top: frame[1], right: frame[2], bottom: frame[3],
        };
        let pending_frame = rect(unsafe { crate::native_insets_source::source_frame(new_source.as_handle()) });
        let pending_visible_frame = unsafe {
            crate::native_insets_source::source_visible_frame(new_source.as_handle())
        }.map(rect);
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.pending_frame = Some(pending_frame);
            fields.pending_visible_frame = pending_visible_frame;
        }
        let frame = unsafe { crate::native_insets_source::source_frame(source.as_handle()) };
        new_source.set_frame(frame[0], frame[1], frame[2], frame[3]);
        unsafe { crate::native_insets_source::source_set_visible_frame(new_source.as_handle(),
            crate::native_insets_source::source_visible_frame(source.as_handle())) };
        controller.add_source(new_source);
    }

    fn apply_requested_visibility_to_control(&self, actual: &crate::native_insets_controller::Consumer)
        -> Result<(), CallbackFailure> {
        let Some(control) = self.control() else { return Ok(()); };
        if control.leash().is_none() { return Ok(()); }
        let requested_visible = self.is_show_requested();
        {
            // Original transaction supplier is Transaction::new. TWR closes even
            // if a later original SurfaceControl precondition fails; no apply-on-error.
            let mut transaction = Transaction::new();
            let leash = self.control().and_then(|control| control.leash())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if requested_visible { transaction.show(&leash)?; }
            else { transaction.hide(&leash)?; }
            let leash = self.control().and_then(|control| control.leash())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            transaction.set_alpha(&leash, if requested_visible { 1.0 } else { 0.0 })?;
            transaction.apply();
        }
        actual.on_perceptible(requested_visible)
    }
}
