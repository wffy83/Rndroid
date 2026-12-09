// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original vertical child frames; inward hierarchy entries escape only as rooted Views.
use super::*;
use super::measurement::{params, margins};
impl LinearLayout {
    pub(super) unsafe fn layout_horizontal(&self, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        let rtl = self.group.view().layout_direction()? == 1;
        let padding_top = self.group.view().padding()[1];
        let height = bottom.wrapping_sub(top);
        let child_bottom = height.wrapping_sub(self.group.view().padding()[3]);
        let child_space = height.wrapping_sub(padding_top).wrapping_sub(self.group.view().padding()[3]);
        let count = self.group.child_count();
        // The original captures the arrays before calling child methods. Once
        // present, the private arrays are reused by any reentrant measurement.
        let (gravity, baseline_aligned, baselines_present) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.gravity, fields.baseline_aligned, fields.baselines.is_some())
        };
        let major = gravity & 0x0080_0007;
        let minor = gravity & 0x70;
        let direction = self.group.view().layout_direction()?;
        let absolute = crate::native_view_gravity::absolute(major, direction == 1);
        let length = self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length;
        let mut child_left = match absolute {
            5 => self.group.view().padding()[0].wrapping_add(right).wrapping_sub(left).wrapping_sub(length),
            1 => self.group.view().padding()[0].wrapping_add(right.wrapping_sub(left).wrapping_sub(length) / 2),
            _ => self.group.view().padding()[0],
        };
        for position in 0..count {
            let index = if rtl { count - 1 - position } else { position };
            let Some(child) = self.measure_child(index)? else { continue; };
            if child.view().visibility() == 8 { continue; }
            let width = child.view().measured_width();
            let height = child.view().measured_height();
            let parameters = params(&child)?;
            let baseline = if baseline_aligned && parameters.base().size().1 != -1 {
                child.get_baseline()?
            } else { -1 };
            let gravity = parameters.linear_values().expect("same LinearLayout gravity").1;
            let gravity = if gravity < 0 { minor } else { gravity };
            let edges = margins(parameters.as_ref())?;
            let child_top = match gravity & 0x70 {
                0x30 => {
                    let mut value = padding_top.wrapping_add(edges[1]);
                    if baseline != -1 {
                        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                        let baselines = fields.baselines.as_deref().filter(|_| baselines_present)
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        value = value.wrapping_add(baselines.ascent[1].wrapping_sub(baseline));
                    }
                    value
                }
                0x10 => padding_top.wrapping_add(child_space.wrapping_sub(height) / 2)
                    .wrapping_add(edges[1]).wrapping_sub(edges[3]),
                0x50 => {
                    let mut value = child_bottom.wrapping_sub(height).wrapping_sub(edges[3]);
                    if baseline != -1 {
                        let child_descent = child.view().measured_height().wrapping_sub(baseline);
                        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                        let baselines = fields.baselines.as_deref().filter(|_| baselines_present)
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        value = value.wrapping_sub(baselines.descent[2].wrapping_sub(child_descent));
                    }
                    value
                }
                _ => padding_top,
            };
            let divider = if rtl { self.has_divider_after_child_at(index)? }
                else { self.has_divider_before_child_at(index)? };
            if divider { child_left = child_left.wrapping_add(self.divider_width()); }
            child_left = child_left.wrapping_add(margins(parameters.as_ref())?[0]);
            child.layout(child_left, child_top, child_left.wrapping_add(width), child_top.wrapping_add(height))?;
            child_left = child_left.wrapping_add(width).wrapping_add(margins(parameters.as_ref())?[2]);
        }
        Ok(())
    }
    pub(super) unsafe fn layout_vertical(&self, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        let padding_left = self.group.view().padding()[0];
        let width = right.wrapping_sub(left);
        let child_right = width.wrapping_sub(self.group.view().padding()[2]);
        let space = width.wrapping_sub(padding_left).wrapping_sub(self.group.view().padding()[2]);
        let count = self.group.child_count();
        let major = self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity & 0x70;
        let minor = self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity & 0x0080_0007;
        let mut child_top = match major {
            0x50 => self.group.view().padding()[1].wrapping_add(bottom).wrapping_sub(top)
                .wrapping_sub(self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length),
            0x10 => self.group.view().padding()[1].wrapping_add(bottom.wrapping_sub(top)
                .wrapping_sub(self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length) / 2),
            _ => self.group.view().padding()[1],
        };
        for index in 0..count {
            let Some(child) = self.measure_child(index)? else { continue; };
            if child.view().visibility() == 8 { continue; }
            let width = child.view().measured_width();
            let height = child.view().measured_height();
            let parameters = params(&child)?;
            let gravity = parameters.linear_values().ok_or_else(native_throwable_sdk::null_pointer_failure)?.1;
            let gravity = if gravity < 0 { minor } else { gravity };
            let absolute = crate::native_view_gravity::absolute(gravity, self.group.view().layout_direction()? == 1);
            let edges = margins(parameters.as_ref())?;
            let child_left = match absolute & 7 {
                1 => padding_left.wrapping_add(space.wrapping_sub(width) / 2).wrapping_add(edges[0]).wrapping_sub(edges[2]),
                5 => child_right.wrapping_sub(width).wrapping_sub(edges[2]),
                _ => padding_left.wrapping_add(edges[0]),
            };
            if self.has_divider_before_child_at(index)? {
                child_top = child_top.wrapping_add(self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider_height);
            }
            child_top = child_top.wrapping_add(margins(parameters.as_ref())?[1]);
            // Actual getLocationOffset/getNextLocationOffset/getChildrenSkipCount are zero.
            child.layout(child_left, child_top, child_left.wrapping_add(width), child_top.wrapping_add(height))?;
            child_top = child_top.wrapping_add(height).wrapping_add(margins(parameters.as_ref())?[3]);
        }
        Ok(())
    }
}
