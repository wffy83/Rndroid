// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View event creation, population and ViewParent dispatch.

use super::{View, ViewGroup, ViewObject, ViewReference, QueuedActionRoot, QueuedViewAction};
use crate::{
    native_accessibility_manager::event::{self, AccessibilityEvent},
    native_spannable::PlainText,
};
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::{sync::{Arc, Mutex, Weak}, cmp::Ordering};

type Result<T> = std::result::Result<T, CallbackFailure>;
const SUBTREE_PENDING: i32 = 0x0800_0000;

impl View {
    pub(super) fn accessibility_enabled_for_event(&self) -> Result<bool> {
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let constructor = context.accessibility_constructor_context()?;
        unsafe { super::context_accessibility_enabled(context.as_ref(), constructor) }
    }

    pub(super) unsafe fn send_accessibility_event_super(&self, event_type: i32) -> Result<()> {
        if self.accessibility_enabled_for_event()? {
            unsafe { self.send_accessibility_event_unchecked(AccessibilityEvent::new(event_type))?; }
        }
        Ok(())
    }

    pub(crate) unsafe fn send_accessibility_event_unchecked(&self, mut event: AccessibilityEvent) -> Result<()> {
        let disappeared = event.event_type == event::WINDOW_STATE_CHANGED
            && event.content_change_types & event::PANE_DISAPPEARED != 0;
        let detached = self.is_detached_from_accessibility_tree()?;
        let source = self.inherited_view().reference()?;
        let view = source.allocation()?;
        if !view.is_shown()? && !disappeared && !detached {
            return Ok(());
        }

        unsafe {
            view.initialize_accessibility_event(&mut event)?;
            if event.event_type & event::POPULATES_TEXT != 0 {
                view.dispatch_populate_accessibility_event(&mut event)?;
            }
        }
        let scrolled = event.event_type == event::VIEW_SCROLLED;
        let state_changed = event.event_type == event::WINDOW_CONTENT_CHANGED
            && event.content_change_types & event::STATE_DESCRIPTION_CHANGED != 0;
        if scrolled || state_changed {
            let delivery = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let throttles = fields.accessibility_throttles.get_or_insert_with(Box::default);
                let slot = if scrolled { &mut throttles.scroll } else { &mut throttles.state };
                slot.get_or_insert_with(|| EventDelivery::new(self.self_reference.clone(), scrolled)).clone()
            };
            unsafe { delivery.post(&source, event)?; }
        } else if !disappeared && detached {
            let delivery = EventDelivery::new(self.self_reference.clone(), false);
            unsafe { delivery.post(&source, event)?; }
        } else {
            unsafe { self.request_parent_send_accessibility_event(&source, &mut event)?; }
        }
        Ok(())
    }

    fn is_detached_from_accessibility_tree(&self) -> Result<bool> {
        let mut current = self.inherited_view();
        loop {
            if current.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .private_flags4 & 0x2000 != 0
            {
                return Ok(true);
            }
            let Some(parent) = current.parent()?.and_then(|parent| parent.field_view()) else { return Ok(false); };
            current = parent;
        }
    }

    pub(crate) unsafe fn initialize_accessibility_event_super(
        &self, receiver: &dyn ViewObject, event: &mut AccessibilityEvent,
    ) -> Result<()> {
        self.set_accessibility_event_source(receiver, event)?;
        event.record.class_name = Some(PlainText::from_owned(receiver.accessibility_class_name().to_vec()));
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        event.package_name = context.package_name()?.map(PlainText::from_owned);
        event.record.set_enabled(self.is_enabled());
        event.record.content_description = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_description.clone();
        event.record.scroll = self.scroll();
        if event.event_type == event::VIEW_FOCUSED {
            let root = self.inherited_view().root_view()?;
            let mut focusables = Vec::new();
            unsafe { super::focus_search::add_focusables(&root, false, &mut focusables)?; }
            event.record.item_count = focusables.len() as i32;
            event.record.current_item_index = focusables.iter()
                .position(|view| std::ptr::eq(view.view().as_ref(), self))
                .map_or(-1, |index| index as i32);
        }
        Ok(())
    }

    fn set_accessibility_event_source(&self, receiver: &dyn ViewObject, event: &mut AccessibilityEvent) -> Result<()> {
        let important = self.is_important_for_accessibility()?;
        let id = receiver.get_accessibility_view_id();
        let window_id = self.attach_info().map_or(-1, |attach| {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).accessibility_window_id
        });
        event.record.set_source(id, window_id, important, self.is_accessibility_data_sensitive());
        Ok(())
    }

    fn is_accessibility_live_region(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 & 0x0180_0000 != 0
    }

    pub(super) fn accessibility_parent(&self) -> Result<Option<Arc<View>>> {
        let mut parent = self.parent()?;
        while let Some(view) = parent.as_ref().and_then(|parent| parent.field_view()) {
            if view.include_for_accessibility(true)? { return Ok(Some(view)); }
            parent = view.parent()?;
        }
        Ok(None)
    }

    /// Same getSelfOrParentImportantForA11y on the original View hierarchy.
    pub(crate) fn self_or_important_accessibility_parent(self: &Arc<Self>) -> Result<Option<Arc<View>>> {
        if self.is_important_for_accessibility()? { Ok(Some(self.clone())) }
        else { self.accessibility_parent() }
    }

    /// Follows the original local, pane and live-region notification paths.
    /// # Safety
    /// Keep this View and its original hierarchy on the View owner during the callback.
    pub unsafe fn notify_accessibility_state_changed(&self, change_type: i32) -> Result<()> {
        if !self.accessibility_enabled_for_event()? || self.attach_info().is_none() { return Ok(()); }
        let visible = self.is_aggregated_visible();
        let disappeared = change_type == event::PANE_DISAPPEARED;
        if change_type != event::SUBTREE_CHANGED
            && (self.is_accessibility_pane() || (disappeared && visible)) && (visible || disappeared)
        {
            let source = self.inherited_view().reference()?;
            let view = source.allocation()?;
            let mut event = AccessibilityEvent::default();
            unsafe { view.initialize_accessibility_event(&mut event)?; }
            event.event_type = event::WINDOW_STATE_CHANGED;
            event.content_change_types = change_type;
            self.set_accessibility_event_source(view.as_ref(), &mut event)?;
            unsafe { view.populate_accessibility_event(&mut event)?; }
            return unsafe { self.request_parent_send_accessibility_event(&source, &mut event) };
        }
        if self.is_accessibility_live_region() {
            let mut event = AccessibilityEvent::new(event::WINDOW_CONTENT_CHANGED);
            event.content_change_types = change_type;
            return unsafe { self.send_accessibility_event_unchecked(event) };
        }
        if let Some(parent) = self.parent()? {
            let source = self.inherited_view().reference()?;
            unsafe { parent.notify_subtree_accessibility_state_changed(&source, change_type)?; }
        }
        Ok(())
    }

    pub(crate) fn notify_subtree_accessibility_state_changed(&self) -> Result<()> {
        if !self.accessibility_enabled_for_event()? || self.attach_info().is_none() { return Ok(()); }
        let source = self.inherited_view().reference()?;
        let receiver = source.allocation()?;
        if let Some(group) = receiver.inherited_group() {
            if self.important_for_accessibility() != 4 && !self.is_important_for_accessibility()?
                && group.child_count() > 0
            {
                if let Some(parent) = self.accessibility_parent()? {
                    return parent.notify_subtree_accessibility_state_changed();
                }
            }
            if !self.accessibility_enabled_for_event()? || self.attach_info().is_none() { return Ok(()); }
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags2 & SUBTREE_PENDING != 0 { return Ok(()); }
            fields.private_flags2 |= SUBTREE_PENDING;
        }
        if let Some(parent) = self.parent()? {
            unsafe { parent.notify_subtree_accessibility_state_changed(&source, event::SUBTREE_CHANGED)?; }
        }
        Ok(())
    }

    unsafe fn request_parent_send_accessibility_event(
        &self, source: &ViewReference, event: &mut AccessibilityEvent,
    ) -> Result<()> {
        if let Some(parent) = self.parent()? {
            unsafe { parent.request_send_accessibility_event(source, event)?; }
        }
        Ok(())
    }

    pub(super) unsafe fn clear_accessibility_throttles(&self) -> Result<()> {
        let (scroll, state) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(throttles) = &fields.accessibility_throttles else { return Ok(()); };
            (throttles.scroll.clone(), throttles.state.clone())
        };
        for delivery in [scroll, state].into_iter().flatten() {
            if delivery.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending {
                self.inherited_view().reference()?.remove_queued_action(delivery.as_ref())?;
                delivery.reset();
            }
        }
        Ok(())
    }
}

impl ViewGroup {
    pub(super) unsafe fn forward_subtree_accessibility_state_changed(
        &self, source: &ViewReference, change_type: i32,
    ) -> Result<()> {
        if self.view().is_accessibility_live_region() {
            return unsafe { self.view().notify_accessibility_state_changed(event::SUBTREE_CHANGED) };
        }
        if let Some(parent) = self.view().parent()? {
            unsafe { parent.notify_subtree_accessibility_state_changed(source, change_type)?; }
        }
        Ok(())
    }

    pub(super) unsafe fn request_send_accessibility_event(
        &self, child: &ViewReference, event: &mut AccessibilityEvent,
    ) -> Result<bool> {
        let Some(parent) = self.view().parent()? else { return Ok(false); };
        let source = self.view().reference()?;
        if !unsafe { source.allocation()?.augment_accessibility_event(child, event)? } {
            return Ok(false);
        }
        unsafe { parent.request_send_accessibility_event(&source, event) }
    }

    pub(super) unsafe fn dispatch_populate_accessibility_event(
        &self, event: &mut AccessibilityEvent,
    ) -> Result<bool> {
        if self.view().include_for_accessibility_events()? {
            unsafe { self.view().reference()?.allocation()?.populate_accessibility_event(event)?; }
        }
        let mut children = Vec::with_capacity(self.child_count());
        for index in 0..self.child_count() {
            self.with_child_at_rooted(index, |_, child| {
                if let Some(child) = child {
                    children.push(ChildLocation::new(self, child.clone())?);
                }
                Ok(())
            })?;
        }
        let rtl = self.view().layout_direction()? == 1;
        let mut order: Vec<usize> = (0..children.len()).collect();
        let sort = |order: &mut [usize], stripes| crate::native_arrays::sort_indices(order, &mut |&a, &b| {
            let a = &children[a];
            let b = &children[b];
            let order = a.compare(b, self, rtl, stripes)?;
            Ok(if order == Ordering::Equal {
                a.view.allocation()?.get_accessibility_view_id()
                    .wrapping_sub(b.view.allocation()?.get_accessibility_view_id())
            } else { order as i32 })
        });
        if let Err(error) = sort(&mut order, true) {
            if !native_throwable_sdk::has_catch_membership(
                &error, native_throwable_text_abi::CatchMembership::IllegalArgument,
            ) { return Err(error); }
            sort(&mut order, false)?;
        }
        for index in order {
            let child = &children[index];
            if child.view.view().visibility() == 0
                && unsafe { child.view.allocation()?.dispatch_populate_accessibility_event(event)? }
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl ViewReference {
    pub(crate) fn reset_subtree_accessibility_state_changed(&self) -> Result<()> {
        reset_subtree_accessibility_state_changed(self.allocation()?.as_ref())
    }
}

pub(super) fn reset_subtree_accessibility_state_changed(receiver: &dyn ViewObject) -> Result<()> {
    receiver.inherited_view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .private_flags2 &= !SUBTREE_PENDING;
    if let Some(group) = receiver.inherited_group() {
        let (children, count) = group.child_array();
        for index in 0..count {
            let child = children.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).and_then(Clone::clone)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            reset_subtree_accessibility_state_changed(child.as_ref())?;
        }
    }
    Ok(())
}

struct ChildLocation {
    view: ViewReference,
    bounds: [i32; 4],
}

impl ChildLocation {
    fn new(root: &ViewGroup, view: ViewReference) -> Result<Self> {
        let mut bounds = view.view().drawing_rect();
        root.offset_descendant_rect_to_my_coords(view.view(), &mut bounds)?;
        Ok(Self { view, bounds })
    }

    fn compare(&self, other: &Self, root: &ViewGroup, rtl: bool, stripes: bool) -> Result<Ordering> {
        let [left, top, right, bottom] = self.bounds;
        let [next_left, next_top, next_right, next_bottom] = other.bounds;
        if stripes {
            if bottom.wrapping_sub(next_top) <= 0 { return Ok(Ordering::Less); }
            if top.wrapping_sub(next_bottom) >= 0 { return Ok(Ordering::Greater); }
        }
        let horizontal = if rtl { right.wrapping_sub(next_right).wrapping_neg() }
            else { left.wrapping_sub(next_left) };
        for diff in [horizontal, top.wrapping_sub(next_top),
            next_bottom.wrapping_sub(next_top).wrapping_sub(bottom.wrapping_sub(top)),
            next_right.wrapping_sub(next_left).wrapping_sub(right.wrapping_sub(left))]
        {
            if diff != 0 { return Ok(diff.cmp(&0)); }
        }
        let first = unsafe { first_different_bounds(&self.view, self.view.view().bounds_on_screen()?)? };
        let second = unsafe { first_different_bounds(&other.view, other.view.view().bounds_on_screen()?)? };
        match (first, second) {
            (Some(first), Some(second)) =>
                Self::new(root, first)?.compare(&Self::new(root, second)?, root, rtl, stripes),
            (Some(_), None) => Ok(Ordering::Greater),
            (None, Some(_)) => Ok(Ordering::Less),
            (None, None) => Ok(Ordering::Equal),
        }
    }
}

unsafe fn first_different_bounds(
    view: &ViewReference, bounds: Option<[i32; 4]>,
) -> Result<Option<ViewReference>> {
    if unsafe { view.view().bounds_on_screen()? } != bounds {
        return Ok(Some(view.clone()));
    }
    if let Some(group) = view.allocation()?.inherited_group() {
        for index in 0..group.child_count() {
            let child = group.with_child_at_rooted(index, |_, child| {
                match child.filter(|child| !child.view().is_root_namespace()) {
                    Some(child) => unsafe { first_different_bounds(child, bounds) },
                    None => Ok(None),
                }
            })?;
            if child.is_some() { return Ok(child); }
        }
    }
    Ok(None)
}

// The View owns the reusable throttle. The original queue retains the exact
// View/Context through delivery or removal, without a resident backedge.
struct EventDelivery {
    view: Weak<View>,
    same: Weak<Self>,
    token: CallbackToken,
    scrolled: bool,
    fields: Mutex<PendingEvent>,
}

#[derive(Default)]
pub(super) struct EventThrottles {
    scroll: Option<Arc<EventDelivery>>,
    state: Option<Arc<EventDelivery>>,
}

#[derive(Default)]
struct PendingEvent {
    pending: bool,
    event: Option<AccessibilityEvent>,
    scroll_delta: [i32; 2],
}

impl EventDelivery {
    fn new(view: Weak<View>, scrolled: bool) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            view, same: same.clone(), token: CallbackToken::new(), scrolled,
            fields: Mutex::new(PendingEvent::default()),
        })
    }

    unsafe fn post(self: &Arc<Self>, source: &ViewReference, mut event: AccessibilityEvent) -> Result<()> {
        let (needs_post, retired) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.scrolled {
                for axis in 0..2 {
                    fields.scroll_delta[axis] = fields.scroll_delta[axis].wrapping_add(event.record.scroll_delta[axis]);
                }
                event.record.scroll_delta = fields.scroll_delta;
            }
            let pending = std::mem::replace(&mut fields.pending, true);
            (!pending, fields.event.replace(event))
        };
        drop(retired);
        if needs_post {
            unsafe { source.post_queued_action(self.clone(), event::RECURRING_EVENT_DELAY_MILLIS as i64)?; }
        }
        Ok(())
    }

    fn reset(&self) {
        let retired = std::mem::take(&mut *self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
    }
}

impl QueuedViewAction for EventDelivery {
    fn callback_token(&self) -> CallbackToken { self.token }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let Some(action) = self.same.upgrade() else { return Ok(None); };
        let source = self.view.upgrade().map(|view| view.reference()).transpose()?
            .map(|source| SourceLease::Rust(Arc::new(source)));
        Ok(Some(QueuedActionRoot::new(action, source)))
    }

    unsafe fn run(&self) -> Result<()> {
        if let Some(view) = self.view.upgrade() {
            if view.accessibility_enabled_for_event()? && view.is_shown()? {
                let event = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).event.take();
                if let Some(mut event) = event {
                    let source = view.reference()?;
                    let result = unsafe { view.request_parent_send_accessibility_event(&source, &mut event) };
                    if result.is_err() {
                        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if fields.pending && fields.event.is_none() { fields.event = Some(event); }
                    }
                    result?;
                }
            }
        }
        self.reset();
        Ok(())
    }
}
