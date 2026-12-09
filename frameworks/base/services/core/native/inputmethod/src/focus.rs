// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IMMS's original tx9 focus/start-input, on the canonical service and ImfLock.
//! The same registered ClientState/window/EditorInfo allocation is retained;
//! unpaired non-editor-independent producers are never replaced by null state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{InputMethodManagerService, IMF_LOCK, TAG, lock};
use crate::input_method::{boundary, client_state::ClientState};
use native_framework::{native_handler_runtime::CallbackFailure,
    native_input_method_manager_interface::StartInputRequest,
    native_ime_tracker_token::Token,
    native_input_method_interface::SoftInputRequest,
    native_input_bind_result::{self, InputBindResult}, native_binder_process,
    native_log_output, native_ime_tracing, native_trace_client};
use std::sync::Arc;

fn visible_allowed(target: i32, flags: i32) -> bool {
    target < 28 || flags & 1 != 0 && flags & 2 != 0
}
impl InputMethodManagerService {
    pub(in crate::input_method) fn show_soft_input(&self, client: Option<binder::SpIBinder>,
        window: Option<binder::SpIBinder>, token: Option<&Arc<Token>>, flags: i32, tool_type: i32,
        receiver: Option<Option<binder::SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        native_trace_client::trace_begin(1 << 5, Some("IMMS.showSoftInput"));
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let result = (|| {
            native_ime_tracing::get_instance()?.trigger_manager_service_dump(Some(
                &"InputMethodManagerService#showSoftInput".to_utf16_vec()))?;
            let _original_monitor = IMF_LOCK.lock();
            if !self.can_interact_with_ime_locked(uid, client.as_ref(), token.map(Arc::as_ref), "showSoftInput")? {
                native_framework::native_ime_tracker::for_logging()?.on_failed(token.map(Arc::as_ref), 3)?;
                return Ok(false);
            }
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            self.show_current_input_locked(window.as_ref(), token.cloned(),
                flags, tool_type, receiver, reason)
        })();
        native_trace_client::trace_end(1 << 5);
        result
    }

    pub(in crate::input_method) fn hide_soft_input(&self, client: Option<binder::SpIBinder>,
        window: Option<binder::SpIBinder>, token: Option<&Arc<Token>>,
        flags: i32, receiver: Option<Option<binder::SpIBinder>>, reason: i32)
        -> Result<bool, CallbackFailure> {
        let uid = binder::ThreadState::get_calling_uid() as i32;
        native_ime_tracing::get_instance()?.trigger_manager_service_dump(Some(
            &"InputMethodManagerService#hideSoftInput".to_utf16_vec()))?;
        let _original_monitor = IMF_LOCK.lock();
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if !self.can_interact_with_ime_locked(uid, client.as_ref(), token.map(Arc::as_ref), "hideSoftInput")? {
            if self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.input_shown() {
                logger.on_failed(token.map(Arc::as_ref), 3)?;
            } else { logger.on_cancelled(token.map(Arc::as_ref), 3)?; }
            return Ok(false);
        }
        let identity = native_binder_process::BinderCallingIdentity::clear();
        let result = (|| {
            native_trace_client::trace_begin(1 << 5, Some("IMMS.hideSoftInput"));
            self.hide_current_input_with_token_locked(window.as_ref(), token, flags, receiver, reason)
        })();
        drop(identity);
        native_trace_client::trace_end(1 << 5);
        result
    }

    fn can_interact_with_ime_locked(&self, uid: i32, client: Option<&binder::SpIBinder>,
        token: Option<&Token>, operation: &str) -> Result<bool, CallbackFailure> {
        let current = lock(&self.current_client).clone();
        let matches = match (current.as_ref(), client) {
            (Some(current), Some(client)) => current.client.target.as_binder() == *client,
            _ => false,
        };
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if !matches {
            // Java dereferences client.asBinder before looking up mClients.
            let client = client.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let state = lock(&self.clients).get(client);
            let Some(state) = state else {
                logger.on_failed(token, 2)?;
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &format!("unknown client {client:?}").to_utf16_vec())));
            };
            logger.on_progress(token, 2)?;
            let window = lock(&self.current_focused_window).clone();
            let manager = self.window_manager.as_ref().and_then(|binding| binding.upgrade())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if manager.has_input_method_client_focus(window.as_ref(), state.uid, state.pid, state.display)? != 0 {
                native_log_output::warning(native_log_output::SYSTEM, TAG,
                    &format!("Ignoring {operation} of uid {uid} : {client:?}"));
                return Ok(false);
            }
        }
        logger.on_progress(token, 3)?;
        Ok(true)
    }
    pub(in crate::input_method) fn start_input_or_window_gained_focus(&self, request: StartInputRequest)
        -> Result<Arc<InputBindResult>, CallbackFailure> {
        if (binder::ThreadState::get_calling_uid() as i32) / 100000 != request.user_id {
            self.context.enforce_calling_or_self_permission(
                "android.permission.INTERACT_ACROSS_USERS_FULL", None)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            if request.editor.as_ref().and_then(|editor| lock(&editor.fields).target_input_method_user)
                != Some(request.user_id) {
                return Err(boundary("IMMS original cross-user InvalidParameterException constructor"));
            }
        }
        if request.window.is_none() {
            native_log_output::error_record(native_log_output::SYSTEM, TAG, "windowToken cannot be null.");
            return Ok(native_input_bind_result::error_result(5));
        }
        // Original outer finally includes traceBegin and the tracing singleton
        // construction, whereas identity restore is inside the original lock.
        let result = (|| {
            native_trace_client::trace_begin(1 << 5, Some("IMMS.startInputOrWindowGainedFocus"));
            native_ime_tracing::get_instance()?.trigger_manager_service_dump(Some(
                &"InputMethodManagerService#startInputOrWindowGainedFocus".to_utf16_vec()))?;
            let _original_monitor = IMF_LOCK.lock();
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            self.start_input_or_window_gained_focus_internal_locked(request)
        })();
        native_trace_client::trace_end(1 << 5);
        result
    }

    fn start_input_or_window_gained_focus_internal_locked(&self, request: StartInputRequest)
        -> Result<Arc<InputBindResult>, CallbackFailure> {
        if !self.user_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_user_running(request.user_id)? {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                &format!("User #{} is not running.", request.user_id));
            return Ok(native_input_bind_result::error_result(10));
        }
        let client = request.client.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = lock(&self.clients).get(client).ok_or_else(||
            native_throwable_sdk::illegal_argument_message(Some(
                &format!("unknown client {client:?}").to_utf16_vec())))?;
        let window = request.window.as_ref().expect("original outer nonnull window guard");
        let window_manager = self.window_manager.as_ref().and_then(|binding| binding.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match window_manager.has_input_method_client_focus(Some(window), state.uid, state.pid, state.display)? {
            // These are the original WMI enum, not Binder status/error guesses.
            -3 => return Ok(native_input_bind_result::error_result(15)),
            -2 => {
                native_log_output::error_record(native_log_output::SYSTEM, TAG,
                    "startInputOrWindowGainedFocusInternal: display ID mismatch.");
                return Ok(native_input_bind_result::error_result(14));
            }
            -1 => return Ok(native_input_bind_result::error_result(12)),
            _ => {},
        }
        if lock(&self.fields).user_switch_task.is_some() {
            return Err(boundary("IMMS existing user-switch task/profile restart producer"));
        }
        let should_clear = self._platform_compat.is_change_enabled_by_uid(214016041, state.uid)?;
        let computer = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if lock(&self.current_focused_window).as_ref() != Some(window)
            && computer.show_forced() && should_clear { computer.clear_show_forced(); }
        if !self.settings.is_current_profile(request.user_id) {
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                "A background user is requesting window. Hiding IME.");
            native_log_output::warning(native_log_output::SYSTEM, TAG,
                "If you need to impersonate a foreground user/profile from a background user, use EditorInfo.targetInputMethodUser with INTERACT_ACROSS_USERS_FULL permission.");
            let current = lock(&self.current_focused_window).clone();
            self.hide_current_input_locked(current.as_ref(), 0, 11)?;
            return Ok(native_input_bind_result::error_result(10));
        }
        if request.user_id != self.settings.current_user_id() {
            return Err(boundary("IMMS actual scheduleSwitchUserTaskLocked profile producer"));
        }
        let same_window = lock(&self.current_focused_window).as_ref() == Some(window);
        let is_editor = request.start_input_flags & 2 != 0;
        let window_state = computer.set_window_state(window, request.soft_input_mode,
            request.window_flags, !same_window, is_editor, request.start_input_flags & 8 != 0);
        if same_window && is_editor {
            return if request.editor.is_some() { self.start_input_unchecked_locked(&state, request) }
                else { Ok(InputBindResult::new_unbound(4, None, -1)) };
        }
        let retired = lock(&self.current_focused_window).replace(window.clone()); drop(retired);
        lock(&self.fields).focused_window_soft_input_mode = request.soft_input_mode;
        let retired = lock(&self.focused_window_client).replace(state.clone()); drop(retired);
        let retired = std::mem::replace(&mut lock(&self.fields).focused_window_editor, request.editor.clone()); drop(retired);
        lock(&self.fields).current_perceptible = true;
        let visibility = computer.compute_state(window, &window_state,
            visible_allowed(request.unverified_target_sdk, request.start_input_flags))?;
        let mut started = false;
        let mut result = None;
        if let Some(visibility) = visibility {
            if matches!(visibility.reason, 23 | 6 | 7 | 8) && request.editor.is_some() {
                result = Some(self.start_input_unchecked_locked(&state, request.clone())?);
                started = true;
            }
            self.apply_focus_visibility_locked(Some(window), visibility.state, visibility.reason)?;
            if visibility.reason == 12 && state.display != lock(&self.fields).current_token_display {
                self.binding()?.unbind_current_method()?;
            }
        }
        if !started {
            result = Some(if request.editor.is_some() { self.start_input_unchecked_locked(&state, request)? }
                else { native_input_bind_result::error_result(11) });
        }
        Ok(result.expect("original start/otherwise assigns the actual nonnull result"))
    }

    fn start_input_unchecked_locked(&self, state: &Arc<ClientState>, request: StartInputRequest)
        -> Result<Arc<InputBindResult>, CallbackFailure> {
        let Some(selected) = self.binding()?.selected_id() else { return Ok(native_input_bind_result::error_result(6)); };
        if !lock(&self.fields).system_ready {
            return Ok(InputBindResult::new_unbound(8, Some(selected.to_utf16_vec()), self.binding()?.sequence()));
        }
        let editor = request.editor.as_ref().expect("actual caller guards EditorInfo");
        let package = lock(&editor.fields).package_name.clone();
        if !self.package_manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_same_app_utf16(package.as_deref(), state.uid, state.uid / 100000)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            let mut message = format!("Rejecting this client as it reported an invalid package name. uid={} package=", state.uid)
                .to_utf16_vec();
            message.extend(package.as_deref().map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec));
            native_log_output::record_utf16(native_log_output::SYSTEM, 6,
                &TAG.to_utf16_vec(), &message);
            return Ok(native_input_bind_result::error_result(7));
        }
        let computer = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = lock(&self.current_focused_window).clone();
        let Some(window_state) = computer.window_state(window.as_ref()) else { return Ok(native_input_bind_result::error_result(12)); };
        lock(&self.fields).display_to_show_ime = computer.compute_ime_display_id(&window_state, state.display)?;
        if computer.hidden_by_display_policy() {
            self.hide_current_input_locked(window.as_ref(), 0, 27)?;
            return Ok(native_input_bind_result::error_result(6));
        }
        if !lock(&self.current_client).as_ref().map_or(false, |current| Arc::ptr_eq(current, state)) {
            self.unbind_current_client_locked(1)?; // Original prepareClientSwitchLocked / SWITCH_CLIENT.
            if lock(&self.fields).interactive { state.client.set_active(true, false)?; }
        }
        self.binding()?.advance_sequence();
        let retired = lock(&self.current_client).replace(state.clone()); drop(retired);
        let retired = std::mem::replace(&mut lock(&self.fields).current_input_connection, request.input_connection); drop(retired);
        let retired = std::mem::replace(&mut lock(&self.fields).current_accessibility_connection, request.accessibility_connection); drop(retired);
        let retired = std::mem::replace(&mut lock(&self.fields).current_ime_dispatcher, request.ime_dispatcher); drop(retired);
        let ime_display = lock(&self.fields).display_to_show_ime;
        if state.display != ime_display && lock(&self.fields).virtual_display_to_parent.iter().any(|(id, _)| *id == state.display) {
            return Err(boundary("IMMS actual virtual-display Matrix chain producer"));
        }
        let retired = lock(&self.fields).current_virtual_display_matrix.take(); drop(retired);
        if lock(&self.fields).virtual_device_manager.is_none() {
            let actual = native_framework::native_local_services::LocalService::get(
                "com.android.server.companion.virtual.VirtualDeviceManagerInternal").map(Arc::new);
            let retired = std::mem::replace(&mut lock(&self.fields).virtual_device_manager, actual); drop(retired);
        }
        if lock(&self.fields).virtual_device_manager.is_some() && lock(&editor.fields).hint_locales.is_none() {
            return Err(boundary("IMMS actual VDM preferred locale lookup producer"));
        }
        let retired = lock(&self.fields).current_editor.replace(editor.clone()); drop(retired);
        if self.should_prevent_ime_startup_locked(&selected, request.start_input_flags, request.unverified_target_sdk)? {
            self.autofill.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.invalidate_session()?;
            self.binding()?.unbind_current_method()?;
            return Ok(native_input_bind_result::error_result(13));
        }
        let bound_id = lock(&self.binding()?.fields).current_id.clone();
        let selected_bound = bound_id.as_ref().map_or(false, |id| id == &selected) && {
            let fields = lock(&self.fields);
            fields.display_to_show_ime == fields.current_token_display
        };
        if selected_bound {
            if lock(&state.sessions).current.is_some() {
                lock(&state.sessions).accessibility_requested = false;
                self.request_client_session_for_accessibility_locked(state)?;
                self.attach_new_accessibility_locked(request.reason, request.start_input_flags & 4 != 0)?;
                return self.attach_new_input_locked(request.reason, request.start_input_flags & 4 != 0);
            }
            if let Some(result) = self.try_reuse_connection_locked(state)? { return Ok(result); }
        }
        self.binding()?.unbind_current_method()?;
        self.binding()?.bind_current_method()
    }

    fn try_reuse_connection_locked(&self, state: &Arc<ClientState>) -> Result<Option<Arc<InputBindResult>>, CallbackFailure> {
        let binding = self.binding()?;
        let has_connection = lock(&binding.fields).has_connection;
        if has_connection {
            if binding.current_method().is_some() {
                let owner = self.self_binding.upgrade().expect("actual caller retains the same IMMS");
                owner.request_client_session_locked(state)?;
                self.request_client_session_for_accessibility_locked(state)?;
                let id = lock(&binding.fields).current_id.as_ref().map(|id| id.to_utf16_vec());
                return Ok(Some(InputBindResult::new_unbound(1, id, binding.sequence())));
            }
            let duration = (native_framework::native_handler_runtime::uptime_millis() as i64)
                .wrapping_sub(lock(&binding.fields).last_bind_time);
            if duration < 3000 {
                let id = lock(&binding.fields).current_id.as_ref().map(|id| id.to_utf16_vec());
                return Ok(Some(InputBindResult::new_unbound(2, id, binding.sequence())));
            }
            use native_framework::native_event_log_client::{EventItem, write_event_array};
            let selected = binding.selected_id();
            let _ = write_event_array(32000, Some(&[
                selected.as_deref().map_or(EventItem::Null, EventItem::String),
                EventItem::Int64(duration), EventItem::Int32(0),
            ]));
        }
        Ok(None)
    }

    fn should_prevent_ime_startup_locked(&self, selected: &str, flags: i32, target: i32)
        -> Result<bool, CallbackFailure> {
        if !lock(&self.fields).prevent_ime_startup_unless_text_editor { return Ok(false); }
        if self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.current_window_show_requested()? { return Ok(false); }
        if visible_allowed(target, flags) { return Ok(false); }
        let method = lock(&self.method_map).get(selected).cloned();
        let Some(method) = method else { return Ok(false); };
        if lock(&self.fields).non_preemptible_input_methods.as_ref().map_or(false, |methods|
            methods.iter().any(|package| package.as_deref() == Some(method.package_name()))) { return Ok(false); }
        Ok(true)
    }
    fn apply_focus_visibility_locked(&self, window: Option<&binder::SpIBinder>, state: i32, reason: i32)
        -> Result<(), CallbackFailure> {
        match state {
            5 => self.hide_current_input_locked(window, 0, reason).map(|_| ()),
            6 => self.hide_current_input_locked(window, 2, reason).map(|_| ()),
            7 => self.show_current_input_locked(window, None, 1, 0, None, reason).map(|_| ()),
            _ => Err(boundary("IMMS actual non-hide focus visibility producer")),
        }
    }
    fn request_stats_token(&self, show: bool, reason: i32) -> Result<Arc<Token>, CallbackFailure> {
        let uid = lock(&self.focused_window_client).as_ref().map_or(-1, |state| state.uid);
        let editor = lock(&self.fields).focused_window_editor.clone();
        let package = match editor {
            Some(editor) => lock(&editor.fields).package_name.clone(),
            None => Some(format!("uid({uid})").to_utf16_vec()),
        };
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if show { logger.on_request_show(package.as_deref(), uid, 3, reason) }
        else { logger.on_request_hide(package.as_deref(), uid, 4, reason) }
    }

    pub(super) fn show_current_input_locked(&self, window: Option<&binder::SpIBinder>,
        token: Option<Arc<Token>>, flags: i32, tool_type: i32,
        receiver: Option<Option<binder::SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        let token = match token { Some(token) => token, None => self.request_stats_token(true, reason)? };
        let stats = Some(token.as_ref());
        let computer = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !computer.record_show_request(stats, flags)? { return Ok(false); }
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if !lock(&self.fields).system_ready {
            logger.on_failed(stats, 5)?;
            return Ok(false);
        }
        logger.on_progress(stats, 5)?;
        computer.request_visibility(window, true)?;
        let binding = self.binding()?;
        binding.set_current_method_visible()?;
        let previous = lock(&self.fields).current_stats_token.clone();
        logger.on_cancelled(previous.as_deref(), 8)?;
        let Some(method) = binding.current_method() else {
            logger.on_progress(stats, 8)?;
            let previous = lock(&self.fields).current_stats_token.replace(token);
            drop(previous);
            return Ok(false);
        };
        logger.on_progress(stats, 9)?;
        let retired = lock(&self.fields).current_stats_token.take();
        drop(retired);
        if tool_type != 0 { method.update_editor_tool_type(tool_type)?; }
        method.set_soft_input_visibility(true, SoftInputRequest { window: window.cloned(),
            stats: Some(token), flags: computer.ime_show_flags(), receiver })?;
        computer.set_input_shown(true);
        Ok(true)
    }
    pub(in crate::input_method) fn hide_current_input_locked(&self, window: Option<&binder::SpIBinder>, flags: i32, reason: i32)
        -> Result<bool, CallbackFailure> {
        self.hide_current_input_with_token_locked(window, None, flags, None, reason)
    }
    fn hide_current_input_with_token_locked(&self, window: Option<&binder::SpIBinder>,
        token: Option<&Arc<Token>>, flags: i32,
        receiver: Option<Option<binder::SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        let issued = if token.is_none() { Some(self.request_stats_token(false, reason)?) } else { None };
        let token = token.or(issued.as_ref());
        let computer = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !computer.can_hide_ime(token.map(Arc::as_ref), flags)? { return Ok(false); }
        let method = self.binding()?.current_method();
        // Original short circuit does not read mImeWindowVis until a method
        // exists and inputShown is false. No null method is synthesized here.
        let hide = if method.is_some() {
            computer.input_shown() || lock(&self.fields).ime_window_visibility & 1 != 0
        } else { false };
        computer.request_visibility(window, false)?;
        let logger = native_framework::native_ime_tracker::for_logging()?;
        if hide {
            logger.on_progress(token.map(Arc::as_ref), 10)?;
            method.expect("hide requires a bound method").set_soft_input_visibility(false,
                SoftInputRequest { window: window.cloned(), stats: token.cloned(),
                    flags: 0, receiver })?;
        } else {
            logger.on_cancelled(token.map(Arc::as_ref), 10)?;
        }
        self.binding()?.set_current_method_not_visible()?;
        computer.clear_show_flags();
        let previous = lock(&self.fields).current_stats_token.clone();
        native_framework::native_ime_tracker::for_logging()?.on_cancelled(previous.as_deref(), 8)?;
        let retired = lock(&self.fields).current_stats_token.take(); drop(retired);
        Ok(hide)
    }
}
