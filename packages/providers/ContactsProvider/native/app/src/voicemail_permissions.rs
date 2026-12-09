// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VoicemailPermissions's original Context/identity/read gates used by the real
//! CallLog and voicemail startup consumers. No Telecom/Phone service is created.
use native_context_sdk::{Context, TelephonyManager};
use native_handler_runtime::CallbackFailure;

extern "C" {
    #[allow(dead_code)] // Original carrier-privilege branch, not selected by startup.
    fn native_binder_process_get_calling_uid() -> u32;
    #[allow(dead_code)]
    fn native_binder_process_clear_calling_identity() -> i64;
    #[allow(dead_code)]
    fn native_binder_process_restore_calling_identity(token: i64);
}

pub(crate) struct VoicemailPermissions {
    context: Context,
}
impl VoicemailPermissions {
    pub(crate) fn new(context: Context) -> Self {
        Self { context }
    }

    fn default_or_system_dialer(&self, package: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let Some(package) = package.filter(|package| !package.is_empty()) else { return Ok(false); };
        let manager = self
            .context
            .telecom_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let default = manager
            .default_dialer_package()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        if default.as_deref() == Some(package) {
            return Ok(true);
        }
        let system = manager
            .system_dialer_package()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(system.as_deref() == Some(package))
    }
    pub(crate) fn caller_has_read_access(
        &self,
        package: Option<&[u16]>,
    ) -> Result<bool, CallbackFailure> {
        if self.default_or_system_dialer(package)? {
            return Ok(true);
        }
        super::contacts_permissions::has_caller_or_self_permission(
            &self.context,
            "com.android.voicemail.permission.READ_VOICEMAIL",
        )
    }
    pub(crate) fn caller_has_write_access(
        &self,
        package: Option<&[u16]>,
    ) -> Result<bool, CallbackFailure> {
        if self.default_or_system_dialer(package)? {
            return Ok(true);
        }
        super::contacts_permissions::has_caller_or_self_permission(
            &self.context,
            "com.android.voicemail.permission.WRITE_VOICEMAIL",
        )
    }
    pub(crate) fn check_read_access(&self, package: Option<&[u16]>) -> Result<(), CallbackFailure> {
        if self.caller_has_read_access(package)? {
            return Ok(());
        }
        Err(native_throwable_sdk::security_message(Some(
            &concat!(
                "The caller must be the default or system dialer, or have the system-only ",
                "com.android.voicemail.permission.READ_VOICEMAIL permission: "
            )
            .encode_utf16()
            .collect::<Vec<_>>(),
        )))
    }
    pub(crate) fn check_write_access(
        &self,
        package: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        if self.caller_has_write_access(package)? {
            return Ok(());
        }
        Err(native_throwable_sdk::security_message(Some(
            &concat!(
                "The caller must be the default or system dialer, or have the system-only ",
                "com.android.voicemail.permission.WRITE_VOICEMAIL permission: "
            )
            .encode_utf16()
            .collect::<Vec<_>>(),
        )))
    }
    #[allow(dead_code)] // Retained original positive voicemail mutation permission path.
    pub(crate) fn caller_has_own_voicemail_access(&self) -> Result<bool, CallbackFailure> {
        if super::contacts_permissions::has_caller_or_self_permission(
            &self.context,
            "com.android.voicemail.permission.ADD_VOICEMAIL",
        )? {
            return Ok(true);
        }
        self.caller_has_carrier_privileges()
    }
    #[allow(dead_code)]
    pub(crate) fn check_caller_has_own_voicemail_access(&self) -> Result<(), CallbackFailure> {
        if !self.caller_has_own_voicemail_access()? {
            return Err(native_throwable_sdk::security_message(Some(
                &concat!(
                "The caller must have permission: com.android.voicemail.permission.ADD_VOICEMAIL",
                " or carrier privileges")
                .encode_utf16()
                .collect::<Vec<_>>(),
            )));
        }
        Ok(())
    }
    #[allow(dead_code)]
    pub(crate) fn caller_has_carrier_privileges(&self) -> Result<bool, CallbackFailure> {
        let telephony = self
            .context
            .telephony_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let packages = self
            .context
            .package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let uid = unsafe { native_binder_process_get_calling_uid() } as i32;
        let packages = packages
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .packages_for_uid(uid)
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for package in packages {
            if Self::carrier_privileges(telephony.as_ref(), &package)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    #[allow(dead_code)]
    fn carrier_privileges(
        telephony: Option<&TelephonyManager>,
        package: &str,
    ) -> Result<bool, CallbackFailure> {
        let identity = unsafe { native_binder_process_clear_calling_identity() };
        let result = (|| {
            let manager = telephony.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager
                .check_carrier_privileges_for_package_any_phone(Some(package))
                .map(|status| status == 1)
                .map_err(native_context_sdk::Error::into_callback_failure)
        })();
        unsafe {
            native_binder_process_restore_calling_identity(identity);
        }
        result
    }
}
