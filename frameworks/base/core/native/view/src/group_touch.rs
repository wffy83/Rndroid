// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewGroup touch routing, including mutable target/pool identities,
//! captured child arrays and normal-only MotionEvent restoration/recycling.
use super::*;
use super::touch_target::TouchTarget;
use crate::native_input_event::InputEvent;
use crate::native_motion_event::MotionEvent;

fn same_child(a: &ViewReference, b: &ViewReference) -> bool { Arc::ptr_eq(a.view(), b.view()) }
fn reset_cancel(view: &View) -> bool {
    let mut fields = view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let old = fields.private_flags & 0x04000000 != 0;
    if old { fields.private_flags &= !0x04000000; }
    old
}
impl ViewGroup {
    fn first_target(&self) -> Option<Arc<TouchTarget>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first_touch_target.clone()
    }
    fn set_first_target(&self, target: Option<Arc<TouchTarget>>) {
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first_touch_target, target);
        drop(old);
    }
    fn clear_touch_targets(&self) -> Result<(), CallbackFailure> {
        let mut target = self.first_target();
        if target.is_some() {
            while let Some(current) = target {
                let next = current.next();
                current.recycle()?;
                target = next;
            }
            // Original writes null only after the entire recycling loop.
            self.set_first_target(None);
        }
        Ok(())
    }
    fn reset_touch_state(&self) -> Result<(), CallbackFailure> {
        self.clear_touch_targets()?;
        reset_cancel(&self.view);
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.flags &= !0x80000;
        fields.nested_scroll_axes = 0;
        Ok(())
    }
    #[inline(always)]
    pub(super) unsafe fn cancel_and_clear_touch_targets<O: ViewObject + ?Sized>(&self,
        receiver: &O, event: Option<&MotionEvent>) -> Result<(), CallbackFailure> {
        self.cancel_and_clear_touch_targets_shared(receiver.as_view_object(), event)
    }
    #[inline(never)]
    unsafe fn cancel_and_clear_touch_targets_shared(&self,
        receiver: &dyn ViewObject, event: Option<&MotionEvent>) -> Result<(), CallbackFailure> {
        if self.first_target().is_none() { return Ok(()); }
        let synthetic = if event.is_none() {
            let now = native_handler_runtime::uptime_millis() as i64;
            let event = MotionEvent::obtain_single(now, now, 3, 0.0, 0.0, 0);
            event.set_source(0x1002); Some(event)
        } else { None };
        let event = event.unwrap_or_else(|| synthetic.as_ref().expect("original synthetic cancel"));
        let mut target = self.first_target();
        while let Some(current) = target {
            let child = current.child().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            reset_cancel(child.view());
            self.dispatch_transformed_touch(receiver, event, true, current.child().as_ref(), current.bits())?;
            // Unlike dispatchTouchEvent's target loop, this original for-loop
            // reads next AFTER the child callback, including recycle/reuse.
            target = current.next();
        }
        self.clear_touch_targets()?;
        if let Some(event) = synthetic { event.recycle()?; }
        Ok(())
    }
    fn touch_target(&self, child: &ViewReference) -> Option<Arc<TouchTarget>> {
        let mut target = self.first_target();
        while let Some(current) = target {
            if current.child().as_ref().map_or(false, |old| same_child(old, child)) { return Some(current); }
            target = current.next();
        }
        None
    }
    fn add_touch_target(&self, child: ViewReference, bits: i32) -> Arc<TouchTarget> {
        let target = TouchTarget::obtain(child, bits);
        target.set_next(self.first_target());
        self.set_first_target(Some(target.clone()));
        target
    }
    fn remove_pointers_from_touch_targets(&self, bits: i32) -> Result<(), CallbackFailure> {
        let mut previous: Option<Arc<TouchTarget>> = None;
        let mut target = self.first_target();
        while let Some(current) = target {
            let next = current.next();
            if current.bits() & bits != 0 && current.remove_bits(bits) {
                match &previous { Some(previous) => previous.set_next(next.clone()), None => self.set_first_target(next.clone()) }
                current.recycle()?;
            } else { previous = Some(current); }
            target = next;
        }
        Ok(())
    }
    pub(super) unsafe fn cancel_touch_target(&self, view: &Arc<dyn ViewObject>) -> Result<(), CallbackFailure> {
        let mut previous: Option<Arc<TouchTarget>> = None;
        let mut target = self.first_target();
        while let Some(current) = target {
            let next = current.next();
            let child = current.child();
            if child.as_ref().map_or(false, |child| Arc::ptr_eq(child.view(), &view.inherited_view())) {
                match &previous { Some(previous) => previous.set_next(next), None => self.set_first_target(next) }
                // Keep the actual method argument/source while recycle clears
                // the resident target. The cancellation itself bypasses transforms.
                let _child = child.expect("matched nonnull child");
                current.recycle()?;
                let now = native_handler_runtime::uptime_millis() as i64;
                let event = MotionEvent::obtain_single(now, now, 3, 0.0, 0.0, 0);
                event.set_source(0x1002);
                view.dispatch_touch_event(&event)?;
                event.recycle()?;
                return Ok(());
            }
            previous = Some(current); target = next;
        }
        Ok(())
    }
    pub(super) unsafe fn transformed_touch_point(&self, x: f32, y: f32, child: &View) -> Result<bool, CallbackFailure> {
        let mut point = [x, y];
        self.transform_point_to_child(&mut point, child)?;
        Ok(child.point_in_view(point[0], point[1], 0.0))
    }
    pub(crate) unsafe fn transform_point_to_child(&self, point: &mut [f32; 2], child: &View) -> Result<(), CallbackFailure> {
        let scroll = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll;
        let bounds = child.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds;
        point[0] += scroll[0].wrapping_sub(bounds[0]) as f32;
        point[1] += scroll[1].wrapping_sub(bounds[1]) as f32;
        if !child.has_identity_matrix()? {
            child.get_inverse_matrix()?.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .map_points(std::slice::from_mut(point));
        }
        Ok(())
    }
    #[inline(always)]
    unsafe fn dispatch_transformed_touch<O: ViewObject + ?Sized>(&self, receiver: &O, event: &MotionEvent,
        cancel: bool, child: Option<&ViewReference>, desired: i32) -> Result<bool, CallbackFailure> {
        self.dispatch_transformed_touch_shared(receiver.as_view_object(), event, cancel, child, desired)
    }
    #[inline(never)]
    unsafe fn dispatch_transformed_touch_shared(&self, receiver: &dyn ViewObject, event: &MotionEvent,
        cancel: bool, child: Option<&ViewReference>, desired: i32) -> Result<bool, CallbackFailure> {
        let dispatch = |event: &MotionEvent| match child {
            None => self.view.dispatch_touch_event_super(receiver, event),
            Some(child) => child.allocation()?.dispatch_touch_event(event),
        };
        let action = event.action();
        if cancel || action == 3 {
            event.set_action(3);
            let handled = dispatch(event)?;
            event.set_action(action);
            return Ok(handled);
        }
        let old_bits = event.pointer_id_bits();
        let new_bits = old_bits & desired;
        if new_bits == 0 { return Ok(false); }
        if new_bits == old_bits && match child { None => true, Some(child) => child.view().has_identity_matrix()? } {
            return match child {
                None => dispatch(event),
                Some(child) => {
                    let offset = self.touch_offset(child.view());
                    event.offset_location(offset[0], offset[1]);
                    let handled = dispatch(event)?;
                    event.offset_location(-offset[0], -offset[1]);
                    Ok(handled)
                },
            };
        }
        let transformed = if new_bits == old_bits { event.copy_event() } else { event.split(new_bits)? };
        if let Some(child) = child {
            let offset = self.touch_offset(child.view());
            transformed.offset_location(offset[0], offset[1]);
            if !child.view().has_identity_matrix()? {
                let mut values = [0.0; 9];
                child.view().get_inverse_matrix()?.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_values(&mut values);
                transformed.transform(&values);
            }
        }
        let handled = dispatch(&transformed)?;
        transformed.recycle()?;
        Ok(handled)
    }
    pub(super) fn touch_offset(&self, child: &View) -> [f32; 2] {
        let scroll = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll;
        let bounds = child.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds;
        [scroll[0].wrapping_sub(bounds[0]) as f32, scroll[1].wrapping_sub(bounds[1]) as f32]
    }
    unsafe fn child_with_accessibility_focus(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let Some(root) = self.view.view_root()? else { return Ok(None); };
        let Some(host) = root.accessibility_focused_view()? else { return Ok(None); };
        self.direct_child_containing(host)
    }

    /// The direct child containing the given View, if it belongs to this group.
    pub(crate) fn direct_child_containing(&self, mut current: ViewReference) -> Result<Option<ViewReference>, CallbackFailure> {
        let mut parent = current.view().parent()?;
        while let Some(view) = parent.as_ref().and_then(|parent| parent.field_view()) {
            if Arc::ptr_eq(&view, &self.view) { return Ok(Some(current)); }
            current = view.reference()?;
            parent = current.view().parent()?;
        }
        Ok(None)
    }
    /// Original public interception body. The ordinary touchscreen path is false;
    /// mouse scrollbar hit testing stays with View's distinct unimplemented branch.
    /// # Safety
    /// Same original UI owner/event.
    pub unsafe fn on_intercept_touch_event_super(&self, event: &MotionEvent) -> Result<bool, CallbackFailure> {
        if event.source() & 0x2002 == 0x2002 && event.action() == 0 && event.button_state() & 1 != 0 {
            return Err(construction::unpaired("ViewGroup.onInterceptTouchEvent mouse scrollbar thumb"));
        }
        Ok(false)
    }
    /// Original flag store and ancestor notification, short-circuiting unchanged state.
    /// # Safety
    /// Same UI hierarchy and actual parent/APP callback sources until RETURN.
    pub unsafe fn request_disallow_intercept_super(&self, disallow: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if disallow == (fields.flags & 0x80000 != 0) { return Ok(()); }
            if disallow { fields.flags |= 0x80000; } else { fields.flags &= !0x80000; }
        }
        if let Some(parent) = self.view.parent()? { parent.request_disallow_intercept_touch_event(disallow)?; }
        Ok(())
    }
    /// Original ViewGroup dispatch including live target mutation and child-array identity.
    /// # Safety
    /// Same hierarchy owner/event; no native storage lock spans a child callback.
    #[inline(always)]
    pub unsafe fn dispatch_touch_event_super<O: ViewObject + ?Sized>(&self, receiver: &O, event: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        self.dispatch_touch_event_super_shared(receiver.as_view_object(), event)
    }
    #[inline(never)]
    unsafe fn dispatch_touch_event_super_shared(&self, receiver: &dyn ViewObject, event: &MotionEvent)
        -> Result<bool, CallbackFailure> {
        if crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier::is_instrumentation_enabled()? {
            return Err(construction::unpaired("ViewGroup touch consistency verifier"));
        }
        if event.is_target_accessibility_focus() && self.view.is_accessibility_focused_view_or_host()? {
            event.set_target_accessibility_focus(false);
        }
        let mut handled = false;
        if !receiver.on_filter_touch_event_for_security(event)? { return Ok(handled); }
        let action = event.action(); let masked = action & 0xff;
        if masked == 0 { self.cancel_and_clear_touch_targets(receiver, Some(event))?; self.reset_touch_state()?; }
        let intercepted = if masked == 0 || self.first_target().is_some() {
            if !self.boolean_flag(0x80000) {
                let intercepted = receiver.on_intercept_touch_event(event)?;
                event.set_action(action);
                intercepted
            } else { false }
        } else { true };
        if intercepted || self.first_target().is_some() { event.set_target_accessibility_focus(false); }
        let canceled = reset_cancel(&self.view) || masked == 3;
        let split = self.boolean_flag(0x200000) && event.source() != 0x2002;
        let mut new_target: Option<Arc<TouchTarget>> = None;
        let mut already_dispatched = false;
        if !canceled && !intercepted {
            let mut accessibility_child = if event.is_target_accessibility_focus() { self.child_with_accessibility_focus()? } else { None };
            if masked == 0 || (split && masked == 5) || masked == 7 {
                let index = event.action_index();
                let bits = if split { 1i32.wrapping_shl(event.point(index)?.id as u32) } else { -1 };
                self.remove_pointers_from_touch_targets(bits)?;
                let count = self.child_count();
                if count != 0 {
                    let x = event.x_dispatch_location(index)?; let y = event.y_dispatch_location(index)?;
                    let parent = self.view.reference()?;
                    let ordered = parent.with_read(|read| self.build_ordered_child_list(read))?;
                    let custom = ordered.is_none() && self.boolean_flag(0x400);
                    let (children, _) = parent.with_read(|read| self.rooted_child_array_in_read(Some(read.receiver)))?;
                    let mut position = count as i32 - 1;
                    while position >= 0 {
                        let child_index = self.get_and_verify_preordered_index(count, position as usize, custom)?;
                        let child = match &ordered {
                            Some(ordered) => Some(ordered.child(child_index)?),
                            None => children.with_optional_child_in_read(child_index, |_child, source|
                                Ok(source.and_then(|source| source.full.clone())))?,
                        };
                        if let Some(focused) = &accessibility_child {
                            if !child.as_ref().map_or(false, |child| same_child(child, focused)) { position -= 1; continue; }
                            accessibility_child = None; position = count as i32;
                        }
                        let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if !child.allocation()?.can_receive_pointer_events()? || !self.transformed_touch_point(x, y, child.view())? {
                            event.set_target_accessibility_focus(false); position -= 1; continue;
                        }
                        new_target = self.touch_target(&child);
                        if let Some(target) = &new_target { target.add_bits(bits); break; }
                        reset_cancel(child.view());
                        if self.dispatch_transformed_touch(receiver, event, false, Some(&child), bits)? {
                            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_touch_down_time = event.down_time();
                            if ordered.is_some() {
                                // Preserve AOSP's children[childIndex] expression,
                                // not the selected entry of the sorted list.
                                for original in 0..count {
                                    let left_slot = { children.array().lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .get(child_index).cloned() }.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
                                    let left = left_slot.map(|child| child.inherited_view());
                                    let current_array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).children.clone();
                                    let slot = { current_array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                        .get(original).cloned() }.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
                                    let right = slot.map(|child| child.inherited_view());
                                    let same = match (&left, &right) { (None, None) => true, (Some(a), Some(b)) => Arc::ptr_eq(a, b), _ => false };
                                    if same { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_touch_down_index = original as i32; break; }
                                }
                            } else { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_touch_down_index = child_index as i32; }
                            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_touch_down_point = [x, y];
                            new_target = Some(self.add_touch_target(child, bits)); already_dispatched = true; break;
                        }
                        event.set_target_accessibility_focus(false);
                        position -= 1;
                    }
                    if let Some(ordered) = ordered { ordered.clear(); }
                }
                if new_target.is_none() {
                    if let Some(mut last) = self.first_target() {
                        while let Some(next) = last.next() { last = next; }
                        last.add_bits(bits); new_target = Some(last);
                    }
                }
            }
        }
        if self.first_target().is_none() { handled = self.dispatch_transformed_touch(receiver, event, canceled, None, -1)?; }
        else {
            let mut previous: Option<Arc<TouchTarget>> = None;
            let mut target = self.first_target();
            while let Some(current) = target {
                let next = current.next();
                if already_dispatched && new_target.as_ref().map_or(false, |new| Arc::ptr_eq(new, &current)) { handled = true; }
                else {
                    let child = current.child().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let cancel_child = reset_cancel(child.view()) || intercepted;
                    if self.dispatch_transformed_touch(receiver, event, cancel_child, current.child().as_ref(), current.bits())? { handled = true; }
                    if cancel_child {
                        match &previous { Some(previous) => previous.set_next(next.clone()), None => self.set_first_target(next.clone()) }
                        current.recycle()?; target = next; continue;
                    }
                }
                previous = Some(current); target = next;
            }
        }
        if canceled || masked == 1 || masked == 7 { self.reset_touch_state()?; }
        else if split && masked == 6 { self.remove_pointers_from_touch_targets(1i32.wrapping_shl(event.point(event.action_index())?.id as u32))?; }
        Ok(handled)
    }
}
