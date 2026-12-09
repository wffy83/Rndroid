// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::*;
use native_drawable_client::class_abi::DrawableValue;
use native_view_client::{
    ConstructorContext, ScopedViewResult, ViewCallback, ViewCallbacks, ViewClick,
    ViewOverrides, ViewOwner,
};
static RECENTS_INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(set_recents_insets),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

fn set_recents_insets(result: &ScopedViewResult<'_>, insets: [i32; 4]) -> Result<(), CallbackFailure> {
    RecentsView::with_view(result, |recents, view| unsafe { recents.apply_insets(view, insets) })
}

impl RecentsView {
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    pub unsafe fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        style: i32,
        activity: Weak<Launcher>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            paged: PagedView::uninitialized(Arc::new(crate::paged_view::pages::PageState::new())),
            activity: slot(),
            resident_activity: slot(),
            view: slot(),
            
            size_strategy: slot(),
            orientation: slot(),
            orientation_handler: Cell::new(
                crate::quickstep::util::recents_oriented_state::Handler::Portrait,
            ),
            model: slot(),
            recents_animation_controller: slot(),
            pending_dismissal: slot(),
            rotation_fade: slot(),
            deferred_dismiss_load: slot(),
            dismissal_generation: Cell::new(0),
            remote_target_handles: slot(),
            live_task_launch: slot(),
            swipe_down_should_launch_app: Cell::new(false),
            model_callbacks: slot(),
            task_stack_listener: slot(),
            idp: slot(),
            clear_all: slot(),
            task_pool: slot(),
            grouped_pool: slot(),
            desktop_pool: slot(),
            overlay_factory: slot(),
            actions: slot(),
            multiwindow_listener: slot(),
            pinned_listener: slot(),
            split_controller: slot(),
            sync_applier: slot(),
            side_task_launch_callback: slot(),
            split_unsupported_toast: slot(),
            empty: EmptyState::uninitialized(),
            last_task_size: slot(),
            last_grid_size: slot(),
            last_grid_task_size: slot(),
            last_desktop_task_size: slot(),
            temp_rect: slot(),
            temp_rect_f: slot(),
            temp_point_f: slot(),
            temp_matrix: slot(),
            temp_float: slot(),
            scroll_listeners: slot(),
            clear_all_dead_zone: slot(),
            task_dead_zone: slot(),
            top_row_ids: slot(),
            invalid_task_ids: slot(),
            filter: slot(),
            scroll_haptic_gap: Cell::new(0),
            fast_fling_velocity: Cell::new(0.0),
            split_placeholder_size: Cell::new(0),
            split_placeholder_inset: Cell::new(0),
            squared_touch_slop: Cell::new(0.0),
            touch_down_to_start_home: Cell::new(false),
            down_position: Cell::new([0; 2]),
            clamped_scroll_bound: Cell::new(0),
            tinting_color: Cell::new(0),
            overview_enabled: Cell::new(false),
            handle_task_stack_changes: Cell::new(false),
            content_alpha: Cell::new(0.0),
            fullscreen_progress: Cell::new(0.0),
            task_modalness: Cell::new(0.0),
            freeze_visibility: Cell::new(false),
            grid_enabled: Cell::new(false),
            overlay_enabled: Cell::new(false),
            select_enabled: Cell::new(false),
            show_grid_last_layout: Cell::new(false),
            running_task_id: Cell::new(0),
            running_animation_task: Cell::new(None),
            focused_task_id: Cell::new(0),
            ignore_reset_task_id: Cell::new(0),
            task_list_change_id: Cell::new(-1),
            task_load_request: RefCell::new(None),
            next_task_view_id: Cell::new(0),
            load_plan_ever_applied: Cell::new(false),
            split_hidden_index: Cell::new(0),
            task_width: Cell::new(0),
            task_height: Cell::new(0),
            grid_vertical_diff: Cell::new(0.0),
            row_height_diff: Cell::new(0.0),
            start_push_distance: Cell::new(None),
            end_push_distance: Cell::new(None),
            adjacent_horizontal_offset: Cell::new(0.0),
            task_secondary_translation: Cell::new(0.0),
            grid_progress: Cell::new(0.0),
            thumbnail_splash_alpha: Cell::new(0.0),
            color_tint: Cell::new(0.0),
        };
        // LauncherRecentsView evaluates this original superclass argument before
        // entering RecentsView/PagedView's constructor chain.
        let strategy = crate::image::class_fields()?
            .launcher_activity_interface_fields
            .instance();
        let declaration = CLASS.declare::<RecentsCallbacks>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &RECENTS_INTERFACES);
        // No generateLayoutParams override: the immutable None is essential
        // for the original worker's same-parent inherited LayoutParams call.
        let result = View::new_group_subclass(
            context,
            attrs,
            style as u32,
            &Self::NAME_UTF16,
            declaration,
        )?;
        let overview = CLASS.borrow(&result)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields = overview.fields();
        assign(&fields.view, result.weak_binding()?);
        assign(
            &fields.model_callbacks,
            model_callbacks::RecentsCallbacks::new(result.weak_binding()?),
        );
        fields.paged.initialize_with_edge_factory(
            result.view(),
            context,
            attrs,
            style,
            
            crate::paged_view::edge_effect::EdgeEffect::translate,
        )?;
        fields.initialize_members(result.view())?;
        fields
            .paged
            .set_enable_free_scroll(result.view(), fields, true)?;
        assign(&fields.size_strategy, strategy.base.clone());
        let activity = Launcher::from_constructor_context(Some(context), &activity)?;
        let resident = activity.recents_activity();
        let resident = super::super::recents_activity::from_context(context, &resident)?;
        assign(&fields.activity, Rc::downgrade(&activity));
        assign(&fields.resident_activity, resident.clone());
        let parent = result.weak_binding()?;
        let callback_parent = parent.clone();
        let rotation_callback = Arc::new(move |rotation| {
            let view = callback_parent.rooted()?;
            unsafe { RecentsView::with_view(&view, |recents, view| recents.animate_rotation_in_place(view, rotation)) }
        });
        let orientation = RecentsOrientedState::new(
            context,
            parent,
            resident.application_context(),
            rotation_callback,
        )?;
        assign(&fields.orientation, orientation.clone());
        let rotation = activity
            .base
            .display()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .rotation()?;
        orientation.set_recents_rotation(rotation);
        {
            let resources = result.view().resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fields.scroll_haptic_gap.set(
                resources.integer(crate::r::INTEGER_RECENTS_SCROLL_HAPTIC_MIN_GAP_MILLIS)
                    .map_err(|error| error.into_callback_failure())?,
            );
            fields.fast_fling_velocity.set(
                resources.dimension(crate::r::DIMEN_RECENTS_FAST_FLING_VELOCITY)
                    .map_err(|error| error.into_callback_failure())? as f32,
            );
        }
        let model = crate::quickstep::recents_model::RecentsModel::get(context)?;
        assign(&fields.model, model);
        let idp = crate::image::class_fields()?
            .invariant_device_profile(activity.application_context())?;
        assign(&fields.idp, idp);
        let clear_all = native_layout_inflater_client::LayoutInflater::from_context(context)?
            .inflate_with_attach(
                crate::r::LAYOUT_OVERVIEW_CLEAR_ALL_BUTTON,
                Some(result.view()),
                false,
            )?;
        let clear_class = &super::super::clear_all_button::CLASS;
        let clear = clear_class.borrow(&clear_all)?.ok_or_else(super::super::task_view::cast_failure)?;
        assign(&fields.clear_all, clear.member());
        let enclosing = CLASS.borrow(&result)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .downgrade()?;
        clear.fields().bind_dismiss_owner(enclosing.clone())?;
        clear_class.set_click_listener::<DismissAllClick>(&clear_all, Some(&enclosing.erase()))?;
        let task = ViewPool::new(
            context,
            Some(&result),
            crate::r::LAYOUT_TASK,
            20,
            &super::super::task_view::CLASS,
        )?;
        assign(&fields.task_pool, task);
        let grouped = ViewPool::new(
            context,
            Some(&result),
            crate::r::LAYOUT_TASK_GROUPED,
            20,
            &super::super::task_view::CLASS,
        )?;
        assign(&fields.grouped_pool, grouped);
        let desktop = ViewPool::new(
            context,
            Some(&result),
            crate::r::LAYOUT_TASK_DESKTOP,
            5,
            &super::super::task_view::CLASS,
        )?;
        assign(&fields.desktop_pool, desktop);
        let resources = result
            .view()
            .resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handler = fields.orientation()?.orientation_handler();
        fields.orientation_handler.set(handler);
        let rtl = crate::utilities::Utilities::is_rtl(&resources)?;
        fields.paged.set_orientation(fields.primary_axis(),
            if handler == crate::quickstep::util::recents_oriented_state::Handler::Seascape { rtl } else { !rtl });
        result
            .view()
            .set_layout_direction(if fields.paged.is_rtl() { 1 } else { 0 })?;
        {
            let resources = result.view().resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fields.split_placeholder_size.set(
                resources.dimension(crate::r::DIMEN_SPLIT_PLACEHOLDER_SIZE)
                    .map_err(|error| error.into_callback_failure())?,
            );
            fields.split_placeholder_inset.set(
                resources.dimension(crate::r::DIMEN_SPLIT_PLACEHOLDER_INSET)
                    .map_err(|error| error.into_callback_failure())?,
            );
        }
        let touch = native_view_configuration_client::ViewConfiguration::get(context)?
            .scaled_touch_slop()? as f32;
        fields.squared_touch_slop.set(touch * touch);
        fields.clamped_scroll_bound.set(
            result
                .view()
                .resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .dimension(crate::r::DIMEN_TRANSIENT_TASKBAR_CLAMPED_OFFSET_BOUND)
                .map_err(|error| error.into_callback_failure())?,
        );
        unsafe { fields.empty.initialize(result.view(), context) }?;
        unsafe { fields
            .empty
            .update_message(result.view(), fields.task_view_count(result.view())?) }?;
        let application_context = context
            .application_context()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let overlay = TaskOverlayFactory::from_resource(
            &native_context_sdk::Context::from_borrowed(application_context.as_abi()),
        )?;
        assign(&fields.overlay_factory, overlay);
        activity
            .view_cache
            .set_cache_size(crate::r::LAYOUT_DIGITAL_WELLBEING_TOAST, 5)?;
        fields
            .tinting_color
            .set(super::super::task_thumbnail_view::foreground_scrim_dim_color(context)? as i32);
        if crate::config::feature_flags::FeatureFlags::enable_multi_instance(
            activity.application_context(),
        )? {
            let weak = result.weak_binding()?;
            fields
                .filter
                .borrow()
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_listener(Some(Rc::new(move || {
                    let view = weak.rooted()?;
                    RecentsView::with_view(&view, |_, _| {
                        Err(crate::boundary(
                            "Recents enabled multi-instance filter animation is outside cold Home",
                        ))
                    })
                })));
        }
        fields
            .filter
            .borrow()
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_filter_by(None)?;
        fields.register_state_listener(&activity, &result)?;
        drop(overview);
        Ok(result)
    }
    fn initialize_members(
        &self,
        view: &View,
    ) -> Result<(), CallbackFailure> {
        assign(&self.last_task_size, native_rect_client::Rect::new()?);
        assign(&self.last_grid_size, native_rect_client::Rect::new()?);
        assign(&self.last_grid_task_size, native_rect_client::Rect::new()?);
        assign(
            &self.last_desktop_task_size,
            native_rect_client::Rect::new()?,
        );
        assign(&self.temp_rect, native_rect_client::Rect::new()?);
        assign(&self.temp_rect_f, native_geometry_client::RectF::new()?);
        assign(&self.temp_point_f, native_geometry_client::PointF::new()?);
        assign(
            &self.temp_matrix,
            native_graphics_matrix_sdk::Matrix::new()?,
        );
        assign(&self.temp_float, vec![0.0].into_boxed_slice());
        assign(&self.scroll_listeners, Vec::new());
        assign(&self.clear_all_dead_zone, native_rect_client::Rect::new()?);
        assign(&self.task_dead_zone, native_rect_client::Rect::new()?);
        assign(&self.top_row_ids, crate::util::int_set::IntSet::new());
        let listener = model_callbacks::TaskStackCallbacks::new(self.original_view()?);
        let identity = model_callbacks::TaskStackCallbacks::original_identity(&listener);
        let listener = crate::systemui::shared::system::task_stack_change_listeners::Listener::new(
            listener, identity);
        assign(&self.task_stack_listener, listener.clone());
        let pinned = PinnedStackAnimationListener::new()?;
        assign(&self.pinned_listener, pinned.clone());
        self.task_list_change_id.set(-1);
        self.running_task_id.set(-1);
        assign(&self.invalid_task_ids, vec![-1, -1].into_boxed_slice());
        self.focused_task_id.set(-1);
        self.content_alpha.set(1.0);
        self.ignore_reset_task_id.set(-1);
        self.empty.initialize_size_field()?;
        let toast = native_toast_sdk::Toast::make_text_resource_with_context(
            &view.context()?,
            crate::r::STRING_TOAST_SPLIT_APP_UNSUPPORTED,
            0,
        )?;
        // This same RecentsView owns the enclosing Context. The stored Toast
        // owns data only; keep the independent constructor result until stored.
        assign(&self.split_unsupported_toast, toast.member.clone());
        drop(toast);
        self.split_hidden_index.set(-1);
        self.initialize_multiwindow_listener()?;
        assign(&self.filter, RecentsFilterState::new());
        drop(pinned);
        drop(listener);
        Ok(())
    }
}
fn slot<T>() -> RefCell<Option<T>> {
    RefCell::new(None)
}
fn assign<T>(slot: &RefCell<Option<T>>, value: T) {
    let old = slot.replace(Some(value));
    drop(old);
}
struct RecentsCallbacks;

impl ViewOverrides<RecentsView> for RecentsCallbacks {
    const CALLBACKS: ViewCallbacks<RecentsView> = ViewCallbacks {
        on_measure: Some(measure),
        on_layout: Some(layout),
        request_child_rectangle_on_screen: Some(request_child_rectangle),
        compute_scroll: Some(compute_scroll),
        draw: Some(draw),
        dispatch_draw: Some(dispatch_draw),
        on_scroll_changed: Some(scroll_changed),
        intercept_touch_event: Some(intercept_touch),
        on_touch_event: Some(on_touch),
        dispatch_key_event: Some(dispatch_key),
        on_attached_to_window: Some(attached),
        on_detached_from_window: Some(detached),
        on_window_visibility_changed: Some(window_visibility),
        on_configuration_changed: Some(configuration_changed),
        verify_drawable: Some(verify_drawable),
        ..ViewCallbacks::INHERITED
    };
}

fn measure(
    receiver: ViewCallback<'_, RecentsView>, width: i32, height: i32,
) -> Result<(), CallbackFailure> {
    receiver.fields().paged.measure(receiver.view(), width, height, 1)
}

fn layout(
    receiver: ViewCallback<'_, RecentsView>, changed: bool,
    _left: i32, _top: i32, _right: i32, _bottom: i32,
) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().layout(receiver.view(), changed) }
}

fn compute_scroll(receiver: ViewCallback<'_, RecentsView>) -> Result<(), CallbackFailure> {
    let fields = receiver.fields();
    let view = receiver.view();
    let scrolling = fields.paged.compute_scroll(view, fields)?;
    if scrolling || fields.paged.is_handling_touch() {
        unsafe { fields.load_visible_thumbnails(view, false) }?;
    }
    let fast = scrolling && fields.paged.scroller()?.velocity()? > fields.fast_fling_velocity.get();
    fields.current_model()?.thumbnail_cache()?.high_res_loading_state().set_flinging_fast(fast)
}

fn draw(
    receiver: ViewCallback<'_, RecentsView>, canvas: &native_canvas_sdk::Canvas,
) -> Result<(), CallbackFailure> {
    let fields = receiver.fields();
    unsafe { fields.paged.draw(receiver.view(), fields, canvas) }
}

fn dispatch_draw(
    receiver: ViewCallback<'_, RecentsView>, canvas: &native_canvas_sdk::Canvas,
) -> Result<(), CallbackFailure> {
    let fields = receiver.fields();
    let view = receiver.view();
    let shift = unsafe { fields.paged.translated_edge_shift(view) }?;
    if shift == 0.0 {
        return view.super_dispatch_draw(canvas);
    }
    let axis = fields.primary_axis();
    let size = view.geometry()?[axis] as f32;
    let base = shift.abs() - 1.0;
    let influence = (base * base * base + 1.0).min(1.0);
    let position = (f64::from(0.07 * size * shift.signum() * influence) + 0.5).floor() as f32;
    let mut offsets = [0.0, 0.0];
    offsets[axis] = position;
    let saved = canvas.save()?;
    canvas.translate(offsets[0], offsets[1])?;
    let drawn = view.super_dispatch_draw(canvas);
    let restored = canvas.restore_to_count(saved);
    drawn.and(restored)
}

fn intercept_touch(
    receiver: ViewCallback<'_, RecentsView>,
    event: native_motion_event_client::BorrowedMotionEvent<'_>,
) -> Result<bool, CallbackFailure> {
    let fields = receiver.fields();
    Ok(fields.overview_enabled.get() && fields.paged.intercept_touch(receiver.view(), fields, event)?)
}

fn on_touch(
    receiver: ViewCallback<'_, RecentsView>,
    event: native_motion_event_client::BorrowedMotionEvent<'_>,
) -> Result<bool, CallbackFailure> {
    let fields = receiver.fields();
    let result = fields.overview_enabled.get() && unsafe { fields.handle_overview_touch(receiver.view(), event) }?;
    let active = fields.activity()?.state_manager()?.state() == crate::launcher_state::LauncherState::Overview;
    Ok(result || active)
}

fn dispatch_key(
    receiver: ViewCallback<'_, RecentsView>,
    event: native_key_event_client::BorrowedKeyEvent<'_>,
) -> Result<bool, CallbackFailure> {
    unsafe { receiver.fields().dispatch_overview_key(receiver.view(), event) }
}

fn request_child_rectangle(
    receiver: ViewCallback<'_, RecentsView>,
    child: &native_view_client::ScopedViewResult<'_>, _rect: &mut [i32; 4], immediate: bool,
) -> Result<bool, CallbackFailure> {
    let fields = receiver.fields();
    if fields.task_modalness.get() > 0.0 {
        return Ok(false);
    }
    fields.paged.request_child_rectangle(receiver.view(), fields, child.view(), immediate)
}

fn scroll_changed(
    receiver: ViewCallback<'_, RecentsView>, _x: i32, _y: i32, _old_x: i32, _old_y: i32,
) -> Result<(), CallbackFailure> {
    let fields = receiver.fields();
    let view = receiver.view();
    fields.paged.on_scroll_changed(view, fields)?;
    fields.update_curve_properties(view)?;
    if !fields.scroll_listeners.borrow().as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_empty() {
        return Err(crate::boundary(
            "Recents scroll listener callbacks require their actual registered objects",
        ));
    }
    Ok(())
}

fn attached(receiver: ViewCallback<'_, RecentsView>) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().attached(receiver.view()) }
}

fn detached(receiver: ViewCallback<'_, RecentsView>) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().detached(receiver.view()) }
}

fn window_visibility(
    receiver: ViewCallback<'_, RecentsView>, visibility: i32,
) -> Result<(), CallbackFailure> {
    let view = receiver.view();
    let fields = receiver.fields();
    view.super_on_window_visibility_changed(visibility)?;
    if visibility != 0 {
        fields.cancel_rotation_fade(view)?;
    }
    unsafe { fields.update_task_stack_listener_state(view) }
}

fn configuration_changed(
    receiver: ViewCallback<'_, RecentsView>,
    _configuration: Option<&native_configuration_client::Configuration>,
) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().handle_recents_configuration(receiver.view()) }
}

fn verify_drawable(
    receiver: ViewCallback<'_, RecentsView>, drawable: &DrawableValue,
) -> Result<bool, CallbackFailure> {
    let drawable = native_drawable_client::Drawable::from_callback(drawable);
    Ok(receiver.view().verify_drawable_super(&drawable)? || receiver.fields().empty.verify(&drawable)?)
}

struct DismissAllClick;
impl ViewClick<super::super::clear_all_button::ClearAllButton> for DismissAllClick {
    fn on_click(
        button: &super::super::clear_all_button::ClearAllButton,
        _view: &ScopedViewResult<'_>,
        owner: &ViewOwner<'_>,
    ) -> Result<(), CallbackFailure> {
        let view = button.dismiss_owner(owner)?;
        unsafe { view.fields().dismiss_all_tasks(view.view()) }
    }
}
