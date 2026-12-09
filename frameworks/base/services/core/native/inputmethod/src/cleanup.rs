// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original client/session cleanup and connection-loss tail on the same ImfLock.
//! The empty initial session state is not used to accept a later active session.
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

impl InputMethodManagerService {
    fn finish_session_locked(&self, session: Option<&SessionReference>) -> Result<(), CallbackFailure> {
        let Some(session) = session else { return Ok(()); };
        // No field guard crosses the local call or one-way transaction. The
        // outer reference keeps the exact SessionState and whole client alive.
        let target = lock(&session.state.session).clone();
        if let Some(target) = target {
            match target.finish_session() {
                Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => {
                    let original = native_throwable_sdk::borrowed_readout(&failure)
                        .ok_or_else(|| boundary("finishSession RemoteException readout"))?;
                    unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 5,
                        &TAG.to_utf16_vec(),
                        &"Session failed to close due to remote exception".to_utf16_vec(),
                        original) }.map_err(|failure|
                            native_log_wtf::LogPrintFailure::from(failure).into_callback_failure())?;
                    let back = lock(&self.fields).back_disposition;
                    self.update_system_ui_with_visibility_locked(0, back)?;
                },
                Err(failure) => return Err(failure),
                Ok(()) => {},
            }
            let previous = lock(&session.state.session).take();
            drop(previous);
        }
        let channel = lock(&session.state.channel).clone();
        if let Some(channel) = channel {
            channel.dispose();
            let previous = lock(&session.state.channel).take();
            drop(previous);
        }
        Ok(())
    }
    pub(super) fn clear_client_session_locked(&self, client: &Arc<ClientState>)
        -> Result<(), CallbackFailure> {
        let current = lock(&client.sessions).current.clone()
            .map(|state| SessionReference::new(client.clone(), state));
        self.finish_session_locked(current.as_ref())?;
        let retired = lock(&client.sessions).current.take();
        drop(retired);
        lock(&client.sessions).requested = false;
        Ok(())
    }
    pub(super) fn clear_client_accessibility_sessions_locked(&self, client: &Arc<ClientState>)
        -> Result<(), CallbackFailure> {
        let sessions = lock(&client.sessions).accessibility.clone();
        if !lock(&sessions).is_empty() {
            return Err(boundary("IMMS actual non-null accessibility-session finish receiver is not yet paired"));
        }
        let retired = std::mem::take(&mut *lock(&sessions));
        drop(retired);
        lock(&client.sessions).accessibility_requested = false;
        Ok(())
    }
    pub(in crate::input_method) fn clear_client_sessions_locked(&self) -> Result<(), CallbackFailure> {
        if self.binding()?.current_method().is_some() {
            let count = lock(&self.clients).len();
            for index in 0..count {
                // Captured original count, with a fresh live valueAt before
                // each call; a synchronous session callback can reenter.
                let client = lock(&self.clients).value_at(index).ok_or_else(||
                    boundary("IMMS reentrant client ArrayMap valueAt after active-session finish is not yet paired"))?;
                self.clear_client_session_locked(&client)?;
                let client = lock(&self.clients).value_at(index).ok_or_else(||
                    boundary("IMMS reentrant accessibility client ArrayMap valueAt is not yet paired"))?;
                self.clear_client_accessibility_sessions_locked(&client)?;
            }
            let enabled = lock(&self.enabled_session).clone();
            self.finish_session_locked(enabled.as_ref())?;
            let enabled_accessibility = lock(&self.enabled_accessibility_sessions).clone();
            if !lock(&enabled_accessibility).is_empty() {
                return Err(boundary("IMMS actual enabled-accessibility-session finish receiver is not yet paired"));
            }
            let retired = lock(&self.enabled_session).take();
            drop(retired);
            let enabled_accessibility = lock(&self.enabled_accessibility_sessions).clone();
            let retired = std::mem::take(&mut *lock(&enabled_accessibility));
            drop(retired);
            self.schedule_notify_ime_uid_to_audio_service(-1)?;
        }
        let status_bar = lock(&self.status_bar).clone();
        if let Some(status_bar) = status_bar { status_bar.set_icon_visibility(&self.slot_ime, false)?; }
        lock(&self.fields).in_fullscreen_mode = false;
        self.window_manager.as_ref().and_then(|binding| binding.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_dismiss_ime_on_back_key_pressed(false)
    }
    pub(in crate::input_method) fn clear_input_shown_locked(&self) -> Result<(), CallbackFailure> {
        self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_input_shown(false);
        Ok(())
    }
    pub(in crate::input_method) fn unbind_current_client_locked(&self, reason: i32) -> Result<(), CallbackFailure> {
        if lock(&self.current_client).is_none() { return Ok(()); }
        if lock(&self.fields).bound_to_method {
            lock(&self.fields).bound_to_method = false;
            if let Some(method) = self.binding()?.current_method() { method.unbind_input()?; }
        }
        // Original unbindCurrentClient only clears this flag here. The real
        // AccessibilityManagerInternal.unbindInput call belongs to removeClient.
        lock(&self.fields).bound_to_accessibility = false;
        let client = lock(&self.current_client).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        client.client.set_active(false, false)?;
        // Re-read the live mCurClient after the call, like the original. No
        // storage guard crosses either local call/oneway transaction.
        let client = lock(&self.current_client).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        client.client.on_unbind_method(self.binding()?.sequence(), reason)?;
        let client = lock(&self.current_client).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        lock(&client.sessions).requested = false;
        let client = lock(&self.current_client).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        lock(&client.sessions).accessibility_requested = false;
        let retired = lock(&self.current_client).take(); drop(retired);
        let retired = lock(&self.fields).current_virtual_display_matrix.take(); drop(retired);
        let stats = lock(&self.fields).current_stats_token.clone();
        native_framework::native_ime_tracker::for_logging()?.on_failed(stats.as_deref(), 8)?;
        let retired = lock(&self.fields).current_stats_token.take(); drop(retired);
        self.menu.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.hide_input_method_menu_locked()
    }
}
