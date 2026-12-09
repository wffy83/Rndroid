// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayPolicy.getFrameProvider: callbacks read the current rotation's original
//! LayoutParams, not the provider values captured when the window was added.
use crate::window_manager::{display_frames::DisplayFrames, display_policy::DisplayPolicy,
    window_state::WindowStateReference};
use native_framework::{native_rect::Rect, native_window_layout::WindowLayout,
    native_window_manager_layout_params::WindowAttributesReference};
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Weak, atomic::Ordering::Relaxed};

/// The original frame callback's immutable display geometry for one call. The
/// enclosing WMS global lock serializes it; no display-field guard crosses the
/// window/provider getters or the policy callback.
#[derive(Clone, Copy)]
pub(in crate::window_manager) struct FrameGeometry {
    rotation: i32,
    display_frame: Rect,
    safe: Rect,
}
impl FrameGeometry {
    pub(in crate::window_manager) fn from_frames(frames: &DisplayFrames) -> Self {
        let (_, display_frame, safe) = frames.bar_geometry();
        Self { rotation: frames.rotation(), display_frame, safe }
    }
}

/// Callback membership belongs to the WMS source provider. Window callbacks use
/// that provider's backing window, which is promoted for the call. The IME policy
/// is an inward reference: DisplayContent owns both it and the controller.
#[derive(Clone)]
pub(in crate::window_manager) enum FrameProvider {
    Ime(Weak<DisplayPolicy>),
    Window { index: usize, override_index: Option<usize> },
}

impl FrameProvider {
    pub(in crate::window_manager) fn apply(&self, geometry: FrameGeometry,
        window: &WindowStateReference, frame: &mut Rect) -> Result<i32, CallbackFailure> {
        let (index, override_index) = match self {
            Self::Ime(policy) => return policy.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .ime_source_frame(geometry.rotation, window, frame),
            Self::Window { index, override_index } => (*index, *override_index),
        };
        let FrameGeometry { rotation, display_frame, safe } = geometry;
        let lp = WindowAttributesReference::from_attributes(window.attributes.clone())
            .for_rotation(rotation)?;
        let lp = lp.attributes();
        let providers = lp.provided_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut extend_by_cutout = false;
        match provider.source() {
            0 => *frame = display_frame,
            1 => *frame = window.bounds_for_window()?,
            2 => extend_by_cutout = lp.private_flags.load(Relaxed) & (1 << 12) != 0,
            3 => {
                let rectangle = provider.arbitrary_rectangle()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                *frame = *rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            },
            _ => (),
        }
        let size = match override_index {
            None => provider.insets_size(),
            Some(index) => {
                let overrides = provider.insets_size_overrides()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let value = overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                value.insets_size
            },
        };
        let mut minimal_frame = *frame;
        calculate_insets_frame(frame, size);
        let mut temporary = Rect::default();
        if extend_by_cutout && size.is_some() {
            WindowLayout::extend_frame_by_cutout(safe, display_frame, frame, &mut temporary);
        }
        if provider.minimal_insets_size_in_display_cutout_safe().is_some() {
            calculate_insets_frame(&mut minimal_frame,
                provider.minimal_insets_size_in_display_cutout_safe());
            WindowLayout::extend_frame_by_cutout(safe, display_frame, &mut minimal_frame, &mut temporary);
            if minimal_frame.contains(*frame) { *frame = minimal_frame; }
        }
        Ok(provider.flags())
    }
}

fn calculate_insets_frame(frame: &mut Rect, size: Option<[i32; 4]>) {
    let Some([left, top, right, bottom]) = size else { return; };
    if left != 0 { frame.right = frame.left.wrapping_add(left); }
    else if top != 0 { frame.bottom = frame.top.wrapping_add(top); }
    else if right != 0 { frame.left = frame.right.wrapping_sub(right); }
    else if bottom != 0 { frame.top = frame.bottom.wrapping_sub(bottom); }
    else { *frame = Rect::default(); }
}
