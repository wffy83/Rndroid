// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original per-WindowState WindowFrames, distinct from the client Parcel value.
use native_framework::native_rect::Rect;

#[derive(Default)]
pub(in crate::window_manager) struct WindowFrames {
    pub(in crate::window_manager) parent_frame: Rect,
    pub(in crate::window_manager) display_frame: Rect,
    pub(in crate::window_manager) frame: Rect,
    pub(in crate::window_manager) last_frame: Rect,
    pub(in crate::window_manager) rel_frame: Rect,
    pub(in crate::window_manager) last_rel_frame: Rect,
    frame_size_changed: bool,
    pub(in crate::window_manager) compat_frame: Rect,
    parent_frame_was_clipped_by_display_cutout: bool,
    last_force_reporting_resized: bool,
    force_reporting_resized: bool,
    content_changed: bool,
    insets_changed: bool,
}
impl WindowFrames {
    #[allow(dead_code)] // Original utility; WindowState.set_frames writes these at its original points.
    pub(in crate::window_manager) fn set_frames(&mut self, parent: &Rect, display: &Rect) {
        self.parent_frame = *parent;
        self.display_frame = *display;
    }
    pub(in crate::window_manager) fn set_parent_frame_was_clipped_by_display_cutout(&mut self, value: bool) {
        self.parent_frame_was_clipped_by_display_cutout = value;
    }
    pub(in crate::window_manager) fn parent_frame_was_clipped_by_display_cutout(&self) -> bool {
        self.parent_frame_was_clipped_by_display_cutout
    }
    pub(in crate::window_manager) fn did_frame_size_change(&self) -> bool {
        self.last_frame.width() != self.frame.width()
            || self.last_frame.height() != self.frame.height()
    }
    pub(in crate::window_manager) fn set_report_resize_hints(&mut self) -> bool {
        self.last_force_reporting_resized |= self.force_reporting_resized;
        self.frame_size_changed |= self.did_frame_size_change();
        self.last_force_reporting_resized || self.frame_size_changed
    }
    pub(in crate::window_manager) fn is_frame_size_change_reported(&self) -> bool {
        self.frame_size_changed || self.did_frame_size_change()
    }
    pub(in crate::window_manager) fn clear_report_resize_hints(&mut self) {
        self.last_force_reporting_resized = false;
        self.frame_size_changed = false;
    }
    pub(in crate::window_manager) fn on_resize_handled(&mut self) { self.force_reporting_resized = false; }
    pub(in crate::window_manager) fn force_reporting_resized(&mut self) { self.force_reporting_resized = true; }
    pub(in crate::window_manager) fn set_content_changed(&mut self, value: bool) { self.content_changed = value; }
    pub(in crate::window_manager) fn has_content_changed(&self) -> bool { self.content_changed }
    pub(in crate::window_manager) fn set_insets_changed(&mut self, value: bool) { self.insets_changed = value; }
    pub(in crate::window_manager) fn has_insets_changed(&self) -> bool { self.insets_changed }
}
