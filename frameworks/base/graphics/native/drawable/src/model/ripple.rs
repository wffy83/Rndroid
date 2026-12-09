// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RippleState's constructor-time extension of the original LayerState.
use super::*;

#[derive(Clone, Debug)]
pub(crate) struct RippleState {
    pub touch_theme_attrs: Option<Arc<[u32]>>,
    pub color: ColorStateList,
    pub effect_color: ColorStateList,
    pub radius: i32,
    pub style: i32,
}

impl RippleState {
    pub(crate) fn new() -> Self {
        Self {
            touch_theme_attrs: None,
            color: ColorStateList::value_of(0xffff00ff),
            effect_color: ColorStateList::value_of(0x8dffffff),
            radius: -1,
            style: 1,
        }
    }
    pub(crate) fn copied(&self, source: i32, target: i32) -> Self {
        // Java field initializers run even when the constructor then copies the old state.
        let mut copy = Self::new();
        copy.touch_theme_attrs = self.touch_theme_attrs.clone();
        copy.color = self.color.clone();
        copy.effect_color = self.effect_color.clone();
        copy.radius = self.radius;
        copy.style = self.style;
        copy.scale_density(source, target);
        copy
    }
    pub(crate) fn scale_density(&mut self, source: i32, target: i32) {
        if self.radius != -1 {
            self.radius = gradient_scale_pixels(self.radius, source, target, true);
        }
    }
}

// Original per-instance RippleDrawable fields. Active foreground/background and
// patterned shader sessions are not fabricated by this basic idle implementation.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) struct RippleLocal {
    pub(crate) active: bool,
    pub(crate) override_bounds: bool,
    pub(crate) target_background_opacity: f32,
    pub(crate) background_opacity: f32,
    pub(crate) run_background_animation: bool,
    pub(crate) exiting_animation: bool,
    pub(crate) add_ripple: bool,
    pub(crate) bounds_history: Mutex<(Rect, Rect)>,
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) background_animation: Option<Arc<crate::native_value_animator::ValueAnimator>>,
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl RippleLocal {
    pub(crate) fn new()->Self{Self{active:false,override_bounds:false,target_background_opacity:0.0,background_opacity:0.0,
        run_background_animation:false,exiting_animation:false,add_ripple:false,
        bounds_history:Mutex::new((Rect::default(),Rect::default())),
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]background_animation:None}}
}
