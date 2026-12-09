// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Generic pointer and rotary events routed through the original hierarchy.
use super::{View, ViewGroup, ViewReference};
use crate::{native_input_event::InputEvent, native_motion_event::MotionEvent};
use native_handler_runtime::CallbackFailure;
use std::sync::PoisonError;

pub(crate) const ACTION_SCROLL: i32 = 8;
pub(crate) const ACTION_BUTTON_PRESS: i32 = 11;
pub(crate) const ACTION_BUTTON_RELEASE: i32 = 12;
pub(crate) const BUTTON_SECONDARY: i32 = 2;
pub(crate) const BUTTON_STYLUS_PRIMARY: i32 = 32;
pub(crate) const SOURCE_CLASS_POINTER: i32 = 2;
const SOURCE_ROTARY_ENCODER: i32 = 0x0040_0000;
pub(super) const SOURCE_MOUSE: i32 = 0x2002;
const AXIS_VSCROLL: i32 = 9;
const AXIS_SCROLL: i32 = 26;
const PFLAG_HAS_BOUNDS: i32 = 0x10;

/// Returns the original rounded vertical distance and mouse-source predicate.
pub(crate) fn vertical_scroll_pixels(
    event: &MotionEvent,
    factor: f32,
) -> Result<(i32, bool), CallbackFailure> {
    let source = event.source();
    let axis = if source & SOURCE_CLASS_POINTER != 0 {
        AXIS_VSCROLL
    } else if source & SOURCE_ROTARY_ENCODER != 0 {
        AXIS_SCROLL
    } else {
        return Ok((0, false));
    };
    let distance = event.axis_value(axis, 0)? * factor;
    Ok((
        (f64::from(distance) + 0.5).floor() as i32,
        source & SOURCE_MOUSE == SOURCE_MOUSE,
    ))
}

impl ViewReference {
    /// # Safety
    /// The complete View hierarchy and original event remain live on their UI owner.
    pub(crate) unsafe fn dispatch_generic_motion(
        &self,
        event: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        let allocation = self.allocation()?;
        if let Some(group) = allocation.inherited_group() {
            if event.source() & SOURCE_CLASS_POINTER != 0 {
                if unsafe { group.dispatch_generic_pointer_to_child(self, event)? } {
                    return Ok(true);
                }
            } else if !(self.view().is_focused() && has_bounds(self.view())) {
                if let Some(child) = group.focused_child()? {
                    if has_bounds(child.view()) && unsafe { child.dispatch_generic_motion(event)? } {
                        return Ok(true);
                    }
                }
            }
        }
        unsafe { allocation.on_generic_motion_event(event) }
    }
}

fn has_bounds(view: &View) -> bool {
    view.fields
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .private_flags
        & PFLAG_HAS_BOUNDS
        != 0
}

impl ViewGroup {
    unsafe fn dispatch_generic_pointer_to_child(
        &self,
        source: &ViewReference,
        event: &MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        let count = self.child_count();
        if count == 0 {
            return Ok(false);
        }
        // This AOSP generic-pointer path uses XDispatchLocation for both hit coordinates.
        let location = event.x_dispatch_location(0)?;
        let ordered = source.with_read(|read| self.build_ordered_child_list(read))?;
        let custom = ordered.is_none() && self.boolean_flag(0x400);
        let (children, _) =
            source.with_read(|read| self.rooted_child_array_in_read(Some(read.receiver)))?;
        for index in (0..count).rev() {
            let child_index =
                unsafe { self.get_and_verify_preordered_index(count, index, custom)? };
            let child = match &ordered {
                Some(ordered) => ordered.child(child_index)?,
                None => children
                    .with_optional_child_in_read(child_index, |_, source| {
                        Ok(source.and_then(|source| source.full.clone()))
                    })?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            };
            if child.allocation()?.can_receive_pointer_events()?
                && unsafe { self.transformed_touch_point(location, location, child.view())? }
                && unsafe { self.dispatch_transformed_pointer(event, &child, |child, event| {
                    child.dispatch_generic_motion(event)
                })? }
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) unsafe fn dispatch_transformed_pointer(
        &self,
        event: &MotionEvent,
        child: &ViewReference,
        dispatch: impl FnOnce(&ViewReference, &MotionEvent) -> Result<bool, CallbackFailure>,
    ) -> Result<bool, CallbackFailure> {
        let [x, y] = self.touch_offset(child.view());
        if child.view().has_identity_matrix()? {
            event.offset_location(x, y);
            let result = dispatch(child, event);
            event.offset_location(-x, -y);
            return result;
        }
        let transformed = event.copy_event();
        transformed.offset_location(x, y);
        let mut matrix = [0.0; 9];
        child
            .view()
            .get_inverse_matrix()?
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_values(&mut matrix);
        transformed.transform(&matrix);
        let result = dispatch(child, &transformed);
        let recycle = transformed.recycle();
        result.and_then(|handled| recycle.map(|()| handled))
    }
}
