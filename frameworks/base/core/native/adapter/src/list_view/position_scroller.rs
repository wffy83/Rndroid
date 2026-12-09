// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView's position-based animation on the same View and FlingRunnable.

use super::{
    input::{InputAction, Kind},
    scroll_listener::IDLE,
    ListView, Result,
};
use crate::native_rect::Rect;
use std::{ptr, sync::Arc};

pub(super) const DURATION: i32 = 200;

#[derive(Clone, Copy)]
pub(super) enum PositionRequest {
    Visible {
        target: i32,
        bound: i32,
    },
    Offset {
        target: i32,
        offset: i32,
        duration: i32,
    },
}

#[derive(Clone, Copy)]
enum Direction {
    Up,
    Down,
    UpToBound,
    DownToBound,
    Offset(i32),
}

#[derive(Clone, Copy)]
struct Travel {
    direction: Direction,
    target: i32,
    bound: i32,
    duration: i32,
    last_seen: i32,
}

pub(super) struct PositionScroller {
    action: Arc<InputAction>,
    extra_scroll: i32,
    travel: Option<Travel>,
    generation: u64,
}

impl ListView {
    pub(super) unsafe fn smooth_scroll_by_offset(&self, offset: i32) -> Result<()> {
        let mut index = match offset.cmp(&0) {
            std::cmp::Ordering::Less => self.base.first_visible_position(),
            std::cmp::Ordering::Greater => self.base.last_visible_position(),
            std::cmp::Ordering::Equal => return Ok(()),
        };
        if index < 0 { return Ok(()); }
        let Some(child) = self.child(index.wrapping_sub(self.base.first_visible_position()))? else {
            return Ok(());
        };
        let view = child.view();
        let mut visible = Rect::default();
        if unsafe { view.global_visible_rect(Some(&mut visible), None)? } {
            let child_area = view.width().wrapping_mul(view.height());
            let visible_area = visible.width().wrapping_mul(visible.height());
            if (visible_area as f32) / (child_area as f32) < 0.75 {
                index = index.wrapping_sub(offset.signum());
            }
        }
        let target = index.wrapping_add(offset).min(self.base.count()).max(0);
        unsafe { self.smooth_scroll_to(PositionRequest::Visible { target, bound: -1 }) }
    }

    pub(super) unsafe fn smooth_scroll_to(&self, request: PositionRequest) -> Result<()> {
        self.ensure_position_scroller()?;
        self.stop_position_scroll()?;
        if self.base.state().data_changed {
            self.state().position_scroll_after_layout = Some(request);
            return Ok(());
        }
        let count = self.base.group().child_count() as i32;
        if count == 0 {
            return Ok(());
        }
        let first = self.base.first_visible_position();
        let last = first.wrapping_add(count - 1);
        let max_pos = self.base.count().saturating_sub(1).max(0);
        let travel = match request {
            PositionRequest::Visible { target, bound } => {
                let target = target.clamp(0, max_pos);
                if (first..=last).contains(&target) {
                    return unsafe { self.scroll_to_visible(target, bound) };
                }
                let (mut direction, mut travel, room, bounded) = if target < first {
                    (
                        Direction::Up,
                        first.wrapping_sub(target).wrapping_add(1),
                        last.wrapping_sub(bound),
                        Direction::UpToBound,
                    )
                } else {
                    (
                        Direction::Down,
                        target.wrapping_sub(last).wrapping_add(1),
                        bound.wrapping_sub(first),
                        Direction::DownToBound,
                    )
                };
                if bound != -1 {
                    if room < 1 {
                        return Ok(());
                    }
                    if room - 1 < travel {
                        travel = room - 1;
                        direction = bounded;
                    }
                }
                Travel {
                    direction,
                    target,
                    bound,
                    duration: if travel > 0 {
                        DURATION / travel
                    } else {
                        DURATION
                    },
                    last_seen: -1,
                }
            }
            PositionRequest::Offset {
                target,
                offset,
                duration,
            } => {
                let target = target.clamp(0, max_pos);
                let offset = offset.wrapping_add(self.base.view().padding()[1]);
                let travel = if target < first {
                    first.wrapping_sub(target)
                } else if target > last {
                    target.wrapping_sub(last)
                } else {
                    let top = self.child_bounds(target.wrapping_sub(first))?[1];
                    return unsafe {
                        self.smooth_scroll_by(top.wrapping_sub(offset), duration, true, false)
                    };
                };
                let screens = travel as f32 / count as f32;
                let duration = if screens < 1.0 {
                    duration
                } else {
                    (duration as f32 / screens) as i32
                };
                Travel {
                    direction: Direction::Offset(offset),
                    target,
                    bound: -1,
                    duration,
                    last_seen: -1,
                }
            }
        };
        let (generation, action) = {
            let mut state = self.state();
            let scroller = state.position_scroll.as_mut().expect("position scroller initialized");
            scroller.generation = scroller.generation.wrapping_add(1);
            scroller.travel = Some(travel);
            (scroller.generation, scroller.action.clone())
        };
        unsafe { self.post_position_frame(generation, action) }
    }

    fn ensure_position_scroller(&self) -> Result<()> {
        if self.state().position_scroll.is_some() {
            return Ok(());
        }
        let context = self.base.view().context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ids = crate::native_view::ConstructorResources::framework();
        let configuration = unsafe {
            crate::native_view_configuration::ViewConfiguration::get(
                context.as_ref(),
                &ids.configuration,
            )?
        };
        self.state().position_scroll.get_or_insert_with(|| Box::new(PositionScroller {
            action: InputAction::new(self.same.clone(), Kind::PositionScroll),
            extra_scroll: configuration.scaled_fading_edge_length(),
            travel: None,
            generation: 0,
        }));
        Ok(())
    }

    unsafe fn scroll_to_visible(&self, target: i32, bound: i32) -> Result<()> {
        let first = self.base.first_visible_position();
        let last = first.wrapping_add(self.base.group().child_count() as i32 - 1);
        let [_, padded_top, _, padding_bottom] = self.state().list_padding;
        let padded_bottom = self.base.view().height().wrapping_sub(padding_bottom);
        let [_, top, _, bottom] = self.child_bounds(target.wrapping_sub(first))?;
        let mut distance = 0;
        if bottom > padded_bottom {
            distance = bottom.wrapping_sub(padded_bottom);
        }
        if top < padded_top {
            distance = top.wrapping_sub(padded_top);
        }
        if distance == 0 {
            return Ok(());
        }
        if (first..=last).contains(&bound) {
            let [_, top, _, bottom] = self.child_bounds(bound.wrapping_sub(first))?;
            let absolute = distance.wrapping_abs();
            if distance < 0 && bottom.wrapping_add(absolute) > padded_bottom {
                distance = bottom.wrapping_sub(padded_bottom).max(0);
            } else if distance > 0 && top.wrapping_sub(absolute) < padded_top {
                distance = top.wrapping_sub(padded_top).min(0);
            }
        }
        unsafe { self.smooth_scroll_by(distance, DURATION, false, false) }
    }

    pub(super) fn stop_position_scroll(&self) -> Result<()> {
        let action = self.state().position_scroll.as_mut().and_then(|scroller| {
            scroller.travel.take().map(|_| scroller.action.clone())
        });
        if let Some(action) = action {
            self.base
                .view()
                .reference()?
                .remove_queued_action(action.as_ref())?;
        }
        Ok(())
    }

    pub(super) unsafe fn post_position_scroll_after_layout(&self) -> Result<()> {
        let request = self.state().position_scroll_after_layout;
        if let Some(request) = request {
            // The original deferred Runnable is distinct from the animation
            // callback removed by PositionScroller.stop().
            let action = InputAction::new(self.same.clone(), Kind::StartPositionScroll(request));
            unsafe { self.base.view().reference()?.post_queued_action(action, 0)?; }
            self.state().position_scroll_after_layout = None;
        }
        Ok(())
    }

    unsafe fn post_position_frame(&self, generation: u64, action: Arc<InputAction>) -> Result<()> {
        let posted = self
            .base
            .view()
            .reference()
            .and_then(|view| unsafe { view.post_queued_on_animation(action) });
        if posted.is_err() {
            let current = self.state().position_scroll.as_ref().is_some_and(|scroller| {
                scroller.generation == generation && scroller.travel.is_some()
            });
            if current {
                // Choreographer may have inserted the callback before its
                // frame request failed. Remove it before reusing the identity.
                let _ = self.stop_position_scroll();
            }
        }
        posted
    }

    fn retire_position_frame(&self, generation: u64) {
        if let Some(scroller) = self.state().position_scroll.as_mut()
            .filter(|scroller| scroller.generation == generation)
        {
            scroller.travel = None;
        }
    }

    pub(super) unsafe fn run_position_scroll(&self, action: &InputAction) -> Result<()> {
        let (generation, travel, extra_scroll) = {
            let state = self.state();
            let Some(scroller) = state
                .position_scroll
                .as_ref()
                .filter(|scroller| ptr::eq(scroller.action.as_ref(), action))
            else {
                return Ok(());
            };
            let Some(travel) = scroller.travel else {
                return Ok(());
            };
            (scroller.generation, travel, scroller.extra_scroll)
        };
        match unsafe { self.position_frame(travel, extra_scroll) } {
            Ok(Some(next)) => {
                let action = {
                    let mut state = self.state();
                    // A scroll listener can cancel this request or start another
                    // one while this frame is being delivered on the same Looper.
                    let Some(scroller) = state.position_scroll.as_mut().filter(|scroller| {
                        scroller.generation == generation && scroller.travel.is_some()
                    })
                    else {
                        return Ok(());
                    };
                    scroller.travel = Some(next);
                    scroller.action.clone()
                };
                unsafe { self.post_position_frame(generation, action) }
            }
            result => {
                self.retire_position_frame(generation);
                result.map(|_| ())
            }
        }
    }

    unsafe fn position_frame(&self, mut travel: Travel, extra: i32) -> Result<Option<Travel>> {
        let count = self.base.group().child_count() as i32;
        let first = self.base.first_visible_position();
        let items = self.base.count();
        let height = self.base.view().height();
        let [_, padding_top, _, padding_bottom] = self.state().list_padding;
        let last = first.wrapping_add(count - 1);
        if matches!(travel.direction, Direction::Up | Direction::Offset(_))
            && first == travel.last_seen
        {
            return Ok(Some(travel));
        }
        let (position, index) = match travel.direction {
            Direction::Down if count > 0 => (last, count - 1),
            Direction::Up | Direction::Offset(_) if count > 0 => (first, 0),
            Direction::UpToBound if count > 1 => (last.wrapping_sub(1), count - 2),
            Direction::DownToBound => {
                if first == travel.bound || count <= 1 || first.wrapping_add(count) >= items {
                    self.report_scroll_state(IDLE)?;
                    return Ok(None);
                }
                (first.wrapping_add(1), 1)
            }
            _ => return Ok(None),
        };
        if position == travel.last_seen {
            return Ok(Some(travel));
        }
        let [_, top, _, bottom] = self.child_bounds(index)?;
        let (distance, duration, more) = match travel.direction {
            Direction::Down => {
                let limit = if last < items - 1 {
                    padding_bottom.max(extra)
                } else {
                    padding_bottom
                };
                (
                    bottom.wrapping_sub(height).wrapping_add(limit),
                    travel.duration,
                    last < travel.target,
                )
            }
            Direction::Up => {
                let limit = if first > 0 {
                    padding_top.max(extra)
                } else {
                    padding_top
                };
                (
                    top.wrapping_sub(limit),
                    travel.duration,
                    first > travel.target,
                )
            }
            Direction::DownToBound => {
                let limit = padding_bottom.max(extra);
                if position < travel.bound {
                    (bottom.wrapping_sub(limit).max(0), travel.duration, true)
                } else if top > limit {
                    (top.wrapping_sub(limit), travel.duration, false)
                } else {
                    self.report_scroll_state(IDLE)?;
                    return Ok(None);
                }
            }
            Direction::UpToBound => {
                let limit = height.wrapping_sub(padding_top.max(extra));
                if position > travel.bound {
                    (top.wrapping_sub(limit), travel.duration, true)
                } else if bottom < limit {
                    (bottom.wrapping_sub(limit), travel.duration, false)
                } else {
                    self.report_scroll_state(IDLE)?;
                    return Ok(None);
                }
            }
            Direction::Offset(offset) => {
                if (first..=last).contains(&travel.target) {
                    let target = self.child_bounds(travel.target.wrapping_sub(first))?[1];
                    let distance = target.wrapping_sub(offset);
                    let duration = (travel.duration as f32
                        * (distance.wrapping_abs() as f32 / height as f32))
                        as i32;
                    (distance, duration, false)
                } else {
                    let up = travel.target < first;
                    let (row_height, pixels, rows) = if up {
                        let row_height = bottom.wrapping_sub(top);
                        (
                            row_height,
                            row_height.wrapping_add(top),
                            first.wrapping_sub(travel.target),
                        )
                    } else {
                        let [_, top, _, bottom] = self.child_bounds(count - 1)?;
                        let row_height = bottom.wrapping_sub(top);
                        (
                            row_height,
                            row_height.wrapping_add(height).wrapping_sub(bottom),
                            travel.target.wrapping_sub(last),
                        )
                    };
                    let visible = if row_height == 0 {
                        1.0
                    } else {
                        pixels as f32 / row_height as f32
                    };
                    let mut travel_rows = rows as f32 + (1.0 - visible);
                    if up {
                        travel_rows += 1.0;
                    }
                    let screens = (travel_rows / count as f32).abs().min(1.0);
                    let distance =
                        ((if up { height.wrapping_neg() } else { height }) as f32 * screens) as i32;
                    (distance, (travel.duration as f32 * screens) as i32, true)
                }
            }
        };
        unsafe { self.smooth_scroll_by(distance, duration, true, more)? };
        travel.last_seen = position;
        Ok(more.then_some(travel))
    }
}
