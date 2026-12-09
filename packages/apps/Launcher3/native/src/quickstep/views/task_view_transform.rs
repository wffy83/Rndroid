// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskView's visual properties compose on the same card and thumbnail views.
use super::{child, TaskView};
use crate::quickstep::util::recents_oriented_state::Handler;
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView, View, ViewMember};
use std::cell::RefCell;

#[derive(Clone, Copy, Default)]
pub(super) struct TaskTransform {
    grid_progress: f32,
    grid: [f32; 2],
    non_grid: [f32; 2],
    box_y: f32,
    fullscreen_progress: f32,
    offset: [f32; 2],
    resistance: [f32; 2],
    dismiss: [f32; 2],
}

fn axis(handler: Handler, secondary: bool) -> usize {
    match handler {
        Handler::Portrait => usize::from(secondary),
        Handler::Landscape | Handler::Seascape => usize::from(!secondary),
    }
}

fn lerp(start: f32, end: f32, fraction: f32) -> f32 {
    start + (end - start) * fraction
}

impl TaskTransform {
    fn grid_fraction(self) -> f32 {
        ((self.grid_progress + 1.0) * std::f32::consts::PI).cos() / 2.0 + 0.5
    }

    fn persistent_translation(self) -> [f32; 2] {
        let fraction = self.grid_fraction();
        [
            lerp(self.non_grid[0], self.grid[0], fraction),
            self.box_y + lerp(self.non_grid[1], self.grid[1], fraction),
        ]
    }

    fn translation(self) -> [f32; 2] {
        let [x, y] = self.persistent_translation();
        [
            self.offset[0] + self.resistance[0] + self.dismiss[0] + x,
            self.offset[1] + self.resistance[1] + self.dismiss[1] + y,
        ]
    }

    fn persistent_scale(self, non_grid_scale: f32) -> f32 {
        lerp(non_grid_scale, 1.0, self.grid_fraction())
    }
}

impl TaskView {
    pub(in crate::quickstep::views) fn reset_transient_transform(&self, view: &View)
        -> Result<(), CallbackFailure> {
        {
            let mut transform = self.transform.borrow_mut();
            transform.offset = [0.0, 0.0];
            transform.resistance = [0.0, 0.0];
            transform.dismiss = [0.0, 0.0];
        }
        view.set_alpha(self.stable_alpha.get())?;
        self.update_translation(view)
    }

    pub(in crate::quickstep::views) fn secondary_dismiss_translation(&self, orientation: Handler) -> f32 {
        self.transform.borrow().dismiss[axis(orientation, true)]
    }

    pub(in crate::quickstep::views) fn set_secondary_dismiss_translation(&self, view: &View,
        orientation: Handler, translation: f32) -> Result<(), CallbackFailure> {
        self.transform.borrow_mut().dismiss[axis(orientation, true)] = translation;
        self.update_translation(view)
    }

    pub(in crate::quickstep::views) fn set_accessible_overlay(&self, view: &View, enabled: bool)
        -> Result<(), CallbackFailure> {
        if self.is_grouped() {
            return Ok(());
        }
        self.card_children(view, &self.snapshot, &self.snapshot_two, |child| {
            child.fields().set_overlay_enabled(enabled);
            Ok(())
        })
    }
    fn update_translation(&self, view: &View) -> Result<(), CallbackFailure> {
        let [x, y] = self.transform.borrow().translation();
        view.set_translation_x(x)?;
        view.set_translation_y(y)
    }

    pub(in crate::quickstep::views) fn persistent_position(&self) -> ([f32; 2], f32) {
        let properties = *self.transform.borrow();
        let scale = properties.persistent_scale(self.non_grid_scale.get());
        (properties.persistent_translation(), scale)
    }

    pub(in crate::quickstep::views) fn scroll_adjustment(&self, orientation: Handler, grid: bool) -> f32 {
        let transform = self.transform.borrow();
        if grid { transform.grid[0] } else { transform.non_grid[axis(orientation, false)] }
    }

    pub(in crate::quickstep::views) fn non_grid_scale(&self) -> f32 {
        self.non_grid_scale.get()
    }

    pub(in crate::quickstep::views) fn set_primary_offset(
        &self,
        view: &View,
        orientation: Handler,
        value: f32,
    ) -> Result<(), CallbackFailure> {
        self.transform.borrow_mut().offset[axis(orientation, false)] = value;
        self.update_translation(view)
    }

    pub(in crate::quickstep::views) fn set_secondary_resistance(
        &self,
        view: &View,
        orientation: Handler,
        value: f32,
    ) -> Result<(), CallbackFailure> {
        self.transform.borrow_mut().resistance[axis(orientation, true)] = value;
        self.update_translation(view)
    }

    pub(in crate::quickstep::views) fn set_grid_progress(
        &self,
        view: &View,
        parent_scale: f32,
        progress: f32,
    ) -> Result<(), CallbackFailure> {
        self.transform.borrow_mut().grid_progress = progress;
        self.update_translation(view)?;
        self.apply_task_scale(view, parent_scale)
    }

    pub(in crate::quickstep::views) fn set_task_size_transform(
        &self,
        view: &View,
        parent_scale: f32,
        non_grid_scale: f32,
        box_translation_y: f32,
    ) -> Result<(), CallbackFailure> {
        self.non_grid_scale.set(non_grid_scale);
        self.apply_task_scale(view, parent_scale)?;
        self.transform.borrow_mut().box_y = box_translation_y;
        self.update_translation(view)
    }

    fn apply_task_scale(&self, view: &View, parent_scale: f32)
        -> Result<(), CallbackFailure> {
        let (_, persistent_scale) = self.persistent_position();
        let scale = persistent_scale * self.dismiss_scale.get();
        view.set_scale_x(scale)?;
        view.set_scale_y(scale)?;
        self.update_snapshot_radius(view, parent_scale)
    }

    fn card_children<T>(&self, view: &View, primary: &RefCell<Option<ViewMember<T>>>,
        secondary: &RefCell<Option<ViewMember<T>>>,
        mut visit: impl FnMut(OwnedView<T>) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        visit(child(primary, view)?)?;
        if self.is_grouped() {
            visit(child(secondary, view)?)?;
        }
        Ok(())
    }

    pub(in crate::quickstep::views) fn update_snapshot_radius(&self, view: &View,
        parent_scale: f32) -> Result<(), CallbackFailure> {
        let params = self.fullscreen_params()?;
        let progress = self.transform.borrow().fullscreen_progress;
        params.set_progress(progress, parent_scale, view.scale_x()?);
        self.card_children(view, &self.snapshot, &self.snapshot_two, |child| {
            child.fields().set_fullscreen_params(child.view(), params.clone())
        })
    }

    pub(in crate::quickstep::views) fn set_fullscreen_progress(&self, view: &View,
        parent_scale: f32, progress: f32, animate_icons: bool) -> Result<(), CallbackFailure> {
        let progress = progress.clamp(0.0, 1.0);
        self.transform.borrow_mut().fullscreen_progress = progress;
        let visibility = if progress < 1.0 { 0 } else { 4 };
        self.card_children(view, &self.icon, &self.icon_two, |child| child.view().set_visibility(visibility))?;
        if animate_icons {
            self.set_icons_and_banner_progress(view, progress)?;
        }
        self.update_snapshot_radius(view, parent_scale)
    }

    fn set_icons_and_banner_progress(&self, view: &View, progress: f32) -> Result<(), CallbackFailure> {
        const SCALE_ICON_FRACTION: f32 = 120.0 / 700.0;
        let focus = 1.0 - progress;
        self.focus_transition_progress.set(focus);
        let phase = ((focus - (1.0 - SCALE_ICON_FRACTION)) / SCALE_ICON_FRACTION).clamp(0.0, 1.0);
        let alpha = crate::image::class_fields()?.interpolator_fields.fast_out_slow_in()?
            .get_interpolation(phase);
        self.card_children(view, &self.icon, &self.icon_two, |child| child.view().set_alpha(alpha))?;
        if let Some(toast) = self.digital_well_being.get() {
            toast.update_banner_offset(1.0 - alpha)?;
        }
        if self.is_grouped() {
            if let Some(toast) = self.digital_well_being_two.get() {
                toast.update_banner_offset(1.0 - alpha)?;
            }
        }
        Ok(())
    }

    pub(in crate::quickstep::views) unsafe fn set_task_thumbnail_splash_alpha(&self, view: &View,
        alpha: f32) -> Result<(), CallbackFailure> {
        self.card_children(view, &self.snapshot, &self.snapshot_two, |child| {
            unsafe { child.fields().set_splash_alpha(child.view(), alpha) }
        })
    }
}
