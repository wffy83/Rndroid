// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/graphics/java/android/graphics/drawable/TransitionDrawable.java
//   Copyright (C) 2008 The Android Open Source Project

//! TransitionDrawable operations on the same live LayerDrawable and its children.
use super::*;
use super::super::model::{layer::LayerState, transition::Transition};
use crate::native_render_node::canvas::DrawingCanvas;
use native_handler_runtime::{uptime_millis, CallbackFailure};

impl DrawableBorrow<'_> {
    pub(crate) fn is_transition_drawable(&self) -> bool {
        self.instance().lock().unwrap().transition.is_some()
    }

    /// DrawableContainer.getCurrent selects one live child. Other Drawables return themselves.
    pub(crate) fn with_current_transition(
        &self, apply: impl FnOnce(&DrawableBorrow<'_>) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let container = self.instance().lock().unwrap().container_local.clone();
        if let Some(container) = container {
            let current = container.lock().unwrap().current.clone();
            if let Some(current) = current {
                // The current-child lease covers invalidation through the Container to the View.
                let current = DrawableChild { object: current, thread: std::marker::PhantomData };
                let child = current.borrowed();
                if child.is_transition_drawable() { return apply(&child); }
            }
        } else if self.is_transition_drawable() {
            return apply(self);
        }
        Ok(())
    }

    fn update_transition(
        &self, update: impl FnOnce(&mut Transition) -> bool,
    ) -> Result<(), CallbackFailure> {
        let invalidate = {
            let mut instance = self.instance().lock().unwrap();
            let transition = instance.transition.as_deref_mut()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            update(transition)
        };
        if invalidate { self.invalidate_transition()?; }
        Ok(())
    }

    pub(crate) fn start_transition(&self, duration: i32) -> Result<(), CallbackFailure> {
        self.update_transition(|transition| { transition.start(duration); true })
    }

    pub(crate) fn reset_transition(&self) -> Result<(), CallbackFailure> {
        self.update_transition(|transition| { transition.reset(); true })
    }

    pub(crate) fn reverse_transition(&self, duration: i32) -> Result<(), CallbackFailure> {
        self.update_transition(|transition| transition.reverse(duration, uptime_millis() as i64))
    }

    // Platform-local Android operation. Its consumer outside this widget chain is QSDetailClipper.
    #[allow(dead_code)]
    pub(crate) fn show_second_transition_layer(&self) -> Result<(), CallbackFailure> {
        self.update_transition(|transition| { transition.show_second_layer(); true })
    }

    pub(crate) fn set_cross_fade_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.update_transition(|transition| { transition.cross_fade = enabled; false })
    }

    pub(crate) fn is_cross_fade_enabled(&self) -> Result<bool, CallbackFailure> {
        self.instance().lock().unwrap().transition.as_deref().map(|transition| transition.cross_fade)
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }

    fn invalidate_transition(&self) -> Result<(), CallbackFailure> {
        let callback = self.instance().lock().unwrap().background_callback();
        if let Some(callback) = callback {
            unsafe { callback.invalidate(self.handle.cast())?; }
        }
        Ok(())
    }

    pub(super) unsafe fn draw_transition(
        &self, state: &Arc<Mutex<LayerState>>, canvas: &DrawingCanvas<'_>,
    ) -> Result<(), CallbackFailure> {
        let frame = self.instance().lock().unwrap().transition.as_deref_mut()
            .expect("TransitionDrawable instance for TransitionState").frame(uptime_millis() as i64);
        let layer = |index: usize| {
            let state = state.lock().unwrap();
            let layer = state.children.get(index).ok_or_else(|| {
                if frame.inflated_layers {
                    native_throwable_sdk::null_pointer_failure()
                } else {
                    native_throwable_sdk::array_index_out_of_bounds(index as i32)
                }
            })?;
            let object = layer.drawable.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok::<_, CallbackFailure>(DrawableChild { object, thread: std::marker::PhantomData })
        };
        if frame.done {
            if !frame.cross_fade || frame.alpha == 0 {
                let first = layer(0)?;
                unsafe { first.borrowed().draw(canvas)?; }
            }
            if frame.alpha == 255 {
                let second = layer(1)?;
                unsafe { second.borrowed().draw(canvas)?; }
            }
            return Ok(());
        }
        let first = layer(0)?;
        let first = first.borrowed();
        if frame.cross_fade { first.set_alpha(255_i32.wrapping_sub(frame.alpha))?; }
        unsafe { first.draw(canvas)?; }
        if frame.cross_fade { first.set_alpha(255)?; }
        if frame.alpha > 0 {
            let second = layer(1)?;
            let second = second.borrowed();
            second.set_alpha(frame.alpha)?;
            unsafe { second.draw(canvas)?; }
            second.set_alpha(255)?;
        }
        self.invalidate_transition()
    }
}
