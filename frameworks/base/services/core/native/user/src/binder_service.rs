// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder-facing entry point for the Native User authority.
//!
//! The final system_server retains publication of the returned Binder as `user`; this crate only
//! constructs an unpublished owner service around real injected dependencies.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_service;
#[cfg(not(native_services_image))]
extern crate native_package_installer;
#[cfg(not(native_services_image))]
extern crate native_recovery_system;
#[cfg(not(native_services_image))]
extern crate native_restrictions_state;
#[cfg(not(native_services_image))]
extern crate native_storage_process;
#[cfg(not(native_services_image))]
extern crate native_user_names;
#[cfg(not(native_services_image))]
extern crate native_user_package_device_admin_inventory;
#[cfg(not(native_services_image))]
extern crate native_user_runtime;
#[cfg(not(native_services_image))]
extern crate native_user_storage_reset_facts;

mod cross_owner_effects;
#[cfg(target_os = "android")]
mod lock_settings;
#[cfg(target_os = "android")]
pub use lock_settings::NativeUserLockSettingsBridge;
#[cfg(target_os = "android")]
mod installd_client;
mod service;
mod user_visibility_mediator;
#[cfg(target_os = "android")]
mod storage_composition;
mod wire;
#[cfg(target_os = "android")]
mod mode_local;
#[cfg(target_os = "android")]
mod local_service;

pub use cross_owner_effects::*;
#[cfg(target_os = "android")]
pub use installd_client::NativeUserInstalldClient;
pub use service::*;
#[cfg(target_os = "android")]
pub use storage_composition::*;

use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::INativeUser::{
    BnNativeUser, INativeUser,
};
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserCreateRequest::NativeUserCreateRequest as AidlUserCreateRequest;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserLifecycleRequest::NativeUserLifecycleRequest as AidlUserLifecycleRequest;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRecord::NativeUserRecord as AidlUserRecord;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRemovalRequest::NativeUserRemovalRequest as AidlUserRemovalRequest;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserSnapshot::NativeUserSnapshot as AidlUserSnapshot;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserProperties::NativeUserProperties as AidlUserProperties;
use std::sync::Arc;

/// Binder adapter retained by the unpublished composition.  It owns no duplicate state.
struct NativeUserService {
    authority: Arc<NativeUserAuthority>,
}

#[cfg(target_os = "android")]
struct UserControllerUserInfo(std::sync::Weak<NativeUserAuthority>);
#[cfg(target_os = "android")]
impl crate::native_activity_manager_runtime::user_controller::UserControllerUserInfoSource for UserControllerUserInfo {
    fn user_info_is_demo(&self, user_id: i32)
        -> Result<Option<bool>,native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::{native_handler_runtime::CallbackFailure,native_binder_death::failure};
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"UserController lost its original UserManagerService source")))?;
        let transaction = BinderTransactionContext::capture();
        // Same public UserManagerService body, including authorization, partial
        // filtering and owner/guest name Resources callbacks. No Internal map substitute.
        owner.user_info(NativeUserService::caller(&transaction),user_id)
            .map(|user|user.map(|user|user.is_demo()))
            .map_err(|error|failure::status_to_callback_failure(service_status(error)))
    }
}
#[cfg(target_os = "android")]
impl NativeUserAuthority {
    /// Same allocating User owner supplied to the original AMS Injector. The
    /// facet keeps an inward edge so User lifecycle callbacks cannot create a ring.
    pub fn user_controller_user_info_source(self: &Arc<Self>)
        -> Arc<dyn crate::native_activity_manager_runtime::user_controller::UserControllerUserInfoSource> {
        Arc::new(UserControllerUserInfo(Arc::downgrade(self)))
    }
}

impl NativeUserService {
    fn caller(transaction: &BinderTransactionContext) -> UserCaller {
        UserCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        }
    }
}

/// The single production composition result.  The Binder is created but not registered, and both
/// local handles point at the exact registry consumed from [`PreparedUserRegistry`].
#[must_use = "the host must publish the Binder and complete the User publication phase"]
pub struct UnpublishedNativeUserService {
    binder: Strong<dyn INativeUser>,
    authority: Arc<NativeUserAuthority>,
    snapshot_authority: crate::native_user_client::UserSnapshotAuthority,
}

impl UnpublishedNativeUserService {
    /// Binder for the host to register under [`USER_SERVICE_NAME`].  Merely cloning this handle
    /// does not advance User's publication phase.
    pub fn binder(&self) -> Strong<dyn INativeUser> {
        self.binder.clone()
    }

    /// Mutable owner entry point used for ordered boot phases and named late attachments.
    pub fn authority(&self) -> Arc<NativeUserAuthority> {
        Arc::clone(&self.authority)
    }

    /// Read-only local-service projection over the same registry, never a copied authority.
    pub fn snapshot_authority(&self) -> crate::native_user_client::UserSnapshotAuthority {
        self.snapshot_authority.clone()
    }

    /// Returns User's live CrossProfileApps profile-topology projection.
    ///
    /// This is an owner-local handle, not a second Binder or a profile snapshot.  Integration
    /// adapts it to CrossProfileApps' User trait after the host has completed User Binder
    /// publication; each call remains fail-closed until that existing gate is crossed.
    pub fn cross_profile_apps_user_projection(&self) -> NativeUserCrossProfileAppsProjection {
        self.authority.cross_profile_apps_projection()
    }

    /// Returns User's live, zero-state projection for PermissionPolicyService.
    ///
    /// Lead adapts this concrete handle to PermissionPolicy's two-method consumer trait. The
    /// adapter must not retain returned user IDs or infer running/unlocked state.
    pub fn permission_policy_user_projection(&self) -> NativeUserPermissionPolicyProjection {
        self.authority.permission_policy_projection()
    }

    /// Returns UserManager/UserManagerInternal's live SettingsProvider dependency projection.
    ///
    /// Integration installs this exact owner-local handle into the Settings image V2 callback
    /// table.  `handle_incoming_user` and `current_user_id` remain separate AMS/UserController
    /// callbacks and are intentionally absent from this User projection.
    pub fn settings_provider_user_projection(&self) -> NativeUserSettingsProviderProjection {
        self.authority.settings_provider_projection()
    }

    /// Returns UserManagerInternal's volatile device/profile-owner flag endpoint used by DPMS's
    /// `Owners` fanout.  The endpoint retains this exact User authority and no copied registry.
    pub fn device_policy_mirror(&self) -> NativeUserDevicePolicyMirror {
        self.authority.device_policy_mirror()
    }

    /// Returns the PID-aware User authorization source consumed by PackageInstaller.
    ///
    /// The projection retains this service's sole User authority and reads each restriction at
    /// the operation boundary. PackageInstaller supplies the original Binder UID/PID captured
    /// before its clean-identity scope.
    pub fn package_installer_user_environment(&self) -> NativeUserPackageInstallerEnvironment {
        self.authority.package_installer_environment()
    }

    /// Narrow late source paired with [`Self::snapshot_authority`] for AMS's pre-PMS
    /// UserController.  The returned capability writes only UserManagerInternal's running-state
    /// mirror.  Passing both handles to ActivityManager's existing
    /// `attach_user_owner_sources` performs its write-once registration and system-user BOOTING
    /// replay; it must happen before any UserController operation that requires User facts.
    pub fn activity_manager_lifecycle_source(
        &self,
    ) -> Arc<dyn crate::native_activity_manager_runtime::user_controller::UserControllerStateSink> {
        self.authority.clone()
    }

    /// User's live reset/lifecycle projection for the Storage composition edge.
    ///
    /// The host must attach this one source at its existing User/Storage integration boundary;
    /// it must not copy the returned roster or synthesize vold-started state from User records.
    /// User queries have no activity-manager-ready gate. Storage separately gates actual reset
    /// on boot completion and daemon connection, as in API 34.
    pub fn storage_reset_facts_source(
        &self,
    ) -> Arc<dyn crate::native_user_storage_reset_facts::UserStorageResetFactsSource> {
        self.authority.storage_reset_facts_source()
    }

    /// Called only after the host successfully registered [`Self::binder`] as `user`.
    pub fn publication_complete(&self) -> Result<(), UserServiceError> {
        self.authority.publication_complete()
    }
}

/// Consumes one recovered registry and constructs the only production User authority/Binder pair.
/// The required host order is:
///
/// 1. use `PreparedUserRegistry::snapshot_authority` for early Package/Permission consumers;
/// 2. call this function once, preserving that registry;
/// 3. attach this result's snapshot and lifecycle source to the already-created AMS
///    UserController exactly once;
/// 4. register the returned Binder, then call `publication_complete`;
/// 5. attach each later owner exactly once before its first use;
/// 6. call `system_ready`, then `activity_manager_ready` at the matching AOSP phases.
pub fn compose_native_user(
    inputs: UserAuthorityInputs,
) -> Result<UnpublishedNativeUserService, UserServiceError> {
    let authority = NativeUserAuthority::open(inputs)?;
    let snapshot_authority = authority.snapshot_authority();
    let service = NativeUserService {
        authority: Arc::clone(&authority),
    };
    let binder = BnNativeUser::new_binder(service, BinderFeatures::default());
    #[cfg(target_os = "android")]
    assert!(mode_local::attach(&binder.as_binder(), &authority), "new UMS Binder must be local");
    Ok(UnpublishedNativeUserService {
        binder,
        authority,
        snapshot_authority,
    })
}

impl Interface for NativeUserService {}

impl INativeUser for NativeUserService {
    fn r#isDemoUser(&self, user_id: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.is_demo_user(Self::caller(&transaction), user_id).map_err(service_status)
    }
    fn r#getMainUserId(&self) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        self.authority.main_user_id(Self::caller(&transaction)).map_err(service_status)
    }
    fn r#getUserStartRealtime(&self) -> binder::Result<i64> {
        let transaction = BinderTransactionContext::capture();
        self.authority.user_start_realtime(Self::caller(&transaction)).map_err(service_status)
    }
    fn r#getUserUnlockRealtime(&self) -> binder::Result<i64> {
        let transaction = BinderTransactionContext::capture();
        self.authority.user_unlock_realtime(Self::caller(&transaction)).map_err(service_status)
    }
    fn r#isHeadlessSystemUserMode(&self) -> binder::Result<bool> {
        headless_mode(&self.authority)
    }
    fn r#getUserSerialNumber(&self, user_id: i32) -> binder::Result<i32> {
        Ok(self.authority.user_serial_number(user_id))
    }
    fn r#getUserHandle(&self, serial_number: i32) -> binder::Result<i32> {
        Ok(self.authority.user_handle_for_serial(serial_number))
    }
    fn r#isRestricted(&self, user_id: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.is_restricted(Self::caller(&transaction), user_id).map_err(service_status)
    }
    fn r#getUsers(&self) -> binder::Result<Vec<AidlUserRecord>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.users(Self::caller(&transaction))
            .map(|users| users.iter().map(wire::record_to_aidl).collect())
            .map_err(service_status)
    }
    fn r#getAliveUserIds(&self) -> binder::Result<Vec<i32>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.app_hibernation_projection()
            .get_alive_users(Self::caller(&transaction))
            .map_err(service_status)
    }
    fn r#getAliveUsers(&self) -> binder::Result<Vec<AidlUserRecord>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.alive_users(Self::caller(&transaction))
            .map(|users| users.iter().map(wire::record_to_aidl).collect())
            .map_err(service_status)
    }
    fn r#isUserUnlockingOrUnlocked(&self, user_id: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.app_hibernation_projection()
            .is_user_unlocking_or_unlocked(Self::caller(&transaction), user_id)
            .map_err(service_status)
    }
    fn r#isUserUnlocked(&self, user_id: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.app_hibernation_projection()
            .is_user_unlocked(Self::caller(&transaction), user_id)
            .map_err(service_status)
    }
    fn r#isQuietModeEnabled(&self, user_id: i32) -> binder::Result<bool> {
        self.authority.is_quiet_mode_enabled(user_id).map_err(service_status)
    }
    fn r#getProfileType(&self, user_id: i32) -> binder::Result<Option<String>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.profile_type(Self::caller(&transaction), user_id).map_err(service_status)
    }
    fn r#hasBadge(&self, user_id: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.has_badge(Self::caller(&transaction), user_id).map_err(service_status)
    }
    fn r#getUserBadgeLabelResId(&self, user_id: i32) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        self.authority.user_badge_label_resource_id(Self::caller(&transaction), user_id)
            .map_err(service_status)
    }
    fn r#getProfileParent(&self, user_id: i32) -> binder::Result<Option<AidlUserRecord>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.public_profile_parent(Self::caller(&transaction), user_id)
            .map(|user| user.as_ref().map(wire::record_to_aidl))
            .map_err(service_status)
    }
    fn r#getUserPropertiesCopy(&self, user_id: i32) -> binder::Result<AidlUserProperties> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .user_properties_copy(Self::caller(&transaction), user_id)
            .map(|(media, contacts, credential)| AidlUserProperties {
                mediaSharedWithParent: media, hasUseParentsContacts: contacts.is_some(),
                useParentsContacts: contacts.unwrap_or(false),
                credentialShareableWithParent: credential,
            })
            .map_err(service_status)
    }
    fn r#hasUserRestriction(&self, restriction_key: &str, user_id: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .has_user_restriction_for_user(Self::caller(&transaction), restriction_key, user_id)
            .map_err(service_status)
    }
    fn r#getUserHandles(&self, exclude_dying: bool) -> binder::Result<Vec<i32>> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .user_handles(Self::caller(&transaction), exclude_dying)
            .map_err(service_status)
    }
    fn r#getProfiles(
        &self,
        user_id: i32,
        enabled_only: bool,
    ) -> binder::Result<Vec<AidlUserRecord>> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .profiles(Self::caller(&transaction), user_id, enabled_only)
            .map(|users| users.iter().map(wire::record_to_aidl).collect())
            .map_err(service_status)
    }
    fn r#getProfileIds(&self, user_id: i32, enabled_only: bool) -> binder::Result<Vec<i32>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.profile_ids_for_caller(Self::caller(&transaction), user_id, enabled_only)
            .map_err(service_status)
    }
    fn r#findUser(&self, user_id: i32) -> binder::Result<Option<AidlUserRecord>> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .user_info(Self::caller(&transaction), user_id)
            .map(|user| user.as_ref().map(wire::record_to_aidl))
            .map_err(service_status)
    }

    fn r#getUserSnapshot(&self) -> binder::Result<AidlUserSnapshot> {
        let transaction = BinderTransactionContext::capture();
        self.authority
            .user_snapshot(Self::caller(&transaction))
            .map(|users| AidlUserSnapshot {
                users: users.iter().map(wire::record_to_aidl).collect(),
            })
            .map_err(service_status)
    }

    fn r#createUser(&self, request: &AidlUserCreateRequest) -> binder::Result<AidlUserRecord> {
        let transaction = BinderTransactionContext::capture();
        let request = wire::create_request_from_aidl(request).map_err(illegal_argument)?;
        self.authority
            .create_user(Self::caller(&transaction), request)
            .map(|record| wire::record_to_aidl(&record))
            .map_err(service_status)
    }

    fn r#removeUser(&self, request: &AidlUserRemovalRequest) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let request = wire::removal_request_from_aidl(request).map_err(illegal_argument)?;
        self.authority
            .remove_user(Self::caller(&transaction), request)
            .map_err(service_status)
    }

    fn r#dispatchUserLifecycle(&self, request: &AidlUserLifecycleRequest) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let request = wire::lifecycle_request_from_aidl(request).map_err(illegal_argument)?;
        match request.stage {
            USER_LIFECYCLE_BEFORE_START => self
                .authority
                .on_before_start_user_for_binder(caller, request.user_id),
            USER_LIFECYCLE_BEFORE_UNLOCK => self
                .authority
                .on_before_unlock_user_for_binder(caller, request.user_id),
            stage => Err(UserServiceError::InvalidArgument(format!(
                "unknown Native User lifecycle stage {stage}"
            ))),
        }
        .map_err(service_status)
    }
}

fn headless_mode(authority: &NativeUserAuthority) -> binder::Result<bool> {
    authority.headless_system_user_mode().ok_or_else(|| Status::new_exception_str(
        ExceptionCode::NULL_POINTER, Some("UserManager system user data is null")))
}

pub(crate) fn service_status(error: UserServiceError) -> Status {
    match error {
        UserServiceError::Security(message) => security(message),
        UserServiceError::InvalidArgument(message) => illegal_argument(message),
        UserServiceError::Operation { code, message } => {
            Status::new_service_specific_error_str(code, Some(message))
        }
        UserServiceError::Dependency(message)
        | UserServiceError::NotReady(message)
        | UserServiceError::State(message) => illegal_state(message),
        UserServiceError::ProductConfig(_) => unreachable!(
            "UserTypeFactory resource failures escape construction before IUserManager publication"),
        #[cfg(target_os = "android")]
        UserServiceError::Original { original, code, message } =>
            native_framework::native_binder_death::failure::callback_failure_with_status(original,
                Status::new_exception_str(code, Some(message))),
        #[cfg(target_os = "android")]
        UserServiceError::PackageAppData(original) | UserServiceError::NameResource(original) =>
            native_framework::native_binder_death::failure::callback_failure_to_status(original),
    }
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
