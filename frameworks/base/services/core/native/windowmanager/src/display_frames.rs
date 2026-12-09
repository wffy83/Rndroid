// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reached DisplayFrames constructor and its same InsetsState mutation.

use native_framework::native_display_geometry_value_client::{DefaultCutout, Geometry};
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_insets_source_client::create_display_cutout_id;
use native_framework::InsetsState;
use native_framework::native_privacy_indicator_bounds::PrivacyIndicatorBounds;
use native_framework::native_rect::Rect;
use native_framework::native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

// Java initializes these four static fields before evaluating any constructor
// argument. InsetsSource.createId runs in the original shared class owner.
static CUTOUT_SOURCE_IDS: Lazy<[i32; 4]> = Lazy::new(|| {
    [0, 1, 2, 3].map(|index| create_display_cutout_id(index)
        .expect("DisplayFrames static InsetsSource index is valid"))
});

/// Triggers DisplayFrames' static initializer at its original `new` call site.
pub(super) fn initialize_class() -> [i32; 4] { *CUTOUT_SOURCE_IDS }

/// The exact mState object from InsetsStateController plus its independent
/// unrestricted and cutout-safe Rect objects.
#[allow(dead_code)] // Subsequent DisplayContent layout reads are not yet reached.
pub(super) struct DisplayFrames {
    insets_state: Arc<Mutex<InsetsState>>,
    unrestricted: Rect,
    display_cutout_safe: Rect,
    width: i32,
    height: i32,
    rotation: i32,
}

impl DisplayFrames {
    pub(super) fn gesture_dimensions(&self)->(i32,i32){(self.width,self.height)}
    /// DecorInsets.Info.update first allocates a fresh no-argument DisplayFrames with its
    /// own InsetsState, then asks DisplayContent to populate it for the requested rotation.
    #[allow(dead_code)] // First consumed by ready-display DecorInsets calculation.
    pub(super) fn temporary() -> Self {
        let _ = initialize_class();
        Self { insets_state: Arc::new(Mutex::new(InsetsState::new())),
            unrestricted: Rect::default(), display_cutout_safe: Rect::default(),
            width: 0, height: 0, rotation: 0 }
    }

    #[allow(dead_code)] // First consumed by ready-display DecorInsets calculation.
    #[allow(clippy::too_many_arguments)] // Preserve DisplayFrames.update's original argument order.
    pub(super) fn update_for_display(&mut self, rotation: i32, width: i32, height: i32,
        cutout: DefaultCutout, corners: Geometry,
        privacy: Arc<PrivacyIndicatorBounds>, shape: Geometry) -> Result<bool, CallbackFailure> {
        self.update(initialize_class(), rotation, width, height, cutout, corners, privacy, shape)
    }

    #[allow(dead_code)] // First consumed by ready-display DecorInsets calculation.
    pub(super) fn insets_state(&self) -> Arc<Mutex<InsetsState>> {
        Arc::clone(&self.insets_state)
    }

    pub(super) fn bar_geometry(&self) -> (Arc<Mutex<InsetsState>>, Rect, Rect) {
        (self.insets_state(), self.unrestricted, self.display_cutout_safe)
    }

    pub(super) fn rotation(&self) -> i32 { self.rotation }
    pub(super) fn display_cutout_safe(&self) -> Rect { self.display_cutout_safe }

    /// Runs the original field initializers, then update with all six already
    /// evaluated constructor arguments. The four class IDs must be passed from
    /// `initialize_class` before the caller evaluates those arguments.
    pub(super) fn new(ids: [i32; 4], insets_state: Arc<Mutex<InsetsState>>,
        info: &DisplayInfo, cutout: DefaultCutout, corners: Geometry,
        privacy: Arc<PrivacyIndicatorBounds>, shape: Geometry) -> Result<Self, CallbackFailure> {
        let mut frames = Self { insets_state, unrestricted: Rect::default(),
            display_cutout_safe: Rect::default(), width: 0, height: 0, rotation: 0 };
        frames.update(ids, info.rotation, info.logical_width, info.logical_height,
            cutout, corners, privacy, shape)?;
        Ok(frames)
    }

    #[allow(clippy::too_many_arguments)] // Preserve the original update argument order.
    fn update(&mut self, ids: [i32; 4], rotation: i32, width: i32, height: i32,
        cutout: DefaultCutout, corners: Geometry,
        privacy: Arc<PrivacyIndicatorBounds>, shape: Geometry) -> Result<bool, CallbackFailure> {
        let mut state = self.insets_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // DisplayFrames.java intentionally does not compare displayShape here.
        if self.rotation == rotation && self.width == width && self.height == height
            && state.display_cutout().ok_or_else(native_throwable_sdk::null_pointer_failure)? == &cutout
            && state.rounded_corners().ok_or_else(native_throwable_sdk::null_pointer_failure)? == &corners
            && state.privacy_indicator_bounds().ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_ref() == privacy.as_ref() {
            return Ok(false);
        }
        self.rotation = rotation;
        self.width = width;
        self.height = height;
        self.unrestricted = Rect { left: 0, top: 0, right: width, bottom: height };
        state.set_display_frame(self.unrestricted);
        state.set_display_cutout(cutout);
        state.set_rounded_corners(corners);
        state.set_privacy_indicator_bounds(privacy);
        state.set_display_shape(shape);
        state.get_default_display_cutout_safe(&mut self.display_cutout_safe)?;
        let safe = self.display_cutout_safe;
        let unrestricted = self.unrestricted;
        if safe.left > unrestricted.left {
            state.get_or_create_display_cutout_source(ids[0]).set_frame(
                unrestricted.left, unrestricted.top, safe.left, unrestricted.bottom);
        } else {
            state.remove_source(ids[0]);
        }
        if safe.top > unrestricted.top {
            state.get_or_create_display_cutout_source(ids[1]).set_frame(
                unrestricted.left, unrestricted.top, unrestricted.right, safe.top);
        } else {
            state.remove_source(ids[1]);
        }
        if safe.right < unrestricted.right {
            state.get_or_create_display_cutout_source(ids[2]).set_frame(
                safe.right, unrestricted.top, unrestricted.right, unrestricted.bottom);
        } else {
            state.remove_source(ids[2]);
        }
        if safe.bottom < unrestricted.bottom {
            state.get_or_create_display_cutout_source(ids[3]).set_frame(
                unrestricted.left, safe.bottom, unrestricted.right, unrestricted.bottom);
        } else {
            state.remove_source(ids[3]);
        }
        Ok(true)
    }
}

impl DisplayFrames {
    pub(in crate::window_manager) fn anr_dump_line(&self,prefix:&[u16])->Vec<u16>{
        let mut text=prefix.to_vec();
        text.extend(format!("DisplayFrames w={} h={} r={}",self.width,self.height,self.rotation).encode_utf16());text
    }
}
