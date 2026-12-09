// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WindowStateAnimator, owned only by its actual WindowState.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::session::Session;
use crate::window_manager::display_area::{DisplayAreaObject, PendingTransactionLease};
use crate::window_manager::root_window_container::RootDisplayChild;
use crate::window_manager::wallpaper_controller::WallpaperController;
use crate::window_manager::window_animator::WindowAnimator;
use crate::window_manager::window_state::WindowState;
use crate::window_manager::window_state::WindowStateReference;
use crate::window_manager::window_surface_controller::WindowSurfaceController;
use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_rect::Rect;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use crate::native_phone_window_manager::PhoneWindowManager;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::AtomicI32;

pub(in crate::window_manager) struct WindowStateAnimator {
    object_hash: AtomicI32,
    service: Weak<WindowManagerService>,
    window: Weak<WindowState>,
    // Inward binding to WMS's one process-owned WindowAnimator. Its original
    // lastWindowFreezeSource is an escaping strong window root, so this back-edge
    // must not itself root that owner (Java collected the resulting object cycle).
    animator: Weak<WindowAnimator>,
    session: Arc<Session>,
    #[allow(dead_code)] // Original Policy root for animation consumers, not a duplicate Policy.
    policy: Arc<PhoneWindowManager>,
    context: NativeApplicationContext,
    is_wallpaper: bool,
    // The controller's escaping target retains this window. This inward binding
    // must not complete a controller -> window -> animator -> controller cycle.
    wallpaper_controller: Weak<WallpaperController>,
    state: Mutex<AnimatorState>,
}
struct AnimatorState {
    animation_is_entrance: bool,
    shown_alpha: f32,
    alpha: f32,
    last_alpha: f32,
    #[allow(dead_code)] // Original animation decor geometry; positive animation remains unpaired.
    system_decor_rect: Rect,
    enter_animation_pending: bool,
    entering_animation: bool,
    draw_state: i32,
    last_hidden: bool,
    attribute_type: i32,
    surface_controller: Option<Arc<WindowSurfaceController>>,
}
impl WindowStateAnimator {
    /// WindowState's original override invokes this after WindowContainer's
    /// finish callbacks. No animation loader/start policy is supplied here.
    pub(in crate::window_manager) fn on_animation_finished(&self) -> Result<(), CallbackFailure> {
        if native_framework::native_protolog_owner::wm_debug_anim_enabled() {
            let description = self.description_utf16()?;
            let exiting = self.window_for_surface()?.is_animating_exit().to_string()
                .to_utf16_vec();
            let reported = match self.window_for_surface()?.activity_record()? {
                Some(activity) => activity.reported_visible_for_animation(), None => false,
            }.to_string().to_utf16_vec();
            native_framework::native_protolog_owner::verbose_wm_debug_anim_strings(1810209625,
                &[Some(&description), Some(&exiting), Some(&reported)])?;
        }
        let window = self.window_for_surface()?;
        window.check_policy_visibility_change_for_insets()?;
        let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if matches!(self.attribute_type(), 2000 | 2040) && window.visible_by_policy_for_drawn_wait() {
            display.set_layout_needed_for_policy();
        }
        window.on_exit_animation_done()?;
        display.add_pending_layout_changes(8);
        if self.wallpaper_controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_wallpaper_target(&window) {
            display.add_pending_layout_changes(4);
        }
        if let Some(activity) = window.activity_record()? { activity.update_reported_visibility_for_removal()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn hide_global_for_policy_change(&self) -> Result<(), CallbackFailure> {
        let transaction = native_framework::native_surface_control_globals::native_transaction_handle();
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.last_hidden { return Ok(()); }
            state.last_hidden = true;
        }
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        // Preserve original receiver/argument evaluation, including a null
        // global Transaction which is unused when no buffer surface is shown.
        if let Some(controller) = controller { controller.hide_global(transaction)?; }
        Ok(())
    }
    pub(in crate::window_manager) fn finish_entering_animation(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entering = state.entering_animation;
        if entering { state.entering_animation = false; }
        entering
    }
    pub(in crate::window_manager) fn mark_enter_animation_on_add(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.enter_animation_pending = true;
        state.entering_animation = true;
    }
    pub(in crate::window_manager) fn attribute_type(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attribute_type
    }
    pub(in crate::window_manager) fn new(window: &Arc<WindowState>, service: &Arc<WindowManagerService>)
        -> Result<Arc<Self>, CallbackFailure> {
        let animator = service.placement_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let session = Arc::clone(&window.session);
        let attribute_type = window.attributes.window_type.load(std::sync::atomic::Ordering::Relaxed);
        let is_wallpaper = window.is_wallpaper();
        let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let wallpaper_controller = display.wallpaper_controller_for_window()?;
        Ok(Arc::new(Self { object_hash: AtomicI32::new(0), service: Arc::downgrade(service), window: Arc::downgrade(window),
            animator: Arc::downgrade(&animator), session, policy, context, is_wallpaper,
            wallpaper_controller: Arc::downgrade(&wallpaper_controller),
            state: Mutex::new(AnimatorState { animation_is_entrance: false, shown_alpha: 0.0,
                alpha: 0.0, last_alpha: 0.0, system_decor_rect: Rect::default(),
                enter_animation_pending: false, entering_animation: false, draw_state: 0,
                last_hidden: false, attribute_type, surface_controller: None }) }))
    }
    pub(in crate::window_manager) fn set_alpha(&self, value: f32) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alpha = value;
    }
    pub(in crate::window_manager) fn hide(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.last_hidden { return Ok(()); }
            state.last_hidden = true;
        }
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        if let Some(controller) = controller { controller.hide(transaction)?; }
        Ok(())
    }

    fn compute_shown_frame_locked(&self) -> Result<(), CallbackFailure> {
        if self.is_wallpaper && self.service_for_surface()?.root_for_animator()
            .map_err(crate::window_manager::display_area::ordering_failure)?.wallpaper_action_pending_for_window() {
            return Ok(());
        }
        if self.window_for_surface()?.is_drag_resize_changed()? { return Ok(()); }
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.shown_alpha = state.alpha;
        Ok(())
    }

    pub(in crate::window_manager) fn prepare_surface_locked(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        let window = self.window_for_surface()?;
        if !self.has_surface() {
            if window.orientation_changing()? && window.is_gone_for_layout()? {
                window.set_orientation_changing(false)?;
            }
            return Ok(());
        }
        self.compute_shown_frame_locked()?;
        if !window.is_on_screen()? {
            self.hide(transaction)?;
            self.wallpaper_controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .hide_wallpapers(&window)?;
            if window.orientation_changing()? && window.is_gone_for_layout()? {
                window.set_orientation_changing(false)?;
            }
        } else {
            let changed = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.last_alpha != state.shown_alpha || state.last_hidden
            };
            if changed {
                {
                    let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.last_alpha = state.shown_alpha;
                }
                let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .surface_controller.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let shown_alpha = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown_alpha;
                let prepared = controller.prepare_to_show_in_transaction(transaction, shown_alpha)?;
                if prepared && self.draw_state() == 4 && self.last_hidden() {
                    let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .surface_controller.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    controller.show_robustly(transaction)?;
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_hidden = false;
                    let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if !display.last_has_content_for_window() { display.add_pending_layout_changes(8); }
                }
            }
        }
        if window.orientation_changing()? {
            if !window.is_drawn() {
                if window.cached_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .should_sync_rotation_change(&window)? {
                    self.service_for_surface()?.root_for_animator()
                        .map_err(crate::window_manager::display_area::ordering_failure)?
                        .mark_orientation_change_incomplete_for_window();
                    // Keep the complete local window envelope until this preparation returns.
                    #[allow(clippy::redundant_clone)]
                    self.animator.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .set_last_window_freeze_source(window.clone());
                }
            } else { window.set_orientation_changing(false)?; }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn draw_state(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).draw_state
    }
    pub(in crate::window_manager) fn set_draw_pending_for_resize(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).draw_state = 1;
    }
    pub(in crate::window_manager) fn reset_draw_state(&self) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).draw_state = 1;
        let window = self.window_for_surface()?;
        if let Some(activity) = window.token.as_activity_record() {
            if !activity.is_animating(1, -1)? { activity.clear_all_drawn(); }
        }
        Ok(())
    }
    /// Original buffer-layer allocation. The controller publication precedes its
    /// color transaction; neither catch rolls a partially published controller back.
    pub(in crate::window_manager) fn create_surface_locked(self: &Arc<Self>)
        -> Result<Option<Arc<WindowSurfaceController>>, CallbackFailure> {
        let existing = self.surface_controller();
        if existing.is_some() { return Ok(existing); }
        let window = self.window_for_surface()?;
        window.set_has_surface(false);
        self.reset_draw_state()?;
        self.service_for_surface()?.make_window_freezing_screen_if_needed(&window)?;
        let mut flags = 0x0000_0004; // SurfaceControl.HIDDEN.
        if window.is_secure_locked()? { flags |= 0x0000_0080; }
        if window.attributes.private_flags.load(std::sync::atomic::Ordering::Relaxed)
            & (1 << 20) != 0 { flags |= 0x0000_0040; }
        let outcome = (|| {
            let accelerated = window.attributes.flags.load(std::sync::atomic::Ordering::Relaxed)
                & 0x0100_0000 != 0;
            let format = if accelerated { -3 } else {
                window.attributes.format.load(std::sync::atomic::Ordering::Relaxed)
            };
            let controller = WindowSurfaceController::new(&window.attributes.get_title(),
                format, flags, self,
                window.attributes.window_type.load(std::sync::atomic::Ordering::Relaxed))?;
            let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .surface_controller.replace(controller);
            drop(previous);
            let controller = self.surface_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut transaction = PendingTransactionLease::new(window.pending_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            controller.set_color_space_agnostic(transaction.transaction(),
                window.attributes.private_flags.load(std::sync::atomic::Ordering::Relaxed)
                    & (1 << 24) != 0)?;
            // Java holds no local transaction guard across subsequent callbacks.
            drop(transaction);
            window.set_has_surface(true);
            window.force_input_window_handle_change()?;
            Ok(())
        })();
        if let Err(failure) = outcome {
            if native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_text_abi::CatchMembership::SurfaceOutOfResources) {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                    "WindowManager", "OutOfResourcesException creating surface");
                self.service_for_surface()?.root_for_animator()
                    .map_err(crate::window_manager::display_area::ordering_failure)?
                    .reclaim_some_surface_memory(self, "create", true)?;
            } else if crate::window_manager::window_surface_controller::is_runtime_exception(&failure) {
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| failure.clone())?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 6,
                    crate::window_manager::WINDOW_MANAGER_LOG_TAG,
                    &"Exception creating surface (parent dead?)".to_utf16_vec(),
                    readout) }.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            } else { return Err(failure); }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).draw_state = 0;
            return Ok(None);
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_hidden = true;
        Ok(self.surface_controller())
    }
    pub(in crate::window_manager) fn surface_controller(&self) -> Option<Arc<WindowSurfaceController>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone()
    }
    pub(in crate::window_manager) fn session_for_surface(&self) -> Arc<Session> { Arc::clone(&self.session) }
    pub(in crate::window_manager) fn finish_drawing_locked(&self, post_draw_transaction: Option<&mut Transaction>)
        -> Result<bool, CallbackFailure> {
        let mut layout_needed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.draw_state == 1 { state.draw_state = 2; true } else { false }
        };
        if let Some(post_draw_transaction) = post_draw_transaction {
            let window = self.window_for_surface()?;
            let mut transaction = PendingTransactionLease::new(window.sync_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            transaction.transaction().merge(post_draw_transaction);
            layout_needed = true;
        }
        Ok(layout_needed)
    }
    pub(in crate::window_manager) fn commit_finish_drawing_locked(&self) -> Result<bool, CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.draw_state != 2 && state.draw_state != 3 { return Ok(false); }
            state.draw_state = 3;
        }
        let window = self.window_for_surface()?;
        if window.token.as_activity_record().map(|activity| activity.can_show_windows())
            .transpose()?.unwrap_or(true)
            || window.attributes.window_type.load(std::sync::atomic::Ordering::Relaxed) == 3 {
            return window.perform_show_locked();
        }
        Ok(false)
    }
    pub(in crate::window_manager) fn has_surface_controller(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.is_some()
    }
    pub(in crate::window_manager) fn set_drawn_for_show(&self) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.last_alpha = -1.0;
        state.draw_state = 4;
    }

    pub(in crate::window_manager) fn apply_enter_animation_locked(&self) -> Result<(), CallbackFailure> {
        let transit = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.enter_animation_pending { state.enter_animation_pending = false; 1 } else { 3 }
        };
        if self.attribute_type() != 1 && !self.is_wallpaper {
            self.apply_animation_locked(transit, true)?;
        }
        let service = self.service_for_surface()?;
        if service.accessibility_has_callbacks_for_animator()
            .map_err(crate::window_manager::display_area::ordering_failure)? {
            service.on_accessibility_window_transition(self.window_for_surface()?.window.as_ref(), transit)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn apply_animation_locked(&self, transit: i32, entrance: bool)
        -> Result<bool, CallbackFailure> {
        let window = self.window_for_surface()?;
        if window.is_animating(0, -1)? && self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).animation_is_entrance == entrance {
            return Ok(true);
        }
        if window.window_type() == 2011 {
            window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .adjust_for_ime_if_needed()?;
            if entrance {
                window.set_display_layout_needed()?;
                self.service_for_surface()?.request_traversal_locked()?;
            }
        }
        if window.controllable_inset_provider_for_policy().is_some() { return Ok(false); }
        if window.token.ok_to_animate_for_window()? {
            let display = window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let animation = display.display_policy_for_window_add()?.select_window_animation(&window, transit)?;
            let mut attr = -1;
            let loaded = if animation == 0 {
                use native_framework::native_system_resources_client::styleables;
                let selected = match transit {
                    1 => Some(styleables::WINDOWANIMATION_WINDOWENTERANIMATION),
                    2 => Some(styleables::WINDOWANIMATION_WINDOWEXITANIMATION),
                    3 => Some(styleables::WINDOWANIMATION_WINDOWSHOWANIMATION),
                    4 => Some(styleables::WINDOWANIMATION_WINDOWHIDEANIMATION),
                    _ => None,
                };
                if let Some(selected) = selected {
                    attr = selected as i32;
                    display.app_transition_for_launch()?.load_window_animation_attr(
                        &window.attributes, selected)?
                } else { None }
            } else if animation == -1 { None } else {
                native_framework::native_trace_client::trace_begin(1 << 5, Some("WSA#loadAnimation"));
                let loaded = native_framework::native_transition_animation::TransitionAnimation::load_animation_from_context(
                    &self.context, animation)?;
                native_framework::native_trace_client::trace_end(1 << 5);
                loaded
            };
            if native_framework::native_protolog_owner::wm_debug_anim_enabled() {
                let description = self.description_utf16()?;
                let anim = i64::from(animation).to_string().to_utf16_vec();
                let attr = i64::from(attr).to_string().to_utf16_vec();
                let transit = i64::from(transit).to_string().to_utf16_vec();
                let kind = i64::from(self.attribute_type()).to_string().to_utf16_vec();
                let entrance = entrance.to_string().to_utf16_vec();
                let callers = native_framework::native_debug_callers::get_callers(20)?;
                let loaded_text = loaded.as_ref().map_or("null", |value| value.class_name()).to_utf16_vec();
                native_framework::native_protolog_owner::verbose_wm_debug_anim_strings(-1_318_478_129,
                    &[Some(&description), Some(&anim), Some(&attr), Some(&loaded_text),
                      Some(&transit), Some(&kind), Some(&entrance), Some(&callers)])?;
            }
            if let Some(loaded) = loaded {
                native_framework::native_trace_client::trace_begin(1 << 5, Some("WSA#startAnimation"));
                window.start_window_animation(loaded)?;
                native_framework::native_trace_client::trace_end(1 << 5);
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .animation_is_entrance = entrance;
            }
        } else {
            window.cancel_animation()?;
        }
        window.is_animating(0, 16)
    }
    pub(in crate::window_manager) fn set_color_space_agnostic_locked(&self, agnostic: bool)
        -> Result<(), CallbackFailure> {
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        let Some(controller) = controller else { return Ok(()); };
        let window = self.window_for_surface()?;
        let mut transaction = PendingTransactionLease::new(window.pending_transaction_for_window()?)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        controller.set_color_space_agnostic(transaction.transaction(), agnostic)
    }
    pub(in crate::window_manager) fn set_opaque_locked(&self, opaque: bool) -> Result<(), CallbackFailure> {
        let controller = self.surface_controller();
        match controller { Some(controller) => controller.set_opaque(opaque), None => Ok(()) }
    }
    pub(in crate::window_manager) fn set_alpha_from_attributes(&self, alpha: f32) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alpha = alpha;
    }
    pub(in crate::window_manager) fn contributes_to_task_snapshot(&self) -> Result<bool, CallbackFailure> {
        if !self.get_shown()? { return Ok(false); }
        Ok(self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_alpha > 0.0)
    }
    pub(in crate::window_manager) fn set_relayout_animation_state(&self, pending: Option<bool>, entering: bool) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pending) = pending { state.enter_animation_pending = pending; }
        state.entering_animation = entering;
    }
    pub(in crate::window_manager) fn set_enter_animation_pending(&self, pending: bool) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enter_animation_pending = pending;
    }
    pub(in crate::window_manager) fn service_for_surface(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn set_secure_locked(&self, secure: bool) -> Result<(), CallbackFailure> {
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        let Some(controller) = controller else { return Ok(()); };
        controller.set_secure(secure)
    }
    pub(in crate::window_manager) fn window_for_surface(&self) -> Result<WindowStateReference, CallbackFailure> {
        Ok(self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference())
    }
    pub(in crate::window_manager) fn is_wallpaper(&self) -> bool { self.is_wallpaper }
    pub(in crate::window_manager) fn last_hidden(&self) -> bool {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_hidden
    }
    pub(in crate::window_manager) fn get_shown(&self) -> Result<bool, CallbackFailure> {
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        Ok(controller.as_ref().map_or(false,|controller| controller.get_shown()))
    }
    #[allow(dead_code)] // Original buffer-surface getter, distinct from the WindowContainer surface.
    pub(in crate::window_manager) fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        controller.and_then(|controller| controller.surface_control())
    }
    pub(in crate::window_manager) fn has_surface(&self) -> bool {
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        controller.map_or(false,|controller| controller.has_surface())
    }
    fn description_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let window = self.window_for_surface()?;
        let mut result: Vec<u16> = format!("WindowStateAnimator{{{:x} ",
            native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash) as u32).to_utf16_vec();
        result.extend(window.attributes.get_title());
        result.push(b'}' as u16);
        Ok(result)
    }
    fn log_destroy_runtime_failure(&self, prefix: &str, failure: &CallbackFailure)
        -> Result<(), CallbackFailure> {
        let mut message: Vec<u16> = prefix.to_utf16_vec();
        message.extend(self.description_utf16()?);
        message.extend(" surface ".encode_utf16());
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        match controller {
            Some(controller) => message.extend(controller.description_utf16()?),
            None => message.extend("null".encode_utf16()),
        }
        message.extend(" session ".encode_utf16());
        message.extend(self.session.description().encode_utf16());
        message.extend(": ".encode_utf16());
        let readout = native_throwable_sdk::borrowed_readout(failure).ok_or_else(|| failure.clone())?;
        let describe = readout.operations.describe.ok_or_else(|| failure.clone())?;
        let text = unsafe { native_throwable_text_abi::Description::described("", readout.context, describe) };
        if text.code() != 0 { return Err(failure.clone()); }
        message.extend_from_slice(text.message().ok_or_else(|| failure.clone())?);
        native_framework::native_log_output::record_utf16(
            native_framework::native_log_output::SYSTEM, 5,
            crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
        Ok(())
    }
    fn log_destroy_surface_runtime_failure(&self, failure: &CallbackFailure)
        -> Result<(), CallbackFailure> {
        self.log_destroy_runtime_failure("Exception thrown when destroying surface ", failure)
    }
    fn log_destroy_window_runtime_failure(&self, failure: &CallbackFailure)
        -> Result<(), CallbackFailure> {
        self.log_destroy_runtime_failure("Exception thrown when destroying Window ", failure)
    }
    pub(in crate::window_manager) fn destroy_surface(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        let outcome = match controller {
            Some(controller) => controller.destroy(transaction),
            None => Ok(()),
        };
        let outcome = match outcome {
            Err(failure) if crate::window_manager::window_surface_controller::is_runtime_exception(&failure) => {
                self.log_destroy_surface_runtime_failure(&failure)
            }
            other => other,
        };
        // Original finally: hasSurface, controller=null, drawState=NO_SURFACE.
        self.window_for_surface()?.set_has_surface(false);
        let previous = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = state.surface_controller.take();
            state.draw_state = 0;
            previous
        };
        drop(previous);
        outcome
    }
    pub(in crate::window_manager) fn destroy_surface_locked(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.is_none() { return Ok(()); }
        let window = self.window_for_surface()?;
        window.set_hidden(true);
        let outcome = self.destroy_surface(transaction).and_then(|()|
            self.wallpaper_controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .hide_wallpapers(&window));
        if let Err(failure) = outcome {
            if !crate::window_manager::window_surface_controller::is_runtime_exception(&failure) { return Err(failure); }
            self.log_destroy_window_runtime_failure(&failure)?;
        }
        window.set_has_surface(false);
        let controller = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_controller.clone();
        if let Some(controller) = controller { controller.set_shown(false)?; }
        let previous = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = state.surface_controller.take();
            state.draw_state = 0;
            previous
        };
        drop(previous);
        Ok(())
    }
}

impl WindowStateAnimator {
    pub(in crate::window_manager) fn anr_description(&self)->Result<Vec<u16>,CallbackFailure>{self.description_utf16()}
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,line,print_str,line_str};
        let entrance=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).animation_is_entrance;
        if entrance{
            print(writer,prefix)?;print_str(writer," mAnimationIsEntrance=")?;
            let value=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).animation_is_entrance;
            print_str(writer,if value{"true"}else{"false"})?;
        }
        let surface=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_controller.clone();
        if let Some(surface)=surface{surface.dump_anr(writer,prefix,dump_all)?;}
        if dump_all{
        print(writer,prefix)?;print_str(writer,"mDrawState=")?;
        let state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).draw_state;
        let state=match state{0=>"NO_SURFACE".to_owned(),1=>"DRAW_PENDING".to_owned(),
            2=>"COMMIT_DRAW_PENDING".to_owned(),3=>"READY_TO_SHOW".to_owned(),4=>"HAS_DRAWN".to_owned(),
            state=>state.to_string()};print_str(writer,&state)?;
        print(writer,prefix)?;print_str(writer," mLastHidden=")?;
        let hidden=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_hidden;
        line_str(writer,if hidden{"true"}else{"false"})?;
        print(writer,prefix)?;
        let pending=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enter_animation_pending;
        print_str(writer,&format!("mEnterAnimationPending={pending}"))?;
        print(writer,prefix)?;print_str(writer,"mSystemDecorRect=")?;
        // The Rect is an embedded primitive value under the same original
        // Global. Copy its coordinates only, then release field storage before
        // the original printShortString's individual writer operations.
        let rect=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).system_decor_rect;
        print_str(writer,"[")?;print_str(writer,&rect.left.to_string())?;print_str(writer,",")?;
        print_str(writer,&rect.top.to_string())?;print_str(writer,"][")?;
        print_str(writer,&rect.right.to_string())?;print_str(writer,",")?;
        print_str(writer,&rect.bottom.to_string())?;print_str(writer,"]")?;line(writer,&[])?;
        }
        let alpha_values={let state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.shown_alpha,state.alpha,state.last_alpha)};
        if alpha_values.0!=1.0 || alpha_values.1!=1.0 || alpha_values.2!=1.0 {
            print(writer,prefix)?;print_str(writer,"mShownAlpha=")?;
            let value=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).shown_alpha;
            print_str(writer,&native_float_client::to_string(value))?;print_str(writer," mAlpha=")?;
            let value=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).alpha;
            print_str(writer,&native_float_client::to_string(value))?;print_str(writer," mLastAlpha=")?;
            let value=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_alpha;
            line_str(writer,&native_float_client::to_string(value))?;
        }
        let window=self.window_for_surface()?;
        if window.global_scale_for_layout()!=1.0 {
            print(writer,prefix)?;print_str(writer,"mGlobalScale=")?;
            print_str(writer,&native_float_client::to_string(window.global_scale_for_layout()))?;
        }
        Ok(())
    }
}
