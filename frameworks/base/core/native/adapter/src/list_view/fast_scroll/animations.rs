// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/FastScroller.java
//   Copyright (C) 2008 The Android Open Source Project

//! FastScroller's decor and preview transitions on the original animation handler.
use super::Result;
use crate::{
    native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator},
    native_view::{View, ViewReference},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, PoisonError, Weak,
};

#[derive(Default)]
pub(super) struct Animations {
    /// Decor/preview animators / strong while in use / replace, cancel or detach.
    decor: Mutex<Vec<Arc<ValueAnimator>>>,
    preview: Mutex<Vec<Arc<ValueAnimator>>>,
    showing_primary: Arc<AtomicBool>,
}

impl Animations {
    pub(super) fn primary(&self) -> usize {
        usize::from(!self.showing_primary.load(Ordering::Relaxed))
    }

    pub(super) fn cancel_decor(&self) -> Result<()> {
        cancel(&self.decor)
    }

    pub(super) fn cancel_preview(&self) -> Result<()> {
        cancel(&self.preview)
    }

    pub(super) fn start_decor(
        &self,
        host: &ViewReference,
        duration: i64,
        properties: Vec<Change>,
        animate: bool,
    ) -> Result<()> {
        start(host, &self.decor, duration, properties, animate, None)
    }

    pub(super) fn start_preview(
        &self,
        host: &ViewReference,
        fade: Vec<Change>,
        resize: Vec<Change>,
    ) -> Result<()> {
        start(
            host,
            &self.preview,
            50,
            fade,
            true,
            Some(&self.showing_primary),
        )?;
        start(host, &self.preview, 100, resize, true, None)
    }
}

fn cancel(running: &Mutex<Vec<Arc<ValueAnimator>>>) -> Result<()> {
    let animators = std::mem::take(&mut *running.lock().unwrap_or_else(PoisonError::into_inner));
    let mut result = Ok(());
    for animator in animators {
        result = result.and(animator.cancel());
    }
    result
}

fn start(
    host: &ViewReference,
    running: &Mutex<Vec<Arc<ValueAnimator>>>,
    duration: i64,
    properties: Vec<Change>,
    animate: bool,
    change_primary: Option<&Arc<AtomicBool>>,
) -> Result<()> {
    if properties.is_empty() {
        return Ok(());
    }
    let properties = Properties(properties);
    if !animate || !host.view().is_attached_to_window() {
        properties.apply(1.0)?;
        if let Some(primary) = change_primary {
            primary.fetch_xor(true, Ordering::Relaxed);
        }
        return Ok(());
    }
    let animator = ValueAnimator::of_float(1.0);
    animator.set_duration(duration)?;
    animator.add_update_listener(Arc::new(properties));
    if let Some(primary) = change_primary {
        animator.add_listener(Arc::new(SwitchPrimary(Arc::downgrade(primary))));
    }
    running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(animator.clone());
    animator.start(&host.source_lease())
}

/// The original animation holds no inward strong reference to a View hierarchy.
pub(super) struct Change {
    target: Weak<View>,
    property: Property,
}

enum Property {
    Alpha(f32, f32),
    TranslationX(f32, f32),
    ScaleX(f32, f32),
    Bounds([i32; 4], [i32; 4]),
}

impl Change {
    pub(super) fn alpha(view: &Arc<View>, value: f32) -> Self {
        Self {
            target: Arc::downgrade(view),
            property: Property::Alpha(view.alpha(), value),
        }
    }

    pub(super) unsafe fn translation_x(view: &Arc<View>, value: f32) -> Result<Self> {
        let (from, _) = unsafe { view.horizontal_transform()? };
        Ok(Self {
            target: Arc::downgrade(view),
            property: Property::TranslationX(from, value),
        })
    }

    pub(super) unsafe fn scale_x(view: &Arc<View>, value: f32) -> Result<Self> {
        let (_, from) = unsafe { view.horizontal_transform()? };
        Ok(Self {
            target: Arc::downgrade(view),
            property: Property::ScaleX(from, value),
        })
    }

    pub(super) fn bounds(view: &Arc<View>, value: [i32; 4]) -> Self {
        Self {
            target: Arc::downgrade(view),
            property: Property::Bounds(view.bounds(), value),
        }
    }
}

struct Properties(Vec<Change>);

impl Properties {
    fn apply(&self, fraction: f32) -> Result<()> {
        let interpolate = |from: f32, to: f32| from + (to - from) * fraction;
        for change in &self.0 {
            let Some(target) = change.target.upgrade() else {
                continue;
            };
            // AnimationHandler holds the original host's source on its Looper.
            unsafe {
                match change.property {
                    Property::Alpha(from, to) => target.set_alpha(interpolate(from, to))?,
                    Property::TranslationX(from, to) => {
                        target.set_translation_x(interpolate(from, to))?
                    }
                    Property::ScaleX(from, to) => target.set_scale_x(interpolate(from, to))?,
                    Property::Bounds(from, to) => {
                        let [left, top, right, bottom] = std::array::from_fn(|edge| {
                            interpolate(from[edge] as f32, to[edge] as f32) as i32
                        });
                        target.set_frame_super(target.as_ref(), left, top, right, bottom)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl AnimatorUpdateListener for Properties {
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result<()> {
        self.apply(animator.animated_fraction())
    }
}

struct SwitchPrimary(Weak<AtomicBool>);

impl AnimatorListener for SwitchPrimary {
    fn on_start(&self, _animator: &Arc<ValueAnimator>) -> Result<()> {
        Ok(())
    }
    fn on_cancel(&self, _animator: &Arc<ValueAnimator>) -> Result<()> {
        Ok(())
    }

    fn on_end(&self, _animator: &Arc<ValueAnimator>) -> Result<()> {
        if let Some(primary) = self.0.upgrade() {
            primary.fetch_xor(true, Ordering::Relaxed);
        }
        Ok(())
    }
}
