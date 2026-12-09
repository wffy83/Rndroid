// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original cold init/insets/listener order. Shared suppliers remain their
//! original owners; no null Model, replacement Root or reload bypass is used.
use super::super::overview_actions_view::{
    OverviewActionsView, DISABLED_SCROLLING, HIDDEN_ACTIONS_IN_MENU, HIDDEN_NON_ZERO_ROTATION,
    HIDDEN_NO_RECENTS, HIDDEN_NO_TASKS,
};
use super::*;
use crate::launcher_state::LauncherState;
use crate::quickstep::util::split_select_state_controller::SplitSelectStateController;
use crate::statemanager::state_manager::{StateListener, StateListenerBody};

impl RecentsView {
    pub(super) unsafe fn attached(&self, view: &View) -> Result<(), CallbackFailure> {
        view.on_attached_to_window_super()?;
        unsafe { self.update_task_stack_listener_state(view) }?;
        let model = self.model.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callbacks = self.model_callbacks.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        model.thumbnail_cache()?.high_res_loading_state().add_callback(Some(&callbacks))?;
        let activity = self.activity()?;
        let multiwindow = self.multiwindow_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let registered_view=self.original_view()?.result_in_source(view)?;
        activity.add_multi_window_mode_changed_listener(&multiwindow,&registered_view)?;
        drop(registered_view);
        let task_stack = self.task_stack_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::systemui::shared::system::task_stack_change_listeners::get_instance()?
            .register_listener(Some(&task_stack))?;
        let target = self.original_view()?.rooted()?;
        let applier = crate::quickstep::util::surface_transaction_applier::SurfaceTransactionApplier::new(
            &target, activity.application_context().source_binding(),
        )?;
        self.store_sync_applier(Some(applier))?;
        // Original mRemoteTargetHandles is null throughout this cold path.
        // Its for-each action consequently performs no transform assignment.
        crate::quickstep::recents_model::RecentsModel::get(&view.context()?)?
            .add_thumbnail_change_listener(Some(&callbacks))?;
        let pinned = self.pinned_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resident = self.resident_activity.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        pinned.set_activity_and_recents(Some(resident), Some(self.original_view()?))?;
        { crate::quickstep::system_ui_proxy::SystemUiProxy::get_for_launcher(&activity)?
            .set_pip_animation_listener(Some(pinned)) }?;
        self.orientation()?.init_listeners()?;
        self.orientation()?.set_rotation_watcher_enabled(self.overview_enabled.get())?;
        let overlay = self.overlay_factory.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        overlay.init_listeners();
        Ok(())
    }
    pub(super) unsafe fn detached(&self, view: &View) -> Result<(), CallbackFailure> {
        view.on_detached_from_window_super()?;
        unsafe { self.unload_thumbnails(view) }?;
        self.cancel_live_task_launch()?;
        self.cancel_rotation_fade(view)?;
        unsafe { self.cancel_dismissal(view) }?;
        unsafe { self.update_task_stack_listener_state(view) }?;
        let model = self.model.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callbacks = self.model_callbacks.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        model.thumbnail_cache()?.high_res_loading_state().remove_callback(Some(&callbacks));
        let activity = self.activity()?;
        let multiwindow = self.multiwindow_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        activity.remove_multi_window_mode_changed_listener(&multiwindow)?;
        let task_stack = self.task_stack_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::systemui::shared::system::task_stack_change_listeners::get_instance()?
            .unregister_listener(Some(&task_stack))?;
        self.store_sync_applier(None)?;
        self.execute_side_task_launch_callback()?;
        crate::quickstep::recents_model::RecentsModel::get(&view.context()?)?
            .remove_thumbnail_change_listener(Some(&callbacks));
        { crate::quickstep::system_ui_proxy::SystemUiProxy::get_for_launcher(&activity)?
            .set_pip_animation_listener(None) }?;
        let pinned = self.pinned_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        pinned.set_activity_and_recents(None, None)?;
        self.orientation()?.destroy_listeners()?;
        let overlay = self.overlay_factory.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        overlay.remove_listeners();
        // The original neither cancels workers/posts nor clears any pool.
        Ok(())
    }
    fn store_sync_applier(&self,incoming:Option<Arc<crate::quickstep::util::surface_transaction_applier::SurfaceTransactionApplier>>)
        ->Result<(),CallbackFailure>{
        let old=self.sync_applier.replace(incoming);drop(old);Ok(())
    }
    pub(super) fn execute_side_task_launch_callback(&self) -> Result<(), CallbackFailure> {
        let callback = self.side_task_launch_callback.take();
        callback.map_or(Ok(()), |(_, launch)| launch.complete())
    }
    pub unsafe fn init(
        &self,
        view: &View,
        actions: Option<ViewMember<OverviewActionsView>>,
        split: Option<Rc<SplitSelectStateController>>,
    ) -> Result<(), CallbackFailure> {
        let old = self.actions.replace(actions);
        drop(old);
        self.actions(view).with_fields(|actions, _actions_view| {
            actions.update_hidden_flags(HIDDEN_NO_TASKS, self.task_view_count(view)? == 0)
        })?;
        let old = self.split_controller.replace(split.as_ref().map(Rc::downgrade));
        drop(old);
        unsafe { self.set_content_alpha(view, 0.0) }
    }
    pub(super) fn actions<'source>(&self, view: &'source View)
        -> native_view_client::ViewFieldRead<'source, OverviewActionsView> {
        let member = self.actions.borrow();
        native_view_client::ViewFieldRead::capture(view, member.as_ref())
    }
    pub unsafe fn set_content_alpha(&self, view: &View, alpha: f32) -> Result<(), CallbackFailure> {
        if alpha == self.content_alpha.get() {
            return Ok(());
        }
        let alpha = if alpha.is_nan() {
            alpha
        } else {
            alpha.max(0.0).min(1.0)
        };
        self.content_alpha.set(alpha);
        self.for_each_task_view(view, |task, child| task.set_stable_alpha(child, alpha))?;
        self.with_clear_all(view, |clear| {
            clear.fields().set_content_alpha(clear.view(), self.content_alpha.get())
        })?;
        unsafe { self.empty
            .set_alpha(native_java_math_sdk::round_float(alpha * 255.0)) }?;
        self.actions(view)
            .with_fields(|actions, _actions_view| actions.set_content_alpha(self.content_alpha.get()))?;
        if alpha > 0.0 {
            self.set_visibility(view, 0)?;
        } else if !self.freeze_visibility.get() {
            self.set_visibility(view, 4)?;
        }
        Ok(())
    }
    pub fn set_visibility(
        &self,
        view: &View,
        visibility: i32,
    ) -> Result<(), CallbackFailure> {
        view.set_visibility(visibility)?;
        let (present, actions) = {
            let member = self.actions.borrow();
            (member.is_some(), native_view_client::ViewFieldRead::capture(view, member.as_ref()))
        };
        if present {
            actions.with_result_fields(|actions, actions_result| {
                actions.update_hidden_flags(HIDDEN_NO_RECENTS, visibility != 0)?;
                if visibility != 0 {
                    actions.update_disabled_flags(actions_result,DISABLED_SCROLLING, false)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
    pub unsafe fn apply_insets(
        &self,
        view: &View,
        insets: [i32; 4],
    ) -> Result<(), CallbackFailure> {
        self.paged.insets.set(insets);
        let activity = self.activity()?;
        let dp = activity.device_profile()?;
        let state = activity.state_manager()?.state();
        let grid = state.display_overview_tasks_as_grid(dp.is_tablet);
        if grid != self.grid_enabled.get() {
            self.grid_enabled.set(grid);
            if grid {
                return Err(crate::boundary(
                    "Recents focused-grid scroll alpha animation is outside cold Home",
                ));
            }
            view.request_layout()?;
        }
        if crate::config::feature_flags::FeatureFlags::enable_grid_only_overview(
            activity.application_context(),
        )? {
            self.actions(view).with_fields(|actions, _actions_view| {
                actions.update_hidden_flags(HIDDEN_ACTIONS_IN_MENU, dp.is_tablet)
            })?;
        }
        // Read the original scalar before the UI call; a MutexGuard argument
        // would otherwise stay live through requestLayout and its callbacks.
        let page_spacing = dp.layout().overview_page_spacing;
        self.paged.set_page_spacing(view, page_spacing)?;
        self.orientation()?.set_device_profile(dp.is_tablet)?;
        unsafe { self.update_orientation_handler(view, true) }?;
        let task = self.last_computed_task_size()?;
        self.actions(view)
            .with_fields(|actions, actions_view| actions.update_dimension(actions_view, dp, task))
    }
    pub(super) unsafe fn update_orientation_handler(
        &self,
        view: &View,
        force: bool,
    ) -> Result<(), CallbackFailure> {
        let orientation = self.orientation()?;
        let handler = orientation.orientation_handler();
        let old_handler = self.orientation_handler.replace(handler);
        let resources = view
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rtl = crate::utilities::Utilities::is_rtl(&resources)?;
        self.paged.set_orientation(self.primary_axis(),
            if handler == crate::quickstep::util::recents_oriented_state::Handler::Seascape {
                rtl
            } else {
                !rtl
            },
        );
        view.set_layout_direction(if self.paged.is_rtl() { 1 } else { 0 })?;
        self.with_clear_all(view, |clear| {
            clear.view().set_layout_direction(if self.paged.is_rtl() { 0 } else { 1 })?;
            let degrees = match handler {
                crate::quickstep::util::recents_oriented_state::Handler::Portrait => 0.0,
                crate::quickstep::util::recents_oriented_state::Handler::Landscape => 90.0,
                crate::quickstep::util::recents_oriented_state::Handler::Seascape => 270.0,
            };
            clear.view().set_rotation(degrees)
        })?;
        if force || handler != old_handler {
            self.activity()?
                .drag_layer()?
                .acquire_on_owner()?
                .fields()
                .recreate_controllers()?;
            self.on_orientation_changed()?;
            unsafe { self.reset_task_visuals(view) }?;
        }
        let landscape =
            orientation.touch_rotation() != 0 || orientation.recents_activity_rotation() != 0;
        self.actions(view).with_fields(|actions, _actions_view| {
            actions.update_hidden_flags(
                HIDDEN_NON_ZERO_ROTATION,
                !orientation.recents_activity_rotation_allowed() && landscape,
            )
        })?;
        unsafe { self.update_child_task_orientations(view) }?;
        unsafe { self.update_size_and_padding(view) }?;
        view.request_layout()?;
        if self.paged.is_page_scrolls_initialized(view)? {
            self.paged.set_current_page(view, self, self.paged.current_page(), self.paged.current_page())?;
        }
        Ok(())
    }

    pub(super) unsafe fn update_child_task_orientations(&self, view: &View) -> Result<(), CallbackFailure> {
        let (orientation, profile) = self.card_layout_profile()?;
        let focused = self.focused_task_id.get();
        unsafe { self.for_each_task_view(view, |task, child|
            task.update_orientation(child, orientation, profile.as_ref(), task.view_id() == focused)) }?;
        const TYPE_TASK_MENU: i32 = 1 << 11;
        if !self.orientation()?.recents_activity_rotation_allowed()
            && self.activity()?.top_open_floating_view(TYPE_TASK_MENU)?.is_some() {
            return Err(crate::boundary("The open task menu requires its rotation callback"));
        }
        Ok(())
    }
    pub(super) fn on_orientation_changed(&self) -> Result<(), CallbackFailure> {
        if self
            .activity()?
            .is_in_state(LauncherState::OverviewModalTask)?
        {
            return Err(crate::boundary(
                "Recents modal-state orientation animation is outside cold Home",
            ));
        }
        let controller = self
            .split_controller
            .borrow()
            .as_ref()
            .and_then(std::rc::Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if controller.is_split_select_active()? {
            return Err(crate::boundary(
                "Recents active split selection rotation is outside cold Home",
            ));
        }
        Ok(())
    }
    pub(crate) unsafe fn reset_task_visuals(&self, view: &View) -> Result<(), CallbackFailure> {
        self.for_each_task_view(view, |task, child| task.reset_transient_transform(child))?;
        self.update_curve_properties(view)?;
        if self.overview_enabled.get() && self.handle_task_stack_changes.get() {
            unsafe { self.reload_if_needed(view) }?;
        }
        self.set_task_modalness(view, 0.0)?;
        self.color_tint.set(0.0);
        let scrim = self.activity()?.scrim_view()?.rooted()?;
        if let Some(background) = scrim.view().background()? {
            background.set_tint_list(None)?;
        }
        Ok(())
    }
    pub(super) unsafe fn update_size_and_padding(&self, view: &View) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        let dp = activity.device_profile()?;
        let mut task = self.get_task_size(view)?;
        self.task_width.set(task[2].wrapping_sub(task[0]));
        self.task_height.set(task[3].wrapping_sub(task[1]));
        task[1] = task[1].wrapping_sub(dp.layout().overview_task_thumbnail_top_margin_px);
        let temporary = self
            .temp_rect
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        temporary.set(task)?;
        let insets = self.paged.insets.get();
        view.set_padding([
            task[0].wrapping_sub(insets[0]),
            task[1].wrapping_sub(insets[1]),
            dp.width_px.wrapping_sub(insets[2]).wrapping_sub(task[2]),
            dp.height_px.wrapping_sub(insets[3]).wrapping_sub(task[3]),
        ])?;
        let strategy = self.strategy()?;
        let grid = strategy
            .calculate_grid_size(activity.device_profile()?.as_ref(), activity.application_context())?;
        let grid_rect = self
            .last_grid_size
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        grid_rect.set(grid)?;
        let context = activity.base.constructor_context()?;
        let grid_task = strategy.calculate_grid_task_size(
            &context,
            activity.application_context(),
            activity.device_profile()?.as_ref(),
            self.orientation()?.orientation_handler(),
        )?;
        let grid_rect = self
            .last_grid_task_size
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        grid_rect.set(grid_task)?;
        if crate::image::class_fields()?
            .desktop_task_fields
            .proto_two_enabled()?
        {
            let desktop = strategy.calculate_focus_task_size(
                &context,
                activity.application_context(),
                activity.device_profile()?.as_ref(),
            )?;
            let desktop_rect = self
                .last_desktop_task_size
                .borrow()
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            desktop_rect.set(desktop)?;
        }
        self.grid_vertical_diff
            .set(grid_task[1].wrapping_sub(self.last_computed_task_size()?[1]) as f32);
        // These are two original scalar reads, not two overlapping borrows
        // of the same non-recursive DP mutex in one argument expression.
        let thumbnail_top_margin = dp.layout().overview_task_thumbnail_top_margin_px;
        let row_spacing = dp.layout().overview_row_spacing;
        self.row_height_diff.set(
            grid_task[3]
                .wrapping_sub(grid_task[1])
                .wrapping_add(thumbnail_top_margin)
                .wrapping_add(row_spacing) as f32,
        );
        unsafe { self.update_task_sizes(view, grid_task, dp.is_tablet, thumbnail_top_margin) }
    }
    pub fn last_computed_task_size(&self) -> Result<[i32; 4], CallbackFailure> {
        let rect = self
            .last_task_size
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        rect.values()
    }
    pub(super) fn register_state_listener(
        &self,
        activity: &Rc<Launcher>,
        view: &ViewResult,
    ) -> Result<(), CallbackFailure> {
        let listener = StateListener::new(
            RecentsStateListener {
                view: view.weak_binding()?,
            },
            activity.activity_source()?,
        );
        activity.state_manager()?.add_state_listener(&listener)
    }
    pub(super) fn initialize_multiwindow_listener(&self)->Result<(),CallbackFailure>{
        let listener=crate::launcher::multi_window::MultiWindowListener::new(
            MultiWindowCallback{view:self.original_view()?});
        let old=self.multiwindow_listener.replace(Some(listener));drop(old);Ok(())
    }
    pub unsafe fn set_layout_rotation(
        &self,
        view: &View,
        touch: i32,
        display: i32,
    ) -> Result<(), CallbackFailure> {
        if self.orientation()?.update(touch, display) {
            unsafe { self.prepare_for_rotation(view) }?;
            unsafe { self.update_orientation_handler(view, true) }?;
        }
        Ok(())
    }
}
pub(crate) struct MultiWindowCallback {
    view: ViewWeak,
}
impl MultiWindowCallback {
    pub unsafe fn changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let root = self.view.rooted()?;
        unsafe { RecentsView::with_view(&root, |recents, view| {
            let orientation = recents.orientation()?;
            orientation.set_multi_window_mode(enabled)?;
            recents.set_layout_rotation(
                view,
                orientation.touch_rotation(),
                orientation.display_rotation()?,
            )?;
            recents.update_child_task_orientations(view)?;
            if !enabled && recents.overview_enabled.get() {
                recents.reload_if_needed(view)?;
            }
            Ok(())
        }) }
    }
}
impl crate::launcher::multi_window::MultiWindowListenerBody for MultiWindowCallback{
    unsafe fn changed(&self,enabled:bool)->Result<(),CallbackFailure>{unsafe { MultiWindowCallback::changed(self,enabled) }}
}
struct RecentsStateListener {
    view: ViewWeak,
}
impl StateListenerBody for RecentsStateListener {
    fn start(
        &self,
        _same: &Rc<StateListener>,
        state: LauncherState,
    ) -> Result<(), CallbackFailure> {
        unsafe {
            RecentsView::with_view(&self.view.rooted()?, |overview, view|
                overview.start_overview_state(view, state))
        }
    }
    fn complete(
        &self,
        _same: &Rc<StateListener>,
        state: LauncherState,
    ) -> Result<(), CallbackFailure> {
        unsafe {
            RecentsView::with_view(&self.view.rooted()?, |overview, view|
                overview.finish_overview_state(view, state))
        }
    }
}
