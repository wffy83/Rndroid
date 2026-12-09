// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected Context's actual CachedServiceFetcher TelecomManager, not another lookup.
use super::NativeContextTelecomManager;
use native_handler_runtime::CallbackFailure;
use crate::native_telecom_manager_client::Utf16ComponentName;

impl NativeContextTelecomManager {
    /// Original getter on this exact CachedServiceFetcher/constructor-selected manager.
    pub fn dialer_package(&self, system: bool) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self._manager.dialer_package(&self.selected_context(), system)
    }
    fn selected_context(&self) -> native_application_abi::Context {
        match self._application_context {
            Some(application) => application.context_view(),
            None => self._fallback_context.as_ref()
                .expect("TelecomManager retained its constructor-selected caller")
                .for_application_attach(),
        }
    }

    /// The original nullable-service query evaluates selected Context getters only after
    /// getITelecomService returned a real service.
    pub fn is_in_managed_call(&self) -> Result<bool, CallbackFailure> {
        self._manager.is_in_managed_call(&self.selected_context())
    }

    /// Preserves the posting package/UserHandle and the same selected Context identity.
    pub fn is_in_self_managed_call(&self, package: &str, user_id: i32)
        -> Result<bool, CallbackFailure> {
        self._manager.is_in_self_managed_call(package, user_id, &self.selected_context())
    }

    /// TelecomManager.getDefaultPhoneApp retains the full ComponentName and original error.
    pub fn get_default_phone_app(&self) -> Result<Option<Utf16ComponentName>, CallbackFailure> {
        self._manager.get_default_phone_app()
    }
}
