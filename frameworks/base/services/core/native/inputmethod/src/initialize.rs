// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original connected-IME initialization, using this same IMMS and its Binder token.
//! The pending APP/session receiver is not substituted by a successful registration.
#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::{BinderFeatures, Interface, SpIBinder};
use native_framework::native_ime_tracker_token::Token;
use crate::input_method::method_invoker::InputMethodInvoker;
use native_framework::native_input_method_interface::privileged_operations::{
    BnInputMethodPrivilegedOperations, IInputMethodPrivilegedOperations,
};

struct PrivilegedOperations {
    // These are original outward Binder roots, not weak member bindings. The
    // passed object owns the same IMMS and token until Binder's final release.
    service: Arc<InputMethodManagerService>,
    token: SpIBinder,
}
impl Interface for PrivilegedOperations {}
impl IInputMethodPrivilegedOperations for PrivilegedOperations {
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        // Constructor metadata and identity of this same actual inner object;
        // neither the IME token nor its service's address supplies this value.
        Ok(format!("com.android.server.inputmethod.InputMethodManagerService$InputMethodPrivilegedOperationsImpl@{:x}",
            self as *const Self as usize as u32).to_utf16_vec())
    }
    fn set_ime_window_status(&self, visibility: i32, back_disposition: i32)
        -> Result<(), CallbackFailure> {
        self.service.set_ime_window_status(&self.token, visibility, back_disposition)
            
    }
    fn report_start_input(&self, start_input_token: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        self.service.report_start_input(&self.token, start_input_token.as_ref())
    }
    fn report_fullscreen(&self, fullscreen: bool) -> Result<(), CallbackFailure> {
        self.service.report_fullscreen_mode(&self.token, fullscreen)
    }
    fn apply_ime_visibility(&self, window: Option<SpIBinder>, visible: bool,
        stats: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        self.service.apply_ime_visibility(&self.token, window.as_ref(), visible, stats)
    }
    fn hide_my_soft_input(&self, flags: i32, reason: i32, future: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        // Original Impl: the hide, then typedFuture.complete(null).
        self.service.hide_my_soft_input(&self.token, flags, reason)?;
        native_framework::native_input_method_interface::android_future::complete_remote_void(future)
    }
}

impl InputMethodManagerService {
    fn hide_my_soft_input(&self, token: &SpIBinder, flags: i32, reason: i32) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(32, Some("IMMS.hideMySoftInput"));
        let result = (|| {
            let _monitor = IMF_LOCK.lock();
            if !self.called_with_valid_token_locked(token, "InputMethodManagerService::hide_my_soft_input")? {
                return Ok(());
            }
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            let window = lock(&self.fields).last_ime_target_window.clone();
            self.hide_current_input_locked(window.as_ref(), flags, reason).map(|_| ())
        })();
        native_framework::native_trace_client::trace_end(32);
        result
    }
    fn apply_ime_visibility(&self, token: &SpIBinder, request: Option<&SpIBinder>, visible: bool,
        stats: Option<Arc<Token>>) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(1 << 5, Some("IMMS.applyImeVisibility"));
        let result = (|| {
            let _monitor = IMF_LOCK.lock();
            if !self.called_with_valid_token_locked(token, "InputMethodManagerService::apply_ime_visibility")? {
                return native_framework::native_ime_tracker::for_logging()?.on_failed(stats.as_deref(), 17);
            }
            let computer = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window = computer.window_for_request(request);
            let attached = lock(&self.current_client).is_some();
            let display = lock(&self.fields).display_to_show_ime;
            self.visibility_applier.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .apply_ime_visibility(window.as_ref(), visible, attached, display, stats)
        })();
        native_framework::native_trace_client::trace_end(1 << 5);
        result
    }
    fn set_ime_window_status(&self, token: &SpIBinder, visibility: i32,
        back_disposition: i32) -> Result<(), CallbackFailure> {
        // Original WMI query precedes ImfLock and even the token validation.
        let focused_display = self.window_manager.as_ref().and_then(|binding| binding.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get_top_focused_display_id()?;
        {
            let _monitor = IMF_LOCK.lock();
            if !self.called_with_valid_token_locked(token,
                "InputMethodManagerService::set_ime_window_status")? {
                return Ok(());
            }
            let display = lock(&self.fields).current_token_display;
            if display != focused_display && display != 0 { return Ok(()); }
            {
                let mut fields = lock(&self.fields);
                fields.ime_window_visibility = visibility;
                fields.back_disposition = back_disposition;
            }
            self.update_system_ui_with_visibility_locked(visibility, back_disposition)?;
        }
        let dismiss = match back_disposition {
            2 => true, // Original BACK_DISPOSITION_WILL_DISMISS.
            1 => false, // Original BACK_DISPOSITION_WILL_NOT_DISMISS.
            _ => visibility & 2 != 0, // DEFAULT/other: original IME_VISIBLE.
        };
        // Original policy write is after the ImfLock block and its normal return.
        self.window_manager.as_ref().and_then(|binding| binding.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_dismiss_ime_on_back_key_pressed(dismiss)
    }
    pub(crate) fn report_ime_control(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        // Original reference identity includes null==null. Report does not
        // update SystemUI or notify another consumer after this field write.
        if lock(&self.current_focused_window).as_ref() != token {
            lock(&self.fields).current_perceptible = true;
        }
        Ok(())
    }
    pub(crate) fn on_ime_parent_changed(&self) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let last = lock(&self.fields).last_ime_target_window.clone();
        let focused = lock(&self.current_focused_window).clone();
        if last != focused {
            self.menu.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .hide_input_method_menu_locked()?;
        }
        Ok(())
    }
    fn called_with_valid_token_locked(&self, token: &SpIBinder, caller: &'static str)
        -> Result<bool, CallbackFailure> {
        if self.binding()?.current_token().as_ref() == Some(token) {
            return Ok(true);
        }
        // This private PrivOps token is always BindingController's original new Binder().
        // Java's Debug caller-stack mechanism is replaced by this actual Native call site,
        // not a fabricated Java frame. Keep the original uid/token and ignore ordering.
        let token = unsafe { native_framework::native_binder_death::plain_binder_object_to_string_utf16(token) };
        let uid = native_framework::native_binder_process::calling_uid();
        native_log_output::error_record(native_log_output::SYSTEM, TAG,
            &format!("Ignoring {caller} due to an invalid token. uid:{uid} token:{}",
                String::from_utf16(&token).expect("plain Binder Object.toString is ASCII")));
        Ok(false)
    }
    fn report_fullscreen_mode(&self, token: &SpIBinder, fullscreen: bool) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if !self.called_with_valid_token_locked(token, "InputMethodManagerService::report_fullscreen_mode")? {
            return Ok(());
        }
        if lock(&self.current_client).is_some() {
            lock(&self.fields).in_fullscreen_mode = fullscreen;
            // Original re-reads mCurClient for the call after assigning the field.
            let client = lock(&self.current_client).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            client.client.report_fullscreen_mode(fullscreen)?;
        }
        Ok(())
    }
    fn report_start_input(&self, token: &SpIBinder, start_input_token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if !self.called_with_valid_token_locked(token, "InputMethodManagerService::report_start_input")? {
            return Ok(());
        }
        let target_window = self.ime_target_window_map.get(start_input_token);
        if let Some(target_window) = &target_window {
            let window_manager = self.window_manager.as_ref().and_then(|binding| binding.upgrade())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            window_manager.update_input_method_target_window(token, target_window)?;
        }
        // Original assignment is normal-only, after the synchronous WMI call.
        // Retire the old Binder outside the additional storage guard, not ImfLock.
        let previous = std::mem::replace(&mut lock(&self.fields).last_ime_target_window, target_window);
        drop(previous);
        Ok(())
    }
    pub(in crate::input_method) fn initialize_ime_locked(self: &Arc<Self>, method: Option<&Arc<InputMethodInvoker>>,
        token: &SpIBinder) -> Result<(), CallbackFailure> {
        // Original Java evaluates new PrivOps, then the resource/WindowManager
        // flags, before dereferencing its inputMethod receiver. No local IME or
        // readiness state is created by this actual outbound Binder allocation.
        let operations = BnInputMethodPrivilegedOperations::new_binder(PrivilegedOperations {
            service: self.clone(), token: token.clone(),
        }, BinderFeatures::default());
        let flags = self.input_method_nav_button_flags_locked()?;
        method.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .initialize_internal(token, operations.as_binder(), flags)
    }

    pub(super) fn input_method_nav_button_flags_locked(&self) -> Result<i32, CallbackFailure> {
        // Clone the same Future lease and release only its storage guard. The
        // original caller's ImfLock remains held across ConcurrentUtils.wait.
        let future = lock(&self.ime_nav_future).clone();
        if let Some(future) = future {
            future.wait("Waiting for the lazy init of mImeDrawsImeNavBarRes")
                .map_err(startup::init_pool_failure)?;
        }
        let resource = lock(&self.ime_nav_resource).clone();
        let draws_nav_bar = resource.as_ref().map_or(false, |resource| resource.get());
        let show_switcher = self.should_show_ime_switcher_locked(1 | 2)?;
        Ok(i32::from(draws_nav_bar) | (i32::from(show_switcher) << 1))
    }

    pub(super) fn should_show_ime_switcher_locked(&self, visibility: i32) -> Result<bool, CallbackFailure> {
        if !lock(&self.fields).show_ongoing_ime_switcher_for_phones { return Ok(false); }
        if self.menu.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .switching_dialog_present() { return Ok(false); }
        let window_manager = self.window_manager.as_ref().and_then(|binding| binding.upgrade())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if window_manager.is_keyguard_showing_and_not_occluded()?
            && window_manager.is_keyguard_secure(self.settings.current_user_id())? {
            return Ok(false);
        }
        if visibility & 1 == 0 || visibility & 4 != 0 { return Ok(false); }
        if window_manager.is_hard_keyboard_available()? { return Ok(true); }
        if visibility & 2 == 0 { return Ok(false); }
        let methods = self.settings.enabled_input_method_list()?.into_iter()
            .filter(|info| info.values().show_in_picker).collect::<Vec<_>>();
        if methods.len() > 2 { return Ok(true); }
        if methods.is_empty() { return Ok(false); }
        let mut non_aux_count = 0i32;
        let mut aux_count = 0i32;
        let mut non_aux = None;
        let mut aux = None;
        for method in methods {
            let subtypes = self.settings.enabled_subtypes(&method, true)?;
            if subtypes.is_empty() {
                non_aux_count = non_aux_count.wrapping_add(1);
            } else {
                for subtype in subtypes {
                    if !subtype.is_auxiliary() {
                        non_aux_count = non_aux_count.wrapping_add(1);
                        non_aux = Some(subtype);
                    } else {
                        aux_count = aux_count.wrapping_add(1);
                        aux = Some(subtype);
                    }
                }
            }
        }
        if non_aux_count > 1 || aux_count > 1 { return Ok(true); }
        if non_aux_count == 1 && aux_count == 1 {
            if let (Some(non_aux), Some(aux)) = (non_aux, aux) {
                if (non_aux.locale() == aux.locale() || aux.values().overrides_implicitly_enabled
                    || non_aux.values().overrides_implicitly_enabled)
                    && non_aux.contains_extra_value_key("TrySuppressingImeSwitcher")? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub(in crate::input_method) fn schedule_notify_ime_uid_to_audio_service(&self, uid: i32)
        -> Result<(), CallbackFailure> {
        self.handler.handler().remove_messages(7000);
        self.send(Message::NotifyImeUid(uid), 7000)
    }
    pub(super) fn notify_ime_uid_to_audio_service_on_handler(&self, _: i32)
        -> Result<(), CallbackFailure> {
        let current = lock(&self.audio_manager_internal).clone();
        if current.is_none() {
            let service = native_framework::native_local_services::LocalService::get("android.media.AudioManagerInternal")
                .map(Arc::new);
            let retired = std::mem::replace(&mut *lock(&self.audio_manager_internal), service);
            drop(retired);
        }
        if lock(&self.audio_manager_internal).is_some() {
            // Audio remains outside this batch. A real non-null publisher must
            // supply its own typed operation; no Binder AudioManager substitute.
            return Err(boundary("AudioManagerInternal actual setInputMethodServiceUid receiver is not yet paired"));
        }
        Ok(())
    }

    pub(in crate::input_method) fn re_request_current_client_session_locked(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let client = lock(&self.current_client).clone();
        let Some(client) = client else { return Ok(()); };
        // Clear the actual selected client's current null/empty sessions, at
        // the original call points. Positive finish/create are not fake success.
        self.clear_client_session_locked(&client)?;
        self.clear_client_accessibility_sessions_locked(&client)?;
        self.request_client_session_locked(&client)?;
        self.request_client_session_for_accessibility_locked(&client)
    }

    pub(in crate::input_method) fn perform_on_create_inline_suggestions_request_locked(&self)
        -> Result<(), CallbackFailure> {
        self.autofill.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .perform_on_create_inline_suggestions_request()
    }
}
