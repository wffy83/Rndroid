// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.window.ClientWindowFrames, shared by Root, WindowLayout and Session.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_client_window_frames;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy::{read_float, read_int, write_int, write_float};
use crate::native_rect::Rect;

/// One original frame container. Copying creates independent rectangles, including the
/// nullable attached frame; the three final rectangle slots are never nullable.
#[derive(Clone)]
pub struct ClientWindowFrames {
    /// Actual computed window bounds.
    pub frame: Rect,
    /// Container bounds after inset fitting.
    pub display_frame: Rect,
    /// Parent bounds used for gravity and MATCH_PARENT.
    pub parent_frame: Rect,
    /// Same nullable attached-parent frame.
    pub attached_frame: Option<Rect>,
    /// Original cutout clipping result, initially false.
    pub is_parent_frame_clipped_by_display_cutout: bool,
    /// Original client compatibility scale, initially one.
    pub compat_scale: f32,
}
impl Default for ClientWindowFrames {
    fn default() -> Self {
        Self { frame: Rect::default(), display_frame: Rect::default(),
            parent_frame: Rect::default(), attached_frame: None,
            is_parent_frame_clipped_by_display_cutout: false, compat_scale: 1.0 }
    }
}
impl ClientWindowFrames {
    /// Original AIDL out-parameter reader mutates the same frame object in wire order.
    /// Primitive reads retain Framework Parcel's short-read values and cursor behavior.
    pub fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) {
        read_rect_into(&mut self.frame, parcel);
        read_rect_into(&mut self.display_frame, parcel);
        read_rect_into(&mut self.parent_frame, parcel);
        self.attached_frame = if read_int(parcel) == 0 { None } else {
            let mut frame = Rect::default();
            read_rect_into(&mut frame, parcel);
            Some(frame)
        };
        self.is_parent_frame_clipped_by_display_cutout = read_int(parcel) != 0;
        self.compat_scale = read_float(parcel);
    }

    /// Original Parcelable writer, including nullable attached-Rect presence and raw
    /// floating-point bits. No generated C++ Status decoder or reordered fields are used.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        write_rect(self.frame, parcel)?;
        write_rect(self.display_frame, parcel)?;
        write_rect(self.parent_frame, parcel)?;
        write_int(parcel, i32::from(self.attached_frame.is_some()))?;
        if let Some(frame) = self.attached_frame { write_rect(frame, parcel)?; }
        write_int(parcel, i32::from(self.is_parent_frame_clipped_by_display_cutout))?;
        // Use the actual Parcel.writeFloat call and error origin, not a writeInt
        // surrogate with equal bits. The mature primitive keeps signed zero/NaN.
        write_float(parcel, self.compat_scale)
    }
}
fn read_rect_into(rect: &mut Rect, parcel: &BorrowedParcel<'_>) {
    rect.left = read_int(parcel);
    rect.top = read_int(parcel);
    rect.right = read_int(parcel);
    rect.bottom = read_int(parcel);
}
fn write_rect(rect: Rect, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
    write_int(parcel, rect.left)?;
    write_int(parcel, rect.top)?;
    write_int(parcel, rect.right)?;
    write_int(parcel, rect.bottom)
}
