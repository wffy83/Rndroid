// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original requestClientSession send/FD finally and its same-owner callback roots.
//! Positive attachment uses the same live ClientState/SessionState and original method.
//! Unpaired IME APP/conditional interaction receivers remain explicit, not readiness.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::input_method::method_invoker::InputMethodInvoker;
use binder::{BinderFeatures, Interface, Strong};
use native_framework::native_input_method_session::IInputMethodSession;
use native_framework::native_input_bind_result::InputBindResult;
use super::start_input_history::StartInputInfo;
use native_framework::native_framework_input_channel::InputChannel;
use native_framework::native_input_method_interface::session_callback::{
    BnInputMethodSessionCallback, IInputMethodSessionCallback};

struct MethodCallback {
    // These are the original callback capture values, not re-read current state.
    method: Option<Arc<InputMethodInvoker>>,
    channel: Arc<InputChannel>,
    service: Arc<InputMethodManagerService>,
}
impl Interface for MethodCallback {}
impl IInputMethodSessionCallback for MethodCallback {
    fn session_created(&self, session: Option<Strong<dyn IInputMethodSession>>) -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.service.on_session_created(self.method.as_ref(), session, &self.channel)
    }
}
impl InputMethodManagerService {
    fn live_client(&self) -> Result<Arc<ClientState>, CallbackFailure> {
        lock(&self.current_client).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn current_session_reference(&self) -> Result<Option<SessionReference>, CallbackFailure> {
        let client = self.live_client()?;
        let session = lock(&client.sessions).current.clone();
        Ok(session.map(|session| SessionReference::new(client, session)))
    }
    fn set_enabled_session_locked(&self, session: Option<SessionReference>) -> Result<(), CallbackFailure> {
        let previous = lock(&self.enabled_session).clone();
        let same = match (&previous, &session) {
            (None, None) => true,
            (Some(previous), Some(session)) => Arc::ptr_eq(&previous.state, &session.state),
            _ => false,
        };
        if same { return Ok(()); }
        if let Some(previous) = previous {
            let target = lock(&previous.state.session).clone();
            if let Some(target) = target { previous.state.method.set_session_enabled(target, false)?; }
        }
        let retired = std::mem::replace(&mut *lock(&self.enabled_session), session);
        drop(retired);
        // Original re-reads mEnabledSession after the disable call/assignment.
        let current = lock(&self.enabled_session).clone();
        if let Some(current) = current {
            let target = lock(&current.state.session).clone();
            if let Some(target) = target { current.state.method.set_session_enabled(target, true)?; }
        }
        Ok(())
    }
    pub(super) fn attach_new_input_locked(&self, reason: i32, initial: bool)
        -> Result<Arc<InputBindResult>, CallbackFailure> {
        if !lock(&self.fields).bound_to_method {
            let method = self.binding()?.current_method();
            let binding = self.live_client()?.binding.clone();
            method.ok_or_else(native_throwable_sdk::null_pointer_failure)?.bind_input(binding)?;
            lock(&self.fields).bound_to_method = true;
        }
        let restarting = !initial;
        let mut token = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        // Preserve the original left-to-right argument reads, before StartInputInfo's
        // own sequence/uptime/wall-clock initializers and virtual history formatting.
        let ime_user = self.settings.current_user_id();
        let ime_token = self.binding()?.current_token();
        let ime_display = lock(&self.fields).current_token_display;
        let ime_id = lock(&self.binding()?.fields).current_id.as_ref().map(|id| id.to_utf16_vec());
        let target_user = self.live_client()?.uid / 100000;
        let target_display = self.live_client()?.display;
        let target_window = lock(&self.current_focused_window).clone();
        let editor = lock(&self.fields).current_editor.clone();
        let soft_mode = lock(&self.fields).focused_window_soft_input_mode;
        let sequence = self.binding()?.sequence();
        let info = StartInputInfo::new(ime_user, ime_token, ime_display, ime_id, reason,
            restarting, target_user, target_display, target_window, editor, soft_mode, sequence);
        let window = lock(&self.current_focused_window).clone();
        self.ime_target_window_map.put(&mut token, window);
        self.start_input_history.add_entry(&info)?;
        if self.settings.current_user_id() == self.live_client()?.uid / 100000 {
            let manager = self.package_manager.as_ref();
            let user = self.settings.current_user_id();
            let recipient_app_id = lock(&self.binding()?.fields).current_method_uid % 100000;
            let visible_uid = self.live_client()?.uid;
            manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .grant_implicit_access_null_intent(user, recipient_app_id, visible_uid, true, false)?;
        }
        let flags = self.input_method_nav_button_flags_locked()?;
        let session = self.current_session_reference()?;
        self.set_enabled_session_locked(session.clone())?;
        let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let connection = lock(&self.fields).current_input_connection.clone();
        let editor = lock(&self.fields).current_editor.clone();
        let dispatcher = lock(&self.fields).current_ime_dispatcher.clone();
        session.state.method.start_input(token, connection, editor, restarting, flags, dispatcher)?;
        let visibility = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if visibility.current_window_show_requested()? {
            let stats = lock(&self.fields).current_stats_token.take();
            let window = lock(&self.current_focused_window).clone();
            self.show_current_input_locked(window.as_ref(), stats, 1, 0, None, 2)?;
        }
        let id = lock(&self.binding()?.fields).current_id.clone();
        let method = id.as_ref().and_then(|id| lock(&self.method_map).get(id).cloned());
        let suppress = method.as_ref().map_or(false, |method| method.values().suppresses_spell_checker);
        let accessibility = lock(&self.live_client()?.sessions).accessibility.clone();
        let mut accessibility_sessions = Vec::new();
        let mut index = 0;
        while index < lock(&accessibility).len() {
            let key = lock(&accessibility).get(index).map(|(key, _)| *key)
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let value = lock(&accessibility).get(index).map(|(_, value)| value.clone())
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            accessibility_sessions.push((key, value.session.clone()));
            index += 1;
        }
        let target = lock(&session.state.session).clone();
        let channel = lock(&session.state.channel).clone();
        let channel = channel.map(|channel| channel.dup().map(Arc::new)).transpose()?;
        let sequence = self.binding()?.sequence();
        let matrix = lock(&self.fields).current_virtual_display_matrix.clone();
        if matrix.is_some() { return Err(boundary("IMMS actual non-null virtual display Matrix getValues producer")); }
        Ok(InputBindResult::new(0, target, Some(accessibility_sessions), channel,
            id.map(|id| id.to_utf16_vec()), sequence, None, suppress))
    }
    fn set_enabled_accessibility_sessions_locked(&self, sessions: AccessibilitySessionMap)
        -> Result<(), CallbackFailure> {
        let mut disabled = Vec::new();
        let mut index = 0;
        loop {
            let enabled = lock(&self.enabled_accessibility_sessions).clone();
            if index >= lock(&enabled).len() { break; }
            let key = lock(&enabled)[index].0;
            if !lock(&sessions).iter().any(|(id, _)| *id == key) {
                let enabled = lock(&self.enabled_accessibility_sessions).clone();
                let value = lock(&enabled).get(index).map(|(_, value)| value.clone())
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let enabled = lock(&self.enabled_accessibility_sessions).clone();
                let key = lock(&enabled).get(index).map(|(key, _)| *key)
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                disabled.push((key, value.session.clone()));
            }
            index += 1;
        }
        if !disabled.is_empty() { crate::native_accessibility_manager_internal::get().set_ime_session_enabled(&disabled, false)?; }
        let mut enabled = Vec::new();
        let mut index = 0;
        while index < lock(&sessions).len() {
            let key = lock(&sessions)[index].0;
            let current = lock(&self.enabled_accessibility_sessions).clone();
            if !lock(&current).iter().any(|(id, _)| *id == key) {
                let value = lock(&sessions).get(index).map(|(_, value)| value.clone())
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let key = lock(&sessions).get(index).map(|(key, _)| *key)
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                enabled.push((key, value.session.clone()));
            }
            index += 1;
        }
        if !enabled.is_empty() { crate::native_accessibility_manager_internal::get().set_ime_session_enabled(&enabled, true)?; }
        let retired = std::mem::replace(&mut *lock(&self.enabled_accessibility_sessions), sessions);
        drop(retired);
        Ok(())
    }
    pub(super) fn attach_new_accessibility_locked(&self, reason: i32, initial: bool)
        -> Result<(), CallbackFailure> {
        if !lock(&self.fields).bound_to_accessibility {
            crate::native_accessibility_manager_internal::get().bind_input()?;
            lock(&self.fields).bound_to_accessibility = true;
        }
        if reason != 11 {
            let sessions = lock(&self.live_client()?.sessions).accessibility.clone();
            self.set_enabled_accessibility_sessions_locked(sessions)?;
            let manager = crate::native_accessibility_manager_internal::get();
            let connection = lock(&self.fields).current_accessibility_connection.clone();
            let editor = lock(&self.fields).current_editor.clone();
            manager.start_input(connection.as_ref(), editor.as_ref(), !initial)?;
        }
        Ok(())
    }
    pub(super) fn request_client_session_locked(self: &Arc<Self>, client: &Arc<ClientState>)
        -> Result<(), CallbackFailure> {
        if lock(&client.sessions).requested { return Ok(()); }
        let name = client.to_string_utf16();
        let [server_channel, client_channel] = InputChannel::open_pair(Some(&name))?;
        let client_channel = Arc::new(client_channel);
        lock(&client.sessions).requested = true;
        let method = self.binding()?.current_method();
        let callback = BnInputMethodSessionCallback::new_binder(MethodCallback {
            method: method.clone(), channel: Arc::new(server_channel), service: self.clone(),
        }, BinderFeatures::default());
        struct ClientChannelFinally<'a>(&'a InputChannel);
        impl Drop for ClientChannelFinally<'_> {
            fn drop(&mut self) { self.0.dispose(); }
        }
        // Original finally starts only after callback construction. No rollback
        // of mSessionRequested, and no server-channel explicit dispose on send failure.
        let _finally = ClientChannelFinally(&client_channel);
        method.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .create_session(client_channel.clone(), callback.as_binder())
    }
    pub(super) fn request_client_session_for_accessibility_locked(&self, client: &Arc<ClientState>)
        -> Result<(), CallbackFailure> {
        if lock(&client.sessions).accessibility_requested { return Ok(()); }
        lock(&client.sessions).accessibility_requested = true;
        let sessions = lock(&client.sessions).accessibility.clone();
        let mut ignore = Vec::new();
        let mut index = 0;
        while index < lock(&sessions).len() {
            let key = lock(&sessions).get(index).map(|(key, _)| *key)
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            // Integer hash equals its value; original ArraySet order is hash order.
            if let Err(index) = ignore.binary_search(&key) { ignore.insert(index, key); }
            index += 1;
        }
        crate::native_accessibility_manager_internal::get().create_ime_session(&ignore)
    }
    fn on_session_created(&self, method: Option<&Arc<InputMethodInvoker>>,
        session: Option<Strong<dyn IInputMethodSession>>, channel: &Arc<InputChannel>) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(32, Some("IMMS.onSessionCreated"));
        struct TraceFinally;
        impl Drop for TraceFinally { fn drop(&mut self) {
            native_framework::native_trace_client::trace_end(32);
        } }
        let _finally = TraceFinally;
        {
            let _monitor = IMF_LOCK.lock();
            if lock(&self.fields).user_switch_task.is_some() { channel.dispose(); return Ok(()); }
            let current = self.binding()?.current_method();
            if let (Some(current), Some(method)) = (current.as_ref(), method) {
                if current.as_binder() == method.as_binder() && lock(&self.current_client).is_some() {
                    let client = self.live_client()?;
                    self.clear_client_session_locked(&client)?;
                    // Original live mCurClient is re-read after session finish callbacks.
                    let client = self.live_client()?;
                    let created = Arc::new(SessionState { client: Arc::downgrade(&client),
                        method: method.clone(), session: Mutex::new(session),
                        channel: Mutex::new(Some(channel.clone())) });
                    let retired = lock(&client.sessions).current.replace(created);
                    drop(retired);
                    let result = self.attach_new_input_locked(10, true)?;
                    self.attach_new_accessibility_locked(10, true)?;
                    if result.method.is_some() { self.live_client()?.client.on_bind_method(result)?; }
                    return Ok(());
                }
            }
        }
        // Original abandoned-session dispose is outside ImfLock, but before trace finally.
        channel.dispose();
        Ok(())
    }
}
