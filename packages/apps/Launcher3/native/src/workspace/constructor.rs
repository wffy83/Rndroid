// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual Workspace XML constructor, SAME PagedView superclass and hierarchy.
//! Original initializers/constructor assignments retain their failure prefixes.
use super::*;
use native_view_client::{ConstructorContext, ViewCallback, ViewCallbacks, ViewOverrides};
impl Workspace{
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    pub fn construct(context:&ConstructorContext,
        attrs:Option<&native_system_resources_client::XmlParserSdkView>,style:i32,
        activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let paged_state=Arc::new(crate::paged_view::pages::PageState::new());
        // These are only uninitialized language slots. Android constructors
        // execute below after ViewGroup and then PagedView return successfully.
        let fields=Self{paged:PagedView::uninitialized(paged_state.clone()),
            activity:RefCell::new(None),original_view:RefCell::new(None),
            screens:RefCell::new(None),screen_order:RefCell::new(None),restored_pages:RefCell::new(None),saved_states:RefCell::new(None),
            overlay_callbacks:RefCell::new(None),overlay_progress:Cell::new(0.0),overlay_shown:Cell::new(false),all_apps_icon_size:Cell::new(0),
            layout_transition:RefCell::new(None),first_page_pinned_item:RefCell::new(None),
            workspace_fade_adjacent:Cell::new(false),unlock_wallpaper_on_layout:Cell::new(false),
            wallpaper_manager:RefCell::new(None),wallpaper_offset:RefCell::new(None),state_animation:RefCell::new(None),
            drag_controller:RefCell::new(None),spring_loaded_drag_controller:RefCell::new(None),reorder_alarm:RefCell::new(None),
            stats_log_manager:RefCell::new(None),strip_screens_on_page_stop_moving:Cell::new(false),
            is_switching_state:Cell::new(false),children_layers_enabled:Cell::new(false),force_draw_adjacent_pages:Cell::new(false),
            transition_progress:Cell::new(0.),touch_down:Cell::new([0.;2]),event_over_pinned:Cell::new(false),temp_xy:Cell::new([0;2])};
        let declaration = CLASS.declare::<Self>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = View::new_group_subclass(context, attrs, style as u32, &Self::NAME_UTF16, declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        let binding = declared.downgrade()?;
        let old = fields.original_view.replace(Some(binding.clone()));
        drop(old);
        fields.paged.initialize(result.view(),context,attrs,style)?;
        // Original Workspace instance initializers, before constructor mLauncher.
        let screens=Rc::new(IntSparseArrayMap::new());
        let old=fields.screens.replace(Some(screens));drop(old);
        let order=Arc::new(pages::ScreenOrder::new(paged_state)?);
        let old=fields.screen_order.replace(Some(order));drop(old);
        fields.children_layers_enabled.set(true);
        let alarm=crate::alarm::Alarm::new()?;let old=fields.reorder_alarm.replace(Some(alarm));drop(old);
        let restored=crate::util::int_array::IntArray::new()?;let old=fields.restored_pages.replace(Some(restored));drop(old);
        let callbacks=Rc::new(super::overlay::OverlayCallbacks::new());
        let old=fields.overlay_callbacks.replace(Some(callbacks));drop(old);
        // Launcher.getLauncher(context) is the exact inflater-supplied finite
        // Launcher relation, not currentActivity or an Application substitute.
        let activity=Launcher::from_constructor_context(Some(context),&activity)?;
        let old=fields.activity.replace(Some(Rc::downgrade(&activity)));drop(old);
        let animation=crate::workspace_state_transition_animation::WorkspaceStateTransitionAnimation::new(&activity, binding.clone())?;
        let old=fields.state_animation.replace(Some(animation));drop(old);
        let manager=context.wallpaper_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old=fields.wallpaper_manager.replace(Some(manager.into_inward_binding()));drop(old);
        fields.all_apps_icon_size.set(activity.device_profile()?.layout().all_apps_icon_size_px);
        let offset = crate::util::wallpaper_offset_interpolator::WallpaperOffsetInterpolator::new(&declared,
            activity.application_context(), activity.activity_source()?)?;
        let old=fields.wallpaper_offset.replace(Some(offset));drop(old);
        result.view().set_haptic_feedback_enabled(false)?;
        fields.paged.set_current_page_field(0);result.view().set_clip_to_padding(false)?;
        fields.setup_layout_transition(result.view())?;
        fields.set_wallpaper_dimension(result.view())?;
        result.view().set_motion_event_splitting_enabled(true)?;
        let touch = crate::touch::workspace_touch_listener::WorkspaceTouchListener::new(&activity, &declared)?;
        crate::touch::workspace_touch_listener::WorkspaceTouchListener::assign(&touch,result.view())?;
        fields.initialize_stats_log_manager(context)?;
        Ok(result)
    }
    fn setup_layout_transition(&self,view:&View)->Result<(),CallbackFailure>{
        let transition=native_layout_transition_client::LayoutTransitionMember::new()?;
        let old=self.layout_transition.replace(Some(transition.clone()));drop(old);
        transition.enable_transition_type(3)?;transition.enable_transition_type(1)?;
        let fields=crate::image::class_fields()?;
        let curve=fields.interpolator_fields.workspace_clamp(true);
        transition.set_interpolator(3, Some(&curve))?;
        let curve=fields.interpolator_fields.workspace_clamp(false);
        transition.set_interpolator(1, Some(&curve))?;
        transition.disable_transition_type(2)?;transition.disable_transition_type(0)?;
        transition.set_on(view)
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let workspace = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { workspace.fields().apply_insets(workspace.view(), insets) }
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

impl ViewOverrides<Workspace> for Workspace {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(|entry, _, _, _, _, _| unsafe { entry.fields().layout(entry.view()) }),
        on_scroll_changed: Some(|entry, _, _, _, _| unsafe { entry.fields().on_scroll_changed(entry.view()) }),
        on_view_added: Some(|entry, child| entry.fields().on_view_added(entry.view(), child)),
        on_view_removed: Some(|entry, _| entry.fields().on_view_removed(entry.view())),
        on_attached_to_window: Some(|entry| entry.fields().attached(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().detached(entry.view())),
        compute_scroll: Some(|entry| entry.fields().compute_scroll(entry.view())),
        draw: Some(|entry, canvas| unsafe { entry.fields().paged.draw(entry.view(), entry.fields(), canvas) }),
        intercept_touch_event: Some(|entry, event| entry.fields().intercept_touch(entry.view(), event)),
        on_touch_event: Some(|entry, event| entry.fields().touch(entry.view(), event)),
        request_disallow_intercept: Some(disallow_intercept),
        request_child_rectangle_on_screen: Some(|_, _, _, _| Err(
            crate::boundary("requestChildRectangleOnScreen scroll-to-child override"))),
        ..ViewCallbacks::INHERITED
    };
}

fn disallow_intercept(entry: ViewCallback<'_, Workspace>, disallow: bool) -> Result<(), CallbackFailure> {
    let workspace = entry.fields();
    let view = entry.view();
    if disallow {
        workspace.paged.cancel_current_page_long_press(view, workspace)?;
    }
    view.super_request_disallow_intercept_touch_event(disallow)
}
