// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WindowAnimationSpec, with the same Framework Animation allocation.

use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_rect::Rect;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use native_framework::native_view_animation::{Animation, SharedInterpolator, Transformation};
use std::sync::{Arc, Mutex};

/// Animation specs scheduled by the shared SurfaceAnimationRunner.
#[derive(Clone)]
pub(super) enum AnimationSpec {
    Window(Arc<WindowAnimationSpec>),
    Alpha { from: f32, to: f32, duration: i64 },
    Move { from: (i32, i32), to: (i32, i32), duration: i64, interpolator: SharedInterpolator },
}

impl AnimationSpec {
    pub(super) fn duration(&self) -> i64 {
        match self {
            Self::Window(spec) => spec.duration(),
            Self::Alpha { duration, .. } | Self::Move { duration, .. } => *duration,
        }
    }

    pub(super) fn has_extension(&self) -> bool {
        matches!(self, Self::Window(spec) if spec.has_extension())
    }

    pub(super) fn can_skip_first_frame(&self) -> bool {
        matches!(self, Self::Window(spec) if spec.can_skip_first_frame)
    }

    pub(super) fn show_wallpaper(&self) -> bool {
        matches!(self, Self::Window(spec) if spec.show_wallpaper())
    }

    pub(super) fn status_bar_start_time(&self) -> i64 {
        match self {
            Self::Window(spec) => spec.status_bar_start_time(),
            _ => native_framework::native_handler_runtime::uptime_millis() as i64,
        }
    }

    pub(super) fn apply(&self, transaction: &mut Transaction, leash: &SurfaceControl,
        play_time: i64) -> Result<(), CallbackFailure> {
        match self {
            Self::Window(spec) => spec.apply(transaction, leash, play_time),
            Self::Alpha { from, to, duration } => {
                let fraction = if *duration > 0 { play_time as f32 / *duration as f32 } else { 1.0 };
                transaction.set_alpha(leash, (to - from) * fraction + from)?;
                Ok(())
            }
            Self::Move { from, to, duration, interpolator } => {
                let fraction = if *duration > 0 { play_time as f32 / *duration as f32 } else { 1.0 };
                let progress = interpolator.get_interpolation(fraction);
                let x = from.0 as f32 + to.0.wrapping_sub(from.0) as f32 * progress;
                let y = from.1 as f32 + to.1.wrapping_sub(from.1) as f32 * progress;
                transaction.set_position(leash, x, y)?;
                Ok(())
            }
        }
    }
}

pub(in crate::window_manager) struct WindowAnimationSpec {
    pub(in crate::window_manager) animation: Arc<Animation>,
    position: (i32, i32),
    bounds: Rect,
    clip_mode: i32,
    corner_radius: f32,
    alpha_only: bool,
    pub(in crate::window_manager) can_skip_first_frame: bool,
    // The original spec's private ThreadLocal, not another Animation/state cache.
    // Only the short per-thread field lookup holds this Rust storage loan.
    temporaries: Mutex<Vec<(std::thread::ThreadId, Arc<Transformation>)>>,
}

impl WindowAnimationSpec {
    pub(in crate::window_manager) fn new(animation: Arc<Animation>, position: (i32, i32),
        bounds: Rect, can_skip_first_frame: bool, clip_mode: i32, corner_radius: f32) -> Arc<Self> {
        Arc::new(Self { animation, position, bounds, clip_mode, corner_radius, can_skip_first_frame,
            alpha_only: false, temporaries: Mutex::new(Vec::new()) })
    }
    pub(in crate::window_manager) fn for_token_fade(animation: Arc<Animation>) -> Arc<Self> {
        Arc::new(Self { animation, position: (0, 0), bounds: Rect::default(), clip_mode: 1,
            corner_radius: 0.0, can_skip_first_frame: false, alpha_only: true,
            temporaries: Mutex::new(Vec::new()) })
    }
    pub(in crate::window_manager) fn duration(&self) -> i64 {
        if self.alpha_only { self.animation.duration() } else { self.animation.compute_duration_hint() }
    }
    pub(in crate::window_manager) fn has_extension(&self) -> bool { !self.alpha_only && self.animation.has_extension() }
    pub(in crate::window_manager) fn show_wallpaper(&self) -> bool { self.alpha_only || self.animation.show_wallpaper() }

    fn temporary(self: &Arc<Self>) -> Arc<Transformation> {
        {
            let entries = self.temporaries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let thread = std::thread::current().id();
            if let Some((_, value)) = entries.iter().find(|(owner, _)| *owner == thread) {
                return value.clone();
            }
            drop(entries);
            let value = Arc::new(Transformation::new());
            let mut entries = self.temporaries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let retired = if let Some((_, entry)) = entries.iter_mut().find(|(owner, _)| *owner == thread) {
                Some(std::mem::replace(entry, value.clone()))
            } else { entries.push((thread, value.clone())); None };
            drop(entries);
            drop(retired);
            value
        }
    }
    pub(in crate::window_manager) fn apply(self: &Arc<Self>, transaction: &mut Transaction,
        leash: &SurfaceControl, play_time: i64) -> Result<(), CallbackFailure> {
        let transformation = self.temporary();
        transformation.clear();
        self.animation.get_transformation(play_time, &transformation)?;
        if self.alpha_only {
            transaction.set_alpha(leash, transformation.alpha())?;
            return Ok(());
        }
        transformation.post_translate(self.position.0 as f32, self.position.1 as f32);
        let values = transformation.matrix_values();
        transaction.set_matrix(leash, values[0], values[3], values[1], values[4])?;
        transaction.set_position(leash, values[2], values[5])?;
        transaction.set_alpha(leash, transformation.alpha())?;
        let clip = transformation.clip_rect();
        let mut crop = if self.clip_mode == 1 {
            clip.map(|[left, top, right, bottom]| Rect { left, top, right, bottom })
        } else {
            let mut crop = self.bounds;
            if let Some([left, top, right, bottom]) = clip {
                // Rect.intersect mutates only when the two rectangles intersect.
                if crop.left < right && left < crop.right && crop.top < bottom && top < crop.bottom {
                    crop.left = crop.left.max(left); crop.top = crop.top.max(top);
                    crop.right = crop.right.min(right); crop.bottom = crop.bottom.min(bottom);
                }
            }
            Some(crop)
        };
        if let Some(crop) = crop.as_mut() {
            let insets = transformation.insets().map(|value| value.min(0));
            crop.left = crop.left.wrapping_add(insets[0]);
            crop.top = crop.top.wrapping_add(insets[1]);
            crop.right = crop.right.wrapping_sub(insets[2]);
            crop.bottom = crop.bottom.wrapping_sub(insets[3]);
            transaction.set_window_crop_rect(leash, Some(*crop))?;
            if self.animation.has_rounded_corners() && self.corner_radius > 0.0 {
                transaction.set_corner_radius(leash, self.corner_radius)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn status_bar_start_time(&self) -> i64 {
        let translate = if self.animation.translate_info().is_some() {
            Some(self.animation.clone())
        } else {
            self.animation.children().and_then(|children|
                children.into_iter().find(|child| child.translate_info().is_some()))
        };
        let Some(translate) = translate else {
            return native_framework::native_handler_runtime::uptime_millis() as i64;
        };
        let info = translate.translate_info().expect("the same TranslateAnimation");
        let middle = info.is_x_axis && info.full_width;
        let target = if middle { 0.5 } else { 0.99 };
        let mut fraction = 0.5;
        let mut adjustment = 0.25;
        while adjustment >= 0.01 {
            if translate.interpolation(fraction) < target { fraction += adjustment; }
            else { fraction -= adjustment; }
            adjustment *= 0.5;
        }
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        now.wrapping_add(translate.start_offset())
            .wrapping_add((translate.duration() as f32 * fraction) as i64)
            .wrapping_sub(if middle { 60 } else { 120 })
    }
}
