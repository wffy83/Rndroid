// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecentsView chooses which original cards hold thumbnail data on the main Looper.
use super::*;
use native_systemui_shared::thumbnail_data::ThumbnailData;

impl RecentsView {
    pub(super) unsafe fn load_visible_thumbnails(&self, view: &View, force: bool)
        -> Result<(), CallbackFailure> {
        let count = self.task_view_count(view)?;
        if count == 0 || self.task_list_change_id.get() == -1 { return Ok(()); }
        if !self.overview_enabled.get() && self.paged.scroller_is_finished()? {
            return unsafe { self.unload_thumbnails(view) };
        }
        if !view.is_attached_to_window()? || !self.paged.is_page_scrolls_initialized(view)? { return Ok(()); }
        let model = self.model.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let cache = model.thumbnail_cache()?;
        let icons = model.icon_cache()?;
        let rotation = self.orientation()?.recents_activity_rotation();
        let profile = self.activity()?.device_profile()?;
        let axis = self.primary_axis();
        let scroll = view.scroll()?[axis];
        let measured = view.measured_size()?[axis];
        let grid = self.grid_enabled.get() && profile.is_tablet;
        let mut center = self.paged.current_page();
        if !grid {
            let mut closest = i64::MAX;
            for page in 0..count {
                let distance = (i64::from(self.paged.scroll_for_page(view, page)?) - i64::from(scroll)).abs();
                if distance < closest {
                    center = page;
                    closest = distance;
                }
            }
        }
        let start = scroll - measured / 2;
        let end = scroll + measured + measured / 2;
        unsafe { self.for_each_task_view(view, |task, child| {
            let visible = if grid {
                let bounds = child.bounds()?;
                let (translation, scale) = task.persistent_position();
                let left = bounds[axis] as f32 + translation[axis];
                let right = left + (bounds[axis + 2] - bounds[axis]) as f32 * scale;
                left < end as f32 && right > start as f32
            } else {
                let page = view.index_of_child(child)?;
                (center.saturating_sub(2)..=center.saturating_add(2)).contains(&page)
            };
            task.thumbnail_visibility(child, visible.then_some((&cache, rotation, profile.is_tablet)), force)?;
            task.icon_visibility(child, visible.then_some(&icons))
        }) }
    }

    pub(super) unsafe fn unload_thumbnails(&self, view: &View) -> Result<(), CallbackFailure> {
        unsafe { self.for_each_task_view(view, |task, child| {
            task.thumbnail_visibility(child, None, false)?;
            task.icon_visibility(child, None)
        }) }
    }

    pub(super) unsafe fn apply_thumbnail_update(&self, view: &View, id: i32, thumbnail: &Arc<ThumbnailData>)
        -> Result<(), CallbackFailure> {
        if !self.handle_task_stack_changes.get() { return Ok(()); }
        unsafe { self.for_each_task_view(view, |task, child| task.thumbnail_changed(child, id, thumbnail)) }
    }
}
