// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ClearAllButton on the SAME Button/TextView superclass allocation.
//! The detached cold clear-all stays a Recents field, not an inserted task.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{recents_activity::{self, RecentsActivity}, task_view::cast_failure};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass,
    ViewOverrides, ViewOwner, ViewResult, ViewWeak};
use crate::{quickstep::{util::recents_oriented_state::Handler, views::recents_view::RecentsView},
};
use std::{cell::{OnceCell, RefCell}, sync::Arc};
pub(super) static CLASS: ViewClass<ClearAllButton> = ViewClass::new();
struct State {
    scroll_alpha: f32,
    content_alpha: f32,
    visibility_alpha: f32,
    dismiss_alpha: f32,
    fullscreen: f32,
    grid: f32,
    is_rtl: bool,
    normal_translation: f32,
    fullscreen_translation: f32,
    grid_translation: f32,
    grid_scroll_offset: f32,
    scroll_offset: f32,
    side_padding: i32,
}
pub struct ClearAllButton {
    dismiss_owner: OnceCell<ViewWeak<RecentsView>>,
    state: RefCell<State>,
    activity: RefCell<Option<Arc<dyn RecentsActivity>>>,
}
impl ClearAllButton {
    pub const NAME: &'static str = "com.android.quickstep.views.ClearAllButton";
    pub fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        activity: Arc<dyn RecentsActivity>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            dismiss_owner: OnceCell::new(),
            state: RefCell::new(State {
                scroll_alpha: 1.0,
                content_alpha: 1.0,
                visibility_alpha: 1.0,
                dismiss_alpha: 1.0,
                fullscreen: 1.0,
                grid: 1.0,
                is_rtl: false,
                normal_translation: 0.0,
                fullscreen_translation: 0.0,
                grid_translation: 0.0,
                grid_scroll_offset: 0.0,
                scroll_offset: 0.0,
                side_padding: 0,
            }),
            activity: RefCell::new(None),
        };
        let declaration = CLASS.declare::<ClearAllCallbacks>(fields, Self::NAME)
            .with_overlapping_rendering(false);
        let result = native_button_client::Button::new_subclass(
            context,
            attrs,
            &Self::NAME.to_utf16_vec(),
            declaration,
        )?;
        let button = CLASS.borrow(&result)?.ok_or_else(cast_failure)?;
        let rtl = result.view().layout_direction()? == 1;
        button.fields().state.borrow_mut().is_rtl = rtl;
        let activity = recents_activity::from_context(context, &activity)?;
        button.fields().activity.replace(Some(activity));
        drop(button);
        Ok(result)
    }
    pub(super) fn bind_dismiss_owner(&self, owner: ViewWeak<RecentsView>) -> Result<(), CallbackFailure> {
        self.dismiss_owner.set(owner).map_err(|_| crate::boundary("ClearAllButton already has a dismiss owner"))
    }

    pub(super) fn dismiss_owner(&self, owner: &ViewOwner<'_>)
        -> Result<native_view_client::OwnedView<RecentsView>, CallbackFailure> {
        self.dismiss_owner.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.upgrade(owner)
    }

    pub fn with_result<R>(
        view: &ViewResult,
        body: impl FnOnce(&Self) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let button = CLASS.borrow(view)?.ok_or_else(cast_failure)?;
        body(button.fields())
    }
    pub fn set_content_alpha(&self, view: &View, alpha: f32) -> Result<(), CallbackFailure> {
        let changed = {
            let mut state = self.state.borrow_mut();
            if state.content_alpha == alpha {
                false
            } else {
                state.content_alpha = alpha;
                true
            }
        };
        if changed {
            self.update_alpha(view)?;
        }
        Ok(())
    }
    pub fn set_fullscreen_progress(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.state.borrow_mut().fullscreen = value;
        self.apply_primary_translation(view)
    }
    pub fn set_grid_progress(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.state.borrow_mut().grid = value;
        self.apply_primary_translation(view)
    }
    fn apply_primary_translation(&self, view: &View) -> Result<(), CallbackFailure> {
        let Some(parent) = view.parent()? else { return Ok(()); };
        let recents = parent.as_view()?.ok_or_else(cast_failure)?;
        let (orientation, base_y) = RecentsView::with_view(&recents, |recents, _| recents.clear_all_position())?;
        let normal = {
            let state = self.state.borrow();
            state.normal_translation
                + if state.fullscreen > 0.0 { state.fullscreen_translation } else { 0.0 }
                + if state.grid > 0.0 { state.grid_translation } else { 0.0 }
        };
        match orientation {
            Handler::Portrait => view.set_translation_x(normal),
            Handler::Landscape | Handler::Seascape => view.set_translation_y(base_y + normal),
        }
    }

    pub(super) fn scroll_alpha(&self) -> f32 {
        self.state.borrow().scroll_alpha
    }
    pub(super) fn visibility_alpha(&self) -> f32 {
        self.state.borrow().visibility_alpha
    }
    pub(super) fn set_scroll_offset_primary(&self, offset: f32) {
        self.state.borrow_mut().scroll_offset = offset;
    }
    pub(super) fn scroll_adjustment(&self, fullscreen: bool, grid: bool) -> f32 {
        let state = self.state.borrow();
        let fullscreen_adjustment = if fullscreen { state.fullscreen_translation } else { 0.0 };
        let grid_adjustment = if grid { state.grid_translation + state.grid_scroll_offset } else { 0.0 };
        fullscreen_adjustment + grid_adjustment + state.scroll_offset
    }

    pub(super) fn on_recents_view_scroll(&self, view: &View,
        orientation: Handler, base_y: f32, padding: [i32; 2], scroll: i32,
        clear_scroll: i32, page_spacing: i32, grid_enabled: bool)
        -> Result<(), CallbackFailure> {
        let bounds = view.bounds()?;
        let extent = match orientation {
            Handler::Portrait => bounds[2] - bounds[0],
            Handler::Landscape | Handler::Seascape => bounds[3] - bounds[1],
        };
        if extent == 0 { return Ok(()); }
        let shift = (scroll.wrapping_sub(clear_scroll).wrapping_abs() as f32).min(extent as f32);
        let spacing = {
            let mut state = self.state.borrow_mut();
            state.side_padding = if state.is_rtl { padding[1] } else { -padding[0] } / 2;
            state.normal_translation = if state.is_rtl { -shift } else { shift };
            if !grid_enabled {
                state.normal_translation += state.side_padding as f32;
            }
            if state.is_rtl { -page_spacing } else { page_spacing }
        } as f32;
        self.apply_primary_translation(view)?;
        match orientation {
            Handler::Portrait => view.set_translation_y(base_y)?,
            Handler::Landscape | Handler::Seascape => view.set_translation_x(0.0)?,
        }
        let alpha = (clear_scroll as f32 + spacing - scroll as f32) / spacing;
        self.state.borrow_mut().scroll_alpha = if alpha < 0.0 { 0.0 } else { alpha };
        self.update_alpha(view)
    }
    pub fn set_visibility_alpha(
        &self,
        view: &View,
        alpha: f32,
    ) -> Result<(), CallbackFailure> {
        let changed = {
            let mut state = self.state.borrow_mut();
            if state.visibility_alpha == alpha {
                false
            } else {
                state.visibility_alpha = alpha;
                true
            }
        };
        if changed {
            self.update_alpha(view)?;
        }
        Ok(())
    }
    fn update_alpha(&self, view: &View) -> Result<(), CallbackFailure> {
        let alpha = {
            let state = self.state.borrow();
            state.scroll_alpha * state.content_alpha * state.visibility_alpha * state.dismiss_alpha
        };
        view.set_alpha(alpha)?;
        // Math.min(float,1) propagates NaN; a NaN alpha is never clickable.
        view.set_clickable(!alpha.is_nan() && alpha.min(1.0) == 1.0)
    }
}
struct ClearAllCallbacks;
impl ViewOverrides<ClearAllButton> for ClearAllCallbacks {
    const CALLBACKS: ViewCallbacks<ClearAllButton> = ViewCallbacks {
        on_rtl_properties_changed: Some(rtl_changed),
        ..ViewCallbacks::INHERITED
    };
}

fn rtl_changed(receiver: ViewCallback<'_, ClearAllButton>, direction: i32) -> Result<(), CallbackFailure> {
    let view = receiver.view();
    native_text_view_client::TextView::on_rtl_properties_changed_super(view, direction)?;
    let rtl = view.layout_direction()? == 1;
    receiver.fields().state.borrow_mut().is_rtl = rtl;
    Ok(())
}
