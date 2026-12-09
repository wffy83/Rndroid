// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for the PackageInstaller Binder returned by PackageManager.

#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_package_installer_client;
#[cfg(not(native_framework_libcore))]
extern crate native_pooled_lambda;

#[cfg(target_os = "android")]
#[path = "client_session_info.rs"]
mod session_info;
#[cfg(target_os = "android")]
pub use session_info::SessionInfo;

#[cfg(target_os = "android")]
pub mod session_callback_delegate;

/// Typed synchronous checksum-start failures shared by the client and service Binder boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageChecksumStartError {
    FileNotFound(String),
    OwnerUnavailable(String),
}
use binder::{ExceptionCode, ParcelFileDescriptor, Status, Strong};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativeInstallConstraintsCallback::INativeInstallConstraintsCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativeChecksumsReadyCallback::INativeChecksumsReadyCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstaller::INativePackageInstaller;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstallerCallback::INativePackageInstallerCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstallerSession::{
    INativePackageInstallerSession, CHECKSUM_START_ERROR_FILE_NOT_FOUND,
    CHECKSUM_START_ERROR_OWNER_UNAVAILABLE,
};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::INativePackageInstallerStatusCallback::INativePackageInstallerStatusCallback;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeDataLoaderParams::NativeDataLoaderParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallConstraints::NativeInstallConstraints;
pub use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionInfo::NativeInstallSessionInfo;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallationFile::NativeInstallationFile;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativePreapprovalDetails::NativePreapprovalDetails;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeTrustedInstaller::NativeTrustedInstaller;

/// Synchronous failure from starting `requestChecksums`. Once accepted, completion remains solely
/// asynchronous through the one-shot callback.
pub enum RequestChecksumsError {
    Start(PackageChecksumStartError),
    Binder(Status),
}

impl From<Status> for RequestChecksumsError {
    fn from(status: Status) -> Self {
        if status.exception_code() == ExceptionCode::SERVICE_SPECIFIC {
            let message = status.to_string();
            return match status.service_specific_error() {
                CHECKSUM_START_ERROR_FILE_NOT_FOUND => {
                    Self::Start(PackageChecksumStartError::FileNotFound(message))
                }
                CHECKSUM_START_ERROR_OWNER_UNAVAILABLE => {
                    Self::Start(PackageChecksumStartError::OwnerUnavailable(message))
                }
                _ => Self::Binder(status),
            };
        }
        Self::Binder(status)
    }
}

#[derive(Clone)]
pub struct NativePackageInstallerClient {
    service: Strong<dyn INativePackageInstaller>,
}

impl NativePackageInstallerClient {
    /// Wrap the exact Installer Binder handed out by PackageManager, without service lookup.
    pub fn from_binder(service: binder::SpIBinder) -> binder::Result<Self> {
        use binder::FromIBinder;
        Ok(Self::new(<dyn INativePackageInstaller>::try_from(service)?))
    }
    /// Wraps the Binder returned by PackageManager's `getPackageInstaller()` owner method.
    ///
    /// API 34 has no independently registered PackageInstaller service and therefore no
    /// ServiceManager reconnect path. Binder death is reported by the retained proxy itself.
    pub fn new(service: Strong<dyn INativePackageInstaller>) -> Self {
        Self { service }
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativePackageInstaller>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        operation(&self.service)
    }

    pub fn create_session(
        &self,
        params: &NativeInstallSessionParams,
        installer_package: &str,
        attribution_tag: Option<&str>,
        user_id: i32,
    ) -> binder::Result<i32> {
        self.call(|service| {
            service.r#createSession(params, installer_package, attribution_tag, user_id)
        })
    }

    pub fn open_session(
        &self,
        session_id: i32,
    ) -> binder::Result<NativePackageInstallerSessionClient> {
        self.call(|service| service.r#openSession(session_id))
            .map(NativePackageInstallerSessionClient::new)
    }

    pub fn update_session_label(&self, session_id: i32, label: Option<&str>) -> binder::Result<()> {
        self.call(|service| service.r#updateSessionAppLabel(session_id, label))
    }

    pub fn update_session_icon(
        &self,
        session_id: i32,
        icon_png: Option<&[u8]>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#updateSessionAppIcon(session_id, icon_png))
    }

    pub fn abandon_session(&self, session_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#abandonSession(session_id))
    }

    pub fn session_info(
        &self,
        session_id: i32,
    ) -> binder::Result<Option<NativeInstallSessionInfo>> {
        self.call(|service| service.r#getSessionInfo(session_id))
    }

    pub fn all_sessions(&self, user_id: i32) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        self.call(|service| service.r#getAllSessions(user_id))
    }

    pub fn my_sessions(
        &self,
        installer_package: &str,
        user_id: i32,
    ) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        self.call(|service| service.r#getMySessions(installer_package, user_id))
    }

    pub fn staged_sessions(&self) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        self.call(|service| service.r#getStagedSessions())
    }

    pub fn register_callback(
        &self,
        callback: &Strong<dyn INativePackageInstallerCallback>,
        user_id: i32,
    ) -> binder::Result<()> {
        self.call(|service| service.r#registerCallback(callback, user_id))
    }

    pub fn unregister_callback(
        &self,
        callback: &Strong<dyn INativePackageInstallerCallback>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#unregisterCallback(callback))
    }

    pub fn uninstall(
        &self,
        package: &str,
        version: i64,
        caller_package: &str,
        flags: i32,
        user_id: i32,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#uninstall(package, version, caller_package, flags, user_id, callback)
        })
    }

    pub fn uninstall_existing(
        &self,
        package: &str,
        version: i64,
        caller_package: &str,
        user_id: i32,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#uninstallExistingPackage(package, version, caller_package, user_id, callback)
        })
    }

    pub fn install_existing(
        &self,
        package: &str,
        flags: i32,
        reason: i32,
        user_id: i32,
        allowlisted_permissions: &[String],
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#installExistingPackage(
                package,
                flags,
                reason,
                user_id,
                allowlisted_permissions,
                callback,
            )
        })
    }

    pub fn set_permissions_result(&self, session_id: i32, accepted: bool) -> binder::Result<()> {
        self.call(|service| service.r#setPermissionsResult(session_id, accepted))
    }

    pub fn bypass_next_staged_installer_check(&self, value: bool) -> binder::Result<()> {
        self.call(|service| service.r#bypassNextStagedInstallerCheck(value))
    }

    pub fn bypass_next_allowed_apex_update_check(&self, value: bool) -> binder::Result<()> {
        self.call(|service| service.r#bypassNextAllowedApexUpdateCheck(value))
    }

    pub fn disable_verification_for_uid(&self, uid: i32) -> binder::Result<()> {
        self.call(|service| service.r#disableVerificationForUid(uid))
    }

    pub fn set_allow_unlimited_silent_updates(
        &self,
        installer_package: Option<&str>,
    ) -> binder::Result<()> {
        self.call(|service| service.r#setAllowUnlimitedSilentUpdates(installer_package))
    }

    pub fn set_silent_updates_throttle_time(&self, seconds: i64) -> binder::Result<()> {
        self.call(|service| service.r#setSilentUpdatesThrottleTime(seconds))
    }

    pub fn check_constraints(
        &self,
        installer_package: &str,
        package_names: &[String],
        constraints: &NativeInstallConstraints,
        timeout_millis: i64,
        callback: &Strong<dyn INativeInstallConstraintsCallback>,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#checkInstallConstraints(
                installer_package,
                package_names,
                constraints,
                timeout_millis,
                callback,
            )
        })
    }
}

pub struct NativePackageInstallerSessionClient {
    session: Strong<dyn INativePackageInstallerSession>,
}

impl NativePackageInstallerSessionClient {
    pub fn new(session: Strong<dyn INativePackageInstallerSession>) -> Self {
        Self { session }
    }

    pub fn set_progress(&self, progress: f32) -> binder::Result<()> {
        self.session.r#setClientProgress(progress)
    }

    pub fn add_progress(&self, progress: f32) -> binder::Result<()> {
        self.session.r#addClientProgress(progress)
    }

    pub fn names(&self) -> binder::Result<Vec<String>> {
        self.session.r#getNames()
    }

    pub fn stage_file(
        &self,
        name: &str,
        offset: i64,
        length: i64,
        source: &ParcelFileDescriptor,
    ) -> binder::Result<()> {
        self.session.r#stageFile(name, offset, length, source)
    }

    pub fn open_write(
        &self,
        name: &str,
        offset: i64,
        length: i64,
    ) -> binder::Result<ParcelFileDescriptor> {
        self.session.r#openWrite(name, offset, length)
    }

    pub fn stage_via_hard_link(&self, target: &str) -> binder::Result<()> {
        self.session.r#stageViaHardLink(target)
    }

    pub fn open_read(&self, name: &str) -> binder::Result<Option<ParcelFileDescriptor>> {
        self.session.r#openRead(name)
    }

    pub fn remove_split(&self, split: &str) -> binder::Result<()> {
        self.session.r#removeSplit(split)
    }

    pub fn set_checksums(
        &self,
        name: &str,
        checksums: &[NativeChecksum],
        signature: &[u8],
    ) -> binder::Result<()> {
        self.session.r#setChecksums(name, checksums, signature)
    }

    pub fn request_checksums(
        &self,
        name: &str,
        optional: i32,
        required: i32,
        trusted_installers: Option<&[Option<NativeTrustedInstaller>]>,
        callback: &Strong<dyn INativeChecksumsReadyCallback>,
    ) -> Result<(), RequestChecksumsError> {
        self.session
            .r#requestChecksums(name, optional, required, trusted_installers, callback)
            .map_err(RequestChecksumsError::from)
    }

    pub fn commit(
        &self,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
        for_transferred: bool,
    ) -> binder::Result<()> {
        self.session.r#commit(callback, for_transferred)
    }

    pub fn transfer(&self, package: &str) -> binder::Result<()> {
        self.session.r#transfer(package)
    }

    pub fn abandon(&self) -> binder::Result<()> {
        self.session.r#abandon()
    }

    pub fn seal(&self) -> binder::Result<()> {
        self.session.r#seal()
    }

    pub fn fetch_package_names(&self) -> binder::Result<Vec<String>> {
        self.session.r#fetchPackageNames()
    }

    pub fn data_loader_params(&self) -> binder::Result<Option<NativeDataLoaderParams>> {
        self.session.r#getDataLoaderParams()
    }

    pub fn add_installation_file(&self, file: &NativeInstallationFile) -> binder::Result<()> {
        self.session.r#addInstallationFile(file)
    }

    pub fn remove_installation_file(&self, location: i32, name: &str) -> binder::Result<()> {
        self.session.r#removeInstallationFile(location, name)
    }

    pub fn add_child(&self, child_session_id: i32) -> binder::Result<()> {
        self.session.r#addChildSessionId(child_session_id)
    }

    pub fn remove_child(&self, child_session_id: i32) -> binder::Result<()> {
        self.session.r#removeChildSessionId(child_session_id)
    }

    pub fn child_ids(&self) -> binder::Result<Vec<i32>> {
        self.session.r#getChildSessionIds()
    }

    pub fn is_multi_package(&self) -> binder::Result<bool> {
        self.session.r#isMultiPackage()
    }

    pub fn parent_id(&self) -> binder::Result<i32> {
        self.session.r#getParentSessionId()
    }

    pub fn is_staged(&self) -> binder::Result<bool> {
        self.session.r#isStaged()
    }

    pub fn install_flags(&self) -> binder::Result<i32> {
        self.session.r#getInstallFlags()
    }

    pub fn is_application_enabled_setting_persistent(&self) -> binder::Result<bool> {
        self.session.r#isApplicationEnabledSettingPersistent()
    }

    pub fn is_request_update_ownership(&self) -> binder::Result<bool> {
        self.session.r#isRequestUpdateOwnership()
    }

    pub fn request_preapproval(
        &self,
        details: &NativePreapprovalDetails,
        callback: &Strong<dyn INativePackageInstallerStatusCallback>,
    ) -> binder::Result<()> {
        self.session.r#requestUserPreapproval(details, callback)
    }

    pub fn get_app_metadata(&self) -> binder::Result<Option<ParcelFileDescriptor>> {
        self.session.r#getAppMetadata()
    }

    pub fn set_app_metadata(
        &self,
        source: &ParcelFileDescriptor,
        length: i64,
    ) -> binder::Result<()> {
        self.session.r#setAppMetadata(source, length)
    }

    pub fn remove_app_metadata(&self) -> binder::Result<()> {
        self.session.r#removeAppMetadata()
    }

    pub fn close(&self) -> binder::Result<()> {
        self.session.r#close()
    }
}
