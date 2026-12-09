// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! PopupWindow's fields that determine original WindowManager.LayoutParams values.
use crate::native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference};
use binder::SpIBinder;
use std::sync::{atomic::Ordering::Relaxed, Arc, PoisonError};

pub(super) const MATCH_PARENT: i32 = -1;
pub(super) const WRAP_CONTENT: i32 = -2;
const ANIMATION_STYLE_DEFAULT: i32 = -1;
const DEFAULT_GRAVITY: i32 = 0x0080_0033; // START | TOP
const DISPLAY_CLIP_VERTICAL: i32 = 0x1000_0000;

const NOT_FOCUSABLE: i32 = 0x0000_0008;
const NOT_TOUCHABLE: i32 = 0x0000_0010;
const NOT_TOUCH_MODAL: i32 = 0x0000_0020;
const LAYOUT_IN_SCREEN: i32 = 0x0000_0100;
const LAYOUT_NO_LIMITS: i32 = 0x0000_0200;
const IGNORE_CHEEK_PRESSES: i32 = 0x0000_8000;
const LAYOUT_INSET_DECOR: i32 = 0x0001_0000;
const ALT_FOCUSABLE_IM: i32 = 0x0002_0000;
const WATCH_OUTSIDE_TOUCH: i32 = 0x0004_0000;
const SPLIT_TOUCH: i32 = 0x0080_0000;
const LAYOUT_ATTACHED_IN_DECOR: i32 = 0x4000_0000;
const LAYOUT_CHILD_WINDOW_IN_PARENT_FRAME: i32 = 1 << 14;

const INPUT_METHOD_FROM_FOCUSABLE: i32 = 0;
const INPUT_METHOD_NEEDED: i32 = 1;
const INPUT_METHOD_NOT_NEEDED: i32 = 2;

pub(super) fn disable_input_for_exit(params: &WindowAttributes) {
    let flags = params.flags.load(Relaxed);
    params.flags.store(
        (flags | NOT_TOUCHABLE | NOT_FOCUSABLE) & !ALT_FOCUSABLE_IM,
        Relaxed,
    );
}

#[derive(Clone, Copy)]
pub(super) struct Options {
    pub focusable: bool,
    pub input_method_mode: i32,
    pub soft_input_mode: i32,
    pub touchable: bool,
    pub outside_touchable: bool,
    pub clipping_enabled: bool,
    pub split_touch: Option<bool>,
    pub layout_in_screen: bool,
    pub clip_to_screen: bool,
    pub allow_scrolling_anchor_parent: bool,
    pub layout_inset_decor: bool,
    pub not_touch_modal: bool,
    pub attached_in_decor: bool,
    pub attached_in_decor_set: bool,
    pub ignore_cheek_press: bool,
    pub overlap_anchor: bool,
    pub dimensions: [i32; 2],
    pub dimension_modes: [i32; 2],
    pub last_dimensions: [i32; 2],
    pub window_type: i32,
    pub animation_style: i32,
    pub elevation: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            focusable: false,
            input_method_mode: INPUT_METHOD_FROM_FOCUSABLE,
            soft_input_mode: 1, // SOFT_INPUT_STATE_UNCHANGED
            touchable: true,
            outside_touchable: false,
            clipping_enabled: true,
            split_touch: None,
            layout_in_screen: false,
            clip_to_screen: false,
            allow_scrolling_anchor_parent: true,
            layout_inset_decor: false,
            not_touch_modal: false,
            attached_in_decor: true,
            attached_in_decor_set: false,
            ignore_cheek_press: false,
            overlap_anchor: false,
            dimensions: [WRAP_CONTENT; 2],
            dimension_modes: [0; 2],
            last_dimensions: [0; 2],
            window_type: 1000, // TYPE_APPLICATION_PANEL
            animation_style: ANIMATION_STYLE_DEFAULT,
            elevation: 0.0,
        }
    }
}

impl Options {
    pub(super) fn computed_gravity(self, gravity: i32, is_dropdown: bool) -> i32 {
        let gravity = if gravity == 0 {
            DEFAULT_GRAVITY
        } else {
            gravity
        };
        if is_dropdown && (self.clip_to_screen || self.clipping_enabled) {
            gravity | DISPLAY_CLIP_VERTICAL
        } else {
            gravity
        }
    }

    pub(super) fn flags_before_split_touch(self, flags: i32) -> i32 {
        let mut flags = flags
            & !(IGNORE_CHEEK_PRESSES
                | NOT_FOCUSABLE
                | NOT_TOUCHABLE
                | WATCH_OUTSIDE_TOUCH
                | LAYOUT_NO_LIMITS
                | ALT_FOCUSABLE_IM
                | SPLIT_TOUCH);
        if self.ignore_cheek_press {
            flags |= IGNORE_CHEEK_PRESSES;
        }
        if !self.focusable {
            flags |= NOT_FOCUSABLE;
        }
        if (!self.focusable && self.input_method_mode == INPUT_METHOD_NEEDED)
            || (self.focusable && self.input_method_mode == INPUT_METHOD_NOT_NEEDED)
        {
            flags |= ALT_FOCUSABLE_IM;
        }
        if !self.touchable {
            flags |= NOT_TOUCHABLE;
        }
        if self.outside_touchable {
            flags |= WATCH_OUTSIDE_TOUCH;
        }
        if !self.clipping_enabled || self.clip_to_screen {
            flags |= LAYOUT_NO_LIMITS;
        }
        flags
    }

    pub(super) fn flags_after_split_touch(self, mut flags: i32, split_touch: bool) -> i32 {
        if split_touch {
            flags |= SPLIT_TOUCH;
        }
        if self.layout_in_screen {
            flags |= LAYOUT_IN_SCREEN;
        }
        if self.layout_inset_decor {
            flags |= LAYOUT_INSET_DECOR;
        }
        if self.not_touch_modal {
            flags |= NOT_TOUCH_MODAL;
        }
        if self.attached_in_decor {
            flags |= LAYOUT_ATTACHED_IN_DECOR;
        }
        flags
    }

    pub(super) fn computed_animation(
        self,
        is_dropdown: bool,
        above_anchor: bool,
        dropdown_animation: [u32; 2],
    ) -> i32 {
        if self.animation_style != ANIMATION_STYLE_DEFAULT {
            self.animation_style
        } else if is_dropdown {
            dropdown_animation[usize::from(above_anchor)] as i32
        } else {
            0
        }
    }

    pub(super) fn update_size(&mut self, dimensions: [i32; 2]) {
        for (axis, dimension) in dimensions.into_iter().enumerate() {
            if dimension >= 0 {
                self.last_dimensions[axis] = dimension;
                self.dimensions[axis] = dimension;
            }
        }
    }

    pub(super) fn create_attributes(
        self,
        gravity: i32,
        flags: i32,
        animation: i32,
        token: Option<SpIBinder>,
        title: Arc<[u16]>,
    ) -> WindowAttributesReference {
        let p = Arc::new(WindowAttributes::default());
        p.gravity.store(gravity, Relaxed);
        p.flags.store(flags, Relaxed);
        p.window_type.store(self.window_type, Relaxed);
        *p.token.lock().unwrap_or_else(PoisonError::into_inner) = token;
        p.soft_input_mode.store(self.soft_input_mode, Relaxed);
        p.window_animations.store(animation, Relaxed);
        p.private_flags
            .store(LAYOUT_CHILD_WINDOW_IN_PARENT_FRAME, Relaxed);
        *p.title.lock().unwrap_or_else(PoisonError::into_inner) = Some(title);
        WindowAttributesReference::from_attributes(p)
    }

    pub(super) fn apply_initial_size(&mut self, p: &WindowAttributes) {
        for (axis, property) in [(1, &p.height), (0, &p.width)] {
            let mode = self.dimension_modes[axis];
            let dimension = if mode < 0 {
                mode
            } else {
                self.dimensions[axis]
            };
            self.last_dimensions[axis] = dimension;
            property.store(dimension, Relaxed);
        }
    }
}
