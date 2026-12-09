// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DesktopTaskView's original post-super field prefix and cold inflation.
use super::{icon_view::IconView, recents_activity::RecentsActivity, task_view::child};
use super::task_view::TaskCard;
use crate::quickstep::task_thumbnail_cache::ThumbnailRequest;
use native_drawable_client::{Drawable, RoundRectShape};
use native_handler_runtime::CallbackFailure;
use native_view_client::{View, ViewMember};
use std::collections::BTreeMap;
use std::{cell::RefCell, sync::Arc};

pub(super) struct DesktopFields {
    tasks: RefCell<Option<Vec<TaskCard>>>,
    snapshot_views: RefCell<Option<Vec<ViewMember>>>,
    snapshot_view_map: RefCell<Option<BTreeMap<i32, ViewMember>>>,
    pending_thumbnail_requests: RefCell<Option<Vec<ThumbnailRequest>>>,
    background: RefCell<Option<ViewMember>>,
}
impl DesktopFields {
    pub(super) fn uninitialized() -> Self {
        Self {
            tasks: RefCell::new(None),
            snapshot_views: RefCell::new(None),
            snapshot_view_map: RefCell::new(None),
            pending_thumbnail_requests: RefCell::new(None),
            background: RefCell::new(None),
        }
    }
    pub(super) fn initialize(&self) {
        // Create the four original fields in declaration order after the superclass.
        *self.tasks.borrow_mut() = Some(Vec::new());
        *self.snapshot_views.borrow_mut() = Some(Vec::new());
        *self.snapshot_view_map.borrow_mut() = Some(BTreeMap::new());
        *self.pending_thumbnail_requests.borrow_mut() = Some(Vec::new());
    }
    pub(super) unsafe fn finish_inflate(
        &self,
        view: &View,
        activity: &Arc<dyn RecentsActivity>,
        radius: f32,
        icon: &RefCell<Option<ViewMember<IconView>>>,
    ) -> Result<(), CallbackFailure> {
        let background = view.find_view_by_id(crate::r::ID_BACKGROUND as i32)?;
        drop(self.background.replace(background.map(|result| result.into_member())));
        let margin = activity.overview_task_thumbnail_top_margin_px()?;
        let background = self.background.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let background_view = background.rooted()?;
        let params = background_view
            .view()
            .layout_params()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_frame_layout_client::FrameLayout::set_layout_params_top_margin(&params, margin)?;
        background_view.view().set_layout_params(Some(&params))?;

        let radii = [radius; 8];
        let shape = unsafe { RoundRectShape::new(Some(&radii), None, None) }?;
        let drawable = unsafe { Drawable::new_shape(Some(&shape)) }?;
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = view.context()?;
        let theme = context.theme()?;
        let color = resources
            .color_with_theme(crate::r::COLOR_SYSTEM_NEUTRAL2_300, theme.as_ref())
            .map_err(|error| error.into_callback_failure())?;
        unsafe { drawable.set_tint(color) }?;
        background_view.view().set_background(Some(&drawable))?;

        let context = view.context()?;
        let theme = context.theme()?;
        let desktop_icon = resources
            .drawable_with_theme(crate::r::DRAWABLE_IC_DESKTOP, theme.as_ref())?;
        let context = view.context()?;
        let theme = context.theme()?;
        let icon_background = resources
            .drawable_with_theme(crate::r::DRAWABLE_BG_CIRCLE, theme.as_ref())?;
        let layered =
            unsafe { Drawable::new_layer(Some(&[icon_background.as_ref(), desktop_icon.as_ref()])) }?;
        let icon = child(icon, view)?;
        unsafe { icon.fields().set_drawable(icon.view(), Some(&layered)) }
    }
}
