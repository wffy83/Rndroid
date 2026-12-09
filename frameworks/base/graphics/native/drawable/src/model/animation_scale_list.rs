// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AnimationScaleListDrawable's selection state, separate from StateListDrawable.
use super::*;

extern "C" {
    fn native_value_animator_duration_scale() -> f32;
}

#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    pub theme_attrs: Option<Arc<[u32]>>,
    pub static_index: Option<usize>,
    pub animatable_index: Option<usize>,
}

impl State {
    pub(crate) fn current_index(&self) -> Option<usize> {
        // SAFETY: Stateless C entry into the single ValueAnimator state owner.
        if unsafe { native_value_animator_duration_scale() } == 0.0 {
            self.static_index
        } else {
            self.animatable_index
        }
    }

    pub(crate) fn mutate(&mut self) {
        self.theme_attrs = self
            .theme_attrs
            .as_ref()
            .map(|attrs| Arc::from(attrs.to_vec()));
    }
}
