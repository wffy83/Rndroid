// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
// Copyright (C) 2006 The Android Open Source Project

//! DecorView's actual constructor over FrameLayout and its same PhoneWindow/Context.
//! This construction does not attach a ViewRoot or render a frame.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::decor_context::DecorContext;
use native_handler_runtime::CallbackFailure;
use crate::native_frame_layout::FrameLayout;
use crate::native_view::{ConstructorResources, View, ViewContext, ViewObject};
use crate::native_window::{Window, WindowAttributes, WindowContext};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Weak};
mod lifecycle;
mod context_menu;
pub(super) use context_menu::{ContextMenuCallback, ContextMenuPresentation};
mod action_mode;
mod measurement;
mod layout;
mod insets;

/// Exact framework-res inputs to DecorView's constructor, never product defaults.
pub struct DecorResources {
    /// Original inherited View constructor resource IDs.
    pub view: ConstructorResources,
    /// android.R.interpolator.linear_out_slow_in.
    pub show_interpolator: u32,
    /// android.R.interpolator.fast_out_linear_in.
    pub hide_interpolator: u32,
    /// R.integer.dock_enter_exit_duration.
    pub bar_enter_exit_duration: u32,
    /// R.bool.config_forceWindowDrawsStatusBarBackground.
    pub force_window_draws_bar_backgrounds: u32,
    /// R.color.system_bar_background_semi_transparent.
    pub semi_transparent_bar_color: u32,
}

#[allow(dead_code)]
struct Fields {
    default_opacity: i32,
    drawing_bounds: [i32; 4],
    background_padding: [i32; 4],
    frame_padding: [i32; 4],
    frame_offsets: [i32; 4],
    floating_insets: [i32; 4],
    apply_floating_horizontal_insets: bool,
    apply_floating_vertical_insets: bool,
    allow_update_elevation: bool,
    elevation_adjusted_for_stack: bool,
    is_in_picture_in_picture_mode: bool,
    has_caption: bool,
    decor_caption_view: Option<native_application_abi::LocalFieldValue>,
    changing: bool,
    last_insets: [i32; 4],
    last_stable_insets: [bool; 4],
    last_window_flags: i32,
    last_suppress_scrim_types: i32,
    last_should_always_consume_system_bars: bool,
    root_scroll_y: i32,
    window: Option<Weak<Window>>,
    phone_window_fields: Weak<Mutex<super::Fields>>,
    phone_payload: Option<super::PhonePayloadBinding>,
    // Constructor-null, distinct from the separately applied original window background.
    pending_window_background: Arc<Mutex<Option<crate::native_view::DrawableReference>>>,
    original_background: Option<crate::native_view::DrawableReference>,
    last_original_background: Option<crate::native_view::DrawableReference>,
    resizing_background: Option<crate::native_view::DrawableReference>,
    background_blur: Option<crate::native_view::DrawableReference>,
    last_background_blur: Option<crate::native_view::DrawableReference>,
    background_insets: [i32; 4],
    last_background_insets: [i32; 4],
    content_root: Option<Arc<dyn ViewObject>>,
    backdrop_frame_renderer: Option<native_application_abi::LocalFieldValue>,
    original_background_blur_radius: i32,
    cross_window_blur_enabled_listener: Option<native_application_abi::LocalFieldValue>,
    cross_window_blur_enabled: bool,
    background_blur_radius: i32,
    window_resize_callbacks_added: bool,
    primary_action_mode_popup: Option<Arc<crate::native_popup_window::PopupWindow>>,
    primary_action_mode: Option<action_mode::PrimaryActionMode>,
    floating_action_mode: Option<native_application_abi::LocalFieldValue>,
    floating_toolbar: Option<native_application_abi::LocalFieldValue>,
    last_background_drawable_callback: Option<Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback>>,
    legacy_navigation_bar_background_paint: crate::native_graphics_paint::Paint,
    log_tag: Vec<u16>,
    background_fallback: Option<crate::native_view::DrawableReference>,
    draw_legacy_navigation_bar_background: bool,
    draw_legacy_navigation_bar_background_handled: bool,
    navigation_color: insets::ColorViewState,
    status_color: insets::ColorViewState,
    primary_action_mode_view: Option<Arc<crate::native_toolbar::context_view::ActionBarContextView>>,
    primary_action_mode_pending_popup: Option<Arc<action_mode::ShowPopup>>,
    primary_action_mode_fade: Option<crate::native_value_animator::animator_inflater::Animator>,
    status_guard: Option<crate::native_view::ViewBinding>,
}

/// Concrete DecorView with its same inherited FrameLayout/View allocation.
pub struct DecorView {
    same: Weak<Self>,
    frame: Arc<FrameLayout>,
    pending_insets_controller: Arc<crate::native_pending_insets_controller::PendingInsetsController>,
    feature_id: i32,
    show_interpolator: Option<native_interpolator_client::Interpolator>,
    hide_interpolator: Option<native_interpolator_client::Interpolator>,
    bar_enter_exit_duration: i32,
    force_window_draws_bar_backgrounds: bool,
    #[allow(dead_code)] // Original bar drawing state remains stored before its unpaired consumer.
    semi_transparent_bar_color: u32,
    decor_context: Option<Arc<DecorContext>>,
    background_blur_on_pre_draw_listener: Arc<dyn crate::native_view_tree_observer::OnPreDrawListener>,
    fields: Mutex<Fields>,
}
impl ViewObject for DecorView {
    #[allow(private_interfaces, reason = "The mode remains owned by Framework")]
    unsafe fn start_primary_action_mode_for_child(&self, _: &crate::native_view::ViewReference,
        callback: Arc<dyn crate::native_toolbar::action_mode::Callback>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>, CallbackFailure> {
        self.start_primary_action_mode(callback)
    }
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.FrameLayout")
    }
    fn get_accessibility_view_id(&self) -> i32 {
        crate::native_accessibility_node_info::ROOT_ITEM_ID
    }
    unsafe fn show_context_menu_for_child(&self, child: Option<&crate::native_view::ViewReference>,
        point: Option<[f32; 2]>) -> Result<bool, CallbackFailure> {
        unsafe { self.show_child_context_menu(child, point) }
    }
    unsafe fn on_close_system_dialogs(&self, _reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        if self.feature_id < 0 {
            return Ok(());
        }
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phone_payload.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match &phone.fields.binding {
            super::PhoneOwnerBinding::Main(binding) => {
                let window = binding.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                window.borrow_on_owner().close_all_panels()
            }
            super::PhoneOwnerBinding::Looper(binding) => {
                let window = binding.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                window.borrow_on_owner().close_all_panels()
            }
        }
    }
    fn should_delay_child_pressed_state_super(&self)->bool{false}
    fn capture_decor_window(&self) -> Result<Option<crate::native_view::ContextOwnerPayloadPin>,
        native_application_abi::fields::PayloadCaptureStatus> {
        // Both Activity and Dialog constructors publish this SAME Window's
        // physical owner before Decor. Absence is not a nullable mWindow.
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phone_payload.clone();
        phone.as_ref()
            .ok_or(native_application_abi::fields::PayloadCaptureStatus::Unpaired)?
            .capture().map(Some)
    }
    unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dispatch_decor_key_event(event)
    }
    unsafe fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phone_window_fields.upgrade()
            .ok_or_else(|| unpaired("Decor lost original PhoneWindow fields"))?;
        let prepared = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prepared_panel.is_some();
        if prepared && unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.prepared_panel_shortcut(event, false))? } {
            return Ok(true);
        }
        let window = self.window()?;
        let callback = window.callback()?;
        let handled = match callback {
            Some(callback) if !window.is_destroyed() && self.feature_id < 0 => callback.owner().dispatch_key_shortcut_event(event)?,
            _ => self.group().dispatch_key_shortcut_event_super(self, event)?,
        };
        if handled { return Ok(true); }
        unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.temporary_panel_shortcut(event)) }
    }
    unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let callback = self.window()?.callback()?;
        let result = if callback.is_some() && !self.window()?.is_destroyed() && self.feature_id < 0 {
            callback.as_ref().unwrap().dispatch_touch_event(event)
        } else { self.super_dispatch_touch_event(event) };
        result
    }
    unsafe fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.on_intercept_touch_event(event)
    }
    unsafe fn on_intercept_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let action = event.action();
        // Caption construction is already explicitly unavailable in this same owner.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_caption {
            return Err(unpaired("Decor original caption isShowingCaption touch interception"));
        }
        if self.feature_id >= 0 && action == 0 {
            let x = event.point(0)?.x as i32;
            let y = event.point(0)?.y as i32;
            if x < -5 || y < -5 || x > self.view().width().wrapping_add(5)
                || y > self.view().height().wrapping_add(5) {
                unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.close_feature_panel(self.feature_id))?; }
                return Ok(true);
            }
        }
        // Original SWEEP_OPEN_MENU is a false constant.
        Ok(false)
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("com.android.internal.policy.DecorView"))
    }
    fn window_insets_controller_reference(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        let view=self.frame.inherited_view();
        if view.is_attached_to_window(){return view.window_insets_controller_reference_super();}
        let source=view.reference()?.as_reference();
        // Same original mPendingInsetsController, not a new object or null.
        unsafe fn hide(reference:&crate::native_pending_insets_controller_reference::PendingInsetsControllerReference,types:i32)
            ->Result<(),CallbackFailure>{crate::native_pending_insets_controller::PendingInsetsController::from_reference(reference).hide(types)}
        unsafe fn appearance(reference:&crate::native_pending_insets_controller_reference::PendingInsetsControllerReference,
            appearance:i32,mask:i32)->Result<(),CallbackFailure>{
            crate::native_pending_insets_controller::PendingInsetsController::from_reference(reference)
                .set_system_bars_appearance(appearance,mask)
        }
        Ok(Some(unsafe{crate::native_insets_controller::sdk::pending_reference(
            self.pending_insets_controller.reference(),source,hide,appearance)}))
    }
    unsafe fn on_system_bar_appearance_changed(&self, appearance: i32) -> Result<(), CallbackFailure> {
        self.update_color_views(None, true)?;
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        if let Some(window) = window {
            window.upgrade().ok_or_else(|| unpaired("released Decor actual Window"))?
                .dispatch_on_system_bar_appearance_changed(appearance)?;
        }
        Ok(())
    }
    unsafe fn on_apply_window_insets(&self, insets: Option<Arc<crate::native_window_insets::WindowInsets>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        self.apply_window_insets(insets)
    }
    unsafe fn set_frame(&self, left: i32, top: i32, right: i32, bottom: i32) -> Result<bool, CallbackFailure> {
        self.set_decor_frame(left, top, right, bottom)
    }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> { self.layout_decor(changed, left, top, right, bottom) }
    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.measure_decor(width_spec, height_spec, None)
    }
    unsafe fn on_measure_in_read(&self, width_spec: i32, height_spec: i32,
        source: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.measure_decor(width_spec, height_spec, Some(source))
    }
    unsafe fn measure_child_with_margins_in_read(&self, child: &crate::native_view::ViewReadLoan<'_>,
        spec: [i32; 2], used: [i32; 2]) -> Result<(), CallbackFailure> {
        self.frame.group().measure_child_with_margins_in_read(child, spec[0], used[0], spec[1], used[1])
    }
    unsafe fn on_draw(&self, _canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).background_fallback.is_some() {
            return Err(unpaired("Decor actual BackgroundFallback.draw"));
        }
        // Original BackgroundFallback.draw returns immediately when !hasFallback.
        Ok(())
    }
    unsafe fn on_attached_to_window_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_attached_to_window(read)
    }
    unsafe fn on_window_focus_changed_in_read(&self, has_focus: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_window_focus_changed(has_focus, read)
    }
    unsafe fn on_detached_from_window_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_detached_from_window(read)
    }
    unsafe fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut out: Vec<u16> = format!("DecorView@{:x}[", self.view().object_identity_hash_code() as u32)
            .to_utf16_vec();
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = window.upgrade().ok_or_else(|| unpaired("released original PhoneWindow"))?;
        // Read the current same Window attributes, not the earlier mLogTag snapshot.
        out.extend(title_suffix(Some(&window.attributes())));
        out.push(u16::from(b']'));
        Ok(out)
    }
    fn root_surface_taker(&self) -> Option<&dyn crate::native_view::RootViewSurfaceTaker> { Some(self) }
    unsafe fn decor_caption_insets_height(&self) -> Result<Option<i32>, CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .and_then(|window| window.upgrade()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !window.is_overlay_with_decor_caption_enabled() { return Ok(Some(0)); }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_caption_view.is_some() {
            return Err(unpaired("DecorView actual caption isCaptionShowing/getCaptionHeight"));
        }
        Ok(Some(0))
    }
    unsafe fn get_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .view_resources()
    }
    unsafe fn on_configuration_changed(&self,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        let configuration = configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.on_configuration_changed(&configuration.snapshot())
    }
    unsafe fn on_window_system_ui_visibility_changed(&self, _visible: i32)
        -> Result<(), CallbackFailure> {
        self.update_color_views(None, true)?;
        self.update_decor_caption_status(&self.configuration()?)?;
        self.recolor_visible_status_guard()
    }
    unsafe fn on_moved_to_display(&self, display_id: i32,
        _configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_display(display_id)
    }
    fn inherited_view(&self) -> Arc<View> { self.view().clone() }
    fn inherited_group(&self) -> Option<Arc<crate::native_view::ViewGroup>> { Some(self.group().clone()) }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> {
        Some(self.frame.as_ref())
    }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        // DecorView has no override of the original empty View callback.
        Ok(())
    }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.group().resolve_layout_params_super()
    }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.group().resolve_layout_params_super_in_read(Some(read))
    }
    fn has_transient_state(&self) -> bool { self.group().has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void)
        -> Result<(), CallbackFailure> { self.view().invalidate_drawable_super(who) }
}
impl DecorView {
    /// # Safety
    /// Original super call on the same Decor and event, without Window.Callback recursion.
    pub unsafe fn super_dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.group().dispatch_touch_event_super(self, event)
    }
    /// Original constructor order; no resource read is precomputed by generateDecor.
    /// # Safety
    /// The actual Context/component and image remain rooted on the original caller.
    #[allow(clippy::too_many_arguments)] // Original constructor inputs and same-owner inward fields.
    pub(super) unsafe fn new(context: Arc<dyn ViewContext>, feature_id: i32,
        window: &Arc<Window>, window_context: &Arc<dyn WindowContext>,
        decor_context: Option<Arc<DecorContext>>, params: &Arc<WindowAttributes>,
        phone_window_fields: &Arc<Mutex<super::Fields>>,
        phone_payload: Option<super::PhonePayloadBinding>,
        ids: &DecorResources) -> Result<Arc<Self>, CallbackFailure> {
        let pending_window_background = Arc::new(Mutex::new(None));
        let background_setter = |background| {
            // Original Decor override sees mWindow == null during super and only
            // writes the same pending member, which has no later field initializer.
            let previous = std::mem::replace(&mut *pending_window_background.lock()
                .unwrap_or_else(|error| error.into_inner()), background);
            drop(previous);
            Ok(())
        };
        let frame = FrameLayout::new_context_with_background(context.clone(),
            &"com.android.internal.policy.DecorView".to_utf16_vec(),
            &ids.view, Some(&background_setter))?;
        // Original Java instance-field initialization precedes the constructor body.
        let legacy_paint = crate::native_graphics_paint::Paint::new(0)?;
        let pending_insets_controller = crate::native_pending_insets_controller::PendingInsetsController::new();
        let show = crate::native_view::load_context_interpolator(context.as_ref(), ids.show_interpolator)?;
        let hide = crate::native_view::load_context_interpolator(context.as_ref(), ids.hide_interpolator)?;
        let bar_duration = context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .integer(ids.bar_enter_exit_duration).map_err(resource_failure)?;
        let force_draws = context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .boolean(ids.force_window_draws_bar_backgrounds).map_err(resource_failure)?
            && params.window_type.load(Ordering::Relaxed) != 2011
            && context.application_target_sdk()? >= 24;
        let semi_transparent_color = context.view_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(ids.semi_transparent_bar_color, None).map_err(resource_failure)?;
        let decor = Arc::new_cyclic(|same| Self { same: same.clone(), frame,
            pending_insets_controller, feature_id, show_interpolator: show,
            hide_interpolator: hide, bar_enter_exit_duration: bar_duration,
            force_window_draws_bar_backgrounds: force_draws,
            semi_transparent_bar_color: semi_transparent_color, decor_context,
            background_blur_on_pre_draw_listener: Arc::new(lifecycle::BackgroundBlurPreDraw::new(same.clone())),
            fields: Mutex::new(Fields { default_opacity: -1,
                drawing_bounds: [0; 4], background_padding: [0; 4], frame_padding: [0; 4],
                frame_offsets: [0; 4], floating_insets: [0; 4],
                apply_floating_horizontal_insets: false, apply_floating_vertical_insets: false,
                allow_update_elevation: false, elevation_adjusted_for_stack: false,
                is_in_picture_in_picture_mode: false, has_caption: false,
                decor_caption_view: None, changing: false,
                last_insets: [0; 4], last_stable_insets: [false; 4], last_window_flags: 0,
                last_suppress_scrim_types: 0,
                last_should_always_consume_system_bars: false, root_scroll_y: 0,
                window: None, phone_window_fields: Weak::new(), phone_payload: None,
                pending_window_background, original_background: None,
                last_original_background: None, resizing_background: None,
                background_blur: None, last_background_blur: None,
                background_insets: [0; 4], last_background_insets: [0; 4], content_root: None,
                backdrop_frame_renderer: None, original_background_blur_radius: 0,
                cross_window_blur_enabled_listener: None,
                cross_window_blur_enabled: false, background_blur_radius: 0,
                window_resize_callbacks_added: false, primary_action_mode_popup: None,
                primary_action_mode: None, floating_action_mode: None,
                floating_toolbar: None, last_background_drawable_callback: None,
                legacy_navigation_bar_background_paint: legacy_paint,
                log_tag: "DecorView".to_utf16_vec(),
                background_fallback: None, draw_legacy_navigation_bar_background: false,
                draw_legacy_navigation_bar_background_handled: false,
                navigation_color: insets::ColorViewState::default(), status_color: insets::ColorViewState::default(),
                primary_action_mode_view: None, primary_action_mode_pending_popup: None,
                primary_action_mode_fade: None, status_guard: None }) });
        let allocation: Arc<dyn ViewObject> = decor.clone();
        decor.view().bind_allocation(&allocation);
        decor.set_window(window, window_context, phone_window_fields, phone_payload)?;
        decor.update_log_tag(Some(params));
        decor.fields.lock().unwrap_or_else(|error| error.into_inner())
            .legacy_navigation_bar_background_paint.set_color(0xff00_0000);
        Ok(decor)
    }

    /// Same View superclass, not an APP-fabricated or policy-side View.
    pub fn view(&self) -> &Arc<View> { self.frame.view() }
    /// Same inherited ViewGroup used by PhoneWindow's original root initialization.
    pub fn group(&self) -> &Arc<crate::native_view::ViewGroup> { self.frame.group() }

    pub(super) fn default_opacity(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).default_opacity
    }

    pub(super) unsafe fn clear_content_view(&self) -> Result<(), CallbackFailure> {
        let source = self.view().reference()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_caption_view.is_some() {
            return Err(unpaired("DecorCaptionView.removeContentView"));
        }
        self.retire_primary_action_mode_content()?;
        let group = self.group();
        for index in (0..group.child_count()).rev() {
            let remove = group.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_view();
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let preserved = [
                    fields.status_color.view.as_ref(),
                    fields.navigation_color.view.as_ref(),
                    fields.status_guard.as_ref().map(crate::native_view::ViewBinding::inherited_view),
                ].into_iter().flatten().any(|retained| Arc::ptr_eq(retained, &child));
                Ok(!preserved)
            })?;
            if remove {
                group.remove_view_at(index as i32, Some(&source))?;
            }
        }
        Ok(())
    }

    pub(super) fn force_window_draws_bar_backgrounds(&self) -> bool {
        self.force_window_draws_bar_backgrounds
    }

    pub(super) fn cross_window_blur_supported(&self) -> bool {
        crate::native_cross_window_blur_listeners::cross_window_blur_supported()
    }

    pub(super) fn original_background(&self) -> Option<crate::native_view::DrawableReference> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).original_background.clone()
    }

    pub(super) unsafe fn set_background_blur_radius(&self, radius: i32)
        -> Result<(), CallbackFailure> {
        let has_listener = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.original_background_blur_radius = radius;
            fields.cross_window_blur_enabled_listener.is_some()
        };
        if radius > 0 || has_listener {
            return Err(unpaired("Decor cross-window blur listener/pre-draw update"));
        }
        Ok(())
    }

    /// Original resources-loaded body constructs this internal hierarchy only.
    /// Caption/backdrop work remains guarded by the same actual constructor state
    /// and current Resources configuration, not by an assumed fullscreen default.
    pub(super) unsafe fn on_resources_loaded(&self, inflater: &Arc<crate::native_layout_inflater::LayoutInflater>,
        layout: u32, ids: &ConstructorResources) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).backdrop_frame_renderer.is_some() {
            return Err(unpaired("BackdropFrameRenderer.onResourcesLoaded"));
        }
        // clearContentView keeps the color views and status guard on a preserved
        // Decor. createDecorCaptionView extracts only an actual caption view.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_caption_view.is_some() {
            return Err(unpaired("DecorCaptionView child extraction on reused Decor"));
        }
        let window = self.fields.lock().unwrap_or_else(|error| error.into_inner()).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.upgrade()
            .ok_or_else(|| unpaired("released original PhoneWindow"))?;
        let window_type = window.attributes().window_type.load(Ordering::Relaxed);
        let application = matches!(window_type, 1 | 2 | 4);
        // This Resources/configuration read is unconditional, before the caption guard.
        let configuration = self.configuration()?;
        let phone = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .phone_window_fields.upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
        let floating = phone.lock().unwrap_or_else(|error| error.into_inner()).is_floating;
        if !floating && application && configuration.window.windowing_mode == 5
            && !crate::native_view_root_impl::caption_on_shell()? {
            return Err(unpaired("inflateDecorCaptionView/setPhoneWindow"));
        }
        // Original createDecorCaptionView calls enableCaption(false) even for no
        // caption. The genuine initial mHasCaption=false performs no callback.
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).has_caption {
            return Err(unpaired("enableCaption(false) foreground/insets notification"));
        }
        let root = inflater.reference()?.inflate(layout, None, false, ids)?;
        let allocation = root.allocation()?;
        let params: Arc<dyn crate::native_view::LayoutParamsObject> =
            Arc::new(crate::native_view::LayoutParams::new(-1, -1));
        self.group().add_view_in_source(Some(allocation.clone()), 0, params, Some(&root), None)?;
        if allocation.inherited_group().is_none() {
            return Err(unpaired("Decor inflated content root ViewGroup class-cast"));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).content_root = Some(allocation);
        self.initialize_elevation()
    }

    unsafe fn configuration(&self) -> Result<crate::native_configuration::Configuration, CallbackFailure> {
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_system_resources::reference_configuration(resources.borrowed_handle())
            .map_err(resource_failure)
    }

    unsafe fn initialize_elevation(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_update_elevation = false;
        self.update_elevation()
    }

    unsafe fn update_elevation(&self) -> Result<(), CallbackFailure> {
        let configuration = self.configuration()?;
        let phone = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .phone_window_fields.upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
        // updateElevation reads current configuration before this original early return.
        if phone.lock().unwrap_or_else(|error| error.into_inner()).render_shadows_in_compositor {
            return Ok(());
        }
        let (previously_adjusted, resizing) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            (fields.elevation_adjusted_for_stack, fields.backdrop_frame_renderer.is_some())
        };
        let elevation = if configuration.window.windowing_mode == 5 && !resizing {
            // Focus is evaluated before the original !mAllowUpdateElevation override.
            let focused = self.view().has_window_focus()?;
            let elevation = if !self.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_update_elevation || focused { 20.0 } else { 5.0 };
            let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let density = crate::native_system_resources::density_for_resources(&resources)
                .map_err(resource_failure)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).elevation_adjusted_for_stack = true;
            elevation * density
        } else {
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).elevation_adjusted_for_stack = false;
            0.0
        };
        let adjusted = self.fields.lock().unwrap_or_else(|error| error.into_inner()).elevation_adjusted_for_stack;
        if (previously_adjusted || adjusted) && self.view().elevation()? != elevation {
            if !resizing {
                return Err(unpaired("PhoneWindow.setElevation surface-insets/callback"));
            }
            self.view().set_elevation(elevation)?;
        }
        Ok(())
    }

    // View's inherited onConfigurationChanged is empty. Decor then evaluates
    // caption status before its existing original elevation implementation.
    pub(super) unsafe fn on_configuration_changed(&self,
        configuration: &crate::native_configuration::Configuration) -> Result<(), CallbackFailure> {
        self.update_decor_caption_status(configuration)?;
        self.initialize_elevation()
    }

    fn update_decor_caption_status(
        &self, configuration: &crate::native_configuration::Configuration,
    ) -> Result<(), CallbackFailure> {
        let window = &configuration.window;
        let has_caption = window.activity_type == 1
            && (window.windowing_mode == 5 || window.display_windowing_mode == 5);
        let display_caption = has_caption && !(window.windowing_mode == 1
            && (self.view().window_system_ui_visibility() | self.view().system_ui_visibility()) & 4 != 0);
        let caption = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .decor_caption_view.clone();
        if caption.is_none() && display_caption {
            return Err(unpaired("DecorView.createDecorCaptionView/configuration hierarchy"));
        } else if caption.is_some() {
            return Err(unpaired("DecorCaptionView.onConfigurationChanged/enableCaption"));
        }
        Ok(())
    }

    pub(super) unsafe fn update_picture_in_picture_outline_provider(&self, mode: bool)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .is_in_picture_in_picture_mode == mode { return Ok(()); }
        if mode {
            let window = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                .window.as_ref().and_then(Weak::upgrade)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let callback = window.window_controller_callback();
            if let Some(callback) = callback {
                if callback.is_task_root()? {
                    return Err(unpaired("View.setOutlineProvider(PIP_OUTLINE_PROVIDER)"));
                }
            }
        } else {
            return Err(unpaired("View.getOutlineProvider/restore Decor.mLastOutlineProvider"));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).is_in_picture_in_picture_mode = mode;
        Ok(())
    }

    /// PhoneWindow.setTheme only forwards to the original DecorContext subclass, after
    /// committing PhoneWindow.mTheme; another actual View Context remains untouched.
    pub(super) unsafe fn apply_phone_window_theme(&self, resource: u32)
        -> Result<(), CallbackFailure> {
        if let Some(context) = &self.decor_context { context.set_theme(resource)?; }
        Ok(())
    }

    pub(super) unsafe fn set_window(&self, window: &Arc<Window>,
        context: &Arc<dyn WindowContext>, phone_window_fields: &Arc<Mutex<super::Fields>>,
        phone_payload: Option<super::PhonePayloadBinding>) -> Result<(), CallbackFailure> {
        let previous_payload = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window = Some(Arc::downgrade(window));
            fields.phone_window_fields = Arc::downgrade(phone_window_fields);
            std::mem::replace(&mut fields.phone_payload, phone_payload.clone())
        };
        drop(previous_payload);
        if let Some(decor_context) = &self.decor_context {
            decor_context.set_phone_window(window, context, phone_payload)?;
        }
        // Original pending value is cleared before setWindowBackground dispatch.
        let pending_member = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .pending_window_background.clone();
        let pending = pending_member.lock().unwrap_or_else(|error| error.into_inner()).take();
        if let Some(pending) = pending { self.set_window_background(Some(pending))?; }
        Ok(())
    }

    /// Original startChanging suppresses only the subsequent drawableChanged body.
    pub(super) fn start_changing(&self) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).changing = true;
    }

    /// The original flag is cleared before drawableChanged. Its failure must not
    /// put the Decor back into the changing state or roll back prior setters.
    pub(super) unsafe fn finish_changing(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).changing = false;
        self.drawable_changed()
    }

    /// Actual Decor override; the super View receiver still receives exactly this
    /// same Drawable. Field guards never span a Drawable/View virtual callback.
    pub(super) unsafe fn set_window_background(&self,
        drawable: Option<crate::native_view::DrawableReference>) -> Result<(), CallbackFailure> {
        let (window, previous) = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.window.is_none() {
                let pending = fields.pending_window_background.clone();
                drop(fields);
                let previous = std::mem::replace(&mut *pending.lock()
                    .unwrap_or_else(|error| error.into_inner()), drawable);
                drop(previous);
                return Ok(());
            }
            if same_drawable(&fields.original_background, &drawable) { return Ok(()); }
            (fields.window.clone(), std::mem::replace(&mut fields.original_background, drawable.clone()))
        };
        drop(previous);
        self.update_background_drawable()?;
        let window = window.expect("same non-null PhoneWindow member").upgrade()
            .ok_or_else(|| unpaired("released original PhoneWindow"))?;
        let phone = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .phone_window_fields.upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
        let window_translucent = phone.lock().unwrap_or_else(|error| error.into_inner()).is_translucent
            || window.attributes().flags.load(Ordering::Relaxed) & 0x0010_0000 != 0;
        let resizing = match drawable {
            Some(drawable) => enforce_non_translucent_background(drawable, window_translucent)?,
            None => {
                let (background, fallback) = {
                    let fields = phone.lock().unwrap_or_else(|error| error.into_inner());
                    (fields.background_drawable.clone(), fields.background_fallback_drawable.clone())
                };
                match background.or(fallback) {
                    Some(drawable) => enforce_non_translucent_background(drawable, window_translucent)?,
                    None => Arc::new(Mutex::new(crate::native_graphics_drawable::
                        new_color_instance(0xff00_0000)?)),
                }
            }
        };
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(|error| error.into_inner()).resizing_background, Some(resizing.clone()));
        drop(previous);
        let mut padding = crate::native_graphics_drawable::Insets::default();
        crate::native_graphics_drawable::borrow_instance(drawable_handle(&resizing))
            .get_padding(&mut padding)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_padding =
            [padding.left, padding.top, padding.right, padding.bottom];
        if !View::broken_window_background() { self.drawable_changed()?; }
        Ok(())
    }

    unsafe fn update_background_drawable(&self) -> Result<(), CallbackFailure> {
        let (background, blur, insets) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.background_insets == fields.last_background_insets
                && same_drawable(&fields.background_blur, &fields.last_background_blur)
                && same_drawable(&fields.original_background, &fields.last_original_background) {
                return Ok(());
            }
            (fields.original_background.clone(), fields.background_blur.clone(), fields.background_insets)
        };
        if blur.is_some() { return Err(unpaired("Decor background LayerDrawable blur")); }
        if background.is_some() && insets != [0; 4] {
            return Err(unpaired("Decor background InsetDrawable wrapper"));
        }
        self.view().set_background_drawable(background.clone())?;
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.last_background_insets = insets;
        fields.last_background_blur = blur;
        fields.last_original_background = background;
        Ok(())
    }

    /// Original frame setter compares the actual foreground identity, commits it
    /// through View, then reads frame padding and performs drawableChanged.
    pub(super) unsafe fn set_window_frame(&self,
        drawable: Option<crate::native_view::DrawableReference>) -> Result<(), CallbackFailure> {
        if same_drawable(&self.view().foreground(), &drawable) { return Ok(()); }
        self.view().set_foreground(drawable.clone())?;
        let mut padding = crate::native_graphics_drawable::Insets::default();
        if let Some(drawable) = drawable {
            crate::native_graphics_drawable::borrow_instance(drawable_handle(&drawable))
                .get_padding(&mut padding)?;
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).frame_padding =
            [padding.left, padding.top, padding.right, padding.bottom];
        self.drawable_changed()
    }

    unsafe fn drawable_changed(&self) -> Result<(), CallbackFailure> {
        let (frame_padding, background_padding) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.changing { return Ok(()); }
            (fields.frame_padding, fields.background_padding)
        };
        self.view().set_padding([
            frame_padding[0].wrapping_add(background_padding[0]),
            frame_padding[1].wrapping_add(background_padding[1]),
            frame_padding[2].wrapping_add(background_padding[2]),
            frame_padding[3].wrapping_add(background_padding[3])])?;
        self.view().request_layout()?;
        self.view().invalidate()?;
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_system_resources::reference_configuration(resources.borrowed_handle())
            .map_err(resource_failure)?;
        let phone = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .phone_window_fields.upgrade().ok_or_else(|| unpaired("released original PhoneWindow fields"))?;
        let render_shadows = phone.lock().unwrap_or_else(|error| error.into_inner())
            .render_shadows_in_compositor;
        let has_shadow = matches!(configuration.window.windowing_mode, 2 | 5);
        let opacity = if has_shadow && !render_shadows { -3 } else {
            let background = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                .original_background.clone();
            let foreground = self.view().foreground();
            match (background, foreground) {
                (None, _) => -1,
                (Some(background), None) => drawable_opacity(&background)?,
                (Some(background), Some(foreground)) if frame_padding.iter().all(|value| *value <= 0) => {
                    let foreground_opacity = drawable_opacity(&foreground)?;
                    let background_opacity = drawable_opacity(&background)?;
                    if foreground_opacity == -1 || background_opacity == -1 { -1 }
                    else if foreground_opacity == 0 { background_opacity }
                    else if background_opacity == 0 { foreground_opacity }
                    else { resolve_opacity(foreground_opacity, background_opacity) }
                }
                (Some(_), Some(_)) => -3,
            }
        };
        let window = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.default_opacity = opacity;
            fields.window.clone()
        };
        if self.feature_id < 0 {
            window.ok_or_else(native_throwable_sdk::null_pointer_failure)?.upgrade()
                .ok_or_else(|| unpaired("released original PhoneWindow"))?
                .set_default_window_format(opacity)?;
        }
        Ok(())
    }

    fn update_log_tag(&self, params: Option<&Arc<WindowAttributes>>) {
        let mut log_tag = "DecorView[".to_utf16_vec();
        log_tag.extend(title_suffix(params)); log_tag.push(u16::from(b']'));
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).log_tag = log_tag;
    }
}

fn title_suffix(params: Option<&Arc<WindowAttributes>>) -> Vec<u16> {
    let Some(params) = params else { return Vec::new(); };
    let title = params.get_title();
    // Java String.split("\\.") discards trailing empty substrings, but retains
    // the original empty input's empty element. No lossy UTF-16 conversion occurs.
    let end = title.iter().rposition(|unit| *unit != u16::from(b'.'))
        .map_or(0, |last| last + 1);
    title[..end].rsplit(|unit| *unit == u16::from(b'.')).next().unwrap_or(&[]).to_vec()
}
impl crate::native_view::RootViewSurfaceTaker for DecorView {
    unsafe fn on_root_view_scroll_y_changed(&self, scroll_y: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).root_scroll_y = scroll_y;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_caption_view.is_some() {
            return Err(unpaired("Decor actual caption onRootViewScrollYChanged"));
        }
        self.update_color_view_translations()
    }
    fn will_take_surface(&self) -> Option<crate::native_view::SurfaceTakerCallbackReference> {
        if self.feature_id >= 0 { return None; }
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phone_window_fields.upgrade().expect("same PhoneWindow remains rooted through original Decor query");
        let callback = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_surface_callback.clone();
        callback
    }
    fn will_take_input_queue(&self) -> Option<crate::native_view::InputQueueCallbackReference> {
        if self.feature_id >= 0 { return None; }
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phone_window_fields.upgrade().expect("same PhoneWindow remains rooted through original Decor query");
        let callback = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take_input_queue_callback.clone();
        callback
    }
    fn pending_insets_controller(&self)
        -> Option<crate::native_pending_insets_controller_reference::PendingInsetsControllerReference> {
        Some(self.pending_insets_controller.reference())
    }
}

fn drawable_handle(drawable: &crate::native_view::DrawableReference) -> *const std::ffi::c_void {
    drawable.lock().unwrap_or_else(|error| error.into_inner()).as_native_handle()
}
fn same_drawable(left: &Option<crate::native_view::DrawableReference>,
    right: &Option<crate::native_view::DrawableReference>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => drawable_handle(left) == drawable_handle(right),
        _ => false,
    }
}
unsafe fn enforce_non_translucent_background(drawable: crate::native_view::DrawableReference,
    translucent: bool) -> Result<crate::native_view::DrawableReference, CallbackFailure> {
    if !translucent {
        if let Some(copy) = crate::native_graphics_drawable::borrow_instance(
            drawable_handle(&drawable)).non_translucent_color_copy()? {
            return Ok(Arc::new(Mutex::new(copy)));
        }
    }
    Ok(drawable)
}
unsafe fn drawable_opacity(drawable: &crate::native_view::DrawableReference)
    -> Result<i32, CallbackFailure> {
    crate::native_graphics_drawable::borrow_instance(drawable_handle(drawable)).opacity()
}
fn resolve_opacity(left: i32, right: i32) -> i32 {
    if left == right { left }
    else if left == 0 || right == 0 { 0 }
    else if left == -3 || right == -3 { -3 }
    else if left == -2 || right == -2 { -2 }
    else { -1 }
}

pub(super) fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}
fn unpaired(part: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(part)) }
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "original DecorView receiver is unpaired: {}", self.0)
    }
}
impl std::error::Error for Unpaired {}

impl DecorView {
    /// Original action-mode priority, then inherited ViewGroup dispatch, then
    /// this attached Root's same UnhandledKeyManager (detached remains false).
    /// # Safety
    /// Same actual UI hierarchy/component and event/source through callbacks/CF.
    pub unsafe fn super_dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        if event.key_code() == 4 {
            let action = event.action();
            let mode = self.current_primary_action_mode();
            if let Some(mode) = mode {
                if action == 1 { mode.finish()?; }
                return Ok(true);
            }
        }
        if self.group().dispatch_key_event_super(self, event)? { return Ok(true); }
        match self.view().get_view_root_impl()? {
            Some(root) => root.dispatch_unhandled_key_event(event),
            None => Ok(false),
        }
    }
    unsafe fn dispatch_decor_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let code = event.key_code();
        let action = event.action();
        let is_down = action == 0;
        if is_down && event.repeat_count() == 0 {
            let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phone_window_fields.upgrade()
                .ok_or_else(|| unpaired("Decor lost original PhoneWindow fields"))?;
            let chord = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).panel_chording_key;
            if chord > 0 && chord != code && self.dispatch_key_shortcut_event(event)? { return Ok(true); }
            let prepared = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prepared_panel.clone();
            if prepared.is_some_and(|panel| panel.is_open())
                && unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.prepared_panel_shortcut(event, true))? } {
                return Ok(true);
            }
        }
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .and_then(|window| window.upgrade()).ok_or_else(|| unpaired("Decor lost original Window"))?;
        if !window.is_destroyed() {
            let callback = window.callback()?;
            let result = if self.feature_id < 0 {
                match callback.as_ref(){Some(callback)=>callback.dispatch_key_event(event),
                    None=>self.group().dispatch_key_event_super(self,event)}
            }else{self.group().dispatch_key_event_super(self,event)};
            let handled=result?;
            if handled { return Ok(true); }
        }
        // PhoneWindow.onKeyDown/onKeyUp is evaluated after the callback; its
        // fresh getKeyCode can observe a callback's same-event mutation.
        self.window_key_fallback(is_down, event.key_code(), event, &window)
    }
    unsafe fn window_key_fallback(&self, is_down: bool, code: i32, event: &crate::native_key_event::KeyEvent,
        window: &Arc<Window>) -> Result<bool, CallbackFailure> {
        let phone = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).phone_window_fields.upgrade()
            .ok_or_else(|| unpaired("Decor lost original PhoneWindow fields"))?;
        // Original onKeyDown/onKeyUp reads the same Window's mDecor field; the
        // strong field value is held across the synchronous getter.
        let decor = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        let state = decor.map(|decor| decor.view().key_dispatcher_state()).flatten();
        // The original local DispatcherState is an independent strong Java
        // reference even if a callback replaces the original Window's Decor.
        if !is_down { if let Some(state) = state.as_ref() { state.handle_up_event(event)?; } }
        match code {
            24 | 25 | 164 | 85 | 86 | 87 | 88 | 89 | 90 | 91 | 126 | 127 | 130 | 79 =>
                Err(unpaired("PhoneWindow actual media/volume key dispatch")),
            82 => {
                let feature = self.feature_id.max(0);
                unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.panel_key(feature, is_down, event))?; }
                Ok(true)
            }
            4 => {
                if is_down {
                    if event.repeat_count() > 0 || self.feature_id < 0 { return Ok(false); }
                    if let Some(state) = state {
                        unsafe { self.panel_owner()?.with_panel_owner(|phone| {
                            state.start_tracking(event, Some(phone.panel_key_target))
                        })?; }
                    }
                    Ok(true)
                } else if self.feature_id >= 0 && event.is_tracking() && !event.is_canceled() {
                    unsafe { self.panel_owner()?.with_panel_owner(|phone| phone.release_panel_back(self.feature_id))?; }
                    Ok(true)
                } else { Ok(false) }
            }
            84 if !is_down => Err(unpaired("PhoneWindow original SEARCH keyguard/watch/search branch")),
            171 if !is_down => {
                let supports = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).supports_picture_in_picture;
                if supports && !event.is_canceled() {
                    window.window_controller_callback().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .enter_picture_in_picture_mode_if_possible()?;
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn panel_owner(&self) -> Result<super::PhonePayloadBinding, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .phone_payload.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn has_primary_action_mode(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).primary_action_mode.is_some()
    }
}
