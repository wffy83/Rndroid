// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binding of the original pooled TaskView and GroupedTaskView members.
use super::{cast_failure, child, TaskKind, TaskView, CLASS};
use crate::device_profile::DeviceProfile;
use crate::quickstep::util::recents_oriented_state::Handler;
use crate::quickstep::views::task_thumbnail_view::TaskThumbnailView;
use native_activity_task_manager_sdk::RecentTaskInfo;
use native_handler_runtime::CallbackFailure;
use native_shell_recent_tasks_wire::{GroupedRecentTaskInfo, SplitBounds};
use native_view_client::{OwnedView, ScopedViewResult, View, ViewMember};
use crate::quickstep::{task_thumbnail_cache::TaskThumbnailCache, util::task_key_lru_cache::CacheKey};
use crate::quickstep::task_icon_cache::{IconRequest, TaskIconCacheReference, TaskIconData};
use native_drawable_client::Drawable;
use native_systemui_shared::thumbnail_data::ThumbnailData;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct TaskIconSlot {
    request: Option<IconRequest>,
    icon: Option<Drawable>,
    description: Option<Vec<u16>>,
    visible: bool,
    removed: bool,
}

#[derive(Clone)]
pub(in crate::quickstep::views) struct TaskCard {
    snapshot: RecentTaskInfo,
    device_locked: bool,
}

impl TaskCard {
    fn new(snapshot: &RecentTaskInfo, device_locked: bool) -> Self {
        Self { snapshot: snapshot.clone(), device_locked }
    }

    pub(in crate::quickstep::views) fn id(&self) -> i32 {
        self.snapshot.task_info().task_id()
    }

    fn identity(&self) -> (i32, i32) {
        (self.id(), self.snapshot.task_info().user_id())
    }

    pub(in crate::quickstep::views) fn description(&self) -> Option<Vec<u16>> {
        self.snapshot.task_info().description_label()
    }

    fn background(&self) -> i32 {
        self.snapshot.task_info().background_color()
    }
    fn thumbnail_binding(&self) -> (CacheKey, bool) {
        (CacheKey::from_task(self.snapshot.task_info()), self.device_locked)
    }
}

// Each binding retains the actual recent task snapshots and, for a pair, its
// original stage geometry. Both leases are replaced before the pool reuses it.
#[derive(Clone)]
pub(in crate::quickstep::views) struct TaskCardContent {
    first: TaskCard,
    second: Option<TaskCard>,
    split: Option<Arc<SplitBounds>>,
}

impl TaskCardContent {
    pub(in crate::quickstep::views) fn from_group(group: &GroupedRecentTaskInfo,
        mut device_locked: impl FnMut(i32) -> Result<bool, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        let tasks = group.tasks.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let first = tasks.first().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let second = tasks.get(1).and_then(Option::as_ref);
        if group.group_type == 3 {
            return Err(crate::boundary("DesktopTaskView needs the DesktopTask binding"));
        }
        let Some(second) = second else {
            return Ok(Self { first: TaskCard::new(first, device_locked(first.task_info().user_id())?),
                second: None, split: None });
        };
        let split = group.split_bounds.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (left, right) = if split.left_top_task_id == first.task_info().task_id() {
            (first, second)
        } else {
            (second, first)
        };
        Ok(Self { first: TaskCard::new(left, device_locked(left.task_info().user_id())?),
            second: Some(TaskCard::new(right, device_locked(right.task_info().user_id())?)), split: Some(split.clone()) })
    }

    pub(in crate::quickstep::views) fn is_grouped(&self) -> bool { self.second.is_some() }

    pub(super) fn split_bounds(&self) -> Option<Arc<SplitBounds>> {
        self.split.clone()
    }

    pub(in crate::quickstep::views) fn ids(&self) -> [i32; 2] {
        [self.first.id(), self.second.as_ref().map_or(-1, TaskCard::id)]
    }

    pub(in crate::quickstep::views) fn identity(&self) -> [Option<(i32, i32)>; 2] {
        [Some(self.first.identity()), self.second.as_ref().map(TaskCard::identity)]
    }
}

impl TaskView {
    pub(in crate::quickstep::views) unsafe fn update_orientation(&self, view: &View,
        orientation: Handler, profile: &DeviceProfile, focused: bool) -> Result<(), CallbackFailure> {
        if self.kind == TaskKind::Desktop {
            return Err(crate::boundary("Desktop task orientation requires its own task layout"));
        }
        let (top, size, margin, drawable_size) = {
            let layout = profile.layout();
            let drawable_size = if profile.is_tablet && !focused {
                layout.overview_task_icon_drawable_size_grid_px
            } else {
                layout.overview_task_icon_drawable_size_px
            };
            (layout.overview_task_thumbnail_top_margin_px, layout.overview_task_icon_size_px,
                layout.overview_task_margin_px, drawable_size)
        };
        let rtl = view.layout_direction()? == 1;
        let start = 0x0080_0003;
        let end = 0x0080_0005;
        let outside = size.wrapping_neg().wrapping_sub(margin / 2);
        let (gravity, margins, degrees) = match orientation {
            Handler::Portrait => (48 | 1, [0; 4], 0.0),
            Handler::Landscape => ((if rtl { start } else { end }) | 16, [0, top / 2, outside, 0], 90.0),
            Handler::Seascape => ((if rtl { end } else { start }) | 16, [outside, top / 2, 0, 0], 270.0),
        };
        let primary = child(&self.icon, view)?;
        let params = primary.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_frame_layout_client::FrameLayout::set_layout_params_gravity(&params, gravity)?;
        params.set_margin_fields(margins)?;
        params.set_size_fields(size, size)?;
        primary.view().set_layout_params(Some(&params))?;
        primary.view().set_rotation(degrees)?;
        unsafe { primary.fields().set_drawable_size(primary.view(), drawable_size, drawable_size) }?;

        let snapshot = child(&self.snapshot, view)?;
        let params = snapshot.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_frame_layout_client::FrameLayout::set_layout_params_top_margin(&params, top)?;
        snapshot.view().set_layout_params(Some(&params))?;

        if self.is_grouped() {
            let secondary = child(&self.icon_two, view)?;
            unsafe { secondary.fields().set_drawable_size(secondary.view(), drawable_size, drawable_size) }?;
            secondary.view().set_rotation(degrees)?;
        }
        Ok(())
    }
    pub(in crate::quickstep::views) fn with_result<T>(result: &ScopedViewResult<'_>,
        call: impl FnOnce(&TaskView) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        let task = CLASS.borrow(result)?.ok_or_else(cast_failure)?;
        call(task.fields())
    }

    pub(in crate::quickstep::views) fn task_identity(&self) -> [Option<(i32, i32)>; 2] {
        self.bound_tasks.borrow().as_ref().map_or([None; 2], TaskCardContent::identity)
    }

    pub(in crate::quickstep::views) fn task_info(&self, id: i32) -> Option<native_task_organizer_sdk::TaskInfo> {
        let binding = self.bound_tasks.borrow();
        let content = binding.as_ref()?;
        let card = [Some(&content.first), content.second.as_ref()].into_iter().flatten()
            .find(|card| card.id() == id);
        card.map(|card| card.snapshot.task_info().clone())
    }

    pub(in crate::quickstep::views) fn view_id(&self) -> i32 { self.task_view_id.get() }

    pub(in crate::quickstep::views) fn is_grouped(&self) -> bool {
        matches!(self.kind, TaskKind::Grouped)
    }

    pub(in crate::quickstep::views) unsafe fn bind(&self, view: &View, content: TaskCardContent,
        view_id: i32) -> Result<(), CallbackFailure> {
        if self.is_grouped() != content.is_grouped() || matches!(self.kind, TaskKind::Desktop) {
            return Err(cast_failure());
        }
        unsafe { self.clear_task_icons(view) }?;
        self.task_id_container.set(content.ids());
        self.task_view_id.set(view_id);
        let old = self.bound_tasks.replace(Some(content.clone()));
        drop(old);
        unsafe { self.bind_snapshot(view, &self.snapshot, Some(&content.first)) }?;
        if self.is_grouped() {
            unsafe { self.bind_snapshot(view, &self.snapshot_two, content.second.as_ref()) }?;
        } else {
            let activity = self.activity.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let margin = activity.overview_task_thumbnail_top_margin_px()?;
            let snapshot = child(&self.snapshot, view)?;
            let params = snapshot.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut edges = params.margins()?;
            if edges[1] != margin {
                edges[1] = margin;
                params.set_margin_fields(edges)?;
                snapshot.view().set_layout_params(Some(&params))?;
            }
        }
        self.update_description(view, &content)
    }

    unsafe fn bind_snapshot(&self, parent: &View, field: &std::cell::RefCell<Option<ViewMember<TaskThumbnailView>>>,
        card: Option<&TaskCard>) -> Result<(), CallbackFailure> {
        let receiver = child(field, parent)?;
        let view = receiver.view();
        let thumbnail = receiver.fields();
        unsafe { thumbnail.bind_task(view, card.map(TaskCard::thumbnail_binding)) }?;
        thumbnail.bind_background(view, card.map(TaskCard::background))?;
        unsafe { thumbnail.refresh_splash_icon(view, None, 1.0) }
    }

    pub(in crate::quickstep::views) unsafe fn thumbnail_visibility(&self, view: &View,
        load: Option<(&Arc<TaskThumbnailCache>, i32, bool)>, force: bool)
        -> Result<(), CallbackFailure> {
        unsafe { self.for_bound_thumbnails(view, |receiver| receiver.fields().update_visibility(receiver.result(), load, force)) }
    }

    pub(in crate::quickstep::views) unsafe fn thumbnail_changed(&self, view: &View, task: i32,
        data: &Arc<ThumbnailData>) -> Result<(), CallbackFailure> {
        unsafe { self.for_bound_thumbnails(view, |receiver| receiver.fields().on_snapshot_changed(receiver.view(), task, data)) }
    }

    pub(in crate::quickstep::views) unsafe fn icon_visibility(&self, view: &View, cache: Option<&TaskIconCacheReference>)
        -> Result<(), CallbackFailure> {
        let content = self.bound_tasks.borrow().clone();
        let Some(content) = content else { return Ok(()); };
        for (index, card) in [Some(&content.first), content.second.as_ref()].into_iter().enumerate() {
            let Some(card) = card else { continue; };
            if let Some(cache) = cache { unsafe { self.load_task_icon(view, index, card, cache) }?; }
            else {
                let mut icons = self.task_icons.borrow_mut();
                let slot = &mut icons[index];
                slot.request.take();
                let visible = std::mem::replace(&mut slot.visible, false);
                drop(icons);
                if visible { unsafe { self.set_task_icon(view, index, None) }?; }
            }
        }
        Ok(())
    }

    unsafe fn load_task_icon(&self, view: &View, index: usize, card: &TaskCard, cache: &TaskIconCacheReference)
        -> Result<(), CallbackFailure> {
        let mut icons = self.task_icons.borrow_mut();
        let slot = &mut icons[index];
        if slot.removed { return Ok(()); }
        if slot.visible && (slot.request.as_ref().is_some_and(IconRequest::is_pending) || slot.icon.is_some()) {
            return Ok(());
        }
        slot.visible = true;
        if let Some(icon) = slot.icon.clone() {
            drop(icons);
            return unsafe { self.set_task_icon(view, index, Some(&icon)) };
        }
        drop(icons);
        let receiver = self.own_view.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let key = CacheKey::from_task(card.snapshot.task_info());
        let id = self.view_id();
        let request = cache.load(card.snapshot.task_info(), Arc::new(move |icon, owner| {
            if !receiver.is_alive() { return Ok(false); }
            let receiver = receiver.upgrade(owner)?;
            unsafe { receiver.fields().publish_task_icon(receiver.view(), index, id, key, icon) }
        }))?;
        self.task_icons.borrow_mut()[index].request = Some(request);
        Ok(())
    }

    unsafe fn publish_task_icon(&self, view: &View, index: usize, view_id: i32, key: CacheKey,
        data: &TaskIconData) -> Result<bool, CallbackFailure> {
        {
            let icons = self.task_icons.borrow();
            if self.view_id() != view_id || !icons[index].visible || icons[index].removed { return Ok(false); }
        }
        let content = self.bound_tasks.borrow().clone();
        let Some(content) = content else { return Ok(false); };
        let card = if index == 0 { Some(&content.first) } else { content.second.as_ref() };
        if card.map(|card| CacheKey::from_task(card.snapshot.task_info())) != Some(key) { return Ok(false); }
        let icon = data.bitmap.new_icon(&view.context()?, 0)?.drawable().clone();
        unsafe { self.set_task_icon(view, index, Some(&icon)) }?;
        let mut icons = self.task_icons.borrow_mut();
        let slot = &mut icons[index];
        slot.request.take();
        slot.icon = Some(icon);
        slot.description = Some(data.description.clone());
        drop(icons);
        self.update_description(view, &content)?;
        Ok(true)
    }

    pub(in crate::quickstep::views) unsafe fn package_icon_changed(&self, view: &View, cache: &TaskIconCacheReference,
        package: &[u16], user: i32) -> Result<(), CallbackFailure> {
        let content = self.bound_tasks.borrow().clone();
        let Some(content) = content else { return Ok(()); };
        for (index, card) in [Some(&content.first), content.second.as_ref()].into_iter().enumerate() {
            let Some(card) = card else { continue; };
            let task = card.snapshot.task_info();
            if task.user_id() != user || task.base_intent_package().as_deref() != Some(package) { continue; }
            let mut icons = self.task_icons.borrow_mut();
            let slot = &mut icons[index];
            slot.icon.take();
            slot.description.take();
            slot.request.take();
            let visible = slot.visible;
            drop(icons);
            if visible { unsafe { self.load_task_icon(view, index, card, cache) }?; }
        }
        Ok(())
    }

    pub(in crate::quickstep::views) unsafe fn refresh_thumbnail_splash(&self, view: &View, fullscreen_scale: f32)
        -> Result<(), CallbackFailure> {
        let scale = (self.non_grid_scale() * fullscreen_scale).recip();
        let count = if self.is_grouped() { 2 } else { 1 };
        for (index, field) in [&self.snapshot, &self.snapshot_two].into_iter().take(count).enumerate() {
            let icon = self.task_icons.borrow()[index].icon.clone();
            let receiver = child(field, view)?;
            unsafe { receiver.fields().refresh_splash_icon(receiver.view(), icon.as_ref(), scale) }?;
        }
        Ok(())
    }

    unsafe fn clear_task_icons(&self, view: &View) -> Result<(), CallbackFailure> {
        let retired = std::mem::take(&mut *self.task_icons.borrow_mut());
        for (index, slot) in retired.into_iter().enumerate() {
            if slot.visible || slot.icon.is_some() { unsafe { self.set_task_icon(view, index, None) }?; }
        }
        Ok(())
    }

    pub(in crate::quickstep::views) fn stop_removed_task_loads(&self, view: &View, id: i32)
        -> Result<(), CallbackFailure> {
        let ids = self.task_id_container.get();
        for (task, slot) in ids.into_iter().zip(self.task_icons.borrow_mut().iter_mut()) {
            if task == id {
                slot.removed = true;
                slot.request.take();
            }
        }
        self.for_bound_thumbnails(view, |receiver| {
            receiver.fields().stop_removed_task_load(id);
            Ok(())
        })
    }

    unsafe fn set_task_icon(&self, parent: &View, index: usize, icon: Option<&Drawable>) -> Result<(), CallbackFailure> {
        let field = if index == 0 { &self.icon } else { &self.icon_two };
        let receiver = child(field, parent)?;
        unsafe { receiver.fields().set_drawable(receiver.view(), icon) }
    }

    fn for_bound_thumbnails(&self, view: &View, mut apply: impl FnMut(OwnedView<TaskThumbnailView>)
        -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        for field in [&self.snapshot, &self.snapshot_two].into_iter().take(if self.is_grouped() { 2 } else { 1 }) {
            apply(child(field, view)?)?;
        }
        Ok(())
    }

    fn update_description(&self, view: &View, content: &TaskCardContent)
        -> Result<(), CallbackFailure> {
        // TaskDescription gives an optional label. The accessibility text is
        // populated by TaskIconCache when that actual icon/label load finishes.
        let description = self.task_icons.borrow()[0].description.clone()
            .filter(|label| !label.is_empty()).or_else(|| content.first.description());
        view.set_content_description(description.as_deref())
    }

    pub(in crate::quickstep::views) unsafe fn recycle(&self, view: &View)
        -> Result<(), CallbackFailure> {
        unsafe { self.clear_task_icons(view) }?;
        let old = self.bound_tasks.take();
        drop(old);
        self.task_id_container.set([-1, -1]);
        self.task_view_id.set(-1);
        self.non_grid_scale.set(1.0);
        self.dismiss_scale.set(1.0);
        self.focus_transition_progress.set(0.0);
        self.stable_alpha.set(1.0);
        *self.transform.borrow_mut() = Default::default();
        self.is_clickable_as_live_tile.set(true);
        unsafe { self.bind_snapshot(view, &self.snapshot, None) }?;
        if self.is_grouped() {
            unsafe { self.bind_snapshot(view, &self.snapshot_two, None) }?;
        }
        view.set_translation_x(0.0)?;
        view.set_translation_y(0.0)?;
        view.set_scale_x(1.0)?;
        view.set_scale_y(1.0)?;
        view.set_alpha(1.0)?;
        view.set_content_description(None)
    }
}

impl TaskView {
    pub(in crate::quickstep::views) fn stable_alpha(&self) -> f32 { self.stable_alpha.get() }

    pub(in crate::quickstep::views) fn set_stable_alpha(&self, view: &View, alpha: f32)
        -> Result<(), CallbackFailure> {
        self.stable_alpha.set(alpha);
        view.set_alpha(alpha)
    }

    pub(in crate::quickstep::views) fn set_modalness(&self, _view: &View, modalness: f32)
        -> Result<(), CallbackFailure> {
        if modalness != 0.0 {
            return Err(crate::boundary("TaskView modal selection needs its original icon transition"));
        }
        Ok(())
    }

}
