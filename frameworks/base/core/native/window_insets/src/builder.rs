// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/WindowInsets.java
// Copyright (C) 2014 The Android Open Source Project

//! Original WindowInsets.Builder operations selected by Launcher normalization.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{InsetsMap, VisibilityMap, WindowInsets, WindowInsetsArguments, TYPE_SIZE};
use crate::native_display_geometry_value_client::{DefaultCutout, Geometry};
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use crate::native_privacy_indicator_bounds::PrivacyIndicatorBounds;
use std::sync::{Arc, Mutex};

/// One original mutable Builder object; it is not a WindowInsets value/cache.
pub struct Builder {
    insets: InsetsMap,
    max_insets: InsetsMap,
    visibility: VisibilityMap,
    system_consumed: bool,
    stable_consumed: bool,
    cutout: Option<DefaultCutout>,
    corners: Option<Geometry>,
    privacy: Option<Arc<PrivacyIndicatorBounds>>,
    shape: Option<Geometry>,
    is_round: bool,
    always_consume: bool,
    suppress_scrim_types: i32,
}
impl Builder {
    /// Original copy constructor clones all three arrays, not geometry objects.
    pub fn from_window_insets(source: &WindowInsets) -> Self {
        Self {
            insets: source.type_insets.clone(), max_insets: source.type_max_insets.clone(),
            visibility: Arc::new(Mutex::new(*source.visibility.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner))),
            system_consumed: source.system_window_consumed, stable_consumed: source.stable_consumed,
            cutout: source.cutout_copy_argument(), corners: source.rounded_corners.clone(),
            privacy: source.privacy_bounds.clone(), shape: source.display_shape.clone(),
            is_round: source.is_round, always_consume: source.always_consume_system_bars,
            suppress_scrim_types: source.suppress_scrim_types,
        }
    }

    /// Original selected type slots change even for a previously consumed map;
    /// setInsets clears consumed for every typeMask, including zero/unknown bits.
    pub fn set_insets(&mut self, types: i32, insets: Arc<Insets>) {
        set(&mut self.insets, types, insets);
        self.system_consumed = false;
    }

    pub(super) fn set_system_window_insets(&mut self, rect: crate::native_rect::Rect) {
        super::assign_compat_insets(&mut self.insets, rect);
        self.system_consumed = false;
    }
    /// Original hardware rounded-corner reference, without another geometry allocation.
    pub fn set_rounded_corners(&mut self, corners: Option<Geometry>) {
        self.corners = Some(corners.unwrap_or_else(Geometry::no_rounded_corners));
    }
    /// Original setDisplayCutout normalizes null/empty exactly at this setter.
    pub fn set_display_cutout(&mut self, cutout: Option<DefaultCutout>) {
        let cutout = cutout.unwrap_or_default();
        if !cutout.is_empty() {
            let [left, top, right, bottom] = cutout.safe_insets();
            let safe = Insets::of(left, top, right, bottom);
            self.insets[7] = Some(safe.clone()); self.max_insets[7] = Some(safe);
            self.visibility.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[7] = true;
        }
        self.cutout = Some(cutout);
    }

    /// The original gate is typeMask == IME, not any mask containing its bit.
    /// IME rejection precedes the original null Insets precondition.
    pub fn set_insets_ignoring_visibility(&mut self, types: i32, insets: Option<Arc<Insets>>)
        -> Result<(), CallbackFailure> {
        if types == 8 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Maximum inset not available for IME".to_utf16_vec())));
        }
        let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        set(&mut self.max_insets, types, insets);
        self.stable_consumed = false;
        Ok(())
    }

    /// Each build returns a new WindowInsets; the Builder's same visibility
    /// array is shared with all its builds, as in the original constructor.
    pub fn build(&self) -> WindowInsets {
        WindowInsets::new(WindowInsetsArguments {
            insets: (!self.system_consumed).then_some(&self.insets),
            max_insets: (!self.stable_consumed).then_some(&self.max_insets),
            visibility: self.visibility.clone(), is_round: self.is_round,
            always_consume_system_bars: self.always_consume,
            suppress_scrim_types: self.suppress_scrim_types, cutout: self.cutout.clone(),
            corners: self.corners.clone(), privacy: self.privacy.clone(), shape: self.shape.clone(),
            compat_types: 519, compat_ignore_visibility: false,
        })
    }
}
fn set(map: &mut InsetsMap, types: i32, value: Arc<Insets>) {
    for (index, slot) in map.iter_mut().enumerate().take(TYPE_SIZE) {
        if types & (1 << index) != 0 { *slot = Some(value.clone()); }
    }
}
