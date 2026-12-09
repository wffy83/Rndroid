// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ScrollView.java
// Copyright (C) 2006 The Android Open Source Project

//! ScrollView's original OverScroller bridge and nested fling.
use super::ScrollView;
use crate::native_strictmode_runtime::NativeStrictMode;
use crate::native_view::ViewObject;
use native_handler_runtime::CallbackFailure;
use std::sync::PoisonError;

const FLING_DESTRETCH_FACTOR: f32 = 4.0;
const ANIMATED_SCROLL_GAP: i64 = 250;
const DEFAULT_SCROLL_DURATION: i32 = 250;

impl ScrollView {
    fn content_extent(&self) -> i32 {
        let view = self.frame.view();
        let [_, top, _, bottom] = view.padding();
        view.height().wrapping_sub(bottom).wrapping_sub(top)
    }

    pub(super) fn scroll_range(&self) -> Result<i32, CallbackFailure> {
        Ok(self.child()?.map_or(0, |child| {
            child
                .view()
                .height()
                .wrapping_sub(self.content_extent())
                .max(0)
        }))
    }

    pub(super) unsafe fn draw_scroll_edges(&self, canvas: &crate::native_view::DrawingCanvas<'_>)
        -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        if view.over_scroll_mode() == 2 { return Ok(()); }
        let scroll_y = view.scroll()[1];
        let clip_to_padding = self.frame.group().clip_to_padding();
        for (edge, bottom) in [(&self.top, false), (&self.bottom, true)] {
            if edge.is_finished() { continue; }
            let [left, top, right, bottom_padding] = if clip_to_padding { view.padding() } else { [0; 4] };
            let width = view.width().wrapping_sub(left).wrapping_sub(right);
            let height = view.height().wrapping_sub(top).wrapping_sub(bottom_padding);
            let (x, y) = if bottom {
                (width.wrapping_neg() as f32 + left as f32,
                 self.scroll_range()?.max(scroll_y).wrapping_add(height) as f32 + top as f32)
            } else {
                (left as f32, scroll_y.min(0) as f32 + top as f32)
            };
            let saved = canvas.save();
            canvas.translate(x, y);
            if bottom { canvas.rotate_pivot(180.0, width as f32, 0.0); }
            edge.set_size(width, height);
            let drawn = unsafe { edge.draw(Some(canvas)) }.and_then(|more| {
                if more { view.post_invalidate_on_animation()?; }
                Ok(())
            });
            drawn.and(canvas.restore_to_count(saved))?;
        }
        Ok(())
    }

    pub(super) unsafe fn animate_scroll_delta(
        &self,
        dx: i32,
        dy: i32,
    ) -> Result<(), CallbackFailure> {
        use crate::native_animation_utils::current_animation_time_millis;

        let Some(child) = self.child()? else {
            return Ok(());
        };
        let last = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_smooth_scroll;
        let view = self.frame.view();
        let [x, y] = view.scroll();
        if current_animation_time_millis().wrapping_sub(last) > ANIMATED_SCROLL_GAP {
            let max_y = child
                .view()
                .height()
                .wrapping_sub(self.content_extent())
                .max(0);
            let distance = y.wrapping_add(dy).clamp(0, max_y).wrapping_sub(y);
            self.scroller
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .start_scroll(x, y, 0, distance, DEFAULT_SCROLL_DURATION);
            view.post_invalidate_on_animation()?;
        } else {
            let aborted = {
                let mut scroller = self.scroller.lock().unwrap_or_else(PoisonError::into_inner);
                let running = !scroller.is_finished();
                if running {
                    scroller.abort_animation();
                }
                running
            };
            if aborted {
                self.finish_fling_span();
            }
            unsafe { self.scroll_to(x.wrapping_add(dx), y.wrapping_add(dy))? };
        }
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_smooth_scroll = current_animation_time_millis();
        Ok(())
    }

    pub(super) unsafe fn scroll_wheel(
        &self,
        event: &crate::native_motion_event::MotionEvent,
    ) -> Result<bool, CallbackFailure> {
        let (delta, mouse) =
            crate::native_view::vertical_scroll_pixels(event, self.vertical_scroll_factor)?;
        if delta == 0 {
            return Ok(false);
        }
        let view = self.frame.view();
        let range = self.scroll_range()?;
        let old = view.scroll()[1];
        let requested = old.wrapping_sub(delta);
        let y = requested.clamp(0, range);
        let mode = view.over_scroll_mode();
        let absorbed = !mouse && y != requested && (mode == 0 || (mode == 1 && range > 0));
        if absorbed {
            let (edge, distance) = if requested < 0 {
                (&self.top, -(requested as f32))
            } else {
                (&self.bottom, requested.wrapping_sub(range) as f32)
            };
            edge.on_pull_distance(distance / view.height() as f32, 0.5);
            edge.on_release();
            view.invalidate()?;
        }
        if y != old {
            unsafe { view.scroll_to(view.scroll()[0], y)? };
        }
        Ok(y != old || absorbed)
    }

    pub(super) unsafe fn fling(&self, velocity: i32) -> Result<(), CallbackFailure> {
        let Some(child) = self.child()? else {
            return Ok(());
        };
        let height = self.content_extent();
        let range = child.view().height().wrapping_sub(height).max(0);
        let view = self.frame.view();
        let [x, y] = view.scroll();
        self.scroller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fling(x, y, 0, velocity, 0, 0, 0, range, 0, height / 2)?;
        let needs_span = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fling_span
            .is_none();
        if needs_span {
            let span = NativeStrictMode::enter_critical_span(Some("ScrollView-fling"))
                .map_err(CallbackFailure::new)?;
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .fling_span = Some(span);
        }
        view.post_invalidate_on_animation()
    }

    pub(super) unsafe fn fling_with_nested_dispatch(
        &self,
        velocity: i32,
    ) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        let y = view.scroll()[1];
        let can_fling = (y > 0 || velocity > 0) && (y < self.scroll_range()? || velocity < 0);
        let speed = [0.0, velocity as f32];
        if unsafe { view.dispatch_nested_pre_fling(speed)? } {
            return Ok(());
        }
        let consumed = unsafe { view.dispatch_nested_fling(speed, can_fling)? };
        if can_fling {
            return unsafe { self.fling(velocity) };
        }
        if consumed {
            return Ok(());
        }

        let (edge, speed) = if !self.top.is_finished() {
            (&self.top, velocity.wrapping_neg())
        } else if !self.bottom.is_finished() {
            (&self.bottom, velocity)
        } else {
            return Ok(());
        };
        let absorb = if speed > 0 {
            true
        } else {
            let distance = edge.distance() * view.height() as f32;
            let fling_distance = self.scroller.lock().unwrap_or_else(PoisonError::into_inner)
                .spline_fling_distance(speed.wrapping_neg()) as f32;
            fling_distance < distance
        };
        if absorb {
            edge.on_absorb(speed);
            Ok(())
        } else {
            unsafe { self.fling(velocity) }
        }
    }

    pub(super) unsafe fn compute_fling(&self) -> Result<(), CallbackFailure> {
        let step = {
            let mut scroller = self.scroller.lock().unwrap_or_else(PoisonError::into_inner);
            scroller
                .compute_scroll_offset()?
                .then(|| scroller.current())
        };
        let Some([x, y]) = step else {
            self.finish_fling_span();
            return Ok(());
        };
        let view = self.frame.view();
        let old = view.scroll();
        let delta_y = self.consume_fling_in_stretch(y.wrapping_sub(old[1]));
        if x != old[0] || delta_y != 0 {
            let range = self.scroll_range()?;
            let mode = view.over_scroll_mode();
            let can_overscroll = mode == 0 || (mode == 1 && range > 0);
            unsafe {
                self.over_scroll_vertically(
                    old[1].wrapping_add(delta_y),
                    range,
                    self.overfling_distance,
                )?;
                view.on_scroll_changed(view.scroll(), old)?;
            }
            if can_overscroll && delta_y != 0 {
                let edge = if y < 0 && old[1] >= 0 {
                    Some(&self.top)
                } else if y > range && old[1] <= range {
                    Some(&self.bottom)
                } else {
                    None
                };
                if let Some(edge) = edge {
                    let speed = self.scroller.lock().unwrap_or_else(PoisonError::into_inner).current_velocity();
                    edge.on_absorb(speed as i32);
                }
            }
        }
        if !unsafe { view.awaken_scroll_bars()? } {
            view.post_invalidate_on_animation()?;
        }
        Ok(())
    }

    pub(super) fn finish_fling_span(&self) {
        let span = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fling_span
            .take();
        if let Some(span) = span {
            span.finish();
        }
    }

    pub(super) unsafe fn over_scroll_vertically(
        &self,
        requested: i32,
        range: i32,
        distance: i32,
    ) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        let mode = view.over_scroll_mode();
        let content_scrolls = unsafe {
            self.compute_vertical_scroll_range()? > self.compute_vertical_scroll_extent()?
        };
        let over = if mode == 0 || (mode == 1 && content_scrolls) {
            distance
        } else {
            0
        };
        let bottom = range.wrapping_add(over);
        let top = over.wrapping_neg();
        // View.overScrollBy checks the bottom bound before the top bound.
        let y = if requested > bottom {
            bottom
        } else {
            requested.max(top)
        };
        let animating = !self
            .scroller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_finished();
        if animating {
            unsafe { view.set_animated_scroll([0, y])? };
            if requested != y {
                // onScrollChanged can move the View again before springBack.
                let [x, y] = view.scroll();
                let range = self.scroll_range()?;
                self.scroller
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .spring_back(x, y, 0, 0, 0, range);
            }
        } else {
            unsafe { view.scroll_to(0, y)? };
        }
        unsafe { view.awaken_scroll_bars()? };
        Ok(())
    }

    fn consume_fling_in_stretch(&self, delta: i32) -> i32 {
        let (edge, sign) = if delta > 0 && self.top.distance() != 0.0 {
            (&self.top, -1.0)
        } else if delta < 0 && self.bottom.distance() != 0.0 {
            (&self.bottom, 1.0)
        } else {
            return delta;
        };
        let height = self.frame.view().height() as f32;
        let distance = sign * delta as f32 * FLING_DESTRETCH_FACTOR / height;
        let consumed = crate::native_java_math::round_float(
            sign * height / FLING_DESTRETCH_FACTOR * edge.on_pull_distance(distance, 0.5),
        );
        edge.on_release();
        if consumed != delta {
            edge.finish();
        }
        delta.wrapping_sub(consumed)
    }
}
