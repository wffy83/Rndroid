// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original bar registration, death and attach notification. No bar or window
//! is synthesized: the returned state belongs to the published service owner.
use super::*;
use native_framework::native_status_bar_icon::register_result::{IconMap, RegisterStatusBarResult};
use crate::native_global_actions_provider::{self as global_actions, GlobalActionsListener};

impl StatusBarManagerService {
    pub(super) fn set_biometic_context_listener(&self, listener: Option<Strong<dyn IBiometricContextListener>>)
        -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR_SERVICE")?;
        let retired = {
            let _monitor = self.lock.enter();
            std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .biometric_context, listener.clone())
        };
        drop(retired);
        if let Some(bar) = self.bar() {
            ignore_remote(bar.setBiometicContextListener(listener.as_ref().map(|value| value.as_binder())))?;
        }
        Ok(())
    }

    pub(super) fn register_status_bar(&self, bar: Option<Strong<dyn StatusBar>>)
        -> Result<RegisterStatusBarResult, CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR_SERVICE")?;
        native_framework::native_log_output::info_nullable(
            native_framework::native_log_output::SYSTEM,
            Some(&"StatusBarManagerService".to_utf16_vec()), Some(&"registerStatusBar".to_utf16_vec()))?;
        let retired = std::mem::replace(
            &mut *self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner), bar);
        drop(retired);
        let bar = self.bar().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        if let Err(error) = self.bar_death.link(&bar.as_binder()) {
            if !error.is_remote_failure() {
                return Err(native_framework::native_binder_failure_sdk::status_to_callback_failure(
                    error.original_link_exception_status()));
            }
            let original = native_framework::native_binder_failure_sdk::status_to_callback_failure(
                error.original_link_exception_status());
            let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                .ok_or_else(|| original.clone())?;
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                &"StatusBarManagerService".to_utf16_vec(),
                &"Unable to register Death Recipient for status bar".to_utf16_vec(), readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        self.notify_bar_attach_changed()?;
        // Original monitors are deliberately separate: never nest mIcons in mLock.
        let icons = {
            let _monitor = self.icons_monitor.enter();
            IconMap::copy_of(Some(&self.icons))?
        };
        let _monitor = self.lock.enter();
        let (disabled1, appearance, regions, ime_vis, ime_back, switcher, disabled2,
            token, ime_color, behavior, requested, package, transient, letterboxes) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (disabled1, disabled2) = fields.disabled_for_current_user();
            let state = fields.displays.get(&0)
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            (disabled1, state.appearance, state.appearance_regions.clone(), state.ime_vis,
                state.ime_back, state.show_ime_switcher, disabled2, state.ime_token.clone(),
                state.navbar_color_managed_by_ime, state.behavior, state.requested_visible_types,
                state.package_name.as_deref().map(Arc::from), state.transient_types,
                state.letterbox_details.clone())
        };
        RegisterStatusBarResult::new(Some(&icons), disabled1, appearance, Some(regions),
            ime_vis, ime_back, switcher, disabled2, token, ime_color, behavior, requested,
            package, transient, Some(letterboxes))
    }

    pub(super) fn bar_died(&self) -> Result<(), CallbackFailure> {
        // Match the original recipient: it unlinks the current mBar. Replacing
        // this with a generation-filtered callback would change registration races.
        let bar = self.bar().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        self.bar_death.unlink(&bar.as_binder()).map_err(|error|
            native_framework::native_binder_failure_sdk::status_to_callback_failure(error.unlink_exception_status()))?;
        let retired = self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(retired);
        self.notify_bar_attach_changed()
    }

    fn notify_bar_attach_changed(&self) -> Result<(), CallbackFailure> {
        let owner = self.root();
        let ui = crate::native_ui_thread::UiThread::process_shared().map_err(CallbackFailure::new)?;
        match HandlerExecutor::new(&ui.handler()).execute_fallible(move || {
            let listener = owner.global_action_listener.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(listener) = listener {
                listener.on_global_actions_available_changed(owner.bar().is_some())?;
            }
            Ok(())
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let owner = self.root();
        self.post(move || {
            let _monitor = owner.lock.enter();
            let udfps = owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .udfps_refresh_rate_callback.clone();
            owner.send_udfps_refresh_rate_callback(udfps)?;
            // Read the second field only after the first outward call: a true
            // local callback can reenter and replace it under the same monitor.
            let biometric = owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .biometric_context.clone();
            owner.set_biometic_context_listener(biometric)
        })
    }

    pub(super) fn send_udfps_refresh_rate_callback(&self,
        callback: Option<Strong<dyn UdfpsRefreshRateCallback>>) -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR_SERVICE")?;
        if let Some(bar) = self.bar() {
            ignore_remote(bar.setUdfpsRefreshRateCallback(callback.as_ref().map(|value| value.as_binder())))?;
        }
        Ok(())
    }

    /// Original non-watch SystemServer publication. Existing publication wins;
    /// availability remains the actual mBar state, including the initial null.
    pub fn publish_global_actions_provider(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if global_actions::get().is_none()
            && native_framework::native_local_services::add_typed_service(
                global_actions::NAME, self.clone()) != 0 {
            return Err(native_framework::native_throwable_sdk::illegal_state_message(
                Some(&"Overriding service registration".to_utf16_vec())));
        }
        Ok(())
    }

    pub(crate) fn set_global_actions_listener(&self, listener: Option<Arc<dyn GlobalActionsListener>>)
        -> Result<(), CallbackFailure> {
        let retired = std::mem::replace(&mut *self.global_action_listener.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), listener.clone());
        drop(retired);
        listener.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .on_global_actions_available_changed(self.bar().is_some())
    }

    pub(crate) fn is_global_actions_disabled(&self) -> Result<bool, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let display = fields.displays.get(&0)
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        Ok(display.disabled2 & (1 << 3) != 0)
    }

    pub(crate) fn show_global_actions(&self) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() {
            ignore_remote(bar.showGlobalActionsMenu())?;
        }
        Ok(())
    }
}
