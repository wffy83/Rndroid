// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework PackageInstaller.SessionInfo received from a bulk list.
//! This is the original value owner, not another installer/session registry.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NativeInstallSessionInfo;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;

pub struct SessionInfo {
    fields: NativeInstallSessionInfo,
    app_icon: Mutex<Option<Reference>>,
}
impl SessionInfo {
    /// Only the real getAllSessions(generateInfoForCaller(false)) result enters
    /// here. The initially omitted field remains null; its GETTER is not a
    /// permanent null result and does not decode the old PNG persistence view.
    pub fn from_bulk_without_icon(fields: NativeInstallSessionInfo) -> Self {
        Self { fields, app_icon: Mutex::new(None) }
    }
    pub fn session_id(&self) -> i32 { self.fields.sessionId }
    pub fn user(&self) -> i32 { self.fields.userId }
    pub fn installer_uid(&self) -> i32 { self.fields.installerUid }
    pub fn installer_package_name(&self) -> Option<Vec<u16>> {
        self.fields.installerPackageName.as_ref().map(|value| value.to_utf16_vec())
    }
    pub fn app_package_name(&self) -> Option<Vec<u16>> {
        self.fields.appPackageName.as_ref().map(|value| value.to_utf16_vec())
    }
    pub fn app_label(&self) -> Option<Vec<u16>> {
        self.fields.appLabel.as_ref().map(|value| value.to_utf16_vec())
    }
    pub fn progress(&self) -> f32 { self.fields.progress }
    pub fn install_reason(&self) -> i32 { self.fields.installReason }
    pub fn app_icon(&self) -> Result<Option<Reference>, CallbackFailure> {
        if let Some(icon) = self.app_icon.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).clone() { return Ok(Some(icon)); }
        // Original PackageInstaller.java3521 performs the AppGlobals PM ->
        // Installer -> getSessionInfo(id) IPC HERE, then writes back its actual
        // Bitmap. Current restored input has no sessions, so that positive
        // consumer/Parcelable is expressly NOT paired in this batch. Never
        // turn its missing implementation into a fabricated null success.
        Err(CallbackFailure::new(UnpairedLazyIcon))
    }
}
#[derive(Debug)]
struct UnpairedLazyIcon;
impl std::fmt::Display for UnpairedLazyIcon {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("NativeBoundary: selected SessionInfo.getAppIcon lazy Installer IPC/Bitmap value is unpaired")
    }
}
impl std::error::Error for UnpairedLazyIcon {}
