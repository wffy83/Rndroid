// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/Session.java
// Copyright (C) 2011 The Android Open Source Project

//! Original Session allocation, constructor/death registration and remove dispatch.
//! WindowState creation/removal and killSessionLocked's surface suffix remain paired
//! in this same owner; an interface projection is not a substitute Session.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::drag_drop_controller::DragDropController;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::window_surface_controller::WindowSurfaceReference;
use binder::{Interface, SpIBinder, Status};
use native_framework::native_binder_death::BinderDeathRecipient;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_window_session_client::{
    AddWindowRequest, AddWindowOutputs, AddWindowOutputsWithoutInput,
    RelayoutWindowRequest, RelayoutWindowOutputs,
    IWindowSession, WindowSessionCallback, KeepClearRectList,
};
use native_throwable_print_abi::Cause;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::AtomicI32;

#[cold]
#[inline(never)]
fn invalid_wallpaper_zoom(zoom: f32) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&format!(
        "Zoom must be a valid float between 0 and 1: {}", native_float_client::to_string(zoom))
        .to_utf16_vec()))
}

/// The same Session allocation retained by its WindowStates and Binder implementation.
/// The published Binder must root the allocating WMS while the inward service edge is weak;
/// the existing WMS mSessions/window map may not close a permanent ownership ring.
pub(in crate::window_manager) struct Session {
    service: Weak<WindowManagerService>,
    callback: Option<WindowSessionCallback>,
    pub(in crate::window_manager) uid: i32,
    pub(in crate::window_manager) pid: i32,
    string_name: String,
    // The original header persists with this same allocation after its ctor-only read.
    _object_hash: AtomicI32,
    pub(in crate::window_manager) can_add_internal_system_window: bool,
    pub(in crate::window_manager) can_hide_non_system_overlay_windows: bool,
    pub(in crate::window_manager) can_create_system_application_overlay: bool,
    pub(in crate::window_manager) can_start_tasks_from_recents: bool,
    pub(in crate::window_manager) sets_unrestricted_keep_clear_areas: bool,
    pub(in crate::window_manager) can_set_unrestricted_gesture_exclusion: bool,
    drag_drop_controller: Option<Arc<DragDropController>>,
    state: Mutex<SessionState>,
    death_recipient: Mutex<Option<Arc<BinderDeathRecipient>>>,
    dummy_controls: native_framework::native_insets_source_control::Array,
}

struct SessionState {
    num_window: i32,
    surface_session: Option<Arc<native_framework::SurfaceSession>>,
    client_dead: bool,
    last_reported_animator_scale: f32,
    showing_alert_window_notification_allowed: bool,
    package_name: Option<String>,
    relayout_tag: Option<String>,
    // Original two independently initialized ArraySets. Entries are outward
    // surface references and retain the same whole WindowState/ActivityRecord.
    alert_window_surfaces: Vec<WindowSurfaceReference>,
    app_overlay_surfaces: Vec<WindowSurfaceReference>,
    alert_window_notification: Option<Arc<dyn AlertWindowNotification>>,
}

/// Original AlertWindowNotification's two Session callees. Its positive producer
/// and NMS/UI body are not implemented in the selected Home/app-window cohort;
/// no empty notification object or successful default implementation is installed.
pub(in crate::window_manager) trait AlertWindowNotification: Send + Sync {
    fn post(&self) -> Result<(), CallbackFailure>;
    fn cancel(&self, delete_channel: bool) -> Result<(), CallbackFailure>;
}

/// Original WindowManager.LayoutParams.isSystemAlertWindowType, not a range test.
/// Application/sub-window types stay unchanged at all callers.
pub(in crate::window_manager) fn is_system_alert_window_type(window_type: i32) -> bool {
    matches!(window_type, 2002 | 2003 | 2006 | 2007 | 2010 | 2038)
}

/// The original Binder's escaping root, not a second Session or another window map.
/// WindowStates retain `session`; the Binder alone additionally roots its same WMS,
/// so the inward Session -> WMS edge cannot form a WMS -> window -> Session ring.
pub(in crate::window_manager) struct SessionBinderReceiver {
    session: Arc<Session>,
    _service: Arc<WindowManagerService>,
}

impl SessionBinderReceiver {
    /// The Binder additionally roots the allocating WMS, without another Session.
    pub(in crate::window_manager) fn for_session(session: Arc<Session>) -> Result<Self, CallbackFailure> {
        let service = session.service.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { session, _service: service })
    }

    fn wallpaper_completion(&self, client: Option<SpIBinder>) -> binder::Result<()> {
        let result = (|| {
            self._service.global_lock_for_animator()?.with_lock(|| {
                let window = self._service.required_window_for_client_locked(&self.session,
                    client.as_ref())?;
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .wallpaper_controller_for_window()?.wallpaper_completion(client.as_ref())
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    // Bounded add diagnostics, before the SAME owner failure enters Binder's original
    // exception encoding. No Throwable formatter, policy callback or payload read is used.
    fn report_add_result(&self, method: &str, request: &AddWindowRequest, user: i32,
        result: Result<i32, CallbackFailure>) -> binder::Result<i32> {
        let window_type = request.attributes.as_ref().map(|attributes|
            attributes.attributes().window_type.load(std::sync::atomic::Ordering::Relaxed));
        match &result {
            Ok(value) if *value < 0 || native_framework::native_log_output::is_debug_loggable(c"NativeWindowDiag") => {
                native_framework::native_log_output::info_record(3, "NativeWindowDiag",
                    &format!("DIAG add return owner=Session method={method} session_uid={} session_pid={} user={user} type={window_type:?} display={} result={value}",
                        self.session.uid, self.session.pid, request.display_id));
            },
            Ok(_) => {},
            Err(failure) => {
                let root = native_throwable_sdk::borrowed_readout(failure)
                    .and_then(|readout| unsafe { readout.root() });
                let class = root.as_ref().and_then(|root| unsafe { root.description.as_ref() })
                    .and_then(|description| description.resolved_class_name()).unwrap_or("UNKNOWN");
                native_framework::native_log_output::warning_record(3, "NativeWindowDiag",
                    &format!("DIAG add failure owner=Session method={method} session_uid={} session_pid={} user={user} type={window_type:?} display={} throwable={class} membership={:?} original_failure_preserved=true payload=REDACTED",
                        self.session.uid, self.session.pid, request.display_id,
                        native_throwable_sdk::catch_membership(failure)));
            },
        }
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}

impl Interface for SessionBinderReceiver {}
impl IWindowSession for SessionBinderReceiver {
    fn perform_haptic_feedback(&self, effect: i32, always: bool) -> binder::Result<bool> {
        let result = (|| {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            let package = self.session.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .package_name.clone();
            let policy = self._service.policy_for_display_content().map_err(CallbackFailure::new)?;
            policy.perform_haptic_feedback(self.session.uid, package.as_deref(), effect, always, None)
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn perform_haptic_feedback_async(&self, effect: i32, always: bool) -> binder::Result<()> {
        self.perform_haptic_feedback(effect, always).map(|_| ())
    }
    fn send_wallpaper_command(&self,client:Option<SpIBinder>,request:native_framework::native_window_session_client::WallpaperCommandRequest)
        ->binder::Result<Option<native_framework::native_bundle_object_client::Bundle>>{
        let result=(||{
            self._service.global_lock_for_animator()?.with_lock(||{
                let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
                let window=self._service.required_window_for_client_locked(&self.session,client.as_ref())?;
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .wallpaper_controller_for_window()?.send_window_wallpaper_command(&window,&request)?;
                Ok(None)
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn set_wallpaper_zoom_out(&self,client:Option<SpIBinder>,zoom:f32)->binder::Result<()>{
        use native_framework::native_trace_client::{is_tag_enabled, trace_begin, trace_end};
        const WINDOW_MANAGER_TRACE: u64 = 1 << 5;
        let result=(||{
            // Float.compare rejects negative zero as well as negative values;
            // WallpaperManager's preceding primitive bounds check does not.
            if native_framework::native_java_float::compare(0.0,zoom)>0
                ||native_framework::native_java_float::compare(1.0,zoom)<0||zoom.is_nan(){
                return Err(invalid_wallpaper_zoom(zoom));
            }
            let tracing = is_tag_enabled(WINDOW_MANAGER_TRACE);
            if tracing {
                trace_begin(WINDOW_MANAGER_TRACE, Some("WallpaperZoom.readGlobalLock"));
            }
            let lock = self._service.global_lock_for_animator();
            if tracing {
                trace_end(WINDOW_MANAGER_TRACE);
            }
            let lock = lock?;
            if tracing {
                trace_begin(WINDOW_MANAGER_TRACE, Some("WallpaperZoom.waitForGlobalLock"));
            }
            lock.with_lock(|| {
                if tracing {
                    trace_end(WINDOW_MANAGER_TRACE);
                    trace_begin(WINDOW_MANAGER_TRACE, Some("WallpaperZoom.withGlobalLock"));
                }
                let result = (|| {
                    let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                    let window = self._service.required_window_for_client_locked(&self.session, client.as_ref())?;
                    window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .wallpaper_controller_for_window()?.set_wallpaper_zoom_out(&window, zoom)
                })();
                if tracing {
                    trace_end(WINDOW_MANAGER_TRACE);
                }
                result
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn set_wallpaper_position(&self, client: Option<SpIBinder>, x: f32, y: f32,
        x_step: f32, y_step: f32) -> binder::Result<()> {
        let result = (|| {
            self._service.global_lock_for_animator()?.with_lock(|| {
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                let window = self._service.required_window_for_client_locked(&self.session, client.as_ref())?;
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .wallpaper_controller_for_window()?.set_window_wallpaper_position(&window,
                        x, y, x_step, y_step)
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn set_insets(&self, request: &native_framework::native_window_session_client::SetInsetsRequest)
        -> binder::Result<()> {
        self._service.set_insets_window(&self.session, request)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn set_should_zoom_out_wallpaper(&self, client: Option<SpIBinder>, should_zoom: bool)
        -> binder::Result<()> {
        let result = (|| {
            self._service.global_lock_for_animator()?.with_lock(|| {
                let window = self._service.required_window_for_client_locked(&self.session,
                    client.as_ref())?;
                window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .wallpaper_controller_for_window()?.set_should_zoom_out_wallpaper(&window,
                        should_zoom)
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn wallpaper_offsets_complete(&self, client: Option<SpIBinder>) -> binder::Result<()> {
        self.wallpaper_completion(client)
    }

    fn wallpaper_command_complete(&self, client: Option<SpIBinder>,
        _result: Option<native_framework::native_bundle_object_client::Bundle>) -> binder::Result<()> {
        // Original Session ignores the returned Bundle and completes the same waiter.
        self.wallpaper_completion(client)
    }

    fn poke_draw_lock(&self, client: Option<SpIBinder>) -> binder::Result<()> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self._service.poke_draw_lock(&self.session, client.as_ref())
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn add_to_display(&self, request: &AddWindowRequest, output: &mut AddWindowOutputs<'_>)
        -> binder::Result<i32> {
        let user = native_framework::native_user_handle::get_user_id(self.session.uid);
        let result = self._service.add_window(&self.session, request, user, output);
        self.report_add_result("addToDisplay", request, user, result)
    }

    fn add_to_display_as_user(&self, request: &AddWindowRequest, user: i32,
        output: &mut AddWindowOutputs<'_>) -> binder::Result<i32> {
        let result = self._service.add_window(&self.session, request, user, output);
        self.report_add_result("addToDisplayAsUser", request, user, result)
    }

    fn add_to_display_without_input_channel(&self, request: &AddWindowRequest,
        output: &mut AddWindowOutputsWithoutInput<'_>) -> binder::Result<i32> {
        let request = AddWindowRequest { window: request.window.clone(),
            attributes: request.attributes.clone(), view_visibility: request.view_visibility,
            display_id: request.display_id, requested_visible_types: !8 };
        let mut output = AddWindowOutputs { input_channel: None,
            insets_state: &mut *output.insets_state, active_controls: &self.session.dummy_controls,
            attached_frame: &mut *output.attached_frame,
            size_compat_scale: output.size_compat_scale.as_deref_mut() };
        let user = native_framework::native_user_handle::get_user_id(self.session.uid);
        let result = self._service.add_window(&self.session, &request, user, &mut output);
        self.report_add_result("addToDisplayWithoutInputChannel", &request, user, result)
    }
    fn remove(&self, client: Option<SpIBinder>) -> binder::Result<()> {
        self.session.remove(client.as_ref())
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn relayout(&self, request: &RelayoutWindowRequest, output: &mut RelayoutWindowOutputs<'_>)
        -> binder::Result<i32> {
        let tag = self.session.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .relayout_tag.clone();
        native_framework::native_trace_client::trace_begin(1 << 5, tag.as_deref());
        let result = self._service.relayout_window(&self.session, request,
            Some(&mut *output.frames), Some(output.merged_configuration), Some(output.surface_control),
            Some(&mut *output.insets_state), Some(output.active_controls), Some(output.bundle))
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        // Session's traceEnd is normal-only, not a newly introduced finally.
        native_framework::native_trace_client::trace_end(1 << 5);
        Ok(result)
    }

    fn relayout_async(&self, request: &RelayoutWindowRequest) -> binder::Result<()> {
        // The original delegates to the same relayout body with all six OUTs
        // null. Its Session trace is still normal-only and no reply is invented.
        let tag = self.session.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .relayout_tag.clone();
        native_framework::native_trace_client::trace_begin(1 << 5, tag.as_deref());
        self._service.relayout_window(&self.session, request,
            None, None, None, None, None, None)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        native_framework::native_trace_client::trace_end(1 << 5);
        Ok(())
    }

    fn update_requested_visible_types(&self, client: Option<SpIBinder>, types: i32)
        -> binder::Result<()> {
        let result = (|| {
            self._service.global_lock_for_animator()?.with_lock(|| {
                let client = client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(window) = self._service.window_for_client_locked(&self.session, Some(client))? {
                    window.set_requested_visible_types(types);
                    window.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .insets_policy_for_window()?.on_insets_modified(&window)?;
                }
                Ok(())
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn set_on_back_invoked_callback_info(&self, client: Option<SpIBinder>,
        info: Option<Arc<native_framework::native_on_back_invoked_callback_info::OnBackInvokedCallbackInfo>>)
        -> binder::Result<()> {
        let result = (|| {
            let global = self._service.global_lock_for_animator()?;
            global.with_lock(|| {
                let client = client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(window) = self._service.window_for_client_locked(&self.session, Some(client))? {
                    window.set_on_back_invoked_callback_info(info);
                } else {
                    let package = self.session.state.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).package_name.clone();
                    native_framework::native_log_output::info_record(3, "WindowManager",
                        &format!("setOnBackInvokedCallback(): No window state for package:{}",
                            package.as_deref().unwrap_or("null")));
                }
                Ok(())
            })
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn report_system_gesture_exclusion_changed(&self, client: Option<SpIBinder>,
        rects: Option<KeepClearRectList>) -> binder::Result<()> {
        let result = {
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            self._service.report_system_gesture_exclusion_changed(&self.session, client.as_ref(), rects.as_ref())
        };
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn report_keep_clear_areas_changed(&self, client: Option<SpIBinder>,
        restricted: Option<KeepClearRectList>, mut unrestricted: Option<KeepClearRectList>)
        -> binder::Result<()> {
        let result = (|| {
            // Original unrestricted.isEmpty executes only behind the captured permission
            // gate, and before clearCallingIdentity. A null list throws at that same point.
            if !self.session.sets_unrestricted_keep_clear_areas
                && !unrestricted.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_empty() {
                unrestricted = Some(KeepClearRectList::empty());
            }
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            self._service.report_keep_clear_areas_changed(&self.session, client.as_ref(),
                restricted.as_ref(), unrestricted.as_ref())
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn cancel_draw(&self, client: Option<SpIBinder>) -> binder::Result<bool> {
        self._service.cancel_draw(&self.session, client.as_ref())
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn out_of_memory(&self, client: Option<SpIBinder>) -> binder::Result<bool> {
        self._service.out_of_memory_window(&self.session, client.as_ref())
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn finish_drawing(&self, client: Option<SpIBinder>,
        transaction: Option<Arc<Mutex<native_framework::native_surface_control_client::Transaction>>>,
        sequence: i32) -> binder::Result<()> {
        const TRACE_TAG: u64 = 1 << 5;
        if native_framework::native_trace_client::is_tag_enabled(TRACE_TAG) {
            let package = self.session.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).package_name.clone();
            native_framework::native_trace_client::trace_begin(TRACE_TAG,
                Some(&format!("finishDrawing: {}", package.as_deref().unwrap_or("null"))));
        }
        self._service.finish_drawing_window(&self.session, client.as_ref(), transaction, sequence)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        // Original Session does not close this trace on an exceptional WMS return.
        native_framework::native_trace_client::trace_end(TRACE_TAG);
        Ok(())
    }

    fn on_transact_exception(&self, error: &Status) -> binder::Result<()> {
        // Borrow the Stub's unchanged Status and acquire its actual producer
        // exception lease. Status itself is not Clone; copying scalar/message
        // fields would discard the original Throwable identity and cause.
        let Some(original) = native_framework::native_binder_death::failure::uncaught_exception(error)
            else { return Ok(()); };
        let failure = unsafe { CallbackFailure::from_uncaught(original) };
        let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else { return Ok(()); };
        if !readout.operations.runtime_exception || readout.operations.java_error {
            return Ok(());
        }
        match native_throwable_sdk::catch_membership(&failure) {
            Some(native_throwable_sdk::CatchMembership::Security) | None => return Ok(()),
            Some(_) => {}
        }
        let Some(original) = failure.uncaught() else {
            // No fabricated cause, class or printer can replace the original failure.
            return Err(native_framework::native_binder_death::failure::callback_failure_to_status(failure));
        };
        if original.error.payload.is_null() || original.print_stack.is_none()
            || original.readout.context.is_null() {
            unsafe {
                if !original.error.payload.is_null() {
                    original.error.destroy.expect("original exception lease release")(
                        original.error.payload);
                }
            }
            return Err(native_framework::native_binder_death::failure::callback_failure_to_status(failure));
        }
        let cause = Cause { context: original.error.payload, release: original.error.destroy,
            describe: original.error.describe, print_stack: original.print_stack,
            readout: original.readout };
        // Session.onTransact logs only a known non-Security RuntimeException, then
        // rethrows the same failure. Shared Stub keeps its Status unless WTF itself fails.
        unsafe { native_framework::native_log_wtf::wtf_exception(
            native_framework::native_log_wtf::SYSTEM, "WindowManager", "Window Session Crash", cause) }
            .map(|_| ())
            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                error.into_callback_failure()))
    }
}

impl Session {
    /// Original Session.toString returns this constructor-built immutable name.
    pub(in crate::window_manager) fn anr_description(&self)->&str{&self.string_name}

    pub(in crate::window_manager) fn hold_screen_work_source(&self)
        -> Result<native_framework::native_power_manager_interface::WorkSource, CallbackFailure> {
        let package = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).package_name.clone();
        let package = package.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
            "packageName can't be null".to_utf16_vec())));
        Ok(native_framework::native_power_manager_interface::WorkSource::from_uid_and_package(self.uid, &package?))
    }
    /// Original Session.java:124 constructor. In particular, permission failures
    /// precede death registration and do not leave a newly linked recipient.
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>,
        callback: Option<WindowSessionCallback>) -> Result<Arc<Self>, CallbackFailure> {
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        // Same original final Array output object; no Session fields guard is
        // borrowed across WMS callbacks when withoutInputChannel uses it.
        let dummy_controls = native_framework::native_insets_source_control::Array::default();
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let pid = binder::ThreadState::get_calling_pid();
        let scale = service.current_animator_scale().map_err(status_to_callback_failure)?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let granted = |permission| context.check_calling_or_self_permission(permission)
            .map(|result| result == 0).map_err(status_to_callback_failure);
        let can_add_internal_system_window = granted("android.permission.INTERNAL_SYSTEM_WINDOW")?;
        let can_hide_non_system_overlay_windows =
            granted("android.permission.HIDE_NON_SYSTEM_OVERLAY_WINDOWS")?
            || granted("android.permission.HIDE_OVERLAY_WINDOWS")?;
        let can_create_system_application_overlay =
            granted("android.permission.SYSTEM_APPLICATION_OVERLAY")?;
        let can_start_tasks_from_recents = granted("android.permission.START_TASKS_FROM_RECENTS")?;
        let sets_unrestricted_keep_clear_areas =
            granted("android.permission.SET_UNRESTRICTED_KEEP_CLEAR_AREAS")?;
        let can_set_unrestricted_gesture_exclusion =
            granted("android.permission.SET_UNRESTRICTED_GESTURE_EXCLUSION")?;
        let showing_alert_window_notification_allowed = service.show_alert_window_notifications();
        let drag_drop_controller = service.drag_drop_controller_for_session();
        let session = Arc::new_cyclic(|_allocation| {
            // This unpublished header slot moves once into this same Session.
            // Core's one generator stores the value; no address-keyed registry,
            // copied generator or second slot is introduced by that move.
            let object_hash=AtomicI32::new(0);
            let identity=native_core_oj::native_java_lang_object::identity_hash_code(&object_hash) as u32;
            let user = if uid < 10_000 { format!("{uid}") }
                else { format!("u{}a{}", uid / 100_000, uid % 100_000) };
            Self { service: Arc::downgrade(service), callback,
                uid, pid, string_name: format!("Session{{{identity:x} {pid}:{user}}}"),
                _object_hash: object_hash,
                can_add_internal_system_window, can_hide_non_system_overlay_windows,
                can_create_system_application_overlay, can_start_tasks_from_recents,
                sets_unrestricted_keep_clear_areas, can_set_unrestricted_gesture_exclusion,
                drag_drop_controller,
                state: Mutex::new(SessionState { num_window: 0, surface_session: None,
                    client_dead: false, last_reported_animator_scale: scale,
                    showing_alert_window_notification_allowed,
                    package_name: None, relayout_tag: None,
                    alert_window_surfaces: Vec::new(), app_overlay_surfaces: Vec::new(),
                    alert_window_notification: None }),
                death_recipient: Mutex::new(None), dummy_controls }
        });
        // The original dereference is after all of the constructor's assignments.
        let callback = session.callback.as_ref().ok_or_else(||
            native_throwable_sdk::null_pointer_message(Some(&
                "Attempt to invoke interface method 'android.os.IBinder android.view.IWindowSessionCallback.asBinder()' on a null object reference"
                    .to_utf16_vec())))?;
        let binder = callback.as_binder();
        let recipient = Arc::new(if binder.is_remote() {
            // JavaDeathRecipient holds the Session strongly until the obituary.
            // Its callback's finally removes the Session's handle; the mature
            // bridge then demotes/releases its registration root after invoke.
            let owner = Arc::clone(&session);
            let service = Arc::clone(service);
            BinderDeathRecipient::new_fallible(move |_| owner.deliver_binder_death(&service))
        } else {
            // Local Binder.linkToDeath is a no-op, not a registration/root.
            let owner = Arc::downgrade(&session);
            BinderDeathRecipient::new_fallible(move |_| {
                let owner = owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let service = owner.service.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                owner.deliver_binder_death(&service)
            })
        });
        *session.death_recipient.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&recipient));
        if let Err(error) = recipient.link(&binder) {
            let previous = session.death_recipient.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
            if !error.is_remote_failure() {
                return Err(status_to_callback_failure(error.original_link_exception_status()));
            }
            // Original RemoteException catch does not mark dead or kill the Session.
        }
        Ok(session)
    }

    fn deliver_binder_death(&self, service: &Arc<WindowManagerService>)
        -> Result<(), CallbackFailure> {
        let result = self.binder_died(service);
        // This is the registration lifetime's strong->weak demotion, not a
        // business rollback. Even an uncaught failure must not retain a dead client.
        let previous = self.death_recipient.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
        result
    }

    fn binder_died(&self, service: &Arc<WindowManagerService>) -> Result<(), CallbackFailure> {
        let global = service.global_lock_for_animator()?;
        global.with_lock(|| {
            let callback = self.callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let recipient = self.death_recipient.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().cloned()
                .expect("Session death callback retains its original recipient");
            recipient.unlink(&callback.as_binder()).map_err(|error|
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    error.unlink_exception_status()))?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).client_dead = true;
            self.kill_session_locked(service)
        })
    }

    /// The callback snapshot keeps the same callback Binder, not a new Session.
    pub(in crate::window_manager) fn animator_scale_callback(&self) -> Option<WindowSessionCallback> {
        self.callback.clone()
    }

    pub(in crate::window_manager) fn identity_hash(&self) -> i32 { self as *const Self as usize as i32 }
    pub(in crate::window_manager) fn description(&self) -> &str { &self.string_name }

    /// Original WindowState construction registers its Session only when that
    /// Session first creates its SurfaceSession. openSession itself does not.
    pub(in crate::window_manager) fn window_added_locked(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let needs_package = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).package_name.is_none();
        if needs_package {
            let atm = service.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?;
            if let Some(process) = atm.process_controller_for_session_pid(self.pid) {
                let package_name = process.application_package_name().to_owned();
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.relayout_tag = Some(format!("relayoutWindow: {package_name}"));
                state.package_name = Some(package_name);
            } else {
                let _ = native_framework::native_log_output::error_record(
                    native_framework::native_log_output::SYSTEM, "WindowManager",
                    &format!("Unknown process pid={}", self.pid));
            }
        }
        let needs_surface_session = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).surface_session.is_none();
        if needs_surface_session {
            let surface_session = Arc::new(
                native_framework::SurfaceSession::new());
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .surface_session = Some(surface_session);
            service.add_session_locked(Arc::clone(self));
            let previous_scale = self.state.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).last_reported_animator_scale;
            let scale = service.current_animator_scale().map_err(
                native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if previous_scale != scale {
                service.dispatch_new_animator_scale_for_session_locked(Some(Arc::clone(self)))?;
            }
        }
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.num_window = state.num_window.wrapping_add(1);
        Ok(())
    }

    pub(in crate::window_manager) fn window_removed_locked(&self) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.num_window = state.num_window.wrapping_sub(1);
        }
        self.kill_session_locked(&service)
    }

    fn kill_session_locked(&self, service: &WindowManagerService) -> Result<(), CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.num_window > 0 || !state.client_dead { return Ok(()); }
        drop(state);
        service.remove_session_locked(self);
        let surface_session = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).surface_session.clone();
        let Some(surface_session) = surface_session else { return Ok(()); };
        // Mature SurfaceSession.kill is nativeDestroy/void, so no invented
        // failure or replacement SurfaceComposerClient is introduced here.
        surface_session.kill();
        let previous = self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).surface_session.take();
        drop(previous);
        self.clear_alert_window_surfaces();
        self.clear_app_overlay_surfaces();
        self.set_has_overlay_ui(false)?;
        self.cancel_alert_window_notification()?;
        Ok(())
    }

    fn clear_alert_window_surfaces(&self) {
        let previous = std::mem::take(&mut self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).alert_window_surfaces);
        drop(previous);
    }

    fn clear_app_overlay_surfaces(&self) {
        let previous = std::mem::take(&mut self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).app_overlay_surfaces);
        drop(previous);
    }

    /// Original type and privilege guards precede the respective overlay collections.
    pub(in crate::window_manager) fn on_window_surface_visibility_changed(&self,
        _surface: &WindowSurfaceReference, _shown: bool, window_type: i32)
        -> Result<(), CallbackFailure> {
        if !is_system_alert_window_type(window_type) { return Ok(()); }
        // Privileged alert dialogs skip the user-facing overlay notification. Only
        // TYPE_APPLICATION_OVERLAY also participates in the app-overlay collection.
        if window_type != 2038
            && (self.can_add_internal_system_window || self.can_create_system_application_overlay) {
            return Ok(());
        }
        Err(crate::window_manager::display_area::ordering_failure(
            "Session system-alert WindowToken/surface collection and notification producer are not paired"))
    }

    /// Original state is committed before the optional existing notification call.
    /// The notifier lease covers the synchronous post/cancel call and its failure.
    pub(in crate::window_manager) fn set_showing_alert_window_notification_allowed(&self, allowed: bool)
        -> Result<(), CallbackFailure> {
        let notification = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.showing_alert_window_notification_allowed = allowed;
            state.alert_window_notification.clone()
        };
        if let Some(notification) = notification {
            if allowed { notification.post()?; } else { notification.cancel(false)?; }
        }
        Ok(())
    }

    fn cancel_alert_window_notification(&self) -> Result<(), CallbackFailure> {
        let notification = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .alert_window_notification.clone();
        let Some(notification) = notification else { return Ok(()); };
        notification.cancel(true)?;
        // Read the live field after cancel, matching Java's following null write.
        // Failure does not clear it, and the former root retires outside the guard.
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .alert_window_notification.take();
        drop(previous);
        Ok(())
    }

    fn set_has_overlay_ui(&self, shown: bool) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.post_set_has_overlay_ui(self.pid, shown)
    }

    /// Session.java:230 does not clear Binder identity before WMS.removeWindow.
    pub(in crate::window_manager) fn remove(&self, client: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let service = self.service.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.remove_window(self, client)
    }
}
