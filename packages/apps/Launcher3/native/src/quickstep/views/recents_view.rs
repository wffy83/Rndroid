// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherRecentsView's original MAIN declaration on its SAME PagedView.
//! Pooled descendants are separate resident declarations; this mother payload
//! is never borrowed on the non-Looper ViewPool constructor workers.
mod constructor;
mod lifecycle;
mod normal_state;
mod overview_state;
mod task_cards;
mod thumbnails;
mod dismissal;
pub(crate) use dismissal::DismissedCard;
mod rotation;
mod live_task_launch;
mod keyboard;
mod card_layout;
pub(crate) mod model_callbacks;
use super::{
    clear_all_button::ClearAllButton,
    pinned_stack_animation_listener::PinnedStackAnimationListener,
    recents_activity::RecentsActivity, recents_empty_state::EmptyState,
    task_view::TaskView,
};
use crate::{
    launcher::Launcher,
    paged_view::{PagedView, PagedViewHost, ScrollAction},
    quickstep::{
        base_activity_interface::BaseActivityInterface, recents_filter_state::RecentsFilterState,
        task_overlay_factory::TaskOverlayFactory,
        util::recents_oriented_state::RecentsOrientedState,
    },
    util::view_pool::ViewPool,
};
use native_handler_runtime::CallbackFailure;
use native_interaction_jank_monitor_sdk::InteractionJankMonitor;
use native_view_client::{OwnedView, View, ViewClass, ViewMember, ViewResult, ViewWeak};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
};
const CUJ_RECENTS_SCROLLING: i32 = 65;
pub(crate) static CLASS: ViewClass<RecentsView> = ViewClass::new();
pub struct RecentsView {
    paged: PagedView,
    activity: RefCell<Option<Weak<Launcher>>>,
    resident_activity: RefCell<Option<Arc<dyn RecentsActivity>>>,
    view: RefCell<Option<ViewWeak>>,
    size_strategy: RefCell<Option<Arc<BaseActivityInterface>>>,
    orientation: RefCell<Option<Arc<RecentsOrientedState>>>,
    orientation_handler: Cell<crate::quickstep::util::recents_oriented_state::Handler>,
    // Original nullable fields. Cold Home has no animation-target producer;
    // reads still consult these actual members rather than hardcoding null.
    recents_animation_controller: RefCell<Option<Arc<crate::quickstep::task_animation_manager::RecentsAnimationController>>>,
    remote_target_handles: RefCell<Option<Arc<crate::quickstep::task_animation_manager::RecentsAnimationTargets>>>,
    live_task_launch: RefCell<Option<Rc<native_value_animator_client::AnimatorSet>>>,
    swipe_down_should_launch_app: Cell<bool>,
    model: RefCell<Option<Arc<crate::quickstep::recents_model::RecentsModel>>>,
    model_callbacks: RefCell<Option<Arc<model_callbacks::RecentsCallbacks>>>,
    task_stack_listener: RefCell<Option<crate::systemui::shared::system::task_stack_change_listeners::Listener>>,
    idp: RefCell<Option<Arc<crate::invariant_device_profile::InvariantDeviceProfile>>>,
    clear_all: RefCell<Option<ViewMember<ClearAllButton>>>,
    task_pool: RefCell<Option<Arc<ViewPool<TaskView>>>>,
    grouped_pool: RefCell<Option<Arc<ViewPool<TaskView>>>>,
    desktop_pool: RefCell<Option<Arc<ViewPool<TaskView>>>>,
    overlay_factory: RefCell<Option<Arc<TaskOverlayFactory>>>,
    actions: RefCell<Option<ViewMember<super::overview_actions_view::OverviewActionsView>>>,
    multiwindow_listener: RefCell<Option<Arc<crate::launcher::multi_window::MultiWindowListener>>>,
    // Launcher owns SplitSelectStateController (which reaches this view through its
    // StateManager handlers); the view's setSplitSelectStateController edge is weak.
    split_controller: RefCell<
        Option<
            std::rc::Weak<crate::quickstep::util::split_select_state_controller::SplitSelectStateController>,
        >,
    >,
    sync_applier: RefCell<
        Option<Arc<crate::quickstep::util::surface_transaction_applier::SurfaceTransactionApplier>>,
    >,
    side_task_launch_callback: RefCell<Option<(i32, crate::quickstep_transition_manager::app_launch::TaskLaunch)>>,
    pinned_listener: RefCell<Option<Arc<PinnedStackAnimationListener>>>,
    split_unsupported_toast: RefCell<Option<native_toast_sdk::ToastMember>>,
    empty: EmptyState,
    // Actual independent field initializer objects, in original source order.
    last_task_size: RefCell<Option<native_rect_client::Rect>>,
    last_grid_size: RefCell<Option<native_rect_client::Rect>>,
    last_grid_task_size: RefCell<Option<native_rect_client::Rect>>,
    last_desktop_task_size: RefCell<Option<native_rect_client::Rect>>,
    temp_rect: RefCell<Option<native_rect_client::Rect>>,
    temp_rect_f: RefCell<Option<native_geometry_client::RectF>>,
    temp_point_f: RefCell<Option<native_geometry_client::PointF>>,
    temp_matrix: RefCell<Option<native_graphics_matrix_sdk::Matrix>>,
    temp_float: RefCell<Option<Box<[f32]>>>,
    scroll_listeners: RefCell<Option<Vec<crate::util::runnable_list::Runnable>>>,
    clear_all_dead_zone: RefCell<Option<native_rect_client::Rect>>,
    task_dead_zone: RefCell<Option<native_rect_client::Rect>>,
    top_row_ids: RefCell<Option<crate::util::int_set::IntSet>>,
    invalid_task_ids: RefCell<Option<Box<[i32]>>>,
    filter: RefCell<Option<RecentsFilterState>>,
    scroll_haptic_gap: Cell<i32>,
    fast_fling_velocity: Cell<f32>,
    split_placeholder_size: Cell<i32>,
    split_placeholder_inset: Cell<i32>,
    squared_touch_slop: Cell<f32>,
    touch_down_to_start_home: Cell<bool>,
    down_position: Cell<[i32; 2]>,
    clamped_scroll_bound: Cell<i32>,
    tinting_color: Cell<i32>,
    overview_enabled: Cell<bool>,
    handle_task_stack_changes: Cell<bool>,
    content_alpha: Cell<f32>,
    fullscreen_progress: Cell<f32>,
    task_modalness: Cell<f32>,
    freeze_visibility: Cell<bool>,
    grid_enabled: Cell<bool>,
    overlay_enabled: Cell<bool>,
    select_enabled: Cell<bool>,
    show_grid_last_layout: Cell<bool>,
    running_task_id: Cell<i32>,
    running_animation_task: Cell<Option<(i32, i32)>>,
    focused_task_id: Cell<i32>,
    ignore_reset_task_id: Cell<i32>,
    task_list_change_id: Cell<i32>,
    task_load_request: RefCell<Option<Arc<std::sync::atomic::AtomicI32>>>,
    pending_dismissal: RefCell<Option<dismissal::Dismissal>>,
    deferred_dismiss_load: RefCell<Option<crate::quickstep::recent_tasks_list::Tasks>>,
    dismissal_generation: Cell<u64>,
    rotation_fade: RefCell<Option<Rc<rotation::RotationFade>>>,
    next_task_view_id: Cell<i32>,
    load_plan_ever_applied: Cell<bool>,
    split_hidden_index: Cell<i32>,
    task_width: Cell<i32>,
    task_height: Cell<i32>,
    grid_vertical_diff: Cell<f32>,
    row_height_diff: Cell<f32>,
    start_push_distance: Cell<Option<f32>>,
    end_push_distance: Cell<Option<f32>>,
    adjacent_horizontal_offset: Cell<f32>,
    task_secondary_translation: Cell<f32>,
    grid_progress: Cell<f32>,
    thumbnail_splash_alpha: Cell<f32>,
    color_tint: Cell<f32>,
}
impl RecentsView {
    pub(crate) const NAME: &'static str = "com.android.quickstep.views.LauncherRecentsView";

    pub(crate) fn with_view<R>(
        result: &native_view_client::ScopedViewResult<'_>,
        call: impl FnOnce(&Self, &View) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let receiver = CLASS.borrow(result)?.ok_or_else(super::task_view::cast_failure)?;
        call(receiver.fields(), receiver.view())
    }

    fn activity(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.activity
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn original_view(&self) -> Result<ViewWeak, CallbackFailure> {
        self.view
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn orientation(&self) -> Result<Arc<RecentsOrientedState>, CallbackFailure> {
        self.orientation
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn strategy(&self) -> Result<Arc<BaseActivityInterface>, CallbackFailure> {
        self.size_strategy
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn with_clear_all<R>(
        &self, view: &View, use_button: impl FnOnce(&OwnedView<ClearAllButton>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let member = self.clear_all.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let button = member.acquire(&view.owner())?;
        use_button(&button)
    }
    /// Same public task-count loop condition, not the detached pool slot count.
    pub(crate) fn task_view_count(&self, view: &View) -> Result<i32, CallbackFailure> {
        let count = view.child_count()?;
        self.with_clear_all(view, |clear_all| Ok(if view.index_of_child(clear_all.view())? != -1 {
            count.wrapping_sub(1)
        } else {
            count
        }))
    }
    unsafe fn update_task_stack_listener_state(&self, view: &View) -> Result<(), CallbackFailure> {
        let enabled = self.overview_enabled.get()
            && view.is_attached_to_window()?
            && view.window_visibility()? == 0;
        if enabled != self.handle_task_stack_changes.get() {
            self.handle_task_stack_changes.set(enabled);
            if enabled {
                unsafe { self.reload_if_needed(view) }?;
            } else if self.task_load_request.borrow_mut().take().is_some() {
                self.task_list_change_id.set(-1);
            }
        }
        Ok(())
    }
    pub unsafe fn layout(&self, view: &View, changed: bool) -> Result<(), CallbackFailure> {
        if !self.overview_enabled.get() && !self.paged.is_first_layout() {
            return Ok(());
        }
        self.show_grid_last_layout.set(self.grid_enabled.get());
        let clear = self.with_clear_all(view, |clear| view.index_of_child(clear.view()))?;
        let extra_spacing = self.clear_all_extra_page_spacing()?;
        unsafe { self.paged.layout(view, self, &|from, to| {
            if from == clear || to == clear { extra_spacing } else { 0 }
        }) }?;
        unsafe { self.empty.update_ui(view, changed) }?;
        let task = self.get_task_size(view)?;
        let activity = self.activity()?;
        let pivot = BaseActivityInterface::fullscreen_pivot(
            activity.application_context(),
            activity.device_profile()?.as_ref(),
            task,
        )?;
        let point = self
            .temp_point_f
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        point.set(pivot)?;
        view.set_pivot_x(pivot[0])?;
        view.set_pivot_y(pivot[1])?;
        // Original setTaskModalness stores, updates offsets, then iterates tasks.
        self.set_task_modalness(view, self.task_modalness.get())?;
        self.start_push_distance.set(None);
        self.end_push_distance.set(None);
        self.update_page_offsets(view)?;
        unsafe { self.load_visible_thumbnails(view, false) }?;
        // Original remote-handle array is null throughout this path.
        view.set_important_for_accessibility(if self.task_modalness.get() > 0.0 {
            2
        } else {
            0
        })
    }
    pub(crate) fn max_scale_for_fullscreen(&self, view: &View, launcher: &Launcher)
        -> Result<f32, CallbackFailure> {
        let [left, top, right, bottom] = self.get_task_size(view)?;
        let profile = launcher.device_profile()?;
        let [width, height] = crate::quickstep::base_activity_interface::BaseActivityInterface::task_dimension(
            launcher.application_context(), &profile)?;
        Ok((width / (right - left) as f32).min(height / (bottom - top) as f32))
    }

    pub(crate) fn get_task_size(&self, _view: &View) -> Result<[i32; 4], CallbackFailure> {
        let activity = self.activity()?;
        let dp = activity.device_profile()?;
        let rect = self.strategy()?.calculate_task_size(
            &activity.base.constructor_context()?,
            activity.application_context(),
            &dp,
            self.orientation_handler.get(),
        )?;
        let last = self
            .last_task_size
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        last.set(rect)?;
        let temporary = self
            .temp_rect
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        temporary.set(rect)?;
        Ok(rect)
    }
    pub fn set_task_modalness(&self, view: &View, value: f32) -> Result<(), CallbackFailure> {
        self.task_modalness.set(value);
        self.update_page_offsets(view)?;
        self.for_each_task_view(view, |task, child| task.set_modalness(child, value))?;
        let orientation = self.orientation()?;
        let landscape =
            !orientation.recents_activity_rotation_allowed() && orientation.touch_rotation() != 0;
        self.actions(view).with_fields(|actions, _actions_view| {
            actions.update_hidden_flags(
                super::overview_actions_view::HIDDEN_NON_ZERO_ROTATION,
                value < 1.0 && landscape,
            )
        })
    }
    fn update_page_offsets(&self, view: &View) -> Result<(), CallbackFailure> {
        self.apply_page_offsets(view)
    }
}
impl PagedViewHost for RecentsView {
    fn update_dragged_on_down(&self, view: &View,
        event: native_motion_event_client::BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure> {
        self.paged.update_dragged_on_down(view, self, event)
    }
    fn determine_scrolling_start(&self, view: &View,
        event: native_motion_event_client::BorrowedMotionEvent<'_>) -> Result<(), CallbackFailure> {
        if self.task_modalness.get() <= 0.0 {
            self.paged.determine_scrolling_start(view, self, event, 1.0)?;
        }
        Ok(())
    }
    fn panel_count(&self) -> Result<i32, CallbackFailure> {
        Ok(1)
    }
    fn is_workspace(&self) -> bool {
        false
    }
    fn original_simple_class_name(&self) -> &str {
        "LauncherRecentsView"
    }
    fn notify_page_switch_listener(
        &self,
        _view: &View,
        _previous: i32,
    ) -> Result<(), CallbackFailure> {
        self.paged.notify_page_switch_listener()
    }
    fn on_page_end_transition(&self, view: &View) -> Result<(), CallbackFailure> {
        self.paged.on_page_end_transition(view)?;
        if !self.activity()?.device_profile()?.is_tablet &&
            self.with_clear_all(view, |clear| clear.view().alpha())? != 1.0 {
            self.set_actions_scrolling(view, false)?;
        }
        if self.paged.next_page() > 0 {
            self.swipe_down_should_launch_app.set(true);
        }
        InteractionJankMonitor::get_instance()?.end(CUJ_RECENTS_SCROLLING)?;
        self.update_card_overlays(view)
    }
    fn on_page_begin_transition(&self, view: &View) -> Result<(), CallbackFailure> {
        if !self.activity()?.device_profile()?.is_tablet {
            self.set_actions_scrolling(view, true)?;
        }
        if self.overview_enabled.get() {
            InteractionJankMonitor::get_instance()?.begin(view.as_reference(), CUJ_RECENTS_SCROLLING)?;
        }
        Ok(())
    }
    fn defer_scroll_action(&self, view: &View, action: ScrollAction) -> Result<(), CallbackFailure> {
        let owner = self.original_view()?;
        self.paged.run_on_page_scrolls_initialized(view, Rc::new(move || {
            RecentsView::with_view(&owner.rooted()?, |recents, view| {
                recents.paged.run_scroll_action(view, recents, action)
            })
        }))
    }
    fn scroll_bounds(&self, view: &View, paged: &PagedView) -> Result<[i32; 2], CallbackFailure> {
        if self.task_view_count(view)? == 0 { return Ok([0, paged.compute_max_scroll(view)?]); }
        let mut first = 0;
        if self.show_grid_last_layout.get() {
            self.for_each_task_view(view, |task, child| {
                if task.view_id() == self.focused_task_id.get() {
                    first = view.index_of_child(child)?;
                }
                Ok(())
            })?;
        }
        let last = self.with_clear_all(view, |clear| view.index_of_child(clear.view()))?;
        let bounds = [paged.scroll_for_page(view, first)?, paged.scroll_for_page(view, last)?];
        Ok(if paged.is_rtl() { [bounds[1], bounds[0]] } else { bounds })
    }
    fn adjust_page_scrolls(&self, view: &View, scrolls: &mut [i32])
        -> Result<(), CallbackFailure> {
        let axis = self.primary_axis();
        let task_count = self.task_view_count(view)? as usize;
        let grid = self.grid_enabled.get();
        let rtl = self.paged.is_rtl();
        let fullscreen = self.fullscreen_progress.get() > 0.0;
        let mut last_scroll = 0;
        self.with_clear_all(view, |clear| {
            let index = view.index_of_child(clear.view())? as usize;
            if let Some(scroll) = scrolls.get_mut(index) {
                let bounds = clear.view().bounds()?;
                let size = bounds[axis + 2] - bounds[axis];
                let button = clear.fields();
                let task_size = [self.task_width.get(), self.task_height.get()][axis];
                let difference = task_size - size;
                button.set_scroll_offset_primary(if rtl { difference } else { -difference } as f32);
                *scroll = scroll.wrapping_add(button.scroll_adjustment(fullscreen, grid) as i32);
                let distance = size + self.clear_all_extra_page_spacing()?;
                last_scroll = scroll.wrapping_add(if rtl { distance } else { -distance });
            }
            Ok(())
        })?;
        for (index, scroll) in scrolls.iter_mut().take(task_count).enumerate() {
            let card = view.child_at(index as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let adjustment = super::task_view::TaskView::with_result(&card, |task| {
                Ok(task.scroll_adjustment(self.orientation_handler.get(), grid))
            })? as i32;
            let position = scroll.wrapping_add(adjustment);
            *scroll = if rtl { position.max(last_scroll) } else { position.min(last_scroll) };
        }
        Ok(())
    }
    fn adjusted_page_bounds(&self, view: &View, index: i32, child: &ViewResult,
        [position, size]: [i32; 2]) -> Result<[i32; 2], CallbackFailure> {
        let grid = self.grid_enabled.get();
        let fullscreen = self.fullscreen_progress.get() > 0.0;
        if index < self.task_view_count(view)? {
            return super::task_view::TaskView::with_result(child, |task| {
                let adjustment = task.scroll_adjustment(self.orientation_handler.get(), grid) as i32;
                let adjusted_size = if fullscreen { (size as f32 * task.non_grid_scale()) as i32 } else { size };
                Ok([position.wrapping_add(adjustment), adjusted_size])
            });
        }
        super::clear_all_button::ClearAllButton::with_result(child, |button| {
            Ok([position.wrapping_add(button.scroll_adjustment(fullscreen, grid) as i32), size])
        })
    }
    fn on_not_snapping_in_free_scroll(&self, view: &View, paged: &PagedView)
        -> Result<(), CallbackFailure> {
        let scroller = paged.scroller()?;
        let position = scroller.final_x()?;
        let [min, max] = paged.scroll_bounds();
        if position <= min || position >= max { return Ok(()); }
        let last_index = view.child_count()? - 1;
        let [first, last] = if paged.is_rtl() { [last_index, 0] } else { [0, last_index] };
        let first_scroll = paged.scroll_for_page(view, first)?;
        let last_scroll = paged.scroll_for_page(view, last)?;
        let next_page = paged.next_page();
        let destination = if position < first_scroll.wrapping_add(min) / 2 { min }
            else if position > last_scroll.wrapping_add(max) / 2 { max }
            else { paged.scroll_for_page(view, next_page)? };
        if self.grid_enabled.get() {
            let split = self.split_controller.borrow().as_ref().and_then(Weak::upgrade);
            if let Some(split) = split {
                if split.is_split_select_active()? { return Ok(()); }
            }
            let clear = self.with_clear_all(view, |clear| view.index_of_child(clear.view()))?;
            if next_page != clear && !self.focused_page_fully_visible(view, next_page)? { return Ok(()); }
        }
        scroller.set_final_x(destination)?;
        const MIN_PAGE_SETTLEMENT_MS: i32 = 270;
        let extra = MIN_PAGE_SETTLEMENT_MS - scroller.duration()?;
        if extra > 0 { scroller.extend_duration(extra)?; }
        Ok(())
    }
}
