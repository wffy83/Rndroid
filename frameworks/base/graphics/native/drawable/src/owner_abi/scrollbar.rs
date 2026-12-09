// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ScrollBarDrawable operations on the standard Drawable allocation.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{borrow_instance, DrawableBorrow, DrawableChild, Instance};
use super::super::{model::DrawableKind, Rect};
use native_handler_runtime::CallbackFailure;
use crate::native_render_node::canvas::DrawingCanvas;
use std::sync::Arc;

pub(crate) fn scrollbar_thumb_geometry(size: i32, thickness: i32, extent: i32, range: i32,
    position: i32) -> (i32, i32) {
    let length = thickness.wrapping_mul(2).max(native_core_oj::native_java_math::round_float(
        size as f32 * extent as f32 / range as f32));
    let remaining = size.wrapping_sub(length);
    let offset = native_core_oj::native_java_math::round_float(
        remaining as f32 * position as f32 / range.wrapping_sub(extent) as f32).min(remaining);
    (length, offset)
}

fn slot(vertical: bool, thumb: bool) -> usize {
    (if vertical { 0 } else { 2 }) + usize::from(thumb)
}
fn borrowed(child: &Arc<Instance>) -> DrawableBorrow<'_> {
    // SAFETY: the actual same child Arc remains borrowed throughout the operation.
    unsafe { borrow_instance(Arc::as_ptr(child).cast()) }
}

impl DrawableBorrow<'_> {
    pub(super) fn is_scrollbar(&self) -> bool {
        matches!(self.instance().lock().unwrap().constant.kind, DrawableKind::ScrollBar)
    }
    fn require_scrollbar(&self) -> Result<(), CallbackFailure> {
        if self.is_scrollbar() { Ok(()) } else {
            Err(super::property_failure(super::super::DrawableError::Invalid(
                "ScrollBarDrawable operation requires the same ScrollBarDrawable allocation".to_owned())))
        }
    }
    fn scrollbar_child(&self, index: usize) -> Option<Arc<Instance>> {
        self.instance().lock().unwrap().scrollbar.as_ref().unwrap().children[index].clone()
    }
    // Each virtual operation holds its actual old child, the same parent allocation,
    // and the child's original declaring/code carrier through error RETURN as well.
    fn scrollbar_call<R>(&self, child: &Arc<Instance>,
        operation: impl FnOnce(&DrawableBorrow<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        operation(&borrowed(child)).map_err(|error| {
            // SAFETY: same actual child/parent and their declaring-code leases survive error RETURN.
            error
        })
    }
    /// Updates the original signed range/offset/extent and orientation fields.
    pub fn scrollbar_set_parameters(&self, range: i32, offset: i32, extent: i32, vertical: bool)
        -> Result<(), CallbackFailure> {
        self.require_scrollbar()?;
        let mut instance = self.instance().lock().unwrap();
        let state = instance.scrollbar.as_mut().unwrap();
        if state.vertical != vertical { state.bounds_changed = true; }
        state.vertical = vertical;
        if state.range != range || state.offset != offset || state.extent != extent {
            state.range = range; state.offset = offset; state.extent = extent;
            state.range_changed = true;
        }
        Ok(())
    }
    /// Replaces the nullable track after clearing the old callback and propagating state.
    pub fn scrollbar_set_track(&self, vertical: bool, child: Option<&DrawableBorrow<'_>>)
        -> Result<(), CallbackFailure> {
        self.scrollbar_set_child(slot(vertical, false), child)
    }
    /// Replaces the nullable thumb with the original callback/state/alpha/filter order.
    pub fn scrollbar_set_thumb(&self, vertical: bool, child: Option<&DrawableBorrow<'_>>)
        -> Result<(), CallbackFailure> {
        self.scrollbar_set_child(slot(vertical, true), child)
    }
    fn scrollbar_set_child(&self, index: usize, child: Option<&DrawableBorrow<'_>>)
        -> Result<(), CallbackFailure> {
        self.require_scrollbar()?;
        let parent = self.retained_object();
        let old = self.scrollbar_child(index);
        if let Some(old) = &old { old.lock().unwrap().clear_parent_callback(); }
        let new = child.map(DrawableBorrow::retained_object);
        let result: Result<(), CallbackFailure> = (|| {
            if let Some(new) = &new {
                let mutated = self.instance().lock().unwrap().scrollbar.as_ref().unwrap().mutated;
                if mutated { self.scrollbar_call(new, |child| child.mutate().map(|_| ()))?; }
                let state = self.state();
                self.scrollbar_call(new, |child| child.set_state(state.clone())).map_err(|error| {
                    // SAFETY: preserve the same array read before a reentrant child callback.
                    error
                })?;
                new.lock().unwrap().set_parent_callback(&parent);
                let alpha = { let instance = self.instance().lock().unwrap();
                    let state = instance.scrollbar.as_ref().unwrap();
                    if state.has_alpha { Some(state.alpha) } else { None } };
                if let Some(alpha) = alpha { self.scrollbar_call(new, |child| child.set_alpha(alpha))?; }
                let filter = { let instance = self.instance().lock().unwrap();
                    let state = instance.scrollbar.as_ref().unwrap();
                    if state.has_filter { Some(state.filter.clone()) } else { None } };
                if let Some(filter) = filter {
                    self.scrollbar_call(new, |child| child.set_filter_virtual(filter.as_deref()))
                        .map_err(|error| {
                            // SAFETY: this is the actual filter read before the failed child call.
                            error
                        })?;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            // SAFETY: preserve the same old/new targets and parent through failed propagation RETURN.
            return Err(error);
        }
        // Retire a reentrantly replaced slot only after ending the field guard.
        let retired = std::mem::replace(
            &mut self.instance().lock().unwrap().scrollbar.as_mut().unwrap().children[index], new);
        drop(retired);
        Ok(())
    }
    /// Returns the same nullable track allocation without cloning Drawable state.
    pub fn scrollbar_track(&self, vertical: bool) -> Result<Option<DrawableChild>, CallbackFailure> {
        self.require_scrollbar()?;
        Ok(self.scrollbar_child(slot(vertical, false)).map(|object|
            DrawableChild { object, thread: std::marker::PhantomData }))
    }
    /// Returns the same nullable thumb allocation.
    pub fn scrollbar_thumb(&self, vertical: bool) -> Result<Option<DrawableChild>, CallbackFailure> {
        self.require_scrollbar()?;
        Ok(self.scrollbar_child(slot(vertical, true)).map(|object|
            DrawableChild { object, thread: std::marker::PhantomData }))
    }
    /// Sets the original orientation-specific always-draw-track flag.
    pub fn scrollbar_set_always_draw_track(&self, vertical: bool, always: bool)
        -> Result<(), CallbackFailure> {
        self.require_scrollbar()?;
        self.instance().lock().unwrap().scrollbar.as_mut().unwrap().always_track[usize::from(vertical)] = always;
        Ok(())
    }
    /// Reads the original orientation-specific always-draw-track flag.
    pub fn scrollbar_always_draw_track(&self, vertical: bool) -> Result<bool, CallbackFailure> {
        self.require_scrollbar()?;
        Ok(self.instance().lock().unwrap().scrollbar.as_ref().unwrap().always_track[usize::from(vertical)])
    }
    /// Reads track thickness first, falling back to the thumb only when the track is null.
    pub fn scrollbar_size(&self, vertical: bool) -> Result<i32, CallbackFailure> {
        self.require_scrollbar()?;
        let child = self.scrollbar_child(slot(vertical, false))
            .or_else(|| self.scrollbar_child(slot(vertical, true)));
        match child { Some(child) => self.scrollbar_call(&child, |child|
            if vertical { child.intrinsic_width() } else { child.intrinsic_height() }), None => Ok(0) }
    }
    /// Returns this ScrollBarDrawable's full signed alpha, without Paint clamping.
    pub fn scrollbar_alpha(&self) -> Result<i32, CallbackFailure> {
        self.require_scrollbar()?;
        Ok(self.instance().lock().unwrap().scrollbar.as_ref().unwrap().alpha)
    }
    pub(super) fn scrollbar_set_alpha(&self, alpha: i32) -> Result<(), CallbackFailure> {
        { let mut instance = self.instance().lock().unwrap();
            let state = instance.scrollbar.as_mut().unwrap(); state.alpha = alpha; state.has_alpha = true; }
        for index in 0..4 { if let Some(child) = self.scrollbar_child(index) {
            self.scrollbar_call(&child, |child| child.set_alpha(alpha))?;
        }}
        Ok(())
    }
    pub(super) fn scrollbar_set_filter(&self, filter: Option<&native_application_abi::SharedReference>)
        -> Result<(), CallbackFailure> {
        // Foreign Reference retain/release remains outside the Drawable field guard.
        let filter = filter.cloned().map(Arc::new);
        let retired = { let mut instance = self.instance().lock().unwrap();
            let state = instance.scrollbar.as_mut().unwrap();
            let retired = std::mem::replace(&mut state.filter, filter.clone());
            state.has_filter = true;
            retired };
        drop(retired);
        for index in 0..4 { if let Some(child) = self.scrollbar_child(index) {
            self.scrollbar_call(&child, |child| child.set_filter_virtual(filter.as_deref())).map_err(|error| {
                // SAFETY: retain the same argument even if reentry replaced the resident filter.
                error
            })?;
        }}
        Ok(())
    }
    pub(super) fn scrollbar_filter(&self) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        let filter = self.instance().lock().unwrap().scrollbar.as_ref().unwrap().filter.clone();
        Ok(filter.map(|filter| filter.as_reference().clone()))
    }
    pub(super) fn scrollbar_stateful(&self) -> Result<bool, CallbackFailure> {
        for index in 0..4 { if let Some(child) = self.scrollbar_child(index) {
            if self.scrollbar_call(&child, |child| child.is_stateful())? { return Ok(true); }
        }}
        Ok(false)
    }
    pub(super) fn scrollbar_set_state(&self, state: Option<crate::native_state_set::DrawableState>)
        -> Result<bool, CallbackFailure> {
        let previous = { let mut instance = self.instance().lock().unwrap();
            if instance.has_state(state.as_ref()) { return Ok(false); }
            std::mem::replace(&mut instance.state, state.clone()) };
        drop(previous);
        let mut changed = false;
        for index in 0..4 { if let Some(child) = self.scrollbar_child(index) {
            changed |= self.scrollbar_call(&child, |child| child.set_state(state.clone())).map_err(|error| {
                // SAFETY: the same input array is retained, including reentrant field replacement.
                error
            })?;
        }}
        Ok(changed)
    }
    pub(super) fn scrollbar_mutate(&self) -> Result<(), CallbackFailure> {
        if !self.instance().lock().unwrap().scrollbar.as_ref().unwrap().mutated {
            for index in 0..4 { if let Some(child) = self.scrollbar_child(index) {
                self.scrollbar_call(&child, |child| child.mutate().map(|_| ()))?;
            }}
            self.instance().lock().unwrap().scrollbar.as_mut().unwrap().mutated = true;
        }
        Ok(())
    }
    /// Original ScrollBarDrawable diagnostic text, including its signed parameters.
    pub fn scrollbar_description(&self) -> Result<String, CallbackFailure> {
        self.require_scrollbar()?;
        let instance = self.instance().lock().unwrap(); let state = instance.scrollbar.as_ref().unwrap();
        Ok(format!("ScrollBarDrawable: range={} offset={} extent={} {}", state.range, state.offset,
            state.extent, if state.vertical { "V" } else { "H" }))
    }
    // SAFETY: the original caller retains the same live Canvas/Drawable pair throughout draw.
    pub(super) unsafe fn scrollbar_draw(&self, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        let (vertical, extent, range, always) = { let instance = self.instance().lock().unwrap();
            let state = instance.scrollbar.as_ref().unwrap();
            (state.vertical, state.extent, state.range, state.always_track[usize::from(state.vertical)]) };
        let draw_thumb = extent > 0 && range > extent;
        let draw_track = draw_thumb || always;
        let bounds = self.bounds()?;
        if canvas.quick_reject(bounds.left as f32, bounds.top as f32, bounds.right as f32, bounds.bottom as f32) {
            return Ok(());
        }
        if draw_track { if let Some(track) = self.scrollbar_child(slot(vertical, false)) {
            let changed = self.instance().lock().unwrap().scrollbar.as_ref().unwrap().bounds_changed;
            if changed { self.scrollbar_call(&track, |child| child.set_bounds(bounds))?; }
            self.scrollbar_call(&track, |child| child.draw(canvas))?;
        }}
        if draw_thumb {
            // getBounds is the original mutable Rect: observe track callback mutations.
            let bounds = self.bounds()?;
            let size = if vertical { bounds.height() } else { bounds.width() };
            let thickness = if vertical { bounds.width() } else { bounds.height() };
            let position = self.instance().lock().unwrap().scrollbar.as_ref().unwrap().offset;
            let (length, offset) = scrollbar_thumb_geometry(size, thickness, extent, range, position);
            let changed = { let instance = self.instance().lock().unwrap();
                let state = instance.scrollbar.as_ref().unwrap(); state.range_changed || state.bounds_changed };
            if let Some(thumb) = self.scrollbar_child(slot(vertical, true)) {
                if changed {
                    let bounds = if vertical { Rect { left: bounds.left, top: bounds.top.wrapping_add(offset),
                        right: bounds.right, bottom: bounds.top.wrapping_add(offset).wrapping_add(length) } }
                    else { Rect { left: bounds.left.wrapping_add(offset), top: bounds.top,
                        right: bounds.left.wrapping_add(offset).wrapping_add(length), bottom: bounds.bottom } };
                    self.scrollbar_call(&thumb, |child| child.set_bounds(bounds))?;
                }
                self.scrollbar_call(&thumb, |child| child.draw(canvas))?;
            }
        }
        Ok(())
    }
}
