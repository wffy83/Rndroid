// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayContent's InputMonitor construction on the original WMS owner.
//! Window/input consumer operations remain tied to their later real ingress.

use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::display_area::DisplayAreaObject;
use crate::window_manager::root_window_container::RootDisplayChild;
use crate::window_manager::input_window_handle_wrapper::InputWindowHandleWrapper;
use crate::window_manager::window_state::WindowStateReference;
use binder::SpIBinder;
use native_framework::native_graphics_region_client::Region;
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher};
use native_framework::native_rect::Rect;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::any::Any;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Weak};
use parking_lot::Mutex;

struct UpdateInputWindows {
    owner: Weak<InputMonitor>,
    // Pending keeps these roots through dispatch, observer and identity cleanup.
    _display: Arc<DisplayContent>,
    service: Arc<WindowManagerService>,
}

impl TypedEventDispatcher<()> for UpdateInputWindows {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("InputMonitor update callback failed");
    }

    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "InputMonitor released before update")))?;
        self.service.global_lock_for_animator()
            .and_then(|global| global.with_lock(|| owner.run_update_input_windows()))
    }
}

#[allow(dead_code)]
struct UpdateInputForAllWindowsConsumer {
    owner: Weak<InputMonitor>,
    pip_consumer: Option<Arc<dyn Any + Send + Sync>>,
    wallpaper_consumer: Option<Arc<dyn Any + Send + Sync>>,
    recents_consumer: Option<Arc<dyn Any + Send + Sync>>,
    add_pip_handle: bool,
    add_wallpaper_handle: bool,
    add_recents_handle: bool,
    in_drag: bool,
    tmp_rect: Rect,
}

/// The same per-display InputMonitor later held by DisplayContent. Its input
/// Transaction is a distinct libgui object from the display-area transactions.
#[allow(dead_code)]
pub(in crate::window_manager) struct InputMonitor {
    service: Weak<WindowManagerService>,
    display: Weak<DisplayContent>,
    display_id: i32,
    input_focus: Mutex<Option<SpIBinder>>,
    input_focus_request_time_millis: Mutex<i64>,
    update_input_windows_needed: Mutex<bool>,
    update_input_windows_pending: Mutex<bool>,
    update_input_windows_immediately: Mutex<bool>,
    tmp_region: Mutex<Region>,
    update_input_for_all_windows: Mutex<Option<UpdateInputForAllWindowsConsumer>>,
    display_removed: Mutex<bool>,
    display_width: Mutex<i32>,
    display_height: Mutex<i32>,
    input_transaction: Mutex<Transaction>,
    handler: Handler,
    self_link: Weak<InputMonitor>,
    update_token: CallbackToken,
    input_consumers: Mutex<BTreeMap<String, Arc<dyn Any + Send + Sync>>>,
}

impl InputMonitor {
    /// Same mInputFocus and request timestamp, each read at the original ANR site.
    pub(in crate::window_manager) fn input_focus_for_anr(&self) -> Option<SpIBinder> {
        self.input_focus.lock().clone()
    }
    pub(in crate::window_manager) fn input_focus_request_time_for_anr(&self) -> i64 {
        *self.input_focus_request_time_millis.lock()
    }
    pub(in crate::window_manager) fn set_focused_app_lw(&self, activity: Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>)
        -> Result<(), CallbackFailure> {
        let manager = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .input_manager_for_display_content().map_err(CallbackFailure::new)?;
        let display_id = self.display_id;
        let handle = activity.map(|activity| activity.input_application_handle(true)).transpose()?;
        manager.set_focused_application(display_id, handle.as_ref())
    }
    pub(in crate::window_manager) fn pause_dispatching_lw(&self, record: &crate::window_manager::activity_record::ActivityRecord)
        -> Result<(), CallbackFailure> {
        if record.set_token_paused_for_input(true).map_err(crate::window_manager::display_area::ordering_failure)? { self.update_input_windows_lw(true)?; }
        Ok(())
    }
    pub(in crate::window_manager) fn resume_dispatching_lw(&self, record: &crate::window_manager::activity_record::ActivityRecord)
        -> Result<(), CallbackFailure> {
        if record.set_token_paused_for_input(false).map_err(crate::window_manager::display_area::ordering_failure)? { self.update_input_windows_lw(true)?; }
        Ok(())
    }
    pub(in crate::window_manager) fn set_input_focus(&self, window: Option<&crate::window_manager::window_state::WindowStateReference>, update: bool)
        -> Result<(), CallbackFailure> {
        let focus = window.and_then(|window| window.input_channel_token());
        let same = self.input_focus.lock().as_ref() == focus.as_ref();
        if same { return Ok(()); }
        if let Some(window) = window {
            if window.can_receive_keys(false)? {
                window.token.set_token_paused_for_input(false)?;
            }
        }
        self.set_update_input_windows_needed();
        if update { self.update_input_windows_lw(false)?; }
        Ok(())
    }
    pub(in crate::window_manager) fn update_input_windows_lw(&self, force: bool) -> Result<(), CallbackFailure> {
        if !force && !*self.update_input_windows_needed.lock() { return Ok(()); }
        if *self.display_removed.lock() {
            return Ok(());
        }
        let mut pending = self.update_input_windows_pending.lock();
        if *pending { return Ok(()); }
        *pending = true;
        drop(pending);
        let options = MessageOptions {
            callback_token: Some(self.update_token), ..MessageOptions::default()
        };
        let dispatcher = Arc::new(UpdateInputWindows {
            owner: self.self_link.clone(),
            _display: self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            service: self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        });
        match self.handler.typed(dispatcher).send((), options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn run_update_input_windows(&self) -> Result<(), CallbackFailure> {
        *self.update_input_windows_pending.lock() = false;
        *self.update_input_windows_needed.lock() = false;
        if *self.display_removed.lock() {
            return Ok(());
        }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if service.drag_drop_active_for_input_monitor().map_err(crate::window_manager::display_area::ordering_failure)? {
            return Err(crate::window_manager::display_area::ordering_failure("InputMonitor active DragState input-window consumer is unfinished"));
        }
        native_framework::native_trace_client::trace_begin(32, Some("updateInputWindows"));
        if !self.input_consumers.lock()
            .is_empty() {
            return Err(crate::window_manager::display_area::ordering_failure("InputMonitor nonempty input consumers are unfinished"));
        }
        {
            let mut consumer = self.update_input_for_all_windows.lock();
            let consumer = consumer.as_mut()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let retained = consumer.owner.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !std::ptr::eq(retained.as_ref(), self) {
                return Err(crate::window_manager::display_area::ordering_failure("InputMonitor update consumer belongs to another display"));
            }
            consumer.pip_consumer = None;
            consumer.wallpaper_consumer = None;
            consumer.recents_consumer = None;
            consumer.add_pip_handle = false;
            consumer.add_wallpaper_handle = false;
            consumer.add_recents_handle = false;
            consumer.in_drag = false;
        }
        let display = self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.for_all_windows_top_to_bottom(&mut |window| {
            self.update_input_window(&window.retained_window_reference(), &display, &service)?;
            Ok(false)
        })?;
        self.update_input_focus_request(&display)?;
        let mut input = self.input_transaction.lock();
        if !*self.update_input_windows_immediately.lock() {
            let mut pending = display.lease_policy_pending_transaction().map_err(crate::window_manager::display_area::ordering_failure)?;
            pending.transaction().merge(&mut input);
            drop(pending);
            drop(input);
            service.schedule_animation_locked()?;
        }
        native_framework::native_trace_client::trace_end(32);
        Ok(())
    }

    fn with_window_handle<T>(&self, window: &WindowStateReference,
        mutation: impl FnOnce(&mut InputWindowHandleWrapper) -> T) -> Result<T, CallbackFailure> {
        let mut handle = window.input_window_handle.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(mutation(handle.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
    fn update_input_window(&self, window: &WindowStateReference, display: &Arc<DisplayContent>,
        service: &Arc<WindowManagerService>) -> Result<(), CallbackFailure> {
        if window.input_channel_token().is_none() || window.removed_for_input() || !window.can_receive_touch_input()? {
            let animator = window.animator_for_input()?;
            if animator.has_surface() {
                self.with_window_handle(window, |handle| {
                    handle.set_dispatching_timeout_millis(0);
                    handle.set_focusable(false);
                })?;
                let retired = self.with_window_handle(window, |handle| handle.set_token(None))?;
                drop(retired);
                self.with_window_handle(window, |handle| {
                    handle.set_scale_factor(1.0);
                    handle.set_layout_params_type(1);
                    handle.set_input_config_masked(crate::window_manager::input_config_adapter::input_config(1, 0x10, 1),
                        crate::window_manager::input_config_adapter::mask());
                    handle.clear_touchable_region();
                    handle.set_touchable_region_crop(None);
                })?;
                let occlusion = window.touch_occlusion_mode()?;
                self.with_window_handle(window, |handle| handle.set_touch_occlusion_mode(occlusion))?;
                let controller = animator.surface_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let surface = controller.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.apply_input_window_info_if_needed(window, &surface)?;
            }
            return Ok(());
        }
        // This actual legacy controller query occurs even when the consumer
        // insertion flag is false. Its nullable owner is not replaced by a constant.
        let should_apply_recents = match service.recents_animation_controller_for_keep_clear() {
            Some(controller) => controller.should_apply_input_consumer(window.token.as_activity_record().map(Arc::as_ref))?,
            None => false,
        };
        let (recents, pip, wallpaper, in_drag) = {
            let state = self.update_input_for_all_windows.lock();
            let state = state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (state.add_recents_handle, state.add_pip_handle, state.add_wallpaper_handle, state.in_drag)
        };
        if recents && should_apply_recents {
            return Err(crate::window_manager::display_area::ordering_failure("Recents actual input consumer insertion is not paired"));
        }
        if window.windowing_mode_for_policy()? == 2 && pip {
            return Err(crate::window_manager::display_area::ordering_failure("PiP actual input consumer insertion is not paired"));
        }
        if wallpaper && window.window_type() == 2013 && window.is_visible() {
            return Err(crate::window_manager::display_area::ordering_failure("Wallpaper actual input consumer insertion is not paired"));
        }
        if in_drag && window.is_visible() && window.display()?.map_or(false, |display| display.display_id_for_root() == 0) {
            return Err(crate::window_manager::display_area::ordering_failure("DragState input target notification is not paired"));
        }
        let token = window.input_channel_token();
        let info = window.key_interception_info()?;
        service.set_key_interception_info(token, info);
        let animator = window.animator_for_input()?;
        if animator.has_surface() {
            self.populate_input_window_handle(window, display, service)?;
            let controller = animator.surface_controller().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let surface = controller.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.apply_input_window_info_if_needed(window, &surface)?;
        }
        Ok(())
    }
    fn apply_input_window_info_if_needed(&self, window: &WindowStateReference,
        surface: &native_framework::native_surface_control_client::SurfaceControl) -> Result<(), CallbackFailure> {
        let mut input = self.input_transaction.lock();
        let mut handle = window.input_window_handle.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let handle = handle.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if handle.is_changed() { handle.apply_changes_to_surface(&mut input, surface)?; }
        Ok(())
    }
    fn populate_input_window_handle(&self, window: &WindowStateReference, display: &Arc<DisplayContent>,
        service: &Arc<WindowManagerService>) -> Result<(), CallbackFailure> {
        let application = window.token.as_activity_record()
            .map(|activity| activity.input_application_handle(false)).transpose()?;
        let retired = self.with_window_handle(window, |handle| handle.set_input_application_handle(application))?;
        drop(retired);
        let token = window.input_channel_token();
        let retired = self.with_window_handle(window, |handle| handle.set_token(token))?;
        drop(retired);
        let timeout = match window.token.as_activity_record() {
            Some(activity) => activity.input_dispatching_timeout_for_window(),
            None => crate::native_activity_task_manager::default_input_dispatching_timeout_millis()?,
        };
        self.with_window_handle(window, |handle| handle.set_dispatching_timeout_millis(timeout))?;
        let occlusion = window.touch_occlusion_mode()?;
        self.with_window_handle(window, |handle| handle.set_touch_occlusion_mode(occlusion))?;
        let paused = match window.token.as_activity_record() {
            Some(activity) => activity.token_paused_for_input()?,
            None => false,
        };
        self.with_window_handle(window, |handle| handle.set_paused(paused))?;
        let retired = self.with_window_handle(window, |handle| handle.set_window_token(Some(window.client.clone())))?;
        drop(retired);
        let name = window.name();
        self.with_window_handle(window, |handle| handle.set_name(Some(name)))?;
        let mut flags = window.attributes.flags.load(std::sync::atomic::Ordering::Relaxed);
        if window.attributes.flags.load(std::sync::atomic::Ordering::Relaxed) & (8 | 0x20) == 0 { flags |= 0x20; }
        self.with_window_handle(window, |handle| handle.set_layout_params_flags(flags))?;
        let config = crate::window_manager::input_config_adapter::input_config(window.window_type(), flags,
            window.attributes.input_features.load(std::sync::atomic::Ordering::Relaxed));
        self.with_window_handle(window, |handle| handle.set_input_config_masked(config, crate::window_manager::input_config_adapter::mask()))?;
        let focusable = window.can_receive_keys(false)? && (display.has_own_focus_for_input()? || display.is_on_top_for_ordering()?);
        self.with_window_handle(window, |handle| handle.set_focusable(focusable))?;
        let has_wallpaper = display.wallpaper_controller_for_window()?.is_wallpaper_target(window.window.as_ref())
            && !service.policy_for_display_content().map_err(CallbackFailure::new)?.is_keyguard_showing()
            && window.attributes.wallpaper_touch_events_enabled.load(std::sync::atomic::Ordering::Relaxed);
        self.with_window_handle(window, |handle| handle.set_has_wallpaper(has_wallpaper))?;
        let inset = window.attributes.surface_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).left;
        self.with_window_handle(window, |handle| handle.set_surface_inset(inset))?;
        let scale = window.global_scale_for_layout();
        self.with_window_handle(window, |handle| handle.set_scale_factor(if scale != 1.0 { 1.0 / scale } else { 1.0 }))?;
        let mut use_surface_bounds = false;
        let mut crop = None;
        let task = window.token.as_activity_record()
            .map(|activity| activity.task_for_info()).transpose()
            .map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        if let Some(task) = task {
            if task.is_organized_for_input() && task.windowing_mode_for_launch()? != 1 {
                if window.touchable_insets_for_input() != 3 { use_surface_bounds = true; }
                if window.attributes.flags.load(std::sync::atomic::Ordering::Relaxed) & (8 | 0x20) == 0 {
                    crop = task.surface_control();
                }
            } else if task.crop_windows_to_root_task_bounds()? && window.windowing_mode_for_policy()? != 5 {
                crop = task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?.surface_control();
            }
        }
        self.with_window_handle(window, |handle| handle.set_replace_touchable_region_with_crop(use_surface_bounds))?;
        self.with_window_handle(window, |handle| handle.set_touchable_region_crop(crop.as_ref()))?;
        if !use_surface_bounds {
            let mut region = self.tmp_region.lock();
            window.surface_touchable_region(&mut region)?;
            self.with_window_handle(window, |handle| handle.set_touchable_region(&region))?;
        }
        Ok(())
    }
    fn update_input_focus_request(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        let focus = display.focused_window_for_input();
        let token = focus.as_ref().and_then(|window| window.input_channel_token());
        if token.is_none() {
            if display.focused_activity_for_record().is_some()
                && self.input_focus.lock().is_some() {
                const CLEAR_FOCUS: &[u16] =
                    &native_utf16::ascii_utf16(b"Requesting to set focus to null window");
                self.log_focus_request(CLEAR_FOCUS);
                self.input_transaction.lock()
                    .remove_current_input_focus(self.display_id);
            }
            let retired = self.input_focus.lock().take();
            drop(retired);
            return Ok(());
        }
        let focus = focus.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !focus.animator_for_input()?.has_surface() || !self.with_window_handle(&focus, |handle| handle.is_focusable())? {
            let retired = self.input_focus.lock().take();
            drop(retired);
            return Ok(());
        }
        if *self.input_focus.lock() == token { return Ok(()); }
        let retired = std::mem::replace(&mut *self.input_focus.lock(), token);
        drop(retired);
        *self.input_focus_request_time_millis.lock() =
            native_framework::native_handler_runtime::uptime_millis() as i64;
        let name = focus.name();
        let token = self.input_focus.lock().clone();
        self.input_transaction.lock()
            .set_focused_window(token.as_ref(), Some(&name), self.display_id);
        const PREFIX: &[u16] = &native_utf16::ascii_utf16(b"Focus request ");
        let length = PREFIX.len() + name.len();
        let mut local = [0; 96];
        if let Some(message) = local.get_mut(..length) {
            let (prefix, title) = message.split_at_mut(PREFIX.len());
            prefix.copy_from_slice(PREFIX);
            title.copy_from_slice(&name);
            self.log_focus_request(message);
        } else {
            let mut message = Vec::with_capacity(length);
            message.extend_from_slice(PREFIX);
            message.extend_from_slice(&name);
            self.log_focus_request(&message);
        }
        Ok(())
    }
    fn log_focus_request(&self, message: &[u16]) {
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        const REASON: &[u16] = &native_utf16::ascii_utf16(b"reason=UpdateInputWindows");
        let _ = write_event_array(62001, Some(&[EventItem::StringUtf16(message), EventItem::StringUtf16(REASON)]));
    }
    pub(in crate::window_manager) fn set_update_input_windows_needed(&self) {
        *self.update_input_windows_needed.lock() = true;
    }
    /// InputMonitor.layoutInputConsumers stores the new dimensions before iterating the live
    /// consumer collection. The initial display has no consumers; a later nonempty collection
    /// must use each retained InputConsumerImpl rather than silently skipping its layout.
    pub(in crate::window_manager) fn layout_input_consumers(&self, width: i32, height: i32) -> Result<(), String> {
        let mut old_width = self.display_width.lock();
        let mut old_height = self.display_height.lock();
        if *old_width == width && *old_height == height { return Ok(()); }
        *old_width = width;
        *old_height = height;
        drop(old_height);
        drop(old_width);
        if !self.input_consumers.lock().is_empty() {
            return Err("InputMonitor nonempty InputConsumerImpl.layout is unfinished".into());
        }
        Ok(())
    }

    /// Java field initializers run first, then constructor assignments in
    /// source order. No input-window update is posted by this constructor.
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>,
        display: &Arc<DisplayContent>) -> Result<Arc<Self>, String> {
        let display_id = display.display_for_policy()?.id();
        let handler = service.animation_handler_for_input_monitor();
        Ok(Arc::new_cyclic(|weak| Self {
            service: Arc::downgrade(service),
            display: Arc::downgrade(display),
            display_id,
            input_focus: Mutex::new(None),
            input_focus_request_time_millis: Mutex::new(0),
            update_input_windows_needed: Mutex::new(true),
            update_input_windows_pending: Mutex::new(false),
            update_input_windows_immediately: Mutex::new(false),
            tmp_region: Mutex::new(Region::new()),
            update_input_for_all_windows: Mutex::new(Some(
                UpdateInputForAllWindowsConsumer {
                    owner: weak.clone(),
                    pip_consumer: None,
                    wallpaper_consumer: None,
                    recents_consumer: None,
                    add_pip_handle: false,
                    add_wallpaper_handle: false,
                    add_recents_handle: false,
                    in_drag: false,
                    tmp_rect: Rect::default(),
                })),
            display_removed: Mutex::new(false),
            display_width: Mutex::new(0),
            display_height: Mutex::new(0),
            input_transaction: Mutex::new(Transaction::new()),
            handler,
            self_link: weak.clone(),
            update_token: CallbackToken::new(),
            input_consumers: Mutex::new(BTreeMap::new()),
        }))
    }
}

impl InputMonitor {
    /// Trusted, non-touchable overlay input info without a channel or token.
    pub(in crate::window_manager) fn set_trusted_overlay_input_info(surface: &SurfaceControl,
        transaction: &mut Transaction, display_id: i32, name: &str) -> Result<(), CallbackFailure> {
        use crate::window_manager::input_config_adapter::{input_config, mask};
        use native_framework::native_input_window_handle::InputWindowHandle;
        let mut handle = InputWindowHandleWrapper::new(InputWindowHandle::new(None, display_id));
        handle.set_name(Some(name.encode_utf16().collect()));
        handle.set_trusted_overlay(true);
        handle.set_dispatching_timeout_millis(0);
        handle.set_focusable(false);
        handle.set_scale_factor(1.0);
        const TYPE_APPLICATION: i32 = 2;
        const FLAG_NOT_TOUCHABLE: i32 = 0x10;
        const INPUT_FEATURE_NO_INPUT_CHANNEL: i32 = 1;
        handle.set_layout_params_type(TYPE_APPLICATION);
        handle.set_input_config_masked(input_config(TYPE_APPLICATION, FLAG_NOT_TOUCHABLE,
            INPUT_FEATURE_NO_INPUT_CHANNEL), mask());
        handle.clear_touchable_region();
        handle.set_touchable_region_crop(None);
        handle.apply_changes_to_surface(transaction, surface)
    }

    /// Original InputMonitor.isTrustedOverlay type predicate, not a focus or permission fallback.
    pub(in crate::window_manager) fn is_trusted_overlay(window_type: i32) -> bool {
        matches!(window_type, 2039 | 2011 | 2012 | 2027 | 2000 | 2040 | 2019 | 2024
            | 2015 | 2034 | 2032 | 2022 | 2031 | 2041)
    }
}

impl InputMonitor{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        let nonempty=!self.input_consumers.lock().is_empty();
        if nonempty{
            crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str(writer,prefix,"InputConsumers:")?;
            return Err(crate::window_manager::display_area::ordering_failure("Actual InputConsumerImpl.dump owner is not paired"));
        }Ok(())
    }
}
