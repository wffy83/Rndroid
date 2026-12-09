// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/View.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original View and ViewGroup hover dispatch along the live View hierarchy.
use super::{View, ViewGroup, ViewObject, ViewReference};
use crate::{native_input_event::InputEvent, native_motion_event::MotionEvent};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;
const HOVER_MOVE: i32 = 7;
const HOVER_ENTER: i32 = 9;
const HOVER_EXIT: i32 = 10;
const HOVERED: i32 = 0x1000_0000;

impl ViewReference {
    pub(crate) unsafe fn resolve_pointer_icon_type(
        &self,
        event: &MotionEvent,
    ) -> Result<Option<i32>> {
        unsafe { self.allocation()?.resolve_pointer_icon_type(self, event) }
    }

    unsafe fn dispatch_leaf_hover(&self, event: &MotionEvent) -> Result<bool> {
        unsafe { self.allocation()?.on_hover_event(event) }
    }

    pub(super) unsafe fn dispatch_hover_event(&self, event: &MotionEvent) -> Result<bool> {
        if let Some(group) = self.allocation()?.inherited_group() {
            unsafe { group.dispatch_hover_targets(self, event) }
        } else {
            unsafe { self.dispatch_leaf_hover(event) }
        }
    }
}

impl View {
    pub(crate) fn is_hovered(&self) -> bool {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).private_flags & HOVERED != 0
    }

    pub(crate) unsafe fn intercept_hover_super(
        &self,
        owner: &dyn ViewObject,
        event: &MotionEvent,
    ) -> Result<bool> {
        if event.source() & 0x2002 != 0x2002 || !matches!(event.action(), HOVER_ENTER | HOVER_MOVE) {
            return Ok(false);
        }
        unsafe { self.is_on_scrollbar(owner, event.x_dispatch_location(0)?, event.y_dispatch_location(0)?) }
    }

    pub(crate) fn assigned_pointer_icon_type(&self) -> Option<i32> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).pointer_icon_type
    }

    pub(crate) unsafe fn resolve_pointer_icon_type_super(
        &self,
        owner: &dyn ViewObject,
        source: &ViewReference,
        event: &MotionEvent,
    ) -> Result<Option<i32>> {
        if let Some(group) = owner.inherited_group() {
            let [x, y] = [event.x_dispatch_location(0)?, event.y_dispatch_location(0)?];
            if unsafe { self.pointer_over_scrollbar(owner, x, y)? } {
                return Ok(Some(1000)); // TYPE_ARROW
            }
            let mut selected = None;
            unsafe {
                group.find_pointer_child(source, event, |child, event| {
                    selected = child.resolve_pointer_icon_type(event)?;
                    Ok(selected.is_some())
                })?;
            }
            if selected.is_some() {
                return Ok(selected);
            }
        }
        let point = event.point(0)?;
        if unsafe { self.pointer_over_scrollbar(owner, point.x, point.y)? }
            || event.source() & 0x2002 != 0x2002
        {
            return Ok(None);
        }
        Ok(self.assigned_pointer_icon_type())
    }

    /// # Safety
    /// The complete receiver, event and attached hierarchy stay on their UI owner.
    pub(crate) unsafe fn on_hover_event_super(
        &self,
        receiver: &dyn ViewObject,
        event: &MotionEvent,
    ) -> Result<bool> {
        let action = event.action();
        let point = event.point(0)?;
        let inside = self.point_in_view(point.x, point.y, 0.0);
        let has_hovered_child = receiver.inherited_group().is_some_and(|group| {
            !group
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hover_targets
                .is_empty()
        });
        let (sending, flags, hovered) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (
                fields.sending_hover_accessibility_events,
                fields.view_flags,
                fields.private_flags & HOVERED != 0,
            )
        };
        if !sending && matches!(action, HOVER_ENTER | HOVER_MOVE) && !has_hovered_child && inside {
            unsafe { receiver.send_accessibility_event(0x80)? };
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sending_hover_accessibility_events = true;
        } else if sending && (action == HOVER_EXIT || (action == HOVER_MOVE && !inside)) {
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sending_hover_accessibility_events = false;
            unsafe { receiver.send_accessibility_event(0x100)? };
        }
        if matches!(action, HOVER_ENTER | HOVER_MOVE)
            && event.source() & 0x2002 == 0x2002
            && unsafe { self.is_on_scrollbar(receiver, point.x, point.y)? }
        {
            unsafe { self.awaken_scroll_bars()? };
        }
        let hoverable = flags & 0x20 == 0 && flags & (0x4000 | 0x20_0000 | 0x80_0000) != 0;
        if !(hoverable || hovered) {
            return Ok(false);
        }
        let next = match action {
            HOVER_ENTER => true,
            HOVER_EXIT => false,
            _ => hovered,
        };
        if next != hovered {
            {
                let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                if next {
                    fields.private_flags |= HOVERED;
                } else {
                    fields.private_flags &= !HOVERED;
                }
            }
            unsafe { receiver.refresh_drawable_state()? };
        }
        Ok(true)
    }
}

impl ViewGroup {
    pub(super) unsafe fn dispatch_tooltip_hover(
        &self,
        source: &ViewReference,
        event: &MotionEvent,
    ) -> Result<bool> {
        match event.action() {
            HOVER_MOVE => {
                let next = unsafe {
                    self.find_pointer_child(source, event, |child, event| {
                        child.dispatch_tooltip_hover(event)
                    })?
                }
                .map(|child| child.inward_binding());
                let (old, hovered_self) = {
                    let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    (
                        fields.tooltip_hover_target.clone(),
                        fields.tooltip_hovered_self,
                    )
                };
                let previous = old.as_ref().and_then(super::ViewWeakBinding::binding);
                let same = match (&previous, &next) {
                    (None, None) => old.is_none(),
                    (Some(previous), Some(next)) => previous.same_allocation(next),
                    _ => false,
                };
                if !same {
                    if let Some(previous) = previous {
                        with_hover_action(event, HOVER_EXIT, |event| unsafe {
                            previous.rooted()?.dispatch_tooltip_hover(event)
                        })?;
                    }
                    let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    let retired = std::mem::replace(
                        &mut fields.tooltip_hover_target,
                        next.as_ref().map(super::ViewBinding::weak_binding),
                    );
                    drop(fields);
                    drop(retired);
                }
                if next.is_some() {
                    if hovered_self {
                        self.fields
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .tooltip_hovered_self = false;
                        with_hover_action(event, HOVER_EXIT, |event| unsafe {
                            self.view.tooltip_hover(event)
                        })?;
                    }
                    return Ok(true);
                }
                let handled = unsafe { self.view.tooltip_hover(event)? };
                self.fields
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .tooltip_hovered_self = handled;
                Ok(handled)
            }
            HOVER_EXIT => {
                let (target, hovered_self) = {
                    let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    (
                        fields.tooltip_hover_target.clone(),
                        fields.tooltip_hovered_self,
                    )
                };
                if let Some(target) = target {
                    if let Some(target) = target.binding() {
                        unsafe { target.rooted()?.dispatch_tooltip_hover(event)?; }
                    }
                    let retired = self
                        .fields
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .tooltip_hover_target
                        .take();
                    drop(retired);
                } else if hovered_self {
                    unsafe {
                        self.view.tooltip_hover(event)?;
                    }
                    self.fields
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .tooltip_hovered_self = false;
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }

    unsafe fn find_pointer_child(
        &self,
        source: &ViewReference,
        event: &MotionEvent,
        mut dispatch: impl FnMut(&ViewReference, &MotionEvent) -> Result<bool>,
    ) -> Result<Option<ViewReference>> {
        let count = self.child_count();
        if count == 0 {
            return Ok(None);
        }
        let x = event.x_dispatch_location(0)?;
        let y = event.y_dispatch_location(0)?;
        let ordered = source.with_read(|read| unsafe { self.build_ordered_child_list(read) })?;
        let custom = ordered.is_none() && self.boolean_flag(0x400);
        let (children, _) =
            source.with_read(|read| self.rooted_child_array_in_read(Some(read.receiver)))?;
        for index in (0..count).rev() {
            let index = unsafe { self.get_and_verify_preordered_index(count, index, custom)? };
            let child = match &ordered {
                Some(ordered) => ordered.child(index)?,
                None => children
                    .with_optional_child_in_read(index, |_, source| {
                        Ok(source.and_then(|source| source.full.clone()))
                    })?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            };
            if !child.allocation()?.can_receive_pointer_events()?
                || !unsafe { self.transformed_touch_point(x, y, child.view())? }
            {
                continue;
            }
            if unsafe {
                self.dispatch_transformed_pointer(event, &child, |child, event| {
                    dispatch(child, event)
                })?
            } {
                return Ok(Some(child));
            }
        }
        Ok(None)
    }

    pub(super) unsafe fn exit_tooltip_hover_targets(&self, source: &ViewReference) -> Result<()> {
        let active = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.tooltip_hovered_self || fields.tooltip_hover_target.is_some()
        };
        if active {
            let event = exit_event();
            let dispatch = unsafe { self.dispatch_tooltip_hover(source, &event) };
            let recycle = event.recycle();
            dispatch.and(recycle)?;
        }
        Ok(())
    }

    unsafe fn dispatch_hover_targets(
        &self,
        source: &ViewReference,
        event: &MotionEvent,
    ) -> Result<bool> {
        let action = event.action();
        let allocation = source.allocation()?;
        let intercepted = unsafe { allocation.on_intercept_hover_event(event)? };
        event.set_action(action);
        let mut previous = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut fields.hover_targets)
        };
        let mut handled = false;
        if !intercepted && action != HOVER_EXIT {
            let x = event.x_dispatch_location(0)?;
            let y = event.y_dispatch_location(0)?;
            let count = self.child_count();
            let ordered =
                source.with_read(|read| unsafe { self.build_ordered_child_list(read) })?;
            let custom = ordered.is_none() && self.boolean_flag(0x400);
            let (children, _) =
                source.with_read(|read| self.rooted_child_array_in_read(Some(read.receiver)))?;
            for index in (0..count).rev() {
                let index = unsafe { self.get_and_verify_preordered_index(count, index, custom)? };
                let child = match &ordered {
                    Some(ordered) => ordered.child(index)?,
                    None => children
                        .with_optional_child_in_read(index, |_, source| {
                            Ok(source.and_then(|source| source.full.clone()))
                        })?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
                };
                if !child.allocation()?.can_receive_pointer_events()?
                    || !unsafe { self.transformed_touch_point(x, y, child.view())? }
                {
                    continue;
                }
                let matching = previous
                    .iter()
                    .position(|target| Arc::ptr_eq(target.inherited_view(), child.view()));
                let stored =
                    matching.map_or_else(|| child.inward_binding(), |index| previous.remove(index));
                self.fields
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .hover_targets
                    .push(stored);
                if matching.is_none() && action == HOVER_ENTER {
                    handled |= unsafe { self.hover_child(&child, event)? };
                } else if matching.is_none() && action == HOVER_MOVE {
                    handled |= with_hover_action(event, HOVER_ENTER, |event| {
                        let mut child_handled = unsafe { self.hover_child(&child, event)? };
                        event.set_action(HOVER_MOVE);
                        child_handled |= unsafe { self.hover_child(&child, event)? };
                        Ok(child_handled)
                    })?;
                } else if action == HOVER_MOVE {
                    handled |= unsafe { self.hover_child(&child, event)? };
                }
                if handled {
                    break;
                }
            }
        }

        for target in previous {
            let child = target.rooted()?;
            if action == HOVER_EXIT {
                handled |= unsafe { self.hover_child(&child, event)? };
            } else {
                if action == HOVER_MOVE {
                    let original = event.hover_exit_pending();
                    event.set_hover_exit_pending(true);
                    let result = unsafe { self.hover_child(&child, event) };
                    event.set_hover_exit_pending(original);
                    result?;
                }
                with_hover_action(event, HOVER_EXIT, |event| unsafe {
                    self.hover_child(&child, event)
                })?;
            }
        }

        let now = !handled && action != HOVER_EXIT && !event.hover_exit_pending();
        let earlier = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hovered_self;
        if now == earlier {
            if now {
                handled |= unsafe { source.dispatch_leaf_hover(event)? };
            }
            return Ok(handled);
        }
        if earlier {
            if action == HOVER_EXIT {
                handled |= unsafe { source.dispatch_leaf_hover(event)? };
            } else {
                if action == HOVER_MOVE {
                    unsafe { source.dispatch_leaf_hover(event)? };
                }
                with_hover_action(event, HOVER_EXIT, |event| unsafe {
                    source.dispatch_leaf_hover(event)
                })?;
            }
        } else if action == HOVER_ENTER {
            handled |= unsafe { source.dispatch_leaf_hover(event)? };
        } else {
            handled |= with_hover_action(event, HOVER_ENTER, |event| {
                let mut self_handled = unsafe { source.dispatch_leaf_hover(event)? };
                event.set_action(HOVER_MOVE);
                self_handled |= unsafe { source.dispatch_leaf_hover(event)? };
                Ok(self_handled)
            })?;
        }
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hovered_self = now;
        Ok(handled)
    }

    unsafe fn hover_child(&self, child: &ViewReference, event: &MotionEvent) -> Result<bool> {
        unsafe {
            self.dispatch_transformed_pointer(event, child, |child, event| {
                child.dispatch_hover_event(event)
            })
        }
    }

    pub(super) unsafe fn exit_hover_targets(&self, source: &ViewReference) -> Result<()> {
        let has_target = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.hovered_self || !fields.hover_targets.is_empty()
        };
        if has_target {
            let event = exit_event();
            let dispatch = unsafe { self.dispatch_hover_targets(source, &event) };
            let recycle = event.recycle();
            dispatch.and(recycle)?;
        }
        Ok(())
    }

    pub(super) unsafe fn cancel_hover_target(&self, view: &Arc<View>) -> Result<()> {
        let target = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields
                .hover_targets
                .iter()
                .position(|target| Arc::ptr_eq(target.inherited_view(), view))
                .map(|index| fields.hover_targets.remove(index))
        };
        if let Some(target) = target {
            let view = target.rooted()?;
            let event = exit_event();
            let dispatch = unsafe { view.dispatch_hover_event(&event) };
            let recycle = event.recycle();
            dispatch.and(recycle)?;
        }
        Ok(())
    }
}

fn with_hover_action(
    event: &MotionEvent,
    action: i32,
    dispatch: impl FnOnce(&MotionEvent) -> Result<bool>,
) -> Result<bool> {
    if event.history_size() == 0 {
        let original = event.action();
        event.set_action(action);
        let result = dispatch(event);
        event.set_action(original);
        return result;
    }
    let synthetic = event.obtain_no_history();
    synthetic.set_action(action);
    let result = dispatch(&synthetic);
    let recycle = synthetic.recycle();
    result.and_then(|handled| recycle.map(|()| handled))
}

fn exit_event() -> Arc<MotionEvent> {
    let now = native_handler_runtime::uptime_millis() as i64;
    let event = MotionEvent::obtain_single(now, now, HOVER_EXIT, 0.0, 0.0, 0);
    event.set_source(0x1002);
    event
}
