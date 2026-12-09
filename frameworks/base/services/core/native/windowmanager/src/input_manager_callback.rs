// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMS's `mInputManagerCallback` instance field initializer. The same object is retained
//! until SystemServer installs it in InputManagerService after WMS.main returns.

use crate::window_manager::wms_instance::WindowManagerService;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_input_configuration::{UnhandledKey, WindowManagerCallbacks};
use native_monitor_client::{Monitor, WaitError};
use std::io;
use std::sync::{Mutex, Weak};

#[allow(dead_code)]
struct DispatchState {
    input_devices_ready: bool,
    input_dispatch_frozen: bool,
    input_freeze_reason: Option<String>,
    input_dispatch_enabled: bool,
}

/// The original callback identity and its pre-constructor zero/false state. No InputManager
/// registration occurs here; SystemServer owns that later call in its original order.
#[allow(dead_code)]
pub(in crate::window_manager) struct InputManagerCallback {
    service: Weak<WindowManagerService>,
    input_devices_ready_monitor: Monitor,
    dispatch: Mutex<DispatchState>,
}

impl InputManagerCallback {
    /// Original setEventDispatchingLw: update its own enabled bit first, then delegate the
    /// current enabled/frozen pair to WMS's same InputManagerService. WMS mGlobalLock serializes
    /// this call; the short Rust field borrow does not span InputDispatcher's native monitor.
    pub(in crate::window_manager) fn set_event_dispatching_lw(&self, enabled: bool) -> Result<(), String> {
        let frozen = {
            let mut state = self.dispatch.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.input_dispatch_enabled == enabled { return Ok(()); }
            state.input_dispatch_enabled = enabled;
            state.input_dispatch_frozen
        };
        let service = self.service.upgrade()
            .ok_or("InputManagerCallback WMS released before dispatch update")?;
        let input = service.input_manager_for_display_content()
            .map_err(|error| error.to_string())?;
        input.set_input_dispatch_mode(enabled, frozen);
        Ok(())
    }

    pub(in crate::window_manager) fn new(service: Weak<WindowManagerService>) -> Self {
        Self {
            service,
            input_devices_ready_monitor: Monitor::new(),
            dispatch: Mutex::new(DispatchState {
                input_devices_ready: false,
                input_dispatch_frozen: false,
                input_freeze_reason: None,
                input_dispatch_enabled: false,
            }),
        }
    }

    /// Java waits once under mInputDevicesReadyMonitor; a spurious wakeup or interrupt
    /// returns the current flag rather than restarting the timeout. The state mutex is
    /// never held while Object.wait releases and reacquires the original monitor.
    pub(in crate::window_manager) fn wait_for_input_devices_ready(&self, timeout_millis: i64)
        -> Result<bool, String> {
        let guard = self.input_devices_ready_monitor.enter();
        if !self.dispatch.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_devices_ready {
            match guard.wait(timeout_millis, 0) {
                Ok(()) | Err(WaitError::Interrupted) => {},
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(self.dispatch.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_devices_ready)
    }
}

impl WindowManagerCallbacks for InputManagerCallback {
    fn pointer_down_outside_focus(&self,token:Option<&binder::SpIBinder>)->Result<(),CallbackFailure>{
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .post_pointer_down_outside_focus(token)
    }

    fn intercept_key_before_queueing(
        &self, event: &native_framework::native_key_event::KeyEvent, policy_flags: u32,
    ) -> Result<Option<i32>, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.policy_for_display_content().map_err(CallbackFailure::new)?
            .intercept_key_before_queueing(event, policy_flags)
    }

    fn intercept_key_before_dispatching(
        &self, token: Option<&binder::SpIBinder>,
        event: &native_framework::native_key_event::KeyEvent, policy_flags: u32,
    ) -> Result<Option<i64>, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.policy_for_display_content().map_err(CallbackFailure::new)?
            .intercept_key_before_dispatching(&|| service.key_interception_info(token),
                event, policy_flags)
    }

    fn dispatch_unhandled_key(
        &self, token: Option<&binder::SpIBinder>,
        event: &native_framework::native_key_event::KeyEvent, policy_flags: u32,
    ) -> Result<UnhandledKey, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let decision = service.policy_for_display_content().map_err(CallbackFailure::new)?
            .dispatch_unhandled_key(&|| service.key_interception_info(token),
                event, policy_flags)?;
        Ok(match decision {
            None => UnhandledKey::Unported,
            Some(None) => UnhandledKey::Unchanged,
            Some(Some(fallback)) => UnhandledKey::Fallback(fallback),
        })
    }

    fn intercept_motion_before_queueing_non_interactive(&self, display_id: i32,
        when_nanos: i64, policy_flags: u32) -> Result<i32, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result = service.policy_for_display_content().map_err(CallbackFailure::new)?
            .intercept_motion_before_queueing_non_interactive(display_id, when_nanos, policy_flags);
        result
    }
    fn notify_no_focused_window_anr(&self,
        application: Option<&std::sync::Arc<native_framework::native_input_application_handle::InputApplicationHandle>>)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text="Input dispatching timed out (Application does not have a focused window)";
        let mut reason=Vec::new();
        reason.try_reserve_exact(text.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        reason.extend(text.encode_utf16());
        let timeout = native_framework::native_timeout_record::TimeoutRecord::for_input_dispatch_no_focused_window(reason);
        service.anr_controller_for_input()?.notify_app_unresponsive(application.cloned(), timeout)
    }
    fn notify_window_unresponsive(&self, token: Option<&binder::SpIBinder>, pid: Option<i32>,
        reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let prefix="Input dispatching timed out";
        let capacity=reason.map_or(Some(prefix.len()),|reason|prefix.len().checked_add(reason.len())
            .and_then(|length|length.checked_add(3))).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut message=Vec::new();
        message.try_reserve_exact(capacity).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        message.extend(prefix.encode_utf16());
        if let Some(reason) = reason {
            message.extend(" (".encode_utf16()); message.extend_from_slice(reason); message.push(b')' as u16);
        }
        // Keep the original decoder's units in the one TimeoutRecord reason field;
        // no scalar conversion or second text representation is introduced.
        let timeout = native_framework::native_timeout_record::TimeoutRecord::for_input_dispatch_window_unresponsive(message);
        service.anr_controller_for_input()?.notify_window_unresponsive(token, pid, timeout)
    }
    fn notify_window_responsive(&self, token: Option<&binder::SpIBinder>, pid: Option<i32>)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.anr_controller_for_input()?.notify_window_responsive(token, pid)
    }
    fn notify_focus_changed(&self, old: Option<&binder::SpIBinder>, new: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.post_input_focus_changed(old, new)
    }
    fn notify_input_channel_broken(&self, token: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let Some(token) = token else { return Ok(()); };
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.notify_input_channel_broken(token)
    }
    fn create_surface_for_gesture_monitor(&self, name: &[u16], display_id: i32)
        -> Result<Option<std::sync::Arc<native_framework::native_surface_control_client::SurfaceControl>>,
            CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::BrokenPipe,
                "InputManagerCallback gesture surface after WMS release")))?;
        service.global_lock_for_animator()?.with_lock(|| {
            let display = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display_id)?;
            let Some(display) = display else {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "InputManagerCallback", &format!(
                        "Failed to create a gesture monitor on display: {display_id} - DisplayContent not found."));
                return Ok(None);
            };
            // The original makeSurfaceBuilder(dc.getSession()) remains bound
            // to this exact DisplayContent. Parent is its base SurfaceControl.
            let mut builder = display.make_policy_child_surface_builder(&service)
                .map_err(native_framework::native_surface_control_client::SurfaceCreateError::into_callback_failure)?;
            builder.set_container_layer().set_name_utf16(name)
                .set_callsite("createSurfaceForGestureMonitor")
                .set_parent(display.policy_surface_control().map_err(crate::window_manager::display_area::ordering_failure)?);
            builder.build().map(Some)
                .map_err(native_framework::native_surface_control_client::SurfaceCreateError::into_callback_failure)
        })
    }
    fn notify_camera_lens_cover_switch_changed(&self, when_nanos: i64,
        lens_covered: bool) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other,
                "InputManagerCallback camera event after WMS release")))?;
        service.policy_for_display_content().map_err(CallbackFailure::new)?
            .notify_camera_lens_cover_switch_changed(when_nanos, lens_covered)
            .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))
    }

    fn get_pointer_layer(&self) -> Result<i32, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other,
                "InputManagerCallback pointer layer after WMS release")))?;
        let layer = service.policy_for_display_content().map_err(CallbackFailure::new)?
            .window_layer_from_type(2018, false, false);
        Ok(layer * 10_000 + 1_000)
    }

    fn get_pointer_display_id(&self) -> Result<i32, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other,
                "InputManagerCallback pointer display after WMS release")))?;
        service.pointer_display_id_for_input_callback()
    }

    fn get_parent_surface_for_pointers(&self, display_id: i32)
        -> Result<Option<std::sync::Arc<native_framework::native_surface_control_client::SurfaceControl>>, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(|| {
            let display = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display_id)?;
            let Some(display) = display else {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "InputManagerCallback", &format!("Failed to get parent surface for pointers on display {display_id} - DisplayContent not found."));
                return Ok(None);
            };
            Ok(display.overlay_layer_for_pointer())
        })
    }

    fn notify_pointer_display_changed(&self, display_id: i32, x: f32, y: f32)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.global_lock_for_animator()?.with_lock(|| {
            let tracker = service.mouse_position_tracker_for_display();
            tracker.set_pointer_display_id(display_id);
            if display_id == -1 {
                return Ok(());
            }
            let display = service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                .display_content_for_window(display_id)?;
            let Some(display) = display else {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "InputManagerCallback", &format!("The mouse pointer was moved to display {display_id} that does not have a valid DisplayContent."));
                return Ok(());
            };
            service.restore_pointer_icon_locked(&display, x, y)
        })
    }

    fn notify_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other,
                "InputManagerCallback after WMS release")))?;
        service.send_new_configuration_to_input_displays()?;
        // Java releases mGlobalLock before entering this separate monitor. The flag and
        // notification are one synchronized operation; later notifications do not re-signal.
        let guard = self.input_devices_ready_monitor.enter();
        let mut state = self.dispatch.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.input_devices_ready {
            state.input_devices_ready = true;
            guard.notify_all();
        }
        Ok(())
    }

    fn notify_lid_switch_changed(&self, when_nanos: i64, lid_open: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service.upgrade()
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "InputManagerCallback lid event after WMS release")))?;
        service.policy_for_display_content().map_err(CallbackFailure::new)?
            .notify_lid_switch_changed(when_nanos, lid_open)
    }
}

impl InputManagerCallback {
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix:&[u16])->Result<(),CallbackFailure>{
        let reason=self.dispatch.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_freeze_reason.clone();
        if let Some(reason)=reason{
            let mut text=prefix.to_vec();text.extend("mInputFreezeReason=".encode_utf16());
            text.extend(reason.encode_utf16());
            crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)?;
        }
        Ok(())
    }
}
