// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FrameLayout's actual child layout and original gravity resolution.
use super::*;
use super::measurement::{frame_params, margins};
impl FrameLayout {
    /// Original superclass layout used by this FrameLayout and the same Decor.
    /// # Safety
    /// Same main hierarchy and each concrete child/component source.
    pub unsafe fn layout_children(&self, left: i32, top: i32, right: i32, bottom: i32,
        force_left: bool) -> Result<(), CallbackFailure> {
        let count = self.group().child_count();
        let parent_left = self.padding_with_foreground()[0];
        let parent_right = right.wrapping_sub(left).wrapping_sub(self.padding_with_foreground()[2]);
        let parent_top = self.padding_with_foreground()[1];
        let parent_bottom = bottom.wrapping_sub(top).wrapping_sub(self.padding_with_foreground()[3]);
        for index in 0..count {
            self.group().with_child_at(index, |child| {
            let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_view().reference()?;
            if child.view().visibility() == 8 { return Ok(()); }
            let params = frame_params(&child)?;
            let width = child.view().measured_width();
            let height = child.view().measured_height();
            let mut gravity = params.frame_gravity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if gravity == -1 { gravity = 0x0080_0033; }
            let absolute = crate::native_view_gravity::absolute(gravity, self.view().layout_direction()? == 1);
            let edges = margins(params.as_ref())?;
            let child_left = match absolute & 7 {
                1 => parent_left.wrapping_add(parent_right.wrapping_sub(parent_left).wrapping_sub(width) / 2)
                    .wrapping_add(edges[0]).wrapping_sub(edges[2]),
                5 if !force_left => parent_right.wrapping_sub(width).wrapping_sub(edges[2]),
                _ => parent_left.wrapping_add(edges[0]),
            };
            let edges = margins(params.as_ref())?;
            let child_top = match gravity & 0x70 {
                0x10 => parent_top.wrapping_add(parent_bottom.wrapping_sub(parent_top).wrapping_sub(height) / 2)
                    .wrapping_add(edges[1]).wrapping_sub(edges[3]),
                0x50 => parent_bottom.wrapping_sub(height).wrapping_sub(edges[3]),
                _ => parent_top.wrapping_add(edges[1]),
            };
            child.layout(child_left, child_top, child_left.wrapping_add(width), child_top.wrapping_add(height))?;
            Ok(())
            })?;
        }
        Ok(())
    }
}
