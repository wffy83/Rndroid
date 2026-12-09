// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Geometry and visual properties of the attached overview pages.
use super::*;
use crate::quickstep::{
    util::recents_oriented_state::Handler,
    views::task_view::TaskView,
};

impl RecentsView {
    pub(super) fn set_actions_scrolling(&self, view: &View, scrolling: bool) -> Result<(), CallbackFailure> {
        self.actions(view).with_result_fields(|actions, result| {
            actions.update_disabled_flags(result, super::super::overview_actions_view::DISABLED_SCROLLING, scrolling)
        })
    }

    pub(super) fn focused_page_fully_visible(&self, view: &View, page: i32) -> Result<bool, CallbackFailure> {
        if page < 0 || page >= self.task_view_count(view)? { return Ok(false); }
        let card = view.child_at(page)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let axis = self.primary_axis();
        TaskView::with_result(&card, |task| {
            if task.view_id() != self.focused_task_id.get() { return Ok(false); }
            let adjustment = task.scroll_adjustment(self.orientation_handler.get(), true) as i32;
            let start = card.view().bounds()?[axis].wrapping_add(adjustment);
            let end = start.wrapping_add(card.view().measured_size()?[axis]);
            let scroll = view.scroll()?[axis];
            Ok(start >= scroll && end <= scroll.wrapping_add(view.measured_size()?[axis]))
        })
    }

    pub(super) fn clear_all_extra_page_spacing(&self) -> Result<i32, CallbackFailure> {
        if !self.grid_enabled.get() { return Ok(0); }
        let profile = self.activity()?.device_profile()?;
        let margin = profile.layout().overview_grid_side_margin;
        Ok((margin - self.paged.page_spacing()).max(0))
    }

    pub(in crate::quickstep::views) fn card_layout_profile(&self)
        -> Result<(Handler, Arc<crate::device_profile::DeviceProfile>), CallbackFailure> {
        Ok((self.orientation_handler.get(), self.activity()?.device_profile()?))
    }

    pub(super) fn primary_axis(&self) -> usize {
        usize::from(self.orientation_handler.get() != Handler::Portrait)
    }

    pub(super) unsafe fn update_task_sizes(&self, view: &View, grid_task: [i32; 4],
        is_tablet: bool, thumbnail_margin: i32) -> Result<(), CallbackFailure> {
        let scale = view.scale_x()?;
        let focused = self.focused_task_id.get();
        let task_width = self.task_width.get();
        let task_height = self.task_height.get();
        self.for_each_task_view(view, |task, child| {
            let (size, task_scale, box_y) = if is_tablet {
                let (width, height) = if task.view_id() == focused {
                    (task_width, task_height)
                } else {
                    (grid_task[2] - grid_task[0], grid_task[3] - grid_task[1])
                };
                ([width, height + thumbnail_margin], task_width as f32 / width as f32,
                    (height - task_height) as f32 / 2.0)
            } else {
                ([-1, -1], 1.0, 0.0)
            };
            task.set_task_size_transform(child, scale, task_scale, box_y)?;
            let params = child.layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if params.size()? != size {
                params.set_size_fields(size[0], size[1])?;
                child.set_layout_params(Some(&params))?;
            }
            Ok(())
        })
    }

    fn persistent_child_position(&self, view: &View, index: i32, scroll: i32,
        task_count: i32) -> Result<[f32; 4], CallbackFailure> {
        let child = view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut bounds = child.view().bounds()?.map(|value| value as f32);
        if index < task_count {
            let (translation, scale) = TaskView::with_result(&child, |task| Ok(task.persistent_position()))?;
            for index in 0..4 {
                bounds[index] += translation[index % 2];
            }
            bounds[1] += self.activity()?.device_profile()?.layout().overview_task_thumbnail_top_margin_px as f32;
            let pivot = [bounds[if self.paged.is_rtl() { 2 } else { 0 }], bounds[1]];
            for index in 0..4 {
                bounds[index] = pivot[index % 2] + (bounds[index] - pivot[index % 2]) * scale;
            }
        }
        let axis = self.primary_axis();
        bounds[axis] -= scroll as f32;
        bounds[axis + 2] -= scroll as f32;
        Ok(bounds)
    }

    fn horizontal_offset_size(&self, view: &View, child: i32, midpoint: i32,
        progress: f32, task_count: i32) -> Result<f32, CallbackFailure> {
        if progress == 0.0 {
            return Ok(0.0);
        }
        let axis = self.primary_axis();
        let (position, shift_start) = if midpoint >= 0 {
            let scroll = self.paged.scroll_for_page(view, midpoint)?
                .wrapping_add(view.scroll()?[axis])
                .wrapping_sub(self.paged.scroll_for_page(view, self.paged.current_page())?);
            let reference = self.persistent_child_position(view, midpoint, scroll, task_count)?;
            let position = self.persistent_child_position(view, child, scroll, task_count)?;
            (position, position[axis] < reference[axis])
        } else {
            let scroll = self.paged.scroll_for_page(view, child)?;
            (self.persistent_child_position(view, child, scroll, task_count)?, self.paged.is_rtl())
        };

        let start = position[axis];
        let end = position[axis + 2];
        let bounds = view.bounds()?;
        let size = (bounds[axis + 2] - bounds[axis]) as f32;
        let (desired, push, distance) = if shift_start {
            (start - end, &self.start_push_distance, -end)
        } else {
            (size, &self.end_push_distance, size - start)
        };
        let correction = match push.get() {
            Some(correction) => correction,
            None => {
                let mut translated = [0.0, 0.0, position[2] - position[0], position[3] - position[1]];
                translated[axis] += desired;
                translated[axis + 2] += desired;
                view.matrix()?.map_rect(&mut translated)?;
                let scale = if axis == 0 { view.scale_x()? } else { view.scale_y()? };
                let correction = if shift_start {
                    translated[axis + 2] / scale
                } else {
                    (translated[axis] - desired) / scale
                };
                push.set(Some(correction));
                correction
            }
        };
        Ok((distance - correction) * progress)
    }

    pub(super) fn apply_page_offsets(&self, view: &View) -> Result<(), CallbackFailure> {
        let curve = crate::image::class_fields()?.interpolator_fields.accel_0_75();
        let modal_progress = curve.get_interpolation(self.task_modalness.get());
        let count = view.child_count()?;
        if count == 0 {
            return Ok(());
        }
        let task_count = self.task_view_count(view)?;
        let adjacent_progress = self.adjacent_horizontal_offset.get();
        let modal_page = self.paged.current_page();
        if modal_progress != 0.0 && self.grid_enabled.get() {
            return Err(crate::boundary("Grid modal TaskView offsets require the selected row"));
        }

        // A live tile's hidden running page supplies a different offset anchor.
        // Attached static cards use the original absent-running-anchor path.
        let end = self.horizontal_offset_size(view, 0, -1, adjacent_progress, task_count)?;
        let modal_left = if modal_page > 0 {
            self.horizontal_offset_size(view, modal_page - 1, modal_page, modal_progress, task_count)?
        } else {
            0.0
        };
        let modal_right = if modal_page + 1 < count {
            self.horizontal_offset_size(view, modal_page + 1, modal_page, modal_progress, task_count)?
        } else {
            0.0
        };
        for page in 0..count {
            let child = view.child_at(page)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let delta = match page.cmp(&modal_page) {
                std::cmp::Ordering::Less => modal_left,
                std::cmp::Ordering::Equal => 0.0,
                std::cmp::Ordering::Greater => modal_right,
            };
            let offset = end + delta;
            if page < task_count {
                TaskView::with_result(&child, |task| {
                    task.set_primary_offset(child.view(), self.orientation_handler.get(), offset)
                })?;
            } else if self.primary_axis() == 0 {
                child.view().set_translation_x(offset)?;
            } else {
                child.view().set_translation_y(offset)?;
            }
        }
        self.update_curve_properties(view)
    }

    pub(super) fn update_curve_properties(&self, view: &View) -> Result<(), CallbackFailure> {
        let Some(first) = view.child_at(0)? else {
            return Ok(());
        };
        if first.view().measured_size()?[0] == 0 {
            return Ok(());
        }
        let axis = self.primary_axis();
        let scroll = view.scroll()?[axis];
        let padding = view.geometry()?;
        let padding = [padding[2 + axis], padding[4 + axis]];
        let (orientation, base_y) = self.clear_all_position()?;
        let spacing = self.paged.page_spacing();
        let grid_enabled = self.grid_enabled.get();
        let extra = self.clear_all_extra_page_spacing()?;
        let clear_alpha = self.with_clear_all(view, |clear| {
            let index = view.index_of_child(clear.view())?;
            let clear_scroll = self.paged.scroll_for_page(view, index)?;
            let button = clear.fields();
            button.on_recents_view_scroll(clear.view(), orientation, base_y, padding, scroll,
                clear_scroll, spacing + extra, grid_enabled)?;
            Ok(button.scroll_alpha())
        })?;
        self.actions(view).with_fields(|actions, _| actions.set_index_scroll_alpha(1.0 - clear_alpha))
    }

    pub(in crate::quickstep::views) fn clear_all_position(&self) -> Result<(Handler, f32), CallbackFailure> {
        let profile = self.activity()?.device_profile()?;
        let layout = profile.layout();
        let base_y = if profile.is_tablet {
            layout.overview_row_spacing as f32
        } else {
            layout.overview_task_thumbnail_top_margin_px as f32 / 2.0
        };
        Ok((self.orientation_handler.get(), base_y))
    }
}
