// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder-facing implementation of the owner-specific native DevicePolicy authority.
//!
//! Each transaction captures UID/PID, validates authority under that original identity, commits
//! DevicePolicy persistence, and only then clears Binder identity to hand effects to their real
//! owners.  Callback death removes only the dead endpoint; it never mutates DevicePolicy state.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_intent;

#[cfg(not(native_services_image))]
extern crate self as native_device_policy_service;
#[cfg(not(native_services_image))]
extern crate native_app_binding_utils;
#[cfg(not(native_services_image))]
extern crate native_device_policy_state;
#[cfg(not(native_services_image))]
extern crate native_restrictions_state;
#[cfg(not(native_services_image))]
extern crate native_user_package_device_admin_inventory;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod account_compatibility;
mod admin_service_controller;
mod activity_manager_consumer;
mod app_ops_management;
mod cross_profile_apps;
mod profile_broadcast;
mod supervision_local;
mod wire;
mod management_resources;
mod policy_migration_bridge;
pub use policy_migration_bridge::DevicePolicyMigrationSource;
pub use crate::native_device_policy_state::DevicePolicyMigrationFailure;
pub use crate::native_device_policy_state::{DevicePolicyUserStartFailure, DevicePolicyUserStartReceiver};
#[cfg(not(native_services_image))]
pub use crate::native_device_policy_state::{DevicePolicyUserStartUser};
use policy_migration_bridge::MigrationReceiver;

pub use account_compatibility::{
    AccountScanSubmissionError,
    DevicePolicyAccount, DevicePolicyAccountCompatibilityAdapter,
    DevicePolicyAccountCompatibilityBinding,
    DevicePolicyAccountCompatibilitySource, NativeDevicePolicyAccountCompatibilityRuntime,
};
pub use admin_service_controller::DeviceAdminServiceController;
#[cfg(not(native_services_image))]
pub use activity_manager_consumer::{
    ActivityManagerDevicePolicyOwnerChangedBroadcastQueue,
    ActivityManagerDevicePolicyProfileBroadcastQueue,
    DevicePolicyOwnerChangedBroadcastDeliveryReadiness,
    DevicePolicyProfileBroadcastDeliveryReadiness,
};
pub use app_ops_management::{
    DevicePolicyAppOpsResetCrossProfileSource, DevicePolicyAppOpsResetDefaultsBinding,
    DevicePolicyAppOpsResetDefaultsSource, DevicePolicyInteractAcrossProfilesResetMode,
    NativeDevicePolicyAppOpsManagementAdapter,
};
pub use cross_profile_apps::NativeDevicePolicyCrossProfileAppsProjection;
pub use profile_broadcast::{DevicePolicyProfileBroadcastDependencies};
#[cfg(not(native_services_image))]
pub use profile_broadcast::{
    DevicePolicyProfileBroadcastCrossProfileSource,
    DevicePolicyProfileBroadcastPackageSource,
    DevicePolicyProfileBroadcastPermissionSource,
    DevicePolicyProfileBroadcastQueue,
    DevicePolicyProfileBroadcastRoleSource,
    PERMISSION_MODIFY_QUIET_MODE,
};
pub use supervision_local::{DevicePolicyConstantsState, DevicePolicySupervisionLocal};

use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status,
    Strong,
};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_handler_runtime::{Handler, HandlerError, HandlerExecutor};
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::INativeDevicePolicy::{
    BnNativeDevicePolicy, INativeDevicePolicy,
};
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::INativeDevicePolicyCallback::INativeDevicePolicyCallback;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyBundle::NativeDevicePolicyBundle as AidlBundle;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyAdminProperties::NativeDevicePolicyAdminProperties as AidlAdminProperties;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyComponent::NativeDevicePolicyComponent as AidlComponent;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyEngineRequest::NativeDevicePolicyEngineRequest as AidlEngineRequest;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyLifecycle::NativeDevicePolicyLifecycle as AidlLifecycle;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyOwner::NativeDevicePolicyOwner as AidlOwner;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyOwnerProperties::NativeDevicePolicyOwnerProperties as AidlOwnerProperties;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyPersistableBundle::NativeDevicePolicyPersistableBundle as AidlPersistableBundle;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyProperty::NativeDevicePolicyProperty as AidlProperty;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyPropertyValue::NativeDevicePolicyPropertyValue as AidlPropertyValue;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyUserProperties::NativeDevicePolicyUserProperties as AidlUserProperties;
use crate::native_device_policy_state::{
    DevicePolicyAdminLifecycleConsumer,
    DevicePolicyActivityManagerOwnerConsumer, DevicePolicyAppOpsOwnerConsumer,
    DevicePolicyActivityTaskManagerOwnerConsumer, DevicePolicyAuthority, DevicePolicyCacheConsumer,
    DevicePolicyBundle, DevicePolicyCaller, DevicePolicyEffect, DevicePolicyEnginePolicyConsumer,
    DevicePolicyBootAdminData, DevicePolicyError, DevicePolicyIdentity,
    DevicePolicyLoggingPolicyConsumer,
    DevicePolicyNetworkingPolicyConsumer, DevicePolicyPackageAndUserPolicyConsumer,
    DevicePolicyOwnerChangedBroadcastConsumer, DevicePolicyPackageDeletePreflightSource,
    DevicePolicyPackageOwnerConsumer,
    DevicePolicyPermissionPolicyConsumer,
    DevicePolicyPolicyUpdateConsumer,
    DevicePolicyProvisioningPolicyConsumer, DevicePolicyRoles, DevicePolicySecurityPolicyConsumer,
    DevicePolicyStatusBarPolicyConsumer, DevicePolicyStore, DevicePolicyTransaction,
    DevicePolicyUserOwnerConsumer, DevicePolicyUserPolicyConsumer, DevicePolicyUsers,
    DevicePolicyValue, UserRestrictionRequest,
};
use native_intent::ComponentName;
use crate::native_package_service::{
    uninstall_activity_manager_consumer::PackageInternalRemovalDevicePolicySource,
};
use crate::native_restrictions_state::{
    ApplicationRestrictionValue, ApplicationRestrictions, RestrictionsCaller,
    RestrictionsDevicePolicyInternalSource, RestrictionsDevicePolicyManagerSource, RestrictionsError,
};
use crate::native_role_service::NativeDevicePolicyManagementRoleProjection;
use crate::native_user_package_device_admin_inventory::UserPackageDeviceAdminInventory;
use profile_broadcast::DevicePolicyProfileBroadcastDispatcher;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct CallbackRegistration {
    callback: Strong<dyn INativeDevicePolicyCallback>,
    binder: SpIBinder,
    death: Option<DeathRecipient>,
}

/// A death can be delivered immediately after a successful `linkToDeath`, before the registering
/// Binder thread has inserted its endpoint.  Keep that one-bit handoff owner-local so a dead
/// callback is never retained forever (or registered twice) by the policy-update registry.
struct CallbackRegistry {
    callbacks: BTreeMap<u64, CallbackRegistration>,
    /// IDs between the pre-link registration marker and their final insertion.  A death for an
    /// absent non-pending ID is an old/unlinked recipient and must not leave a stale tombstone.
    pending_registrations: BTreeSet<u64>,
    deaths_before_registration: BTreeSet<u64>,
}

struct ServiceInner {
    authority: Arc<DevicePolicyAuthority>,
    user_starting_receiver: Mutex<Option<Arc<dyn DevicePolicyUserStartReceiver>>>,
    resources: management_resources::ManagementResourcesProvider,
    has_device_admin_feature: bool,
    user_policy: Arc<dyn DevicePolicyUserPolicyConsumer>,
    permission_policy: Arc<dyn DevicePolicyPermissionPolicyConsumer>,
    roles: Arc<dyn DevicePolicyRoles>,
    security_policy: DevicePolicySecurityPolicyBinding,
    logging_policy: DevicePolicyLoggingPolicyBinding,
    backup_policy: DevicePolicyBackupServiceBinding,
    networking_policy: Mutex<Option<Arc<dyn DevicePolicyNetworkingPolicyConsumer>>>,
    package_and_user_policy: Arc<dyn DevicePolicyPackageAndUserPolicyConsumer>,
    provisioning_policy: Arc<dyn DevicePolicyProvisioningPolicyConsumer>,
    status_bar_policy: Mutex<Option<Arc<dyn DevicePolicyStatusBarPolicyConsumer>>>,
    engine_policy: Arc<dyn DevicePolicyEnginePolicyConsumer>,
    admin_lifecycle: Arc<dyn DevicePolicyAdminLifecycleConsumer>,
    policy_update: Arc<dyn DevicePolicyPolicyUpdateConsumer>,
    cache: Arc<dyn DevicePolicyCacheConsumer>,
    package_owner: Arc<dyn DevicePolicyPackageOwnerConsumer>,
    user_owner: Arc<dyn DevicePolicyUserOwnerConsumer>,
    activity_manager_owner: Arc<dyn DevicePolicyActivityManagerOwnerConsumer>,
    activity_task_manager_owner: DevicePolicyActivityTaskManagerOwnerBinding,
    owner_changed_broadcasts: Arc<dyn DevicePolicyOwnerChangedBroadcastConsumer>,
    app_ops_owner: Mutex<Option<Arc<dyn DevicePolicyAppOpsOwnerConsumer>>>,
    app_ops_ready: AtomicBool,
    owner_dispatch: Mutex<()>,
    callbacks: Mutex<CallbackRegistry>,
    next_callback_id: AtomicU64,
    publication: Arc<Mutex<ProductionState>>,
}

impl ServiceInner {
    fn callbacks(&self) -> MutexGuard<'_, CallbackRegistry> {
        self.callbacks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn app_ops_owner(&self) -> binder::Result<Option<Arc<dyn DevicePolicyAppOpsOwnerConsumer>>> {
        self.app_ops_owner
            .lock()
            .map(|owner| owner.clone())
            .map_err(|_| illegal_state("DevicePolicy AppOps late attachment is poisoned"))
    }

    fn networking_policy(&self) -> binder::Result<Arc<dyn DevicePolicyNetworkingPolicyConsumer>> {
        self.networking_policy
            .lock()
            .map_err(|_| illegal_state("DevicePolicy networking late attachment is poisoned"))?
            .clone()
            .ok_or_else(|| {
                illegal_state("DevicePolicy networking owner is not attached for this call")
            })
    }

    fn status_bar_policy(&self) -> binder::Result<Arc<dyn DevicePolicyStatusBarPolicyConsumer>> {
        self.status_bar_policy
            .lock()
            .map_err(|_| illegal_state("DevicePolicy StatusBar late attachment is poisoned"))?
            .clone()
            .ok_or_else(|| {
                illegal_state("DevicePolicy StatusBar owner is not attached for this call")
            })
    }

    fn register_callback(
        self: &Arc<Self>,
        callback: &Strong<dyn INativeDevicePolicyCallback>,
    ) -> binder::Result<()> {
        let id = self.next_callback_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = callback.as_binder();
        let death = if binder.is_remote() {
            // Mark the small interval before linkToDeath: Binder may invoke the recipient before
            // this transaction can insert the callback into the visible registry.
            self.callbacks().pending_registrations.insert(id);
            let weak = Arc::downgrade(self);
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.on_callback_death(id);
                }
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                let mut callbacks = self.callbacks();
                callbacks.pending_registrations.remove(&id);
                callbacks.deaths_before_registration.remove(&id);
                return Err(illegal_state(format!(
                    "DevicePolicy callback linkToDeath: {error:?}"
                )));
            }
            Some(recipient)
        } else {
            None
        };
        let mut callbacks = self.callbacks();
        // `RemoteCallbackList` has one endpoint per Binder.  The native host may replay a
        // registration after reconnecting, but that must not produce duplicate callbacks or an
        // extra death recipient.
        if callbacks
            .callbacks
            .values()
            .any(|registration| registration.binder == binder)
        {
            callbacks.pending_registrations.remove(&id);
            callbacks.deaths_before_registration.remove(&id);
            drop(callbacks);
            if let Some(mut death) = death {
                let _ = binder.unlink_to_death(&mut death);
            }
            return Ok(());
        }
        if callbacks.deaths_before_registration.remove(&id) {
            callbacks.pending_registrations.remove(&id);
            drop(callbacks);
            if let Some(mut death) = death {
                let _ = binder.unlink_to_death(&mut death);
            }
            return Ok(());
        }
        callbacks.pending_registrations.remove(&id);
        callbacks.callbacks.insert(
            id,
            CallbackRegistration {
                callback: callback.clone(),
                binder,
                death,
            },
        );
        Ok(())
    }

    fn unregister_callback(&self, callback: &Strong<dyn INativeDevicePolicyCallback>) {
        let binder = callback.as_binder();
        let ids = self
            .callbacks()
            .callbacks
            .iter()
            .filter_map(|(id, registration)| (registration.binder == binder).then_some(*id))
            .collect::<Vec<_>>();
        for id in ids {
            self.remove_callback(id);
        }
    }

    fn remove_callback(&self, id: u64) {
        let registration = {
            let mut callbacks = self.callbacks();
            callbacks.pending_registrations.remove(&id);
            callbacks.deaths_before_registration.remove(&id);
            callbacks.callbacks.remove(&id)
        };
        if let Some(mut registration) = registration {
            if let Some(mut death) = registration.death.take() {
                let _ = registration.binder.unlink_to_death(&mut death);
            }
        }
    }

    fn on_callback_death(&self, id: u64) {
        let registration = {
            let mut callbacks = self.callbacks();
            match callbacks.callbacks.remove(&id) {
                Some(registration) => Some(registration),
                None => {
                    // Only linkToDeath's in-flight registration interval may be recorded.  A
                    // callback after explicit unregister is expected and has no retained state.
                    if callbacks.pending_registrations.contains(&id) {
                        callbacks.deaths_before_registration.insert(id);
                    }
                    None
                }
            }
        };
        if let Some(mut registration) = registration {
            if let Some(mut death) = registration.death.take() {
                let _ = registration.binder.unlink_to_death(&mut death);
            }
        }
    }

    fn dispatch_effects(&self, effects: &[DevicePolicyEffect]) -> binder::Result<()> {
        // The authority returned its effects only after XML commit.  The scoped guard restores the
        // caller's work-source/identity before the Binder method returns.
        let _identity = BinderCallingIdentity::clear();
        for effect in effects {
            match effect {
                DevicePolicyEffect::OwnerMirrors(owners) => {
                    let _owner_dispatch = self
                        .owner_dispatch
                        .lock()
                        .map_err(|_| illegal_state("DevicePolicy owner fanout lock is poisoned"))?;
                    self.user_owner
                        .set_device_and_profile_owner_users(owners)
                        .map_err(authority_status)?;
                    self.cache
                        .invalidate_all_device_policy_caches()
                        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
                    self.package_owner
                        .set_device_and_profile_owner_packages(owners)
                        .map_err(authority_status)?;
                    self.activity_manager_owner
                        .set_device_and_profile_owner_uids(owners)
                        .map_err(authority_status)?;
                    if self.app_ops_ready.load(Ordering::Acquire) {
                        if let Some(app_ops_owner) = self.app_ops_owner()? {
                            app_ops_owner
                                .set_device_and_profile_owners(owners)
                                .map_err(authority_status)?;
                        }
                    }
                    self.activity_task_manager_owner
                        .set_device_and_profile_owner_uids(owners)
                        .map_err(authority_status)?;
                }
                DevicePolicyEffect::UserRestrictions {
                    user_id,
                    restrictions,
                } => self
                    .user_policy
                    .update_user_restrictions(*user_id, restrictions)
                    .map_err(authority_status)?,
                DevicePolicyEffect::ApplicationRestrictions {
                    user_id,
                    package_name,
                    restrictions,
                } => self
                    .user_policy
                    .update_application_restrictions(*user_id, package_name, restrictions.as_ref())
                    .map_err(authority_status)?,
                DevicePolicyEffect::ClearApplicationRestrictions { user_id } => self
                    .user_policy
                    .clear_application_restrictions(*user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::PasswordAndKeyguard(change) => self
                    .security_policy
                    .apply_password_and_keyguard(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::CertificateState(change) => self
                    .security_policy
                    .apply_certificate_state(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::PermissionState(change) => self
                    .permission_policy
                    .apply_permission_state(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::Logging(change) => self
                    .logging_policy
                    .apply_logging(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::Networking(change) => self
                    .networking_policy()?
                    .apply_networking(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::PackageAndUser(change) => self
                    .package_and_user_policy
                    .apply_package_and_user(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::NewPackageInstalled {
                    user_id,
                    package_name,
                } => self
                    .package_and_user_policy
                    .on_new_package_installed(*user_id, package_name)
                    .map_err(authority_status)?,
                DevicePolicyEffect::ProfileOwnerOrganizationOwned {
                    profile_user_id,
                    parent_user_id,
                    enabled,
                } => self
                    .user_policy
                    .set_profile_owner_organization_restrictions(
                        *profile_user_id,
                        *parent_user_id,
                        *enabled,
                    )
                    .map_err(authority_status)?,
                DevicePolicyEffect::Provisioning(change) => self
                    .provisioning_policy
                    .apply_provisioning(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::UserUnlocked { user_id } => self
                    .provisioning_policy
                    .on_user_unlocked(*user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::StatusBar(change) => self
                    .status_bar_policy()?
                    .apply_status_bar(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::Organization(change) => self
                    .provisioning_policy
                    .apply_organization(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::OwnerRecords(change) => self
                    .provisioning_policy
                    .apply_owner_records(change)
                    .map_err(authority_status)?,
                DevicePolicyEffect::EnginePolicy(policy) => self
                    .engine_policy
                    .enforce_engine_policy(policy)
                    .map_err(user_start_status)?,
                DevicePolicyEffect::AdminCommand {
                    command,
                    admin,
                    user_id,
                    transfer_target,
                    transfer_extras,
                } => self
                    .admin_lifecycle
                    .dispatch_admin_command(
                        command.clone(),
                        admin,
                        *user_id,
                        transfer_target.as_ref(),
                        transfer_extras.as_ref(),
                    )
                    .map_err(authority_status)?,
                DevicePolicyEffect::AdminService {
                    change,
                    target,
                    user_id,
                } => self
                    .admin_lifecycle
                    .change_device_admin_service(change.clone(), target, *user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::OwnerChangedBroadcast { kind, user_id } => self
                    .owner_changed_broadcasts
                    .dispatch_owner_changed(kind.clone(), *user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::FinalizeOwnershipTransfer { user_id } => self
                    .authority
                    .finalize_ownership_transfer(*user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::BackupServiceActive { user_id, active } => self
                    .backup_policy
                    .set_backup_service_active(*user_id, *active)
                    .map_err(authority_status)?,
                DevicePolicyEffect::RemoveRoleHolder {
                    role_name,
                    package_name,
                    user_id,
                } => self
                    .roles
                    .remove_role_holder(role_name, package_name, *user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::FinancingStateChanged {
                    package_name,
                    user_id,
                } => self
                    .admin_lifecycle
                    .dispatch_financing_state_changed(package_name, *user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::ClearPermissionPolicyFixedFlags { user_id } => self
                    .permission_policy
                    .clear_permission_policy_fixed_flags(*user_id)
                    .map_err(authority_status)?,
                DevicePolicyEffect::PolicyUpdate(update) => {
                    self.policy_update
                        .publish_policy_update(update)
                        .map_err(authority_status)?;
                    self.publish_callback(update);
                }
                DevicePolicyEffect::InvalidateCaches { user_id } => self
                    .cache
                    .invalidate_device_policy_caches(*user_id)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?,
                DevicePolicyEffect::InvalidateAllCaches => self.cache
                    .invalidate_all_device_policy_caches()
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?,
            }
        }
        Ok(())
    }

    fn publish_callback(&self, update: &crate::native_device_policy_state::DevicePolicyUpdate) {
        let callbacks = self
            .callbacks()
            .callbacks
            .iter()
            .map(|(id, registration)| (*id, registration.callback.clone()))
            .collect::<Vec<_>>();
        let parcel = wire::update_to_aidl(update);
        for (id, callback) in callbacks {
            if callback.r#onPolicyUpdate(&parcel).is_err() {
                self.remove_callback(id);
            }
        }
    }
}

/// The native system-server host creates this service after it has supplied the exact
/// constructor-time Package, User, Role, ActivityManager/TaskManager, and D03 registered-receiver
/// adapters. Publication under `Context.DEVICE_POLICY_SERVICE` remains a host-only wiring step.
#[derive(Clone)]
struct NativeDevicePolicyService {
    inner: Arc<ServiceInner>,
}

struct NativeDevicePolicyOwnerConsumers {
    package: Arc<dyn DevicePolicyPackageOwnerConsumer>,
    user: Arc<dyn DevicePolicyUserOwnerConsumer>,
    activity_manager: Arc<dyn DevicePolicyActivityManagerOwnerConsumer>,
    activity_task_manager: DevicePolicyActivityTaskManagerOwnerBinding,
    owner_changed_broadcasts: Arc<dyn DevicePolicyOwnerChangedBroadcastConsumer>,
    user_policy: Arc<dyn DevicePolicyUserPolicyConsumer>,
    permission_policy: Arc<dyn DevicePolicyPermissionPolicyConsumer>,
    roles: Arc<dyn DevicePolicyRoles>,
    security_policy: DevicePolicySecurityPolicyBinding,
    logging_policy: DevicePolicyLoggingPolicyBinding,
    backup_policy: DevicePolicyBackupServiceBinding,
    package_and_user_policy: Arc<dyn DevicePolicyPackageAndUserPolicyConsumer>,
    provisioning_policy: Arc<dyn DevicePolicyProvisioningPolicyConsumer>,
    engine_policy: Arc<dyn DevicePolicyEnginePolicyConsumer>,
    admin_lifecycle: Arc<dyn DevicePolicyAdminLifecycleConsumer>,
    policy_update: Arc<dyn DevicePolicyPolicyUpdateConsumer>,
    cache: Arc<dyn DevicePolicyCacheConsumer>,
}

impl NativeDevicePolicyService {
    fn report_password_attempt(&self, user: i32, matched: bool) -> binder::Result<()> {
        let caller = Self::caller(&BinderTransactionContext::capture());
        let receiver = self.keyguard_policy_receiver(user)?;
        let transaction = self.inner.authority.report_password_attempt(caller, user, matched,
            self.inner.has_device_admin_feature, receiver.as_ref()).map_err(user_start_status)?;
        let wipe_required = self.dispatch_transaction(transaction)?;
        if wipe_required {
            return Err(illegal_state("DevicePolicy password-attempt wipe requires its original wipe owner"));
        }
        write_keyguard_security_event(210007, &[i32::from(matched), 1]);
        Ok(())
    }

    fn report_keyguard_event(&self, user: i32, tag: u32) -> binder::Result<()> {
        self.inner.authority.authorize_keyguard_report(
            Self::caller(&BinderTransactionContext::capture()), user).map_err(authority_status)?;
        write_keyguard_security_event(tag, &[]);
        Ok(())
    }

    fn keyguard_policy_receiver(&self, user_id: i32) -> binder::Result<Arc<dyn DevicePolicyUserStartReceiver>> {
        if user_id < 0 {
            return Err(native_binder_failure_sdk::callback_failure_to_status(
                native_throwable_sdk::illegal_argument_message(Some(&"Invalid userId".to_utf16_vec()))));
        }
        // Reads use the original receiver and admission checks independently of lifecycle readiness.
        let receiver = self.inner.user_starting_receiver.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        receiver.ok_or_else(|| native_binder_failure_sdk::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::new(DevicePolicyError::Environment(
                "DevicePolicy query receiver is not attached".to_owned()))))
    }

    fn new(
        authority: Arc<DevicePolicyAuthority>,
        resources: management_resources::ManagementResourcesProvider,
        has_device_admin_feature: bool,
        owner_consumers: NativeDevicePolicyOwnerConsumers,
        publication: Arc<Mutex<ProductionState>>,
    ) -> Self {
        Self {
            inner: Arc::new(ServiceInner {
                authority,
                user_starting_receiver: Mutex::new(None),
                resources,
                has_device_admin_feature,
                user_policy: owner_consumers.user_policy,
                permission_policy: owner_consumers.permission_policy,
                roles: owner_consumers.roles,
                security_policy: owner_consumers.security_policy,
                logging_policy: owner_consumers.logging_policy,
                backup_policy: owner_consumers.backup_policy,
                networking_policy: Mutex::new(None),
                package_and_user_policy: owner_consumers.package_and_user_policy,
                provisioning_policy: owner_consumers.provisioning_policy,
                status_bar_policy: Mutex::new(None),
                engine_policy: owner_consumers.engine_policy,
                admin_lifecycle: owner_consumers.admin_lifecycle,
                policy_update: owner_consumers.policy_update,
                cache: owner_consumers.cache,
                package_owner: owner_consumers.package,
                user_owner: owner_consumers.user,
                activity_manager_owner: owner_consumers.activity_manager,
                activity_task_manager_owner: owner_consumers.activity_task_manager,
                owner_changed_broadcasts: owner_consumers.owner_changed_broadcasts,
                app_ops_owner: Mutex::new(None),
                app_ops_ready: AtomicBool::new(false),
                owner_dispatch: Mutex::new(()),
                callbacks: Mutex::new(CallbackRegistry {
                    callbacks: BTreeMap::new(),
                    pending_registrations: BTreeSet::new(),
                    deaths_before_registration: BTreeSet::new(),
                }),
                next_callback_id: AtomicU64::new(1),
                publication,
            }),
        }
    }

    fn into_binder(self) -> Strong<dyn INativeDevicePolicy> {
        BnNativeDevicePolicy::new_binder(self, BinderFeatures::default())
    }

    fn dispatch_transaction<T>(
        &self,
        transaction: DevicePolicyTransaction<T>,
    ) -> binder::Result<T> {
        self.inner.dispatch_effects(&transaction.effects)?;
        Ok(transaction.value)
    }

    fn start_user(&self, caller: DevicePolicyCaller, user: i32)
        -> Result<(), DevicePolicyUserStartFailure> {
        let receiver = self.inner.user_starting_receiver.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| DevicePolicyError::Environment(
                "DevicePolicy UserStarting receiver is not attached".to_owned()))?;
        self.inner.authority.handle_start_user_with_receiver(caller, user,
            self.inner.has_device_admin_feature, receiver.as_ref(), |effect| {
                self.inner.dispatch_effects(&[effect]).map_err(|status|
                    Box::new(native_binder_failure_sdk::status_to_callback_failure(status))
                        as DevicePolicyUserStartFailure)
            })
    }

    fn registered_user_broadcast(&self, caller: DevicePolicyCaller, user: i32, started: bool)
        -> Result<(), DevicePolicyUserStartFailure> {
        let receiver = self.inner.user_starting_receiver.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| DevicePolicyError::Environment(
                "DevicePolicy registered user receiver source is not attached".to_owned()))?;
        self.inner.authority.registered_user_broadcast(caller, user, started,
            receiver.as_ref(), |effect| {
                if matches!(effect, DevicePolicyEffect::InvalidateAllCaches) {
                    // invalidateBinderCaches has no Binder identity-clearing scope.
                    self.inner.cache.invalidate_all_device_policy_caches()
                        .map_err(|failure| Box::new(failure) as DevicePolicyUserStartFailure)
                } else {
                    self.inner.dispatch_effects(&[effect]).map_err(|status|
                        Box::new(native_binder_failure_sdk::status_to_callback_failure(status))
                            as DevicePolicyUserStartFailure)
                }
            })
    }

    fn registered_user_source(&self)
        -> Result<Arc<dyn DevicePolicyUserStartReceiver>, DevicePolicyUserStartFailure> {
        self.inner.user_starting_receiver.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| Box::new(DevicePolicyError::Environment(
                "DevicePolicy registered user receiver source is not attached".to_owned()))
                as DevicePolicyUserStartFailure)
    }

    fn registered_user_effect(&self, effect: DevicePolicyEffect)
        -> Result<(), DevicePolicyUserStartFailure> {
        if matches!(effect, DevicePolicyEffect::InvalidateAllCaches) {
            self.inner.cache.invalidate_all_device_policy_caches()
                .map_err(|failure| Box::new(failure) as DevicePolicyUserStartFailure)
        } else {
            self.inner.dispatch_effects(&[effect]).map_err(|status|
                Box::new(native_binder_failure_sdk::status_to_callback_failure(status))
                    as DevicePolicyUserStartFailure)
        }
    }

    fn registered_user_switched(&self, caller: DevicePolicyCaller)
        -> Result<(), DevicePolicyUserStartFailure> {
        let receiver = self.registered_user_source()?;
        self.inner.authority.registered_user_switched(caller, receiver.as_ref(),
            |effect| self.registered_user_effect(effect))
    }

    fn registered_time_or_date_changed(&self, caller: DevicePolicyCaller)
        -> Result<(), DevicePolicyUserStartFailure> {
        let receiver = self.registered_user_source()?;
        self.inner.authority.registered_time_or_date_changed(caller, receiver.as_ref())
    }

    fn registered_boot_completed(&self, caller: DevicePolicyCaller, user: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let receiver = self.registered_user_source().map_err(registered_callback_failure)?;
        self.inner.authority.registered_boot_completed_prefix(caller, user)
            .map_err(registered_callback_failure)?;
        let handler = receiver.password_expiration_handler();
        let service = self.clone();
        // Original mHandler.post(new Runnable { handlePasswordExpirationNotification }).
        // Only the queued Message pins this original service/source; no inward cycle is added.
        let posted = HandlerExecutor::new(&handler).execute_fallible(move || {
            service.inner.authority.registered_password_expiration_notification(
                caller, user, receiver.as_ref(), |effect| service.registered_user_effect(effect))
                .map_err(registered_callback_failure)
        });
        match posted {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original post(false) ignored
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }

    /// Original DPMS.getPermissionPolicy ignores the nullable admin argument and selects
    /// the caller's user. It reads the same cache filled by handleStartUser.
    #[allow(dead_code)] // Original Binder API has no selected Native AIDL/caller in this batch.
    pub fn get_permission_policy(&self) -> i32 {
        let user = (native_binder_process::calling_uid() / 100_000) as i32;
        self.inner.authority.policy_cache().permission_policy(user)
    }

    /// Original DPMS.canAdminGrantSensorsPermissions feature short circuit and cache read.
    #[allow(dead_code)] // Keep original API body; do not fabricate an APP caller for this cache batch.
    pub fn can_admin_grant_sensors_permissions(&self) -> bool {
        self.inner.has_device_admin_feature
            && self.inner.authority.policy_cache().can_admin_grant_sensors_permissions()
    }

    fn app_ops_system_ready(&self) -> binder::Result<()> {
        let _owner_dispatch = self
            .inner
            .owner_dispatch
            .lock()
            .map_err(|_| illegal_state("DevicePolicy owner fanout lock is poisoned"))?;
        if self.inner.app_ops_ready.load(Ordering::Acquire) {
            return Err(illegal_state(
                "DevicePolicy AppOps owner mirror was made ready more than once",
            ));
        }
        let owners = self.inner.authority.current_owner_state();
        let _identity = BinderCallingIdentity::clear();
        // `Owners.load()` pushed the early owner snapshot, but API 34
        // `Owners.systemReady()` deliberately refreshes ActivityManager before publishing the
        // AppOps owner UID map.  AMS may not have been ready during the constructor-time push,
        // so omitting this second handoff loses the real phase-480 recovery edge.
        self.inner
            .activity_manager_owner
            .set_device_and_profile_owner_uids(&owners)
            .map_err(authority_status)?;
        // API 34 performs a nullable LocalServices lookup here. An absent native AppOps local
        // service therefore skips this mirror without manufacturing a default owner map; later
        // owner changes follow the same nullable projection after Owners becomes system-ready.
        if let Some(app_ops_owner) = self.inner.app_ops_owner()? {
            app_ops_owner
                .set_device_and_profile_owners(&owners)
                .map_err(authority_status)?;
        }
        self.inner.app_ops_ready.store(true, Ordering::Release);
        Ok(())
    }

    fn caller(transaction: &BinderTransactionContext) -> DevicePolicyCaller {
        DevicePolicyCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        }
    }

    fn transaction(&self) -> binder::Result<BinderTransactionContext> {
        let state = self
            .inner
            .publication
            .lock()
            .map_err(|_| illegal_state("DevicePolicy publication gate is poisoned"))?;
        match *state {
            ProductionState::Published
            | ProductionState::LockSettingsStarting
            | ProductionState::LockSettingsReady
            | ProductionState::ActivityManagerStarting
            | ProductionState::ActivityManagerReady
            | ProductionState::BootCompleting
            | ProductionState::BootCompleted => Ok(BinderTransactionContext::capture()),
            ProductionState::Failed => Err(illegal_state("DevicePolicy composition is failed")),
            ProductionState::RecoveredUnpublished
            | ProductionState::PublicationChecking
            | ProductionState::BinderReleased => Err(illegal_state(
                "DevicePolicy Binder is not published by the system-server host",
            )),
        }
    }

    fn commit<T>(
        &self,
        transaction: Result<DevicePolicyTransaction<T>, DevicePolicyError>,
    ) -> binder::Result<T> {
        let transaction = transaction.map_err(authority_status)?;
        self.inner.dispatch_effects(&transaction.effects)?;
        Ok(transaction.value)
    }

    fn require_internal(&self, caller: DevicePolicyCaller) -> binder::Result<()> {
        self.inner
            .authority
            .enforce_internal_caller(caller)
            .map_err(authority_status)
    }
}

/// Existing DPMS Handler/Looper/executor-backed work required at the three API-34 boot phases.
/// Implementations enqueue on their original owners; DevicePolicy never creates a replacement
/// queue or thread and treats enqueue/owner failures as fatal readiness failures.
pub trait DevicePolicySystemReadyAdapter: Send + Sync {
    /// Confirms that DPMS's existing Handler/background Handler/init executor are live.
    /// Constructor receiver registration is acknowledged separately by the D03 host edge;
    /// managed-profile broadcast delivery remains a D03 dependency checked at send time.
    fn require_publication_ready(&self) -> Result<(), DevicePolicyError>;
    /// API-34 `onLockSettingsReady()` followed by `loadAdminDataAsync()`.  The latter must post
    /// to DPMS's existing init executor and resolve UsageStats/NetworkPolicy dependencies there;
    /// the adapter must return after enqueue, not after the work completes. Those phase-480
    /// owners must not be required by [`Self::require_publication_ready`].
    fn on_lock_settings_ready_before_owner_mirror(&self) -> Result<(), DevicePolicyUserStartFailure>;
    /// API-34 `applyManagedSubscriptionsPolicyIfRequired()`, which runs only after
    /// `Owners.systemReady()` has synchronously attempted the nullable AppOps owner UID mirror.
    fn on_lock_settings_ready_after_owner_mirror(&self) -> Result<(), DevicePolicyError>;
    fn on_activity_manager_ready(&self) -> Result<(), DevicePolicyMigrationFailure>;
    fn on_boot_completed(&self) -> Result<(), DevicePolicyError>;
}

/// Owner-specific late boot-phase effects reached after the public DevicePolicy Binder exists.
///
/// This is deliberately narrower than the DevicePolicy API: it carries only the three existing
/// `Lifecycle.onBootPhase` turns. Implementations remain in their original Settings, User,
/// UsageStats, NetworkPolicy, USB and recovery owners and may be attached only once before phase
/// 480. The DPMS runtime retains no replacement facts or fallback behavior.
pub trait DevicePolicyBootPhaseEffects: Send + Sync {
    fn on_lock_settings_ready_before_owner_mirror(&self) -> Result<(), DevicePolicyUserStartFailure>;
    fn on_lock_settings_ready_after_owner_mirror(&self) -> Result<(), DevicePolicyError>;
    fn on_activity_manager_ready(&self) -> Result<(), DevicePolicyMigrationFailure>;
    fn on_boot_completed(&self) -> Result<(), DevicePolicyError>;
}

/// DPMS's constructor-created main/background Handler topology with one late phase attachment.
///
/// Android publishes `device_policy` before phase 480 resolves UsageStats, NetworkPolicy and USB.
/// Keeping that attachment late avoids turning those phase-only owners into publication gates,
/// while every phase call still fails closed until its exact owner effects are present.
pub struct NativeDevicePolicySystemReadyRuntime {
    main_handler: Handler,
    background_handler: Handler,
    phase_effects: Mutex<Option<Arc<dyn DevicePolicyBootPhaseEffects>>>,
}

impl NativeDevicePolicySystemReadyRuntime {
    /// Same DPMS constructor-retained main Handler for its own posted work.
    pub fn main_handler(&self) -> Handler { self.main_handler.clone() }

    pub fn new(main_handler: Handler, background_handler: Handler) -> Result<Arc<Self>, String> {
        if !main_handler.is_current_thread() {
            return Err(
                "DevicePolicy must be constructed on the system_server main Looper".to_owned(),
            );
        }
        if main_handler.is_same_looper(&background_handler) {
            return Err(
                "DevicePolicy main and process-shared BackgroundThread Loopers were collapsed"
                    .to_owned(),
            );
        }
        Ok(Arc::new(Self {
            main_handler,
            background_handler,
            phase_effects: Mutex::new(None),
        }))
    }

    pub fn attach_boot_phase_effects(
        &self,
        effects: Arc<dyn DevicePolicyBootPhaseEffects>,
    ) -> Result<(), String> {
        let mut attached = self
            .phase_effects
            .lock()
            .map_err(|_| "DevicePolicy boot-phase attachment lock is poisoned".to_owned())?;
        if attached.is_some() {
            return Err("DevicePolicy boot-phase effects were attached more than once".to_owned());
        }
        *attached = Some(effects);
        Ok(())
    }

    fn effects(&self) -> Result<Arc<dyn DevicePolicyBootPhaseEffects>, DevicePolicyError> {
        self.phase_effects
            .lock()
            .map_err(|_| {
                DevicePolicyError::Environment(
                    "DevicePolicy boot-phase attachment lock is poisoned".to_owned(),
                )
            })?
            .clone()
            .ok_or_else(|| {
                DevicePolicyError::Environment(
                    "DevicePolicy phase 480 owner effects are not attached".to_owned(),
                )
            })
    }
}

impl DevicePolicySystemReadyAdapter for NativeDevicePolicySystemReadyRuntime {
    fn require_publication_ready(&self) -> Result<(), DevicePolicyError> {
        if !self.main_handler.is_current_thread() {
            return Err(DevicePolicyError::Environment(
                "DevicePolicy publication left the system_server main Looper".to_owned(),
            ));
        }
        if self.main_handler.is_same_looper(&self.background_handler) {
            return Err(DevicePolicyError::Environment(
                "DevicePolicy main and BackgroundThread Loopers were collapsed".to_owned(),
            ));
        }
        Ok(())
    }

    fn on_lock_settings_ready_before_owner_mirror(&self) -> Result<(), DevicePolicyUserStartFailure> {
        self.effects()?.on_lock_settings_ready_before_owner_mirror()
    }

    fn on_lock_settings_ready_after_owner_mirror(&self) -> Result<(), DevicePolicyError> {
        self.effects()?.on_lock_settings_ready_after_owner_mirror()
    }

    fn on_activity_manager_ready(&self) -> Result<(), DevicePolicyMigrationFailure> {
        self.effects()?.on_activity_manager_ready()
    }

    fn on_boot_completed(&self) -> Result<(), DevicePolicyError> {
        self.effects()?.on_boot_completed()
    }
}

/// Typed availability of DPMS's owner-local Handler/background/init-executor runtime.  Recovery
/// may run before that phase runtime is attached, but Binder publication remains fail-closed.
#[derive(Clone)]
pub enum DevicePolicySystemReadyBinding {
    Available(Arc<dyn DevicePolicySystemReadyAdapter>),
    UnavailableUntilDevicePolicyRuntime,
}

impl DevicePolicySystemReadyAdapter for DevicePolicySystemReadyBinding {
    fn require_publication_ready(&self) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(runtime) => runtime.require_publication_ready(),
            Self::UnavailableUntilDevicePolicyRuntime => Err(DevicePolicyError::Environment(
                "DevicePolicy publication requires its real Handler/background/init runtime"
                    .to_owned(),
            )),
        }
    }

    fn on_lock_settings_ready_before_owner_mirror(&self) -> Result<(), DevicePolicyUserStartFailure> {
        match self {
            Self::Available(runtime) => runtime.on_lock_settings_ready_before_owner_mirror(),
            Self::UnavailableUntilDevicePolicyRuntime => self.require_publication_ready().map_err(Into::into),
        }
    }

    fn on_lock_settings_ready_after_owner_mirror(&self) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(runtime) => runtime.on_lock_settings_ready_after_owner_mirror(),
            Self::UnavailableUntilDevicePolicyRuntime => self.require_publication_ready(),
        }
    }

    fn on_activity_manager_ready(&self) -> Result<(), DevicePolicyMigrationFailure> {
        match self {
            Self::Available(runtime) => runtime.on_activity_manager_ready(),
            Self::UnavailableUntilDevicePolicyRuntime => self.require_publication_ready().map_err(Into::into),
        }
    }

    fn on_boot_completed(&self) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(runtime) => runtime.on_boot_completed(),
            Self::UnavailableUntilDevicePolicyRuntime => self.require_publication_ready(),
        }
    }
}

/// Construction-time ATMS owner binding for `Owners.load()` and later owner changes.
///
/// API 34 pushes device/profile-owner UIDs to the real `ActivityTaskManagerInternal`; an absent
/// D04 projection is therefore not an empty UID set.  Keeping the unavailable state in the type
/// makes startup replay fail closed before the public Binder can be released.
#[derive(Clone)]
pub enum DevicePolicyActivityTaskManagerOwnerBinding {
    Available(Arc<dyn DevicePolicyActivityTaskManagerOwnerConsumer>),
    UnavailableUntilActivityTaskManager,
}

impl DevicePolicyActivityTaskManagerOwnerBinding {
    fn set_device_and_profile_owner_uids(
        &self,
        owners: &crate::native_device_policy_state::DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.set_device_and_profile_owner_uids(owners),
            Self::UnavailableUntilActivityTaskManager => Err(DevicePolicyError::Environment(
                "DevicePolicy owner UID replay requires the live ActivityTaskManagerInternal projection"
                    .to_owned(),
            )),
        }
    }
}

/// Call-scoped D05/D06 binding for password, keyguard, credential, and certificate effects.
///
/// DPMS persists its policy before handing these effects to their original owners.  The native
/// owner preserves that ordering, but it must never accept a no-op consumer while those external
/// authorities are absent.
#[derive(Clone)]
pub enum DevicePolicySecurityPolicyBinding {
    Available(Arc<dyn DevicePolicySecurityPolicyConsumer>),
    UnavailableUntilCredentialAndSecurityOwners,
}

impl DevicePolicySecurityPolicyBinding {
    fn require_available(
        &self,
    ) -> Result<&Arc<dyn DevicePolicySecurityPolicyConsumer>, DevicePolicyError> {
        match self {
            Self::Available(owner) => Ok(owner),
            Self::UnavailableUntilCredentialAndSecurityOwners => {
                Err(DevicePolicyError::Environment(
                    "DevicePolicy credential/security effect requires the live D05/D06 owner projection"
                        .to_owned(),
                ))
            }
        }
    }

    fn apply_password_and_keyguard(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        self.require_available()?
            .apply_password_and_keyguard(change)
    }

    fn apply_certificate_state(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        self.require_available()?.apply_certificate_state(change)
    }
}

/// Call-scoped D06 binding for security/network logging side effects.
#[derive(Clone)]
pub enum DevicePolicyLoggingPolicyBinding {
    Available(Arc<dyn DevicePolicyLoggingPolicyConsumer>),
    UnavailableUntilLoggingOwner,
}

impl DevicePolicyLoggingPolicyBinding {
    fn apply_logging(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.apply_logging(change),
            Self::UnavailableUntilLoggingOwner => Err(DevicePolicyError::Environment(
                "DevicePolicy logging effect requires the live D06 logging owner projection"
                    .to_owned(),
            )),
        }
    }
}

/// D05's real BackupManager owner edge used by device/profile owner transitions.
pub trait DevicePolicyBackupServiceConsumer: Send + Sync {
    fn set_backup_service_active(
        &self,
        user_id: i32,
        active: bool,
    ) -> Result<(), DevicePolicyError>;
}

/// Typed construction gate for BackupManager.  The unresolved native D05 attachment is not proof
/// of API 34's meaningful nullable `IBackupManager` lookup result; a remote failure is an
/// `IllegalStateException`, so owner creation/clear fails closed instead of retaining a no-op.
#[derive(Clone)]
pub enum DevicePolicyBackupServiceBinding {
    Available(Arc<dyn DevicePolicyBackupServiceConsumer>),
    UnavailableUntilBackupManager,
}

impl DevicePolicyBackupServiceBinding {
    fn set_backup_service_active(
        &self,
        user_id: i32,
        active: bool,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.set_backup_service_active(user_id, active),
            Self::UnavailableUntilBackupManager => Err(DevicePolicyError::Environment(
                "DevicePolicy owner transition requires the live D05 BackupManager projection"
                    .to_owned(),
            )),
        }
    }
}

/// Operation-scoped User effects. DPMS construction does not push per-user policy; the binding
/// becomes mandatory only when phase/user lifecycle or a Binder mutation emits such an effect.
#[derive(Clone)]
pub enum DevicePolicyUserPolicyBinding {
    Available(Arc<dyn DevicePolicyUserPolicyConsumer>),
    UnavailableUntilUserPolicyPath,
}

impl DevicePolicyUserPolicyConsumer for DevicePolicyUserPolicyBinding {
    fn update_user_restrictions(
        &self,
        user_id: i32,
        restrictions: &BTreeSet<String>,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.update_user_restrictions(user_id, restrictions),
            Self::UnavailableUntilUserPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy User effect requires the live User policy projection".to_owned(),
            )),
        }
    }

    fn update_application_restrictions(
        &self,
        user_id: i32,
        package_name: &str,
        restrictions: Option<&DevicePolicyBundle>,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => {
                owner.update_application_restrictions(user_id, package_name, restrictions)
            }
            Self::UnavailableUntilUserPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy application restriction requires the live User projection".to_owned(),
            )),
        }
    }

    fn clear_application_restrictions(&self, user_id: i32) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.clear_application_restrictions(user_id),
            Self::UnavailableUntilUserPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy application restriction clear requires the live User projection"
                    .to_owned(),
            )),
        }
    }

    fn set_profile_owner_organization_restrictions(
        &self,
        profile_user_id: i32,
        parent_user_id: i32,
        enabled: bool,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.set_profile_owner_organization_restrictions(
                profile_user_id,
                parent_user_id,
                enabled,
            ),
            Self::UnavailableUntilUserPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy organization restriction requires the live User projection"
                    .to_owned(),
            )),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyPermissionPolicyBinding {
    Available(Arc<dyn DevicePolicyPermissionPolicyConsumer>),
    UnavailableUntilPermissionPolicyPath,
}

impl DevicePolicyPermissionPolicyConsumer for DevicePolicyPermissionPolicyBinding {
    fn apply_permission_state(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.apply_permission_state(change),
            Self::UnavailableUntilPermissionPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy permission effect requires the live Permission projection".to_owned(),
            )),
        }
    }

    fn clear_permission_policy_fixed_flags(&self, user_id: i32) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.clear_permission_policy_fixed_flags(user_id),
            Self::UnavailableUntilPermissionPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy permission flag clear requires the live Permission projection"
                    .to_owned(),
            )),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyPackageAndUserPolicyBinding {
    Available(Arc<dyn DevicePolicyPackageAndUserPolicyConsumer>),
    UnavailableUntilPackageAndUserPolicyPath,
}

impl DevicePolicyPackageAndUserPolicyConsumer for DevicePolicyPackageAndUserPolicyBinding {
    fn apply_package_and_user(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.apply_package_and_user(change),
            Self::UnavailableUntilPackageAndUserPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy package/user effect requires the live owner projection".to_owned(),
            )),
        }
    }

    fn on_new_package_installed(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.on_new_package_installed(user_id, package_name),
            Self::UnavailableUntilPackageAndUserPolicyPath => Err(DevicePolicyError::Environment(
                "DevicePolicy new-package effect requires the live Package/User projection"
                    .to_owned(),
            )),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyProvisioningPolicyBinding {
    Available(Arc<dyn DevicePolicyProvisioningPolicyConsumer>),
    UnavailableUntilProvisioningPath,
}

impl DevicePolicyProvisioningPolicyConsumer for DevicePolicyProvisioningPolicyBinding {
    fn apply_provisioning(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.apply_provisioning(change),
            Self::UnavailableUntilProvisioningPath => Err(DevicePolicyError::Environment(
                "DevicePolicy provisioning effect requires its live owner path".to_owned(),
            )),
        }
    }

    fn apply_organization(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.apply_organization(change),
            Self::UnavailableUntilProvisioningPath => Err(DevicePolicyError::Environment(
                "DevicePolicy organization effect requires its live owner path".to_owned(),
            )),
        }
    }

    fn apply_owner_records(
        &self,
        change: &crate::native_device_policy_state::DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.apply_owner_records(change),
            Self::UnavailableUntilProvisioningPath => Err(DevicePolicyError::Environment(
                "DevicePolicy owner-record effect requires its live provisioning path".to_owned(),
            )),
        }
    }

    fn on_user_unlocked(&self, user_id: i32) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.on_user_unlocked(user_id),
            Self::UnavailableUntilProvisioningPath => Err(DevicePolicyError::Environment(
                "DevicePolicy user-unlocked effect requires its live provisioning path".to_owned(),
            )),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyEnginePolicyBinding {
    Available(Arc<dyn DevicePolicyEnginePolicyConsumer>),
    UnavailableUntilPersistedEnginePolicyPath,
}

impl DevicePolicyEnginePolicyConsumer for DevicePolicyEnginePolicyBinding {
    fn enforce_engine_policy(
        &self,
        policy: &crate::native_device_policy_state::DevicePolicyResolvedPolicy,
    ) -> Result<(), crate::native_device_policy_state::DevicePolicyEnginePolicyFailure> {
        match self {
            Self::Available(owner) => owner.enforce_engine_policy(policy),
            Self::UnavailableUntilPersistedEnginePolicyPath => Err(Box::new(DevicePolicyError::Environment(
                "DevicePolicyEngine reapply requires the live policy owner projection".to_owned(),
            ))),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyAdminLifecycleBinding {
    Available(Arc<dyn DevicePolicyAdminLifecycleConsumer>),
    UnavailableUntilAdminLifecyclePath,
}

impl DevicePolicyAdminLifecycleConsumer for DevicePolicyAdminLifecycleBinding {
    fn dispatch_admin_command(
        &self,
        command: crate::native_device_policy_state::DeviceAdminCommand,
        admin: &native_intent::ComponentName,
        user_id: i32,
        transfer_target: Option<&native_intent::ComponentName>,
        transfer_extras: Option<&crate::native_device_policy_state::DevicePolicyPersistableBundle>,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.dispatch_admin_command(
                command,
                admin,
                user_id,
                transfer_target,
                transfer_extras,
            ),
            Self::UnavailableUntilAdminLifecyclePath => Err(DevicePolicyError::Environment(
                "DevicePolicy admin command requires the live D03 delivery path".to_owned(),
            )),
        }
    }

    fn change_device_admin_service(
        &self,
        change: crate::native_device_policy_state::DeviceAdminServiceChange,
        target: &crate::native_device_policy_state::DevicePolicyAdminServiceTarget,
        user_id: i32,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.change_device_admin_service(change, target, user_id),
            Self::UnavailableUntilAdminLifecyclePath => Err(DevicePolicyError::Environment(
                "DevicePolicy admin service change requires the live D03 service path".to_owned(),
            )),
        }
    }

    fn dispatch_financing_state_changed(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.dispatch_financing_state_changed(package_name, user_id),
            Self::UnavailableUntilAdminLifecyclePath => Err(DevicePolicyError::Environment(
                "DevicePolicy financing-state broadcast requires the live D03 delivery path"
                    .to_owned(),
            )),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyPolicyUpdateBinding {
    Available(Arc<dyn DevicePolicyPolicyUpdateConsumer>),
    UnavailableUntilPolicyUpdatePath,
}

impl DevicePolicyPolicyUpdateConsumer for DevicePolicyPolicyUpdateBinding {
    fn publish_policy_update(
        &self,
        update: &crate::native_device_policy_state::DevicePolicyUpdate,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.publish_policy_update(update),
            Self::UnavailableUntilPolicyUpdatePath => Err(DevicePolicyError::Environment(
                "DevicePolicy policy-update delivery path is not attached".to_owned(),
            )),
        }
    }
}

#[derive(Clone)]
pub enum DevicePolicyCacheBinding {
    Available(Arc<dyn DevicePolicyCacheConsumer>),
}

impl DevicePolicyCacheConsumer for DevicePolicyCacheBinding {
    fn invalidate_all_device_policy_caches(&self)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let Self::Available(owner) = self;
        owner.invalidate_all_device_policy_caches()
    }

    fn invalidate_device_policy_caches(&self, user_id: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let Self::Available(owner) = self;
        owner.invalidate_device_policy_caches(user_id)
    }
}

#[derive(Clone)]
pub enum DevicePolicyOwnerChangedBroadcastBinding {
    Available(Arc<dyn DevicePolicyOwnerChangedBroadcastConsumer>),
    UnavailableUntilOwnerMutationPath,
}

impl DevicePolicyOwnerChangedBroadcastConsumer for DevicePolicyOwnerChangedBroadcastBinding {
    fn dispatch_owner_changed(
        &self,
        kind: crate::native_device_policy_state::DevicePolicyOwnerChangedKind,
        user_id: i32,
    ) -> Result<(), DevicePolicyError> {
        match self {
            Self::Available(owner) => owner.dispatch_owner_changed(kind, user_id),
            Self::UnavailableUntilOwnerMutationPath => Err(DevicePolicyError::Environment(
                "DevicePolicy owner-changed broadcast requires the live D03 delivery path"
                    .to_owned(),
            )),
        }
    }
}

/// D05-owned availability of Android's real data hierarchy.
///
/// [`DevicePolicyStore`] appends `system` and `system/users/<id>` to this path, so the production
/// value is exactly `/data`, not `/data/system`. DevicePolicy still owns the files beneath those
/// directories and their JournaledFile/AtomicFile protocol. This binding prevents an unpublished
/// host from substituting a temporary or process-local directory when the mounted storage fact is
/// not ready.
pub enum DevicePolicyAndroidDataBinding {
    Available(PathBuf),
    UnavailableUntilAndroidDataMounted,
}

impl DevicePolicyAndroidDataBinding {
    fn require_available(self) -> Result<PathBuf, String> {
        match self {
            Self::Available(path) => Ok(path),
            Self::UnavailableUntilAndroidDataMounted => {
                Err("DevicePolicy recovery requires D05's mounted Android /data root".to_owned())
            }
        }
    }
}

/// External owners needed to recover the sole DevicePolicy authority and replay API-34's
/// constructor-time effects.  Services that AOSP looks up only at phase 480 or from an individual
/// Binder call are attached separately and do not become artificial compose/publication edges.
pub struct NativeDevicePolicySystemServerDependencies {
    /// Original constructor's PackageManager FEATURE_DEVICE_ADMIN result.
    pub has_device_admin_feature: bool,
    pub android_data: DevicePolicyAndroidDataBinding,
    pub known_users: Vec<i32>,
    pub system_server_identity: DevicePolicyCaller,
    pub package_identity: Arc<dyn DevicePolicyIdentity>,
    pub users: Arc<dyn DevicePolicyUsers>,
    /// Frozen User-owned live inventory for Package's `USER_ALL` admin deletion preflight.
    pub package_device_admin_inventory: Arc<dyn UserPackageDeviceAdminInventory>,
    pub roles: Arc<dyn DevicePolicyRoles>,
    /// Frozen Role-owned live first-holder projection for the management role.
    pub device_policy_management_role: NativeDevicePolicyManagementRoleProjection,
    pub package_owner: Arc<dyn DevicePolicyPackageOwnerConsumer>,
    pub user_owner: Arc<dyn DevicePolicyUserOwnerConsumer>,
    pub activity_manager_owner: Arc<dyn DevicePolicyActivityManagerOwnerConsumer>,
    pub activity_task_manager_owner: DevicePolicyActivityTaskManagerOwnerBinding,
    /// Concrete adapter over D03's sole BroadcastQueue, not an injectable broadcast sink.
    pub owner_changed_broadcasts: DevicePolicyOwnerChangedBroadcastBinding,
    pub user_policy: DevicePolicyUserPolicyBinding,
    pub permission_policy: DevicePolicyPermissionPolicyBinding,
    pub security_policy: DevicePolicySecurityPolicyBinding,
    pub logging_policy: DevicePolicyLoggingPolicyBinding,
    pub backup_policy: DevicePolicyBackupServiceBinding,
    pub package_and_user_policy: DevicePolicyPackageAndUserPolicyBinding,
    pub provisioning_policy: DevicePolicyProvisioningPolicyBinding,
    pub engine_policy: DevicePolicyEnginePolicyBinding,
    pub admin_lifecycle: DevicePolicyAdminLifecycleBinding,
    pub policy_update: DevicePolicyPolicyUpdateBinding,
    pub cache: DevicePolicyCacheBinding,
    pub system_ready: DevicePolicySystemReadyBinding,
    /// DPMS's independent one-worker incompatible-account executor and sampled result authority.
    pub account_compatibility: DevicePolicyAccountCompatibilityBinding,
    /// DPMS's real resource/configuration source for `getDefaultCrossProfilePackages()`.
    /// Use `UnavailableUntilFrameworkResources` while D04 does not expose the two live,
    /// RRO-resolved DPMS arrays. That gate fails AppOps readiness/use closed; it is not an empty
    /// resource-list substitute.
    pub app_ops_reset_defaults: DevicePolicyAppOpsResetDefaultsBinding,
}

/// DPM-owned package-delete preflight over the two frozen owner projections.
/// It retains no User IDs or Role holders: readiness and every decision call the owners directly.
struct DevicePolicyUserSource {
    package_device_admin_inventory: Arc<dyn UserPackageDeviceAdminInventory>,
    device_policy_management_role: NativeDevicePolicyManagementRoleProjection,
}

impl DevicePolicyPackageDeletePreflightSource for DevicePolicyUserSource {
    fn user_ids_for_package_device_admin(&self) -> Result<Vec<i32>, DevicePolicyError> {
        self.package_device_admin_inventory
            .get_user_ids()
            .map_err(|error| {
                DevicePolicyError::Environment(format!(
                    "read User package device-admin inventory: {error}"
                ))
            })
    }

    fn device_policy_management_first_holder(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, DevicePolicyError> {
        self.device_policy_management_role
            .device_policy_management_first_holder(user_id)
            .map_err(|error| {
                DevicePolicyError::Environment(format!(
                    "read Role DevicePolicy management first holder for user {user_id}: {error}"
                ))
            })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProductionState {
    RecoveredUnpublished,
    PublicationChecking,
    BinderReleased,
    Published,
    LockSettingsStarting,
    LockSettingsReady,
    ActivityManagerStarting,
    ActivityManagerReady,
    BootCompleting,
    BootCompleted,
    Failed,
}

#[derive(Default)]
struct ProductionAttachments {
    package: bool,
    user: bool,
    role: bool,
    registered_broadcasts: bool,
    permission: bool,
    restrictions: bool,
    user_profile_broadcast: bool,
}

impl ProductionAttachments {
    fn complete(&self) -> bool {
        self.user && self.role && self.registered_broadcasts
    }

    fn attached(&self, attachment: ProductionAttachment) -> bool {
        match attachment {
            ProductionAttachment::Package => self.package,
            ProductionAttachment::User => self.user,
            ProductionAttachment::Role => self.role,
            ProductionAttachment::RegisteredBroadcasts => self.registered_broadcasts,
            ProductionAttachment::Permission => self.permission,
            ProductionAttachment::Restrictions => self.restrictions,
        }
    }

    fn next_required(&self) -> Option<ProductionAttachment> {
        if !self.user {
            Some(ProductionAttachment::User)
        } else if !self.role {
            Some(ProductionAttachment::Role)
        } else if !self.registered_broadcasts {
            Some(ProductionAttachment::RegisteredBroadcasts)
        } else {
            None
        }
    }

    fn mark_attached(&mut self, attachment: ProductionAttachment) {
        match attachment {
            ProductionAttachment::Package => self.package = true,
            ProductionAttachment::User => self.user = true,
            ProductionAttachment::Role => self.role = true,
            ProductionAttachment::RegisteredBroadcasts => self.registered_broadcasts = true,
            ProductionAttachment::Permission => self.permission = true,
            ProductionAttachment::Restrictions => self.restrictions = true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProductionAttachment {
    Package,
    User,
    Role,
    RegisteredBroadcasts,
    Permission,
    Restrictions,
}

impl ProductionAttachment {
    fn owner_name(self) -> &'static str {
        match self {
            Self::Package => "Package",
            Self::User => "User",
            Self::Role => "Role",
            Self::RegisteredBroadcasts => "registered BroadcastQueue receivers",
            Self::Permission => "Permission",
            Self::Restrictions => "Restrictions",
        }
    }
}

/// The one recovered DevicePolicy owner and its unpublished Binder/lifecycle edges.
#[must_use = "the host must publish device_policy and complete its ordered boot phases"]
pub struct NativeDevicePolicySystemServerComposition {
    binder: Strong<dyn INativeDevicePolicy>,
    service: NativeDevicePolicyService,
    system_server_identity: DevicePolicyCaller,
    system_ready: DevicePolicySystemReadyBinding,
    state: Arc<Mutex<ProductionState>>,
    attachments: Mutex<ProductionAttachments>,
    load_report: crate::native_device_policy_state::DevicePolicyLoadReport,
    package: NativeDevicePolicyPackageLifecycleAdapter,
    user: NativeDevicePolicyUserLifecycleAdapter,
    role: NativeDevicePolicyRoleLifecycleAdapter,
    account: NativeDevicePolicyAccountLifecycleAdapter,
    permission: NativeDevicePolicyPermissionAdapter,
    restrictions: NativeDevicePolicyRestrictionsAdapter,
    profile_broadcast: NativeDevicePolicyProfileBroadcastAdapter,
    app_ops_management: NativeDevicePolicyAppOpsManagementAdapter,
    cross_profile_apps: NativeDevicePolicyCrossProfileAppsProjection,
}

impl NativeDevicePolicySystemServerComposition {
    /// Constructor-retained sources are attached before the first phase-480/UserStarting call.
    /// This adds no new state projection and does not create a UserManager or LockPatternUtils.
    pub fn attach_user_starting_receiver(&self, receiver: Arc<dyn DevicePolicyUserStartReceiver>)
        -> Result<(), DevicePolicyUserStartFailure> {
        let mut slot = self.service.inner.user_starting_receiver.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_some() {
            return Err(DevicePolicyError::Environment(
                "DevicePolicy UserStarting receiver attached twice".to_owned()).into());
        }
        *slot = Some(receiver);
        Ok(())
    }
    /// Constructor-time resource restore, after the original receiver/user registrations and
    /// before Lifecycle.onStart publishes this same service. A featureless DPMS skips load.
    pub fn load_updated_resources(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if !self.service.inner.has_device_admin_feature { return Ok(()); }
        self.service.inner.resources.load()
    }

    /// Restores Android's real `/data/system` owner, per-user, engine, and transfer records and
    /// drains their pre-publication reapply effects before creating the only publication Binder.
    /// Any required dependency/replay failure returns an error and drops the unpublished owner.
    pub fn compose_for_system_server(
        dependencies: NativeDevicePolicySystemServerDependencies,
    ) -> Result<Self, DevicePolicyError> {
        if !dependencies
            .known_users
            .contains(&crate::native_device_policy_state::USER_SYSTEM)
        {
            return Err("DevicePolicy composition requires Android system user 0".to_owned().into());
        }
        let data_root = dependencies.android_data.require_available()?;
        let resources = management_resources::ManagementResourcesProvider::new(data_root.clone());
        let store = DevicePolicyStore::new(data_root);
        let package_delete_preflight: Arc<dyn DevicePolicyPackageDeletePreflightSource> =
            Arc::new(DevicePolicyUserSource {
                package_device_admin_inventory: dependencies.package_device_admin_inventory,
                device_policy_management_role: dependencies.device_policy_management_role,
            });
        let roles = dependencies.roles.clone();
        let authority = Arc::new(DevicePolicyAuthority::new(
            store,
            dependencies.package_identity,
            dependencies.users,
            roles.clone(),
            package_delete_preflight,
        ));
        authority
            .enforce_internal_caller(dependencies.system_server_identity)
            .map_err(|error| format!("DevicePolicy system_server identity rejected: {error}"))?;

        let state = Arc::new(Mutex::new(ProductionState::RecoveredUnpublished));
        let app_ops_management = NativeDevicePolicyAppOpsManagementAdapter::new(
            dependencies.app_ops_reset_defaults.clone(),
            state.clone(),
        );
        let cross_profile_apps = NativeDevicePolicyCrossProfileAppsProjection::new(
            authority.clone(),
            dependencies.app_ops_reset_defaults,
            state.clone(),
        );
        let service = NativeDevicePolicyService::new(
            authority.clone(),
            resources,
            dependencies.has_device_admin_feature,
            NativeDevicePolicyOwnerConsumers {
                package: dependencies.package_owner,
                user: dependencies.user_owner,
                activity_manager: dependencies.activity_manager_owner,
                activity_task_manager: dependencies.activity_task_manager_owner,
                owner_changed_broadcasts: Arc::new(dependencies.owner_changed_broadcasts),
                user_policy: Arc::new(dependencies.user_policy),
                permission_policy: Arc::new(dependencies.permission_policy),
                roles,
                security_policy: dependencies.security_policy,
                logging_policy: dependencies.logging_policy,
                backup_policy: dependencies.backup_policy,
                package_and_user_policy: Arc::new(dependencies.package_and_user_policy),
                provisioning_policy: Arc::new(dependencies.provisioning_policy),
                engine_policy: Arc::new(dependencies.engine_policy),
                admin_lifecycle: Arc::new(dependencies.admin_lifecycle),
                policy_update: Arc::new(dependencies.policy_update),
                cache: Arc::new(dependencies.cache),
            },
            state.clone(),
        );
        let recovered = authority.load_at_boot(&dependencies.known_users)?;
        let load_report = service
            .dispatch_transaction(recovered)
            .map_err(|error| format!("DevicePolicy startup replay failed: {error:?}"))?;
        let binder = service.clone().into_binder();
        let package = NativeDevicePolicyPackageLifecycleAdapter {
            service: service.clone(),
            authority: authority.clone(),
            system_server_identity: dependencies.system_server_identity,
            publication: state.clone(),
        };
        let user = NativeDevicePolicyUserLifecycleAdapter {
            service: service.clone(),
            authority: authority.clone(),
            system_server_identity: dependencies.system_server_identity,
            publication: state.clone(),
        };
        let role = NativeDevicePolicyRoleLifecycleAdapter {
            service: service.clone(),
            authority: authority.clone(),
            system_server_identity: dependencies.system_server_identity,
            publication: state.clone(),
        };
        let permission = NativeDevicePolicyPermissionAdapter {
            authority: authority.clone(),
            publication: state.clone(),
        };
        let restrictions = NativeDevicePolicyRestrictionsAdapter {
            authority,
            publication: state.clone(),
        };
        let account = NativeDevicePolicyAccountLifecycleAdapter {
            compatibility: dependencies.account_compatibility,
            publication: state.clone(),
        };
        let profile_broadcast = NativeDevicePolicyProfileBroadcastAdapter {
            dispatcher: Arc::new(Mutex::new(None)),
            publication: state.clone(),
        };
        Ok(Self {
            binder,
            service,
            system_server_identity: dependencies.system_server_identity,
            system_ready: dependencies.system_ready,
            state,
            attachments: Mutex::new(ProductionAttachments::default()),
            load_report,
            package,
            user,
            role,
            account,
            permission,
            restrictions,
            profile_broadcast,
            app_ops_management,
            cross_profile_apps,
        })
    }

    /// Process-local API-34 `DevicePolicyManagerInternal.supportsResetOp/resetOp` endpoint.
    ///
    /// Successful composition has already recovered the owner, so returning this clone is the
    /// Native equivalent of DPMS constructor-time `DevicePolicyManagerInternal` publication; it
    /// does not wait for the public `device_policy` Binder or phase 480. After SystemServer has
    /// published CrossProfileApps' one local service, Integration attaches that exact endpoint
    /// through [`NativeDevicePolicyAppOpsManagementAdapter::attach_cross_profile_apps`]. Only
    /// then may a thin Integration wrapper expose this adapter through AppOps' management trait,
    /// without either owner depending on the other's Rust contract.
    pub fn app_ops_management_adapter(&self) -> NativeDevicePolicyAppOpsManagementAdapter {
        self.app_ops_management.clone()
    }

    /// Live DPMS facts consumed by the one CrossProfileApps local/Binder owner.
    pub fn cross_profile_apps_projection(&self) -> NativeDevicePolicyCrossProfileAppsProjection {
        self.cross_profile_apps.clone()
    }

    /// Attaches API-34's nullable `AppOpsManagerInternal` projection exactly once. `Owners` does
    /// not obtain this LocalService in its constructor: Integration may attach it after AppOps is
    /// published, but must do so before phase 480 begins if the initial owner mirror is required.
    pub fn attach_app_ops_owner(
        &self,
        owner: Arc<dyn DevicePolicyAppOpsOwnerConsumer>,
    ) -> Result<(), String> {
        let state = self.state()?;
        if !matches!(
            *state,
            ProductionState::RecoveredUnpublished
                | ProductionState::PublicationChecking
                | ProductionState::BinderReleased
                | ProductionState::Published
        ) {
            return Err(format!(
                "DevicePolicy AppOps owner attachment is too late in state {:?}",
                *state
            ));
        }
        let mut attached = self
            .service
            .inner
            .app_ops_owner
            .lock()
            .map_err(|_| "DevicePolicy AppOps late attachment is poisoned".to_owned())?;
        if attached.is_some() {
            return Err("DevicePolicy AppOps owner was attached more than once".to_owned());
        }
        *attached = Some(owner);
        Ok(())
    }

    /// Attaches the call-scoped networking effect sink exactly once. API-34 does not require
    /// NetworkPolicy/Connectivity publication to construct or publish DPMS; an affected call
    /// fails closed until the real owner is attached.
    pub fn attach_networking_policy(
        &self,
        owner: Arc<dyn DevicePolicyNetworkingPolicyConsumer>,
    ) -> Result<(), String> {
        self.require_live_for_optional_attachment("networking")?;
        let mut attached = self
            .service
            .inner
            .networking_policy
            .lock()
            .map_err(|_| "DevicePolicy networking late attachment is poisoned".to_owned())?;
        if attached.is_some() {
            return Err("DevicePolicy networking owner was attached more than once".to_owned());
        }
        *attached = Some(owner);
        Ok(())
    }

    /// Attaches the call-scoped StatusBar effect sink exactly once. API-34 resolves the status
    /// bar Binder with `checkService` only for the relevant operation, never during DPMS compose.
    pub fn attach_status_bar_policy(
        &self,
        owner: Arc<dyn DevicePolicyStatusBarPolicyConsumer>,
    ) -> Result<(), String> {
        self.require_live_for_optional_attachment("StatusBar")?;
        let mut attached = self
            .service
            .inner
            .status_bar_policy
            .lock()
            .map_err(|_| "DevicePolicy StatusBar late attachment is poisoned".to_owned())?;
        if attached.is_some() {
            return Err("DevicePolicy StatusBar owner was attached more than once".to_owned());
        }
        *attached = Some(owner);
        Ok(())
    }

    /// Binder to register exactly as Android's existing `device_policy` service.  It is returned
    /// only after recovery/replay; the host must call [`Self::publication_complete`] only after
    /// ServiceManager registration succeeds.
    pub fn unpublished_binder(&self) -> Result<Strong<dyn INativeDevicePolicy>, String> {
        {
            let mut state = self.state()?;
            match *state {
                ProductionState::RecoveredUnpublished => {
                    if !self.attachments()?.complete() {
                        return Err(
                            "DevicePolicy Binder publication is blocked until its User SystemService lifecycle, Role listener, and DPMS BroadcastQueue receivers are attached exactly once"
                                .to_owned(),
                        );
                    }
                    *state = ProductionState::PublicationChecking;
                }
                ProductionState::Failed => {
                    return Err("DevicePolicy composition is failed".to_owned())
                }
                _ => {
                    return Err(
                        "DevicePolicy Binder has already been released for publication".to_owned(),
                    )
                }
            }
        }

        // API 34 does not invoke every operation-specific Package, Permission, User or Role
        // dependency before adding `device_policy`. Only DPMS's constructor-created phase runtime
        // is a publication prerequisite; each later operation resolves and validates its own
        // owner edge at the call site.
        let publication_dependencies = self
            .system_ready
            .require_publication_ready()
            .map_err(|error| error.to_string());
        if let Err(error) = publication_dependencies {
            let mut state = self.state()?;
            if *state == ProductionState::PublicationChecking {
                *state = ProductionState::RecoveredUnpublished;
            } else {
                *state = ProductionState::Failed;
            }
            return Err(format!(
                "DevicePolicy publication dependency is not ready: {error}"
            ));
        }
        let mut state = self.state()?;
        if *state != ProductionState::PublicationChecking {
            *state = ProductionState::Failed;
            return Err(
                "DevicePolicy publication state changed during dependency check".to_owned(),
            );
        }
        *state = ProductionState::BinderReleased;
        Ok(self.binder.clone())
    }

    pub fn publication_complete(&self) -> Result<(), String> {
        let mut state = self.state()?;
        if *state != ProductionState::BinderReleased {
            return Err(format!(
                "DevicePolicy publication completion in invalid state {:?}",
                *state
            ));
        }
        *state = ProductionState::Published;
        Ok(())
    }

    /// Exact API-34 phase entry. Phases 480, 550, and 1000 execute in that order after a
    /// successful publication; all other `SystemService` phases are no-ops. A dependency failure
    /// permanently poisons this composition so the host cannot report a false ready state or
    /// retry a partially delivered phase.
    pub fn system_ready(&self, phase: i32) -> Result<(), DevicePolicyMigrationFailure> {
        const PHASE_LOCK_SETTINGS_READY: i32 = 480;
        const PHASE_ACTIVITY_MANAGER_READY: i32 = 550;
        const PHASE_BOOT_COMPLETED: i32 = 1000;
        // `Lifecycle.onBootPhase` receives every SystemService phase.  DPMS's API-34 switch
        // intentionally has no default action, so phases such as 500, 520, and 600 are no-ops
        // rather than a host-visible lifecycle failure.
        if !matches!(
            phase,
            PHASE_LOCK_SETTINGS_READY | PHASE_ACTIVITY_MANAGER_READY | PHASE_BOOT_COMPLETED
        ) {
            return Ok(());
        }
        let (in_progress, completed) = {
            let mut state = self.state().map_err(DevicePolicyError::Environment)?;
            let transition = match (*state, phase) {
                (ProductionState::Published, PHASE_LOCK_SETTINGS_READY) => (
                    ProductionState::LockSettingsStarting,
                    ProductionState::LockSettingsReady,
                ),
                (ProductionState::LockSettingsReady, PHASE_ACTIVITY_MANAGER_READY) => (
                    ProductionState::ActivityManagerStarting,
                    ProductionState::ActivityManagerReady,
                ),
                (ProductionState::ActivityManagerReady, PHASE_BOOT_COMPLETED) => (
                    ProductionState::BootCompleting,
                    ProductionState::BootCompleted,
                ),
                (ProductionState::Failed, _) => {
                    return Err(DevicePolicyError::Environment(
                        "DevicePolicy systemReady previously failed".to_owned()).into())
                }
                (current, _) => {
                    return Err(DevicePolicyError::Environment(format!(
                        "DevicePolicy systemReady phase {phase} in invalid state {current:?}"
                    )).into())
                }
            };
            *state = transition.0;
            transition
        };

        // Never call an injected Handler/Looper/executor or another Android authority while the
        // composition lifecycle lock is held.  The in-progress state rejects a concurrent phase
        // without changing Binder availability.
        let result: Result<(), DevicePolicyMigrationFailure> = match phase {
            PHASE_LOCK_SETTINGS_READY => self
                .system_ready
                .on_lock_settings_ready_before_owner_mirror()
                .and_then(|()| {
                    self.service
                        .app_ops_system_ready()
                        .map_err(|status| Box::new(
                            native_binder_failure_sdk::status_to_callback_failure(status))
                            as DevicePolicyUserStartFailure)
                })
                .and_then(|()| {
                    self.system_ready
                        .on_lock_settings_ready_after_owner_mirror()
                        .map_err(Into::into)
                }),
            PHASE_ACTIVITY_MANAGER_READY => self.system_ready.on_activity_manager_ready(),
            PHASE_BOOT_COMPLETED => self.system_ready.on_boot_completed().map_err(Into::into),
            _ => unreachable!("phase was validated under the lifecycle gate"),
        };
        let mut state = self.state().map_err(DevicePolicyError::Environment)?;
        if *state != in_progress {
            *state = ProductionState::Failed;
            return Err(DevicePolicyError::Environment(
                "DevicePolicy systemReady lifecycle changed during phase delivery".to_owned()).into());
        }
        match result {
            Ok(()) => {
                *state = completed;
                Ok(())
            }
            Err(error) => {
                *state = ProductionState::Failed;
                Err(error)
            }
        }
    }

    pub fn load_report(&self) -> &crate::native_device_policy_state::DevicePolicyLoadReport {
        &self.load_report
    }

    /// Owner-local phase-480 facts for the matched user0/no-admin boot branch.
    pub fn boot_admin_data_for_matched_path(
        &self,
    ) -> Result<Vec<DevicePolicyBootAdminData>, String> {
        self.authority()
            .boot_admin_data_for_matched_path()
            .map_err(|error| error.to_string())
    }

    pub fn observe_user_setup_complete(
        &self,
        user_id: i32,
        observed_complete: bool,
    ) -> Result<bool, String> {
        self.authority()
            .observe_user_setup_complete(user_id, observed_complete)
            .map_err(|error| error.to_string())
    }

    pub fn observe_device_provisioned_for_matched_path(&self) -> Result<(), String> {
        self.authority()
            .observe_device_provisioned_for_matched_path()
            .map_err(|error| error.to_string())
    }

    pub fn observe_default_input_method_changed_for_matched_path(
        &self,
        user_id: i32,
    ) -> Result<(), String> {
        self.authority()
            .observe_default_input_method_changed_for_matched_path(user_id)
            .map_err(|error| error.to_string())
    }

    pub fn migrate_policies_to_device_policy_engine(
        &self, source: &dyn DevicePolicyMigrationSource,
    ) -> Result<bool, DevicePolicyMigrationFailure> {
        self.authority()
            .migrate_policies_to_device_policy_engine(&mut MigrationReceiver(source))
    }

    pub fn validate_boot_completed_for_matched_path(&self) -> Result<(), String> {
        self.authority()
            .validate_boot_completed_for_matched_path()
            .map_err(|error| error.to_string())
    }

    pub fn has_organization_owned_profile(&self) -> bool {
        self.authority().has_organization_owned_profile()
    }

    pub fn system_server_identity(&self) -> DevicePolicyCaller {
        self.system_server_identity
    }

    fn authority(&self) -> &DevicePolicyAuthority {
        &self.service.inner.authority
    }

    #[cfg(target_os = "android")]
    pub(crate) fn permitted_accessibility_packages(&self,
        context: &native_framework::native_context_impl::NativeApplicationContext, user: i32,
    ) -> Result<Option<Vec<String>>, native_handler_runtime::CallbackFailure> {
        if !self.service.inner.has_device_admin_feature { return Ok(None); }
        self.authority().permitted_accessibility_packages(|| {
            use native_framework::native_binder_death::failure::status_to_callback_failure;
            let users = context.user_manager().map_err(status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            users.profile_ids(user, false).map_err(status_to_callback_failure)
        })
    }

    /// Returns DevicePolicyManagerInternal's Package-facing `ProtectedPackages` and uninstall
    /// preflight adapter. Package actions themselves are delivered through DPMS's registered D03
    /// receiver and must never call this adapter as a direct lifecycle listener.
    pub fn attach_package_local_services(
        &self,
    ) -> Result<NativeDevicePolicyPackageLifecycleAdapter, String> {
        self.attach_optional(ProductionAttachment::Package, "Package local services")?;
        Ok(self.package.clone())
    }

    pub fn attach_user_lifecycle(&self) -> Result<NativeDevicePolicyUserLifecycleAdapter, String> {
        self.attach(ProductionAttachment::User, "User")?;
        Ok(self.user.clone())
    }

    pub fn attach_role_lifecycle(&self) -> Result<NativeDevicePolicyRoleLifecycleAdapter, String> {
        // API-34 registers one stable DPMS USER_ALL Role listener during its constructor, before
        // `Lifecycle.onStart` publishes `device_policy`.  The host owns that registration and
        // must enqueue every Role callback onto the real DPMS main executor before invoking the
        // returned adapter's `DevicePolicyRoleLifecycleConsumer` implementation.  This owner
        // intentionally does not retain a Role handle or choose Role's executor.
        self.attach(ProductionAttachment::Role, "Role")?;
        Ok(self.role.clone())
    }

    /// Returns the DPMS receiver endpoint before publication so Integration can register the
    /// API-34 `LOGIN_ACCOUNTS_CHANGED` action on D03's sole BroadcastQueue. AccountManager is an
    /// event producer on that queue; it is not a constructor-time listener owner and therefore
    /// must not acknowledge this edge directly.
    pub fn registered_broadcast_lifecycle_adapter(
        &self,
    ) -> Result<NativeDevicePolicyAccountLifecycleAdapter, String> {
        let state = self.state()?;
        if *state != ProductionState::RecoveredUnpublished {
            return Err(
                "DevicePolicy registered-broadcast adapter requested after Binder release"
                    .to_owned(),
            );
        }
        Ok(self.account.clone())
    }

    /// Returns the package-action half of DPMS's registered receiver. D03 owns resolution,
    /// enqueue and Handler dispatch; this endpoint only executes the accepted action against the
    /// one DevicePolicy authority after delivery.
    pub fn registered_package_broadcast_adapter(
        &self,
    ) -> Result<NativeDevicePolicyPackageLifecycleAdapter, String> {
        let state = self.state()?;
        if *state != ProductionState::RecoveredUnpublished {
            return Err(
                "DevicePolicy package-broadcast adapter requested after Binder release".to_owned(),
            );
        }
        Ok(self.package.clone())
    }

    /// Acknowledges that DevicePolicy's constructor-time receiver filters were registered on the
    /// real D03 BroadcastQueue with DPMS's main Handler. This is the fourth publication edge in
    /// AOSP construction order; it does not claim that an Account owner was attached.
    pub fn registered_broadcasts_complete(&self) -> Result<(), String> {
        self.attach(
            ProductionAttachment::RegisteredBroadcasts,
            "registered BroadcastQueue receivers",
        )
    }

    /// The full `DevicePolicyManagerInternal` LocalService is installed at the original
    /// constructor slot, after all three BroadcastQueue registrations and before `onStart`.
    /// An admin-featureless device publishes only DPMS's earlier Lite interface, not this one.
    pub fn publish_supervision_internal(&self, has_device_admin_feature: bool,
        constants: Arc<DevicePolicyConstantsState>,
        default_component: Arc<dyn Fn() -> Result<String, native_handler_runtime::CallbackFailure> + Send + Sync>,
        system_supervision_package: Arc<dyn Fn() -> Result<String, native_handler_runtime::CallbackFailure> + Send + Sync>,
    ) -> Result<Option<Arc<DevicePolicySupervisionLocal>>, String> {
        if !has_device_admin_feature { return Ok(None); }
        self.require_live_for_optional_attachment("DevicePolicyManagerInternal")?;
        if !self.attachments()?.registered_broadcasts {
            return Err("DevicePolicyManagerInternal cannot publish before DPMS receiver registration".to_owned());
        }
        let local = DevicePolicySupervisionLocal::new(
            Arc::clone(&self.service.inner.authority), has_device_admin_feature,
            constants, default_component, system_supervision_package);
        local.publish()?;
        Ok(Some(local))
    }

    pub fn attach_permission_consumer(
        &self,
    ) -> Result<NativeDevicePolicyPermissionAdapter, String> {
        // This is the `DevicePolicyManagerInternal` local-service edge. Permission may use its
        // returned retail-demo and device-identifier decisions after recovery but before the
        // public `device_policy` Binder is registered.
        self.attach_optional(ProductionAttachment::Permission, "Permission")?;
        Ok(self.permission.clone())
    }

    pub fn attach_restrictions_consumer(
        &self,
    ) -> Result<NativeDevicePolicyRestrictionsAdapter, String> {
        self.attach_optional(ProductionAttachment::Restrictions, "Restrictions")?;
        Ok(self.restrictions.clone())
    }

    /// Attaches UserManager's managed-profile manifest stage to this exact DPM owner. User must
    /// attach it before its registered `MANAGED_PROFILE_REMOVED`/`PROFILE_REMOVED` sends. This
    /// local-service consumer does not gate public Binder publication; Package/Permission/Role/D03
    /// delivery readiness is checked at each actual broadcast.
    pub fn attach_user_profile_broadcast(
        &self,
        dependencies: DevicePolicyProfileBroadcastDependencies,
    ) -> Result<NativeDevicePolicyProfileBroadcastAdapter, String> {
        self.require_live_for_optional_attachment("User profile broadcast")?;
        let mut attachments = self.attachments()?;
        if attachments.user_profile_broadcast {
            return Err(
                "DevicePolicy User profile broadcast edge was attached more than once".to_owned(),
            );
        }
        let mut dispatcher = self
            .profile_broadcast
            .dispatcher
            .lock()
            .map_err(|_| "DevicePolicy profile broadcast attachment is poisoned".to_owned())?;
        if dispatcher.is_some() {
            return Err(
                "DevicePolicy User profile broadcast dispatcher was attached more than once"
                    .to_owned(),
            );
        }
        *dispatcher = Some(Arc::new(DevicePolicyProfileBroadcastDispatcher::new(
            dependencies,
        )));
        attachments.user_profile_broadcast = true;
        Ok(self.profile_broadcast.clone())
    }

    fn attach(&self, attachment: ProductionAttachment, owner: &str) -> Result<(), String> {
        let state = self.state()?;
        if *state != ProductionState::RecoveredUnpublished {
            return Err(format!(
                "DevicePolicy {owner} late attachment is forbidden after Binder release"
            ));
        }
        let mut attachments = self.attachments()?;
        if attachments.attached(attachment) {
            return Err(format!(
                "DevicePolicy {owner} lifecycle edge was attached more than once"
            ));
        }
        if attachments.next_required() != Some(attachment) {
            let expected = attachments
                .next_required()
                .map(|attachment| attachment.owner_name())
                .unwrap_or("no further");
            return Err(format!(
                "DevicePolicy {owner} lifecycle edge is out of order; {expected} must attach first"
            ));
        }
        attachments.mark_attached(attachment);
        Ok(())
    }

    fn attach_optional(&self, attachment: ProductionAttachment, owner: &str) -> Result<(), String> {
        self.require_live_for_optional_attachment(owner)?;
        let mut attachments = self.attachments()?;
        if attachments.attached(attachment) {
            return Err(format!(
                "DevicePolicy {owner} local-service edge was attached more than once"
            ));
        }
        attachments.mark_attached(attachment);
        Ok(())
    }

    fn require_live_for_optional_attachment(&self, owner: &str) -> Result<(), String> {
        let state = self.state()?;
        if *state == ProductionState::Failed {
            return Err(format!(
                "DevicePolicy {owner} attachment rejected after lifecycle failure"
            ));
        }
        Ok(())
    }

    fn state(&self) -> Result<MutexGuard<'_, ProductionState>, String> {
        self.state
            .lock()
            .map_err(|_| "DevicePolicy production lifecycle lock is poisoned".to_owned())
    }

    fn attachments(&self) -> Result<MutexGuard<'_, ProductionAttachments>, String> {
        self.attachments
            .lock()
            .map_err(|_| "DevicePolicy production attachment lock is poisoned".to_owned())
    }
}

fn dispatch_lifecycle(
    service: &NativeDevicePolicyService,
    authority: &DevicePolicyAuthority,
    caller: DevicePolicyCaller,
    lifecycle: crate::native_device_policy_state::DevicePolicyLifecycle,
) -> binder::Result<()> {
    if lifecycle.kind == crate::native_device_policy_state::LIFECYCLE_USER_STARTING {
        return service.start_user(caller, lifecycle.user_id).map_err(user_start_status);
    }
    let transaction = authority
        .on_lifecycle(caller, lifecycle)
        .map_err(authority_status)?;
    service.dispatch_transaction(transaction)
}

fn require_published(publication: &Arc<Mutex<ProductionState>>) -> Result<(), String> {
    let state = publication
        .lock()
        .map_err(|_| "DevicePolicy publication gate is poisoned".to_owned())?;
    match *state {
        ProductionState::Published
        | ProductionState::LockSettingsStarting
        | ProductionState::LockSettingsReady
        | ProductionState::ActivityManagerStarting
        | ProductionState::ActivityManagerReady
        | ProductionState::BootCompleting
        | ProductionState::BootCompleted => Ok(()),
        ProductionState::Failed => Err("DevicePolicy composition is failed".to_owned()),
        ProductionState::RecoveredUnpublished
        | ProductionState::PublicationChecking
        | ProductionState::BinderReleased => {
            Err("DevicePolicy is not published by the system-server host".to_owned())
        }
    }
}

/// API-34 `DevicePolicyManagerInternal` is a process-local service installed during DPMS
/// construction, after owner recovery and before `Lifecycle.onStart` publishes the
/// `device_policy` Binder. Permission and AppOps may therefore use their narrow projections over
/// that recovered local authority without waiting for Binder publication. This never makes an
/// unavailable authority look like a deny/allow result: recovery failures prevent composition,
/// later dependency failures still propagate, and a failed composition is rejected.
fn require_recovered_local_service(
    publication: &Arc<Mutex<ProductionState>>,
) -> Result<(), String> {
    let state = publication
        .lock()
        .map_err(|_| "DevicePolicy publication gate is poisoned".to_owned())?;
    match *state {
        ProductionState::RecoveredUnpublished
        | ProductionState::PublicationChecking
        | ProductionState::BinderReleased
        | ProductionState::Published
        | ProductionState::LockSettingsStarting
        | ProductionState::LockSettingsReady
        | ProductionState::ActivityManagerStarting
        | ProductionState::ActivityManagerReady
        | ProductionState::BootCompleting
        | ProductionState::BootCompleted => Ok(()),
        ProductionState::Failed => Err("DevicePolicy composition is failed".to_owned()),
    }
}

/// The Role listener is an API-34 DPMS constructor-time LocalService edge rather than a public
/// `device_policy` Binder client.  A correctly wired host posts each callback to DPMS's actual
/// main executor, which serializes it after construction but may do so before `onStart` has
/// published the Binder.  Recovery has already restored the authority and its effect consumers;
/// only a failed composition must reject the callback.
fn require_recovered_role_lifecycle(
    publication: &Arc<Mutex<ProductionState>>,
) -> Result<(), String> {
    let state = publication
        .lock()
        .map_err(|_| "DevicePolicy publication gate is poisoned".to_owned())?;
    match *state {
        ProductionState::RecoveredUnpublished
        | ProductionState::PublicationChecking
        | ProductionState::BinderReleased
        | ProductionState::Published
        | ProductionState::LockSettingsStarting
        | ProductionState::LockSettingsReady
        | ProductionState::ActivityManagerStarting
        | ProductionState::ActivityManagerReady
        | ProductionState::BootCompleting
        | ProductionState::BootCompleted => Ok(()),
        ProductionState::Failed => Err("DevicePolicy composition is failed".to_owned()),
    }
}

/// DevicePolicy-owned receiver/local-service adapter for Package facts. Package action methods
/// are invoked only after D03 delivers DPMS's registered broadcast on its main Handler;
/// `on_package_removed` therefore observes Package's already-committed authoritative record.
/// Replacement uses `on_package_changed` and never transiently clears DevicePolicy ownership.
#[derive(Clone)]
pub struct NativeDevicePolicyPackageLifecycleAdapter {
    service: NativeDevicePolicyService,
    authority: Arc<DevicePolicyAuthority>,
    system_server_identity: DevicePolicyCaller,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyPackageLifecycleAdapter {
    /// Original primary RegisteredReceiver, separate from Lifecycle.onUserStarting/Unlocked.
    /// Keep the same constructor-retained service/authority/source and callback failure.
    pub fn on_registered_user_broadcast(&self, user_id: i32, started: bool)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.service.registered_user_broadcast(self.system_server_identity, user_id, started)
    }

    pub fn on_registered_user_switched(&self)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.service.registered_user_switched(self.system_server_identity)
            .map_err(registered_callback_failure)
    }

    /// Original ACTION_TIME_CHANGED / ACTION_DATE_CHANGED branch on DPMS.mReceiver.
    pub fn on_registered_time_or_date_changed(&self)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.service.registered_time_or_date_changed(self.system_server_identity)
            .map_err(registered_callback_failure)
    }

    /// The receiver has already submitted the original Account scan before this suffix.
    pub fn on_registered_boot_completed(&self, user: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.service.registered_boot_completed(self.system_server_identity, user)
    }

    /// Exact uninstall preflight consumed by Package's system-DataLoader removal bridge.
    ///
    /// Integration must pass `UserHandle.USER_ALL` (`-1`) for the unrecoverable system-DataLoader
    /// path.  This adapter is process-local and retains the composition-time native
    /// system-server identity; it never accepts a caller-supplied UID or turns an unavailable DPM
    /// or Role read into `false`.
    pub fn is_package_device_admin(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<bool, String> {
        require_published(&self.publication)?;
        self.authority
            .is_package_device_admin(self.system_server_identity, package_name, user_id)
            .map_err(|error| error.to_string())
    }

    pub fn on_package_changed(&self, package_name: &str, user_id: i32) -> binder::Result<()> {
        require_published(&self.publication).map_err(illegal_state)?;
        dispatch_lifecycle(
            &self.service,
            &self.authority,
            self.system_server_identity,
            crate::native_device_policy_state::DevicePolicyLifecycle {
                kind: crate::native_device_policy_state::LIFECYCLE_PACKAGE_CHANGED,
                user_id,
                package_name: Some(package_name.to_owned()),
                admin: None,
                role_name: None,
            },
        )
    }

    pub fn on_package_removed(&self, package_name: &str, user_id: i32) -> binder::Result<()> {
        require_published(&self.publication).map_err(illegal_state)?;
        dispatch_lifecycle(
            &self.service,
            &self.authority,
            self.system_server_identity,
            crate::native_device_policy_state::DevicePolicyLifecycle {
                kind: crate::native_device_policy_state::LIFECYCLE_PACKAGE_REMOVED,
                user_id,
                package_name: Some(package_name.to_owned()),
                admin: None,
                role_name: None,
            },
        )
    }

    pub fn on_package_added(&self, package_name: &str, user_id: i32) -> binder::Result<()> {
        require_published(&self.publication).map_err(illegal_state)?;
        dispatch_lifecycle(
            &self.service,
            &self.authority,
            self.system_server_identity,
            crate::native_device_policy_state::DevicePolicyLifecycle {
                kind: crate::native_device_policy_state::LIFECYCLE_PACKAGE_ADDED,
                user_id,
                package_name: Some(package_name.to_owned()),
                admin: None,
                role_name: None,
            },
        )
    }

    /// `ACTION_EXTERNAL_APPLICATIONS_UNAVAILABLE` and the user-start reconciliation scan check
    /// every active/enforcing admin for the user rather than manufacturing a package name.
    pub fn on_package_inventory_changed(&self, user_id: i32) -> binder::Result<()> {
        require_published(&self.publication).map_err(illegal_state)?;
        dispatch_lifecycle(
            &self.service,
            &self.authority,
            self.system_server_identity,
            crate::native_device_policy_state::DevicePolicyLifecycle {
                kind: crate::native_device_policy_state::LIFECYCLE_PACKAGE_CHANGED,
                user_id,
                package_name: None,
                admin: None,
                role_name: None,
            },
        )
    }
}

impl PackageInternalRemovalDevicePolicySource for NativeDevicePolicyPackageLifecycleAdapter {
    fn ensure_ready(&self) -> Result<(), String> {
        require_published(&self.publication)
    }

    fn is_package_device_admin(&self, package_name: &str, user_id: i32) -> Result<bool, String> {
        NativeDevicePolicyPackageLifecycleAdapter::is_package_device_admin(
            self,
            package_name,
            user_id,
        )
    }
}

#[derive(Clone)]
pub struct NativeDevicePolicyAccountLifecycleAdapter {
    compatibility: DevicePolicyAccountCompatibilityBinding,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyAccountLifecycleAdapter {
    pub fn on_accounts_changed(&self) -> Result<(), AccountScanSubmissionError> {
        require_published(&self.publication).map_err(|error|
            AccountScanSubmissionError::Environment(DevicePolicyError::Environment(error)))?;
        self.compatibility
            .calculate_has_incompatible_accounts()
    }
}

/// User-owned lifecycle edge over the exact recovered DevicePolicy authority.
#[derive(Clone)]
pub struct NativeDevicePolicyUserLifecycleAdapter {
    service: NativeDevicePolicyService,
    authority: Arc<DevicePolicyAuthority>,
    system_server_identity: DevicePolicyCaller,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyUserLifecycleAdapter {
    fn dispatch(&self, kind: i32, user_id: i32) -> binder::Result<()> {
        require_published(&self.publication).map_err(illegal_state)?;
        dispatch_lifecycle(
            &self.service,
            &self.authority,
            self.system_server_identity,
            crate::native_device_policy_state::DevicePolicyLifecycle {
                kind,
                user_id,
                package_name: None,
                admin: None,
                role_name: None,
            },
        )
    }

    pub fn on_user_starting(&self, user_id: i32) -> Result<(), DevicePolicyUserStartFailure> {
        require_published(&self.publication).map_err(DevicePolicyError::Environment)?;
        self.service.start_user(self.system_server_identity, user_id)
    }

    pub fn on_user_unlocking(&self, user_id: i32) -> binder::Result<()> {
        self.dispatch(
            crate::native_device_policy_state::LIFECYCLE_USER_UNLOCKING,
            user_id,
        )
    }

    pub fn on_user_unlocked(&self, user_id: i32) -> binder::Result<()> {
        self.dispatch(crate::native_device_policy_state::LIFECYCLE_USER_UNLOCKED, user_id)
    }

    pub fn on_user_stopping(&self, user_id: i32) -> binder::Result<()> {
        self.dispatch(crate::native_device_policy_state::LIFECYCLE_USER_STOPPING, user_id)
    }

    pub fn on_user_removed(&self, user_id: i32) -> binder::Result<()> {
        self.dispatch(crate::native_device_policy_state::LIFECYCLE_USER_REMOVED, user_id)
    }
}

/// UserManager's process-local handle for the DevicePolicy-owned manifest stage of managed
/// profile removal. It carries no DevicePolicy state projection and cannot send a registered
/// receiver broadcast; User retains both the event and the later registered/general stages.
#[derive(Clone)]
pub struct NativeDevicePolicyProfileBroadcastAdapter {
    dispatcher: Arc<Mutex<Option<Arc<DevicePolicyProfileBroadcastDispatcher>>>>,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyProfileBroadcastAdapter {
    /// Process-local API-34 `broadcastIntentToManifestReceivers`. The template is never modified;
    /// receiver-specific copies are made only inside DevicePolicy before each D03 enqueue.
    pub fn broadcast_intent_to_manifest_receivers(
        &self,
        intent: &native_intent::Intent,
        parent_user_id: i32,
        requires_permission: bool,
        owner_payload: &[u8],
    ) -> Result<(), String> {
        require_published(&self.publication)?;
        let dispatcher = self
            .dispatcher
            .lock()
            .map_err(|_| "DevicePolicy profile broadcast attachment is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "DevicePolicy profile broadcast owners are not attached for this call".to_owned()
            })?;
        dispatcher.broadcast_intent_to_manifest_receivers(
            intent,
            parent_user_id,
            requires_permission,
            owner_payload,
        )
    }

    /// Sends API-34 `ACTION_MANAGED_PROFILE_REMOVED` to allowed manifest receivers in the parent
    /// user. `owner_payload` is User's opaque encoding of `EXTRA_USER` and
    /// `EXTRA_USER_HANDLE`; DevicePolicy copies it unchanged for every explicit D03 enqueue.
    pub fn broadcast_managed_profile_removed_to_manifest_receivers(
        &self,
        parent_user_id: i32,
        removed_user_id: i32,
        owner_payload: &[u8],
    ) -> Result<(), String> {
        if removed_user_id < 0 {
            return Err(format!(
                "managed-profile removal requires a concrete removed user; removed={removed_user_id}"
            ));
        }
        let intent = native_intent::Intent::with_action(
            crate::native_user_broadcast_payload::ACTION_MANAGED_PROFILE_REMOVED,
        );
        self.broadcast_intent_to_manifest_receivers(&intent, parent_user_id, false, owner_payload)
    }
}

impl crate::native_activity_manager_runtime::user_bridge::UserManagedProfileManifestEffects
    for NativeDevicePolicyProfileBroadcastAdapter
{
    fn broadcast_managed_profile_removed_to_manifest_receivers(
        &self,
        parent_user_id: i32,
        removed_user_id: i32,
        owner_payload: &[u8],
    ) -> Result<(), String> {
        NativeDevicePolicyProfileBroadcastAdapter::broadcast_managed_profile_removed_to_manifest_receivers(
            self,
            parent_user_id,
            removed_user_id,
            owner_payload,
        )
    }
}

/// The DPM-side end of API-34's `RoleManager.USER_ALL` holder-change listener.
///
/// The native system-server host registers the listener with Role and must first copy the role
/// name, enqueue this call on DPMS's real main executor, then log any delivery failure.  A Role
/// mutation is already committed when its listener is notified, so this result is deliberately
/// not a signal to roll back or retry that mutation.  This boundary has no Role dependency and
/// does not select an executor; both remain at their original owners.
pub trait DevicePolicyRoleLifecycleConsumer: Send + Sync + 'static {
    fn on_role_changed(&self, role_name: &str, user_id: i32) -> Result<(), String>;
}

#[derive(Clone)]
pub struct NativeDevicePolicyRoleLifecycleAdapter {
    service: NativeDevicePolicyService,
    authority: Arc<DevicePolicyAuthority>,
    system_server_identity: DevicePolicyCaller,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyRoleLifecycleAdapter {
    pub fn on_role_changed(&self, role_name: &str, user_id: i32) -> binder::Result<()> {
        require_recovered_role_lifecycle(&self.publication).map_err(illegal_state)?;
        dispatch_lifecycle(
            &self.service,
            &self.authority,
            self.system_server_identity,
            crate::native_device_policy_state::DevicePolicyLifecycle {
                kind: crate::native_device_policy_state::LIFECYCLE_ROLE_CHANGED,
                user_id,
                package_name: None,
                admin: None,
                role_name: Some(role_name.to_owned()),
            },
        )
    }
}

impl DevicePolicyRoleLifecycleConsumer for NativeDevicePolicyRoleLifecycleAdapter {
    fn on_role_changed(&self, role_name: &str, user_id: i32) -> Result<(), String> {
        NativeDevicePolicyRoleLifecycleAdapter::on_role_changed(self, role_name, user_id)
            .map_err(|error| format!("DevicePolicy Role lifecycle delivery failed: {error:?}"))
    }
}

fn application_restrictions_per_admin_with_legacy_fallback(
    authority: &DevicePolicyAuthority,
    caller: DevicePolicyCaller,
    user_id: i32,
    package_name: &str,
) -> Result<Vec<DevicePolicyBundle>, DevicePolicyError> {
    let restrictions =
        authority.application_restrictions_per_admin_for_caller(caller, user_id, package_name)?;
    if !restrictions.is_empty() {
        return Ok(restrictions);
    }

    // A device may still have the pre-policy-engine value in UserManager.  This is the only
    // cleared-identity part of the DevicePolicyManagerInternal query.
    let _identity = BinderCallingIdentity::clear();
    Ok(authority
        .legacy_application_restrictions_for_user(user_id, package_name)?
        .filter(|restrictions| !restrictions.is_empty())
        .into_iter()
        .collect())
}

/// Converts the DPM-owned application-restrictions Bundle without changing any Bundle shape.
///
/// `DevicePolicyValue` already admits only the six values that UserManager's application
/// restrictions accept.  Keep this recursive conversion at the DPM-to-Restrictions owner edge:
/// the system-server host must not duplicate a Bundle conversion or retain a second projection.
fn application_restrictions_from_device_policy(
    restrictions: DevicePolicyBundle,
) -> ApplicationRestrictions {
    restrictions
        .into_iter()
        .map(|(key, value)| (key, application_restriction_value_from_device_policy(value)))
        .collect()
}

fn application_restriction_value_from_device_policy(
    value: DevicePolicyValue,
) -> ApplicationRestrictionValue {
    match value {
        DevicePolicyValue::Boolean(value) => ApplicationRestrictionValue::Boolean(value),
        DevicePolicyValue::Integer(value) => ApplicationRestrictionValue::Integer(value),
        DevicePolicyValue::String(value) => ApplicationRestrictionValue::String(value),
        DevicePolicyValue::StringArray(value) => ApplicationRestrictionValue::StringArray(value),
        DevicePolicyValue::Bundle(value) => {
            ApplicationRestrictionValue::Bundle(application_restrictions_from_device_policy(value))
        }
        DevicePolicyValue::BundleArray(values) => ApplicationRestrictionValue::BundleArray(
            values
                .into_iter()
                .map(application_restrictions_from_device_policy)
                .collect(),
        ),
    }
}

fn restrictions_error_from_device_policy(error: DevicePolicyError) -> RestrictionsError {
    match error {
        DevicePolicyError::Security(message) => RestrictionsError::Security(message),
        DevicePolicyError::IllegalArgument(message) => RestrictionsError::IllegalArgument(message),
        DevicePolicyError::IllegalState(message) => RestrictionsError::IllegalState(message),
        DevicePolicyError::Environment(message) => RestrictionsError::Environment(message),
        DevicePolicyError::PersistenceFailure(error) => RestrictionsError::Original(error),
    }
}

/// Process-local owner adapter for Permission.  Retail-demo grants pass the target package UID;
/// LegacyPermissionManager device-identifier checks pass the Binder identity captured before any
/// clearCallingIdentity scope plus the checked target.
#[derive(Clone)]
pub struct NativeDevicePolicyPermissionAdapter {
    authority: Arc<DevicePolicyAuthority>,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyPermissionAdapter {
    /// API-34 `DevicePolicyManagerInternal.isActiveProfileOwner(uid) ||
    /// isActiveDeviceOwner(uid)` over the live recovered owner.  The UID is the Permission
    /// target's complete Android UID; this call never substitutes the Permission Binder caller.
    pub fn is_active_profile_or_device_owner(&self, uid: u32) -> Result<bool, String> {
        require_recovered_local_service(&self.publication)?;
        Ok(self.authority.is_active_profile_or_device_owner_uid(uid))
    }

    pub fn has_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String> {
        require_recovered_local_service(&self.publication)?;
        let transaction = BinderTransactionContext::capture();
        self.authority
            .check_device_identifier_access(
                DevicePolicyCaller {
                    uid: transaction.calling_uid(),
                    pid: transaction.calling_pid(),
                },
                package_name,
                pid,
                uid,
            )
            .map_err(|error| error.to_string())
    }
}

/// Process-local owner adapter for RestrictionsManagerService.
///
/// Provider reads retain the Java service's cleared-identity requirement by rechecking the
/// current local Binder identity as native system_server.  Per-admin reads instead receive the
/// original Restrictions Binder caller explicitly; only DevicePolicy's legacy User fallback is
/// allowed to enter a scoped cleared-identity region.  This adapter implements both of
/// Restrictions' distinct production traits, so the host gives each construction-time binding
/// the same recovered DPM instance instead of copying its policy or Bundle conversion.
#[derive(Clone)]
pub struct NativeDevicePolicyRestrictionsAdapter {
    authority: Arc<DevicePolicyAuthority>,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyRestrictionsAdapter {
    /// Called while Restrictions holds its `clearCallingIdentity` guard.
    pub fn restrictions_provider(&self, user_id: u32) -> Result<Option<ComponentName>, String> {
        require_published(&self.publication)?;
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Restrictions provider user id {user_id} exceeds i32"))?;
        let transaction = BinderTransactionContext::capture();
        self.authority
            .get_restrictions_provider(
                DevicePolicyCaller {
                    uid: transaction.calling_uid(),
                    pid: transaction.calling_pid(),
                },
                user_id,
            )
            .map_err(|error| error.to_string())
    }
}

impl RestrictionsDevicePolicyManagerSource for NativeDevicePolicyRestrictionsAdapter {
    fn restrictions_provider(&self, user_id: u32) -> Result<Option<ComponentName>, String> {
        NativeDevicePolicyRestrictionsAdapter::restrictions_provider(self, user_id)
    }
}

impl RestrictionsDevicePolicyInternalSource for NativeDevicePolicyRestrictionsAdapter {
    fn application_restrictions_per_admin(
        &self,
        caller: RestrictionsCaller,
        user_id: i32,
        package_name: &str,
    ) -> Result<Vec<ApplicationRestrictions>, RestrictionsError> {
        require_published(&self.publication).map_err(RestrictionsError::IllegalState)?;

        // Keep API-34's identity-sensitive DPM query before both fallback and conversion.  The
        // legacy User read is scoped inside the helper only after the caller gate returned an
        // empty per-admin list; an empty converted list is still a valid result.
        let restrictions = application_restrictions_per_admin_with_legacy_fallback(
            &self.authority,
            DevicePolicyCaller {
                uid: caller.uid,
                pid: caller.pid,
            },
            user_id,
            package_name,
        )
        .map_err(restrictions_error_from_device_policy)?;
        Ok(restrictions
            .into_iter()
            .map(application_restrictions_from_device_policy)
            .collect())
    }
}

impl Interface for NativeDevicePolicyService {}

// android.app.admin.SecurityLog's logging gate and typed liblog list writer.
fn write_keyguard_security_event(tag: u32, fields: &[i32]) {
    #[cfg(target_os = "android")]
    unsafe {
        use std::ffi::c_void;
        extern "C" {
            fn __android_log_security() -> i32;
            fn create_android_logger(tag: u32) -> *mut c_void;
            fn android_log_write_int32(logger: *mut c_void, value: i32) -> i32;
            fn android_log_write_list(logger: *mut c_void, log_id: i32) -> i32;
            fn android_log_destroy(logger: *mut *mut c_void) -> i32;
        }
        const LOG_ID_SECURITY: i32 = 6;
        if __android_log_security() == 0 { return; }
        let mut logger = create_android_logger(tag);
        if logger.is_null() { return; }
        for value in fields {
            android_log_write_int32(logger, *value);
        }
        android_log_write_list(logger, LOG_ID_SECURITY);
        android_log_destroy(&mut logger);
    }
    #[cfg(not(target_os = "android"))]
    let _ = (tag, fields);
}

impl INativeDevicePolicy for NativeDevicePolicyService {
    fn r#reportFailedPasswordAttempt(&self, user: i32) -> binder::Result<()> {
        self.report_password_attempt(user, false)
    }
    fn r#reportSuccessfulPasswordAttempt(&self, user: i32) -> binder::Result<()> {
        self.report_password_attempt(user, true)
    }
    fn r#reportKeyguardSecured(&self, user: i32) -> binder::Result<()> {
        self.report_keyguard_event(user, 210008)
    }
    fn r#reportKeyguardDismissed(&self, user: i32) -> binder::Result<()> {
        self.report_keyguard_event(user, 210006)
    }

    fn r#isSecondaryLockscreenEnabled(&self, user_id: i32) -> binder::Result<bool> {
        self.inner.authority.is_secondary_lockscreen_enabled(user_id)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }

    fn r#getMaximumTimeToLock(&self, user_id: i32) -> binder::Result<i64> {
        if !self.inner.has_device_admin_feature {
            return Ok(0);
        }
        let receiver = self.keyguard_policy_receiver(user_id)?;
        self.inner.authority.maximum_time_to_lock_for_user(user_id, receiver.as_ref())
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }

    fn r#getKeyguardDisabledFeatures(&self, user_id: i32) -> binder::Result<i32> {
        if !self.inner.has_device_admin_feature { return Ok(0); }
        let receiver = self.keyguard_policy_receiver(user_id)?;
        self.inner.authority.keyguard_disabled_features_for_user(user_id, receiver.as_ref())
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#getDrawable(&self, drawable_id: &str, drawable_style: &str, drawable_source: &str)
        -> binder::Result<Option<
            native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeParcelableResource::NativeParcelableResource>> {
        // DPMS.java22598–22603: this read needs neither the management-write permission
        // nor an added publication gate. Restore the same inbound identity after lookup.
        let _identity = BinderCallingIdentity::clear();
        Ok(self.inner.resources.get_drawable(drawable_id, drawable_style, drawable_source))
    }
    fn r#getString(&self, string_id: &str) -> binder::Result<Option<
        native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeParcelableResource::NativeParcelableResource>> {
        let _identity = BinderCallingIdentity::clear();
        Ok(self.inner.resources.get_string(string_id))
    }
    fn r#getDeviceOwnerComponentOnCallingUser(&self) -> binder::Result<Option<AidlComponent>> {
        if !self.inner.has_device_admin_feature {
            return Ok(None);
        }
        // This read-only original entry needs no Native publication/readiness gate. Binder
        // identity is sampled on this call, after NetworkStatsAccess's clearCallingIdentity.
        let transaction = BinderTransactionContext::capture();
        Ok(self.inner.authority.device_owner_component_on_calling_user(Self::caller(&transaction))
            .as_ref().map(wire::component_to_aidl))
    }
    fn r#getDeviceOwnerComponentOnAnyUser(&self) -> binder::Result<Option<AidlComponent>> {
        if !self.inner.has_device_admin_feature { return Ok(None); }
        self.inner.authority.device_owner_component_on_any_user()
            .map(|component| component.as_ref().map(wire::component_to_aidl))
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#getProfileOwnerComponentAsUser(&self, user: i32) -> binder::Result<Option<AidlComponent>> {
        if !self.inner.has_device_admin_feature { return Ok(None); }
        let transaction = BinderTransactionContext::capture();
        self.inner.authority.profile_owner_component_as_user(Self::caller(&transaction), user)
            .map(|component| component.as_ref().map(wire::component_to_aidl))
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
    fn r#getManagedSubscriptionsPolicy(&self) -> binder::Result<i32> {
        let _transaction = self.transaction()?;
        self.inner.authority.managed_subscriptions_policy().map_err(authority_status)
    }
    fn r#setActiveAdmin(
        &self,
        admin: &AidlComponent,
        user_id: i32,
        refreshing: bool,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let component = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.commit(self.inner.authority.set_active_admin(
            Self::caller(&transaction),
            component,
            user_id,
            refreshing,
        ))
    }

    fn r#removeActiveAdmin(&self, admin: &AidlComponent, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let component = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.commit(self.inner.authority.remove_active_admin(
            Self::caller(&transaction),
            component,
            user_id,
        ))
    }

    fn r#isAdminActive(&self, admin: &AidlComponent, user_id: i32) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let component = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.inner
            .authority
            .is_admin_active(Self::caller(&transaction), &component, user_id)
            .map_err(authority_status)
    }

    fn r#getDeviceOwner(&self) -> binder::Result<Option<AidlOwner>> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .get_device_owner(Self::caller(&transaction))
            .map(|owner| owner.as_ref().map(wire::owner_to_aidl))
            .map_err(authority_status)
    }

    fn r#getProfileOwner(&self, user_id: i32) -> binder::Result<Option<AidlOwner>> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .get_profile_owner(Self::caller(&transaction), user_id)
            .map(|owner| owner.as_ref().map(wire::owner_to_aidl))
            .map_err(authority_status)
    }

    fn r#isDeviceOwnerApp(&self, package_name: &str) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .is_device_owner_app(Self::caller(&transaction), package_name)
            .map_err(authority_status)
    }

    fn r#isProfileOwnerApp(&self, package_name: &str) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .is_profile_owner_app(Self::caller(&transaction), package_name)
            .map_err(authority_status)
    }

    fn r#checkDeviceIdentifierAccess(
        &self,
        package_name: &str,
        pid: i32,
        uid: i32,
    ) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let uid = u32::try_from(uid)
            .map_err(|_| illegal_argument(format!("negative device-identifier uid {uid}")))?;
        self.inner
            .authority
            .check_device_identifier_access(Self::caller(&transaction), package_name, pid, uid)
            .map_err(authority_status)
    }

    fn r#setDeviceOwner(&self, owner: &AidlOwner) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let owner = wire::owner_from_aidl(owner).map_err(illegal_argument)?;
        let backup = self.inner.backup_policy.clone();
        self.commit(self.inner.authority.set_device_owner(
            Self::caller(&transaction),
            owner,
            move || {
                let _identity = BinderCallingIdentity::clear();
                backup.set_backup_service_active(crate::native_device_policy_state::USER_SYSTEM, false)
            },
        ))
    }

    fn r#clearDeviceOwner(&self, package_name: &str, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.commit(self.inner.authority.clear_device_owner(
            Self::caller(&transaction),
            package_name,
            user_id,
        ))
    }

    fn r#setProfileOwner(&self, owner: &AidlOwner) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        let owner = wire::owner_from_aidl(owner).map_err(illegal_argument)?;
        let user_id = owner.user_id;
        let backup = self.inner.backup_policy.clone();
        self.commit(self.inner.authority.set_profile_owner(
            Self::caller(&transaction),
            owner,
            move || {
                let _identity = BinderCallingIdentity::clear();
                backup.set_backup_service_active(user_id, false)
            },
        ))
    }

    fn r#setProfileOwnerOrganizationOwned(
        &self,
        admin: &AidlComponent,
        user_id: i32,
        organization_owned: bool,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.commit(self.inner.authority.set_profile_owner_organization_owned(
            Self::caller(&transaction),
            admin,
            user_id,
            organization_owned,
        ))
    }

    fn r#clearProfileOwner(&self, admin: &AidlComponent) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.commit(
            self.inner
                .authority
                .clear_profile_owner(Self::caller(&transaction), admin),
        )
    }

    fn r#transferOwnership(
        &self,
        source: &AidlComponent,
        target: &AidlComponent,
        user_id: i32,
        transfer_extras: Option<&AidlPersistableBundle>,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let source = wire::component_from_aidl(source).map_err(illegal_argument)?;
        let target = wire::component_from_aidl(target).map_err(illegal_argument)?;
        let transfer_extras = transfer_extras
            .map(wire::persistable_bundle_from_aidl)
            .transpose()
            .map_err(illegal_argument)?
            .unwrap_or_default();
        self.commit(self.inner.authority.transfer_ownership_with_bundle(
            Self::caller(&transaction),
            source,
            target,
            user_id,
            transfer_extras,
        ))
    }

    fn r#getTransferOwnershipBundle(&self) -> binder::Result<Option<AidlPersistableBundle>> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .get_transfer_ownership_bundle(Self::caller(&transaction))
            .map_err(authority_status)
            .and_then(|bundle| {
                bundle
                    .as_ref()
                    .map(wire::persistable_bundle_to_aidl)
                    .transpose()
                    .map_err(illegal_state)
            })
    }

    fn r#setApplicationRestrictions(
        &self,
        admin: &AidlComponent,
        package_name: &str,
        user_id: i32,
        restrictions: &AidlBundle,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        let restrictions = wire::bundle_from_aidl(restrictions).map_err(illegal_argument)?;
        self.commit(self.inner.authority.set_application_restrictions(
            Self::caller(&transaction),
            admin,
            package_name.to_owned(),
            user_id,
            restrictions,
        ))
    }

    fn r#getApplicationRestrictionsForUser(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<AidlBundle> {
        let transaction = self.transaction()?;
        self.require_internal(Self::caller(&transaction))?;
        wire::bundle_to_aidl(
            &self
                .inner
                .authority
                .application_restrictions_for_user(user_id, package_name)
                .unwrap_or_default(),
        )
        .map_err(illegal_state)
    }

    fn r#getApplicationRestrictionsPerAdminForUser(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Vec<AidlBundle>> {
        let transaction = self.transaction()?;
        // This is the `DevicePolicyManagerInternal` path used by RestrictionsManagerService.
        // Preserve the app's Binder identity for the same-user/same-app/system/root gate; only
        // the legacy UserManager fallback below runs with a cleared identity.
        let restrictions = application_restrictions_per_admin_with_legacy_fallback(
            &self.inner.authority,
            Self::caller(&transaction),
            user_id,
            package_name,
        )
        .map_err(authority_status)?;
        restrictions
            .iter()
            .map(|bundle| wire::bundle_to_aidl(bundle).map_err(illegal_state))
            .collect()
    }

    fn r#setUserRestriction(
        &self,
        admin: &AidlComponent,
        admin_user_id: i32,
        target_user_id: i32,
        restriction: &str,
        enabled: bool,
        global: bool,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.commit(self.inner.authority.set_user_restriction(
            Self::caller(&transaction),
            UserRestrictionRequest {
                admin,
                admin_user_id,
                target_user_id,
                restriction: restriction.to_owned(),
                enabled,
                global,
            },
        ))
    }

    fn r#getUserRestriction(&self, user_id: i32, restriction: &str) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .user_restriction_enabled(Self::caller(&transaction), user_id, restriction)
            .map_err(authority_status)
    }

    fn r#setRestrictionsProvider(
        &self,
        admin: &AidlComponent,
        provider: Option<&AidlComponent>,
        user_id: i32,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        let provider = provider
            .map(wire::component_from_aidl)
            .transpose()
            .map_err(illegal_argument)?;
        self.commit(self.inner.authority.set_restrictions_provider(
            Self::caller(&transaction),
            admin,
            provider,
            user_id,
        ))
    }

    fn r#getRestrictionsProvider(&self, user_id: i32) -> binder::Result<Option<AidlComponent>> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .get_restrictions_provider(Self::caller(&transaction), user_id)
            .map(|provider| provider.as_ref().map(wire::component_to_aidl))
            .map_err(authority_status)
    }

    fn r#setAdminProperties(&self, request: &AidlAdminProperties) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let request = wire::admin_properties_from_aidl(request).map_err(illegal_argument)?;
        self.commit(
            self.inner
                .authority
                .set_admin_properties(Self::caller(&transaction), request),
        )
    }

    fn r#getAdminProperties(
        &self,
        admin: &AidlComponent,
        admin_user_id: i32,
        parent: bool,
    ) -> binder::Result<Vec<AidlProperty>> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.inner
            .authority
            .get_admin_properties(Self::caller(&transaction), &admin, admin_user_id, parent)
            .map_err(authority_status)
            .and_then(|properties| wire::properties_to_aidl(&properties).map_err(illegal_state))
    }

    fn r#setUserProperties(&self, request: &AidlUserProperties) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let request = wire::user_properties_from_aidl(request).map_err(illegal_argument)?;
        self.commit(
            self.inner
                .authority
                .set_user_properties(Self::caller(&transaction), request),
        )
    }

    fn r#getUserProperties(
        &self,
        admin: &AidlComponent,
        admin_user_id: i32,
        target_user_id: i32,
    ) -> binder::Result<Vec<AidlProperty>> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.inner
            .authority
            .get_user_properties(
                Self::caller(&transaction),
                &admin,
                admin_user_id,
                target_user_id,
            )
            .map_err(authority_status)
            .and_then(|properties| wire::properties_to_aidl(&properties).map_err(illegal_state))
    }

    fn r#setOwnerProperties(&self, request: &AidlOwnerProperties) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let request = wire::owner_properties_from_aidl(request).map_err(illegal_argument)?;
        self.commit(
            self.inner
                .authority
                .set_owner_properties(Self::caller(&transaction), request),
        )
    }

    fn r#getOwnerProperties(
        &self,
        admin: &AidlComponent,
        owner_user_id: i32,
    ) -> binder::Result<Vec<AidlProperty>> {
        let transaction = self.transaction()?;
        let admin = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.inner
            .authority
            .get_owner_properties(Self::caller(&transaction), &admin, owner_user_id)
            .map_err(authority_status)
            .and_then(|properties| wire::properties_to_aidl(&properties).map_err(illegal_state))
    }

    fn r#setEnginePolicy(&self, request: &AidlEngineRequest) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let request = wire::engine_request_from_aidl(request).map_err(illegal_argument)?;
        self.commit(
            self.inner
                .authority
                .set_engine_policy(Self::caller(&transaction), request),
        )
    }

    fn r#getEnginePolicy(
        &self,
        request: &AidlEngineRequest,
    ) -> binder::Result<Option<AidlPropertyValue>> {
        let transaction = self.transaction()?;
        let request = wire::engine_request_from_aidl(request).map_err(illegal_argument)?;
        self.inner
            .authority
            .get_engine_policy(Self::caller(&transaction), request)
            .map_err(authority_status)
            .and_then(|value| {
                value
                    .as_ref()
                    .map(wire::property_value_to_aidl)
                    .transpose()
                    .map_err(illegal_state)
            })
    }

    fn r#resetDevicePolicyManagementRoleQualification(&self) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.commit(
            self.inner
                .authority
                .reset_device_policy_management_role_qualification(Self::caller(&transaction)),
        )
    }

    fn r#shouldAllowBypassingDevicePolicyManagementRoleQualification(
        &self,
    ) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.inner
            .authority
            .should_allow_bypassing_device_policy_management_role_qualification(Self::caller(
                &transaction,
            ))
            .map_err(authority_status)
    }

    fn r#completeAdminRemoval(&self, admin: &AidlComponent, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let component = wire::component_from_aidl(admin).map_err(illegal_argument)?;
        self.commit(self.inner.authority.complete_admin_removal(
            Self::caller(&transaction),
            component,
            user_id,
        ))
    }

    fn r#onLifecycle(&self, lifecycle: &AidlLifecycle) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let lifecycle = wire::lifecycle_from_aidl(lifecycle).map_err(illegal_argument)?;
        if lifecycle.kind == crate::native_device_policy_state::LIFECYCLE_USER_STARTING {
            return self.start_user(Self::caller(&transaction), lifecycle.user_id)
                .map_err(user_start_status);
        }
        self.commit(
            self.inner
                .authority
                .on_lifecycle(Self::caller(&transaction), lifecycle),
        )
    }

    fn r#registerPolicyUpdateCallback(
        &self,
        callback: &Strong<dyn INativeDevicePolicyCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.require_internal(Self::caller(&transaction))?;
        self.inner.register_callback(callback)
    }

    fn r#unregisterPolicyUpdateCallback(
        &self,
        callback: &Strong<dyn INativeDevicePolicyCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.require_internal(Self::caller(&transaction))?;
        self.inner.unregister_callback(callback);
        Ok(())
    }
}

fn authority_status(error: DevicePolicyError) -> Status {
    let message = error.to_string();
    match error {
        DevicePolicyError::Security(_) => security(message),
        DevicePolicyError::IllegalArgument(_) => illegal_argument(message),
        DevicePolicyError::IllegalState(_) | DevicePolicyError::Environment(_) => {
            illegal_state(message)
        }
        DevicePolicyError::PersistenceFailure(original) =>
            native_binder_failure_sdk::callback_failure_with_status(original,
                Status::from(binder::StatusCode::UNKNOWN_ERROR)),
    }
}

fn user_start_status(error: DevicePolicyUserStartFailure) -> Status {
    match error.downcast::<native_handler_runtime::CallbackFailure>() {
        Ok(original) => native_binder_failure_sdk::callback_failure_with_status(*original,
            Status::from(binder::StatusCode::UNKNOWN_ERROR)),
        Err(error) => match error.downcast::<DevicePolicyError>() {
            Ok(original) => authority_status(*original),
            Err(diagnostic) => illegal_state(diagnostic.to_string()),
        },
    }
}

fn registered_callback_failure(error: DevicePolicyUserStartFailure)
    -> native_handler_runtime::CallbackFailure {
    match error.downcast::<native_handler_runtime::CallbackFailure>() {
        Ok(original) => *original,
        Err(error) => native_handler_runtime::CallbackFailure::from_boxed(error),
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
