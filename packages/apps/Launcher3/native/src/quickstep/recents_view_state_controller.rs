// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher RecentsViewStateController properties on the same Overview hierarchy.
use crate::{anim::pending_animation::{AnimationEvents, FloatTarget, PendingAnimation},
    launcher::Launcher,launcher_state::LauncherState, states::state_animation_config::*,
    quickstep::views::recents_view::RecentsView,
    statemanager::state_manager::StateHandler};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewOwner};
use std::rc::{Rc, Weak};
pub struct RecentsViewStateController{
    launcher:Weak<Launcher>,
    recents:ViewMember<RecentsView>,
}
impl RecentsViewStateController{
    pub fn new(launcher: &Rc<Launcher>) -> Result<Rc<Self>, CallbackFailure> {
        let recents = launcher.overview_panel()?.member();
        Ok(Rc::new(Self { launcher: Rc::downgrade(launcher), recents }))
    }
}

impl RecentsViewStateController {
    fn launcher(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.launcher.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn with_recents<R>(
        &self, call: impl FnOnce(&RecentsView, &native_view_client::View) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let launcher = self.launcher()?;
        let owner = ViewOwner::on_handler(&launcher.handler)?;
        let recents = self.recents.acquire(&owner)?;
        call(recents.fields(), recents.view())
    }

    unsafe fn animate_property(
        &self,
        pending: &mut PendingAnimation,
        name: &str,
        end: f32,
        curve: &native_interpolator_client::Interpolator,
        get: unsafe fn(&RecentsView, &native_view_client::View) -> Result<f32, CallbackFailure>,
        set: unsafe fn(&RecentsView, &native_view_client::View, f32) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let weak = self.recents.weak_binding()?;
        let setter = weak.clone();
        let launcher = self.launcher()?;
        let reader_owner = launcher.handler.clone();
        let setter_owner = reader_owner.clone();
        let source = launcher.activity_source()?;
        pending.set_float(
            FloatTarget::new(weak.identity(),
                move || source.try_rooted().map(|value| value.is_some()),
                move || {
                    let recents = weak.upgrade(&ViewOwner::on_handler(&reader_owner)?)?;
                    unsafe { get(recents.fields(), recents.view()) }
                },
                move |value| {
                    let recents = setter.upgrade(&ViewOwner::on_handler(&setter_owner)?)?;
                    unsafe { set(recents.fields(), recents.view(), value) }
                },
            ),
            name, end, curve,
        )
    }

    pub(crate) unsafe fn animate_state(&self, state: LauncherState, configuration: &StateAnimationConfig,
        pending: &mut PendingAnimation) -> Result<(), CallbackFailure> {
        let launcher = self.launcher()?;
        let [scale, offset] = state.overview_scale_and_offset(&launcher)?;
        let statics = &launcher.class_statics().interpolator_fields;
        let linear = statics.linear();
        let cubic = native_interpolator_client::Interpolator::cubic(0.6, 0.0, 0.4, 1.0)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let quick_switch = state == LauncherState::QuickSwitchFromHome;
        let overview = matches!(state, LauncherState::Overview | LauncherState::QuickSwitchFromHome);
        unsafe { self.animate_property(pending, "recentsScale", scale, &configuration.interpolator(ANIM_OVERVIEW_SCALE, &linear),
            |_, view| view.scale_x(), RecentsView::set_recents_scale) }?;
        unsafe { self.animate_property(pending, "adjacentPageHorizontalOffset", offset,
            &configuration.interpolator(ANIM_OVERVIEW_TRANSLATE_X, &linear), |recents, _| Ok(recents.adjacent_offset()),
            RecentsView::set_adjacent_page_horizontal_offset) }?;
        unsafe { self.animate_property(pending, "taskSecondaryTranslation", 0.0,
            &configuration.interpolator(ANIM_OVERVIEW_TRANSLATE_Y, &linear), |recents, _| Ok(recents.secondary_translation()),
            RecentsView::set_task_secondary_translation) }?;
        unsafe { self.animate_property(pending, "contentAlpha", if overview { 1.0 } else { 0.0 },
            &configuration.interpolator(ANIM_OVERVIEW_FADE, &cubic), |recents, _| Ok(recents.content_alpha()),
            RecentsView::set_content_alpha) }?;
        unsafe { self.animate_property(pending, "taskModalness", 0.0,
            &configuration.interpolator(ANIM_OVERVIEW_MODAL, &linear), |recents, _| Ok(recents.modalness()),
            RecentsView::set_task_modalness) }?;
        let instant = native_interpolator_client::Interpolator::functional(|_| 1.0);
        let final_frame = native_interpolator_client::Interpolator::functional(|t| if t >= 1.0 { 1.0 } else { 0.0 });
        unsafe { self.animate_property(pending, "taskThumbnailSplashAlpha", if quick_switch { 1.0 } else { 0.0 }, &instant,
            |recents, _| Ok(recents.splash_alpha()), RecentsView::set_task_thumbnail_splash_alpha) }?;
        let grid = state.display_overview_tasks_as_grid(launcher.device_profile()?.is_tablet);
        unsafe { self.animate_property(pending, "recentsGridProgress", if grid { 1.0 } else { 0.0 },
            if grid { &instant } else { &final_frame }, |recents, _| Ok(recents.grid_progress()),
            RecentsView::set_recents_grid_progress) }?;
        let weak = self.recents.weak_binding()?;
        if overview {
            let frame = weak.clone();
            pending.add_frame_callback(move || {
                unsafe { RecentsView::with_view(&frame.rooted()?, |recents, view|
                    recents.overview_animation_frame(view)) }
            })?;
            unsafe { self.with_recents(|recents, view| recents.update_state_empty_message(view)) }?;
        }

        let owner = self.launcher.clone();
        pending.add_listener(&AnimationEvents::new(|| Ok(()), move |success| {
            if !success {
                return unsafe { RecentsView::with_view(&weak.rooted()?, |recents, view| recents.reset_overview(view)) };
            }
            if !overview {
                unsafe { RecentsView::with_view(&weak.rooted()?, |recents, view| recents.reset_task_visuals(view)) }?;
            }
            if let Some(owner) = owner.upgrade() {
                owner.depth_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .set_has_content_behind_launcher(overview);
            }
            Ok(())
        }))?;

        let elements = state.visible_elements(&launcher)?;
        unsafe { self.animate_property(pending, "clearAllVisibilityAlpha", if elements & (1 << 4) != 0 { 1.0 } else { 0.0 },
            &linear, RecentsView::clear_all_visibility_alpha, RecentsView::set_clear_all_visibility_alpha) }?;
        unsafe { self.animate_property(pending, "overviewActionsVisibilityAlpha", if elements & (1 << 3) != 0 { 1.0 } else { 0.0 },
            &configuration.interpolator(ANIM_OVERVIEW_ACTIONS_FADE, &linear),
            RecentsView::actions_visibility_alpha, RecentsView::set_actions_visibility_alpha) }?;
        unsafe { self.animate_property(pending, "fullscreenProgress", if quick_switch { 1.0 } else { 0.0 }, &linear,
            |recents, _| Ok(recents.fullscreen_progress()), RecentsView::set_fullscreen_progress) }
    }
}
impl StateHandler for RecentsViewStateController {
    unsafe fn set_state(&self, state: LauncherState) -> Result<(), CallbackFailure> {
        let launcher = self.launcher()?;
        let [scale, offset] = state.overview_scale_and_offset(&launcher)?;
        let quick_switch = state == LauncherState::QuickSwitchFromHome;
        let overview = matches!(state, LauncherState::Overview | LauncherState::QuickSwitchFromHome);
        unsafe { self.with_recents(|recents, view| {
            recents.set_recents_scale(view, scale)?;
            recents.set_adjacent_page_horizontal_offset(view, offset)?;
            recents.set_task_secondary_translation(view, 0.0)?;
            recents.set_content_alpha(view, if overview { 1.0 } else { 0.0 })?;
            recents.set_task_modalness(view, 0.0)?;
            let profile = launcher.device_profile()?;
            recents.set_recents_grid_progress(view, if state.display_overview_tasks_as_grid(profile.is_tablet) { 1.0 } else { 0.0 })?;
            recents.set_task_thumbnail_splash_alpha(view, if quick_switch { 1.0 } else { 0.0 })?;
            if overview {
                recents.update_state_empty_message(view)?;
                recents.reset_task_visuals(view)?;
            }
            Ok(())
        }) }?;
        let _setter = launcher.class_statics().property_setter_fields.initialize()?;
        let config = StateAnimationConfig::new();
        let elements = state.visible_elements(&launcher)?;
        let linear = launcher.class_statics().interpolator_fields.linear();
        self.with_recents(|recents, view| {
            recents.set_clear_all_visibility_alpha(view, if elements & (1 << 4) != 0 { 1.0 } else { 0.0 })
        })?;
        let _actions = launcher.actions_view()?;
        let _interpolator = config.interpolator(ANIM_OVERVIEW_ACTIONS_FADE, &linear);
        self.with_recents(|recents, view| {
            recents.set_actions_visibility_alpha(view, if elements & (1 << 3) != 0 { 1.0 } else { 0.0 })?;
            recents.set_fullscreen_progress(view, if quick_switch { 1.0 } else { 0.0 })
        })?;
        launcher.depth_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_has_content_behind_launcher(overview);
        let _builder = PendingAnimation::new(state.transition_duration(&launcher, true)?)?;
        Ok(())
    }
}
