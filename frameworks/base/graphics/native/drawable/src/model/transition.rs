// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/graphics/java/android/graphics/drawable/TransitionDrawable.java
//   Copyright (C) 2008 The Android Open Source Project

//! TransitionDrawable's per-instance alpha and draw-time clock.

#[derive(Default)]
enum Phase {
    #[default]
    None,
    Starting,
    Running,
}

#[derive(Default)]
pub(crate) struct Transition {
    phase: Phase,
    started_at: i64,
    reversed: bool,
    from: i32,
    to: i32,
    alpha: i32,
    duration: i32,
    original_duration: i32,
    pub(in super::super) cross_fade: bool,
    // XML addition leaves spare null entries in the original LayerDrawable
    // child array. Array construction and ConstantState cloning are exact size.
    pub(crate) inflated_layers: bool,
}

pub(in super::super) struct Frame {
    pub alpha: i32,
    pub done: bool,
    pub cross_fade: bool,
    pub inflated_layers: bool,
}

impl Transition {
    pub(in super::super) fn start(&mut self, duration: i32) {
        self.from = 0;
        self.to = 255;
        self.alpha = 0;
        self.duration = duration;
        self.original_duration = duration;
        self.reversed = false;
        self.phase = Phase::Starting;
    }

    pub(in super::super) fn reset(&mut self) {
        self.alpha = 0;
        self.phase = Phase::None;
    }

    pub(in super::super) fn show_second_layer(&mut self) {
        self.alpha = 255;
        self.reversed = false;
        self.phase = Phase::None;
    }

    /// Returns whether the original reverse call invalidates immediately.
    pub(in super::super) fn reverse(&mut self, duration: i32, now: i64) -> bool {
        let elapsed = now.wrapping_sub(self.started_at);
        self.phase = Phase::Starting;
        if elapsed > i64::from(self.duration) {
            self.reversed = self.to != 0;
            (self.from, self.to) = if self.reversed { (255, 0) } else { (0, 255) };
            self.alpha = self.from;
            self.duration = duration;
            self.original_duration = duration;
            return true;
        }
        self.reversed = !self.reversed;
        self.from = self.alpha;
        self.to = if self.reversed { 0 } else { 255 };
        self.duration = if self.reversed {
            elapsed as i32
        } else {
            i64::from(self.original_duration).wrapping_sub(elapsed) as i32
        };
        false
    }

    pub(in super::super) fn frame(&mut self, now: i64) -> Frame {
        let done = match self.phase {
            Phase::None => true,
            Phase::Starting => {
                self.started_at = now;
                self.phase = Phase::Running;
                false
            }
            Phase::Running if self.started_at >= 0 => {
                let fraction = now.wrapping_sub(self.started_at) as f32 / self.duration as f32;
                // Java Math.min retains NaN when duration and elapsed are both zero.
                let normalized = if fraction > 1.0 { 1.0 } else { fraction };
                self.alpha = (self.from as f32 + (self.to - self.from) as f32 * normalized) as i32;
                fraction >= 1.0
            }
            Phase::Running => true,
        };
        Frame { alpha: self.alpha, done, cross_fade: self.cross_fade,
            inflated_layers: self.inflated_layers }
    }
}
