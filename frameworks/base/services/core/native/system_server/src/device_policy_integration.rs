// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow system-server adapters for DevicePolicy's constructor recovery path.
//!
//! The current D01-D03 product path restores and publishes the API-34 owner, performs the exact
//! `Owners.load()` mirror fanout, and attaches only the constructor and boot branches reached by
//! the matched user0/no-owner state. Receiver actions and policy mutations outside that path stay
//! owner-local and fail closed until their real consumer reaches them.

#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_system_sdk as native_system;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_service::owner::ActivityManagerDevicePolicyOwnerMirror;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
};
use crate::native_appops_service::AppOpsManagementDevicePolicySource;
use crate::native_appstandby_networkpolicy::NativeAppStandbyNetworkPolicyOwner;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentObserverTransport, ContentUri,
    NativeContentObserverTransport, NativeContentResolver, USER_ALL,
};
use native_framework::native_content_settings_client::NativeDevicePolicySetupSettingsClient;
use crate::native_cross_profile_apps_owner::{
    CrossProfileAppsLocalAppOpResetMode, NativeCrossProfileAppsAppOpsResetEndpoint,
};
use crate::native_device_policy_service::{
    DevicePolicyAccount, DevicePolicyAccountCompatibilitySource,
    DevicePolicyAppOpsResetCrossProfileSource, DevicePolicyAppOpsResetDefaultsSource,
    DevicePolicyBootPhaseEffects, DevicePolicyInteractAcrossProfilesResetMode,
    DevicePolicyMigrationSource,
    NativeDevicePolicyAccountLifecycleAdapter, NativeDevicePolicyAppOpsManagementAdapter,
    NativeDevicePolicyPackageLifecycleAdapter, NativeDevicePolicySystemServerComposition,
    NativeDevicePolicyUserLifecycleAdapter,
};
use crate::native_device_policy_state::{
    DevicePolicyActivityManagerOwnerConsumer, DevicePolicyActivityTaskManagerOwnerConsumer,
    DevicePolicyBundle, DevicePolicyCaller, DevicePolicyError, DevicePolicyIdentity,
    DevicePolicyMigrationFailure,
    DevicePolicyUserStartFailure, DevicePolicyUserStartReceiver, DevicePolicyUserStartUser,
    DevicePolicyOwnerState, DevicePolicyPackageOwnerConsumer, DevicePolicyRoles,
    DevicePolicyUserOwnerConsumer, DevicePolicyUsers, ResolvedDeviceAdmin, UserId,
};
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_intent::ComponentName;
use crate::native_network_policy_manager_internal::NetworkPolicyManagerInternal;
use crate::native_package_service::install_broadcast_consumer::{
    PackageInstallDecodedBroadcastExtras, PackageInstallUserBroadcastPayloadCodec,
};
use crate::native_package_service::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec,
};
use crate::native_package_service::{PackageDevicePolicyMirror, PackageSnapshotAuthority};
use crate::native_role_runtime::service::RoleManagerLocal;
use native_framework::native_binder_process::BinderCallingIdentity;
use crate::native_device_policy_state::{
    DevicePolicyEnginePolicyConsumer, DevicePolicyPropertyValue, DevicePolicyResolvedPolicy,
};
use crate::native_package_state::resources::FrameworkResources;
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::native_system_service::{SystemServerInitTaskError, SystemServerInitThreadPool};
use crate::usb_port_current_path::NativeUsbPortCurrentPathOwner;
use crate::native_user_client::UserSnapshotAuthority;
use crate::native_user_service::NativeUserDevicePolicyMirror;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, Weak};

const DEVICE_POLICY_NAMESPACE: &str = "device_policy_manager";
const USER_SETUP_COMPLETE_URI: &str = "content://settings/secure/user_setup_complete";
const DEVICE_PROVISIONED_URI: &str = "content://settings/global/device_provisioned";
const DEFAULT_INPUT_METHOD_URI: &str = "content://settings/secure/default_input_method";

/// Original DPM.invalidateBinderCaches: the same process-global PIC nonce as every
/// per-manager child, never a DPMS policy snapshot or a replacement property authority.
pub struct DevicePolicyBinderCacheSource;

impl crate::native_device_policy_state::DevicePolicyCacheConsumer for DevicePolicyBinderCacheSource {
    fn invalidate_all_device_policy_caches(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let property = std::ffi::CStr::from_bytes_with_nul(
            b"cache_key.system_server.device_policy_manager_caches\0")
            .expect("literal DPM cache property");
        native_framework::native_property_invalidated_cache::invalidate(property)
            .map_err(native_framework::native_property_invalidated_cache::property_write_failure)
    }
    fn invalidate_device_policy_caches(&self, _user: UserId)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // The original DPM Config invalidates the same property, not a per-user nonce.
        self.invalidate_all_device_policy_caches()
    }
}

/// DPMS's live view of the two framework CrossProfileApps default-package arrays.
pub struct DevicePolicyCrossProfileDefaults {
    resources: Arc<FrameworkResources>,
}

impl DevicePolicyCrossProfileDefaults {
    pub fn new(resources: Arc<FrameworkResources>) -> Self {
        Self { resources }
    }
}

impl DevicePolicyAppOpsResetDefaultsSource for DevicePolicyCrossProfileDefaults {
    fn ensure_default_cross_profile_packages_ready(&self) -> Result<(), String> {
        self.resources
            .cross_profile_apps()
            .and_then(|_| self.resources.vendor_cross_profile_apps().map(|_| ()))
            .map_err(|error| error.to_string())
    }

    fn is_default_cross_profile_package(&self, package_name: &str) -> Result<bool, String> {
        let platform = self
            .resources
            .cross_profile_apps()
            .map_err(|error| error.to_string())?;
        if platform.iter().any(|candidate| candidate == package_name) {
            return Ok(true);
        }
        self.resources
            .vendor_cross_profile_apps()
            .map(|packages| packages.iter().any(|candidate| candidate == package_name))
            .map_err(|error| error.to_string())
    }

    fn default_cross_profile_packages(&self) -> Result<Vec<String>, String> {
        let mut packages = BTreeSet::new();
        packages.extend(
            self.resources
                .cross_profile_apps()
                .map_err(|error| error.to_string())?
                .iter()
                .cloned(),
        );
        packages.extend(
            self.resources
                .vendor_cross_profile_apps()
                .map_err(|error| error.to_string())?
                .iter()
                .cloned(),
        );
        Ok(packages.into_iter().collect())
    }
}

/// Zero-state type join from AppOps' management contract to DPMS's recovered local service.
/// Binder identity, reset selection, resources, and CrossProfileApps delegation all remain in
/// the DPMS adapter; this wrapper neither caches nor interprets their result.
pub struct DevicePolicyAppOpsManagementBridge {
    owner: NativeDevicePolicyAppOpsManagementAdapter,
}

impl DevicePolicyAppOpsManagementBridge {
    pub fn new(owner: NativeDevicePolicyAppOpsManagementAdapter) -> Self {
        Self { owner }
    }
}

impl AppOpsManagementDevicePolicySource for DevicePolicyAppOpsManagementBridge {
    fn supports_reset_op(&self, code: u32) -> Result<bool, String> {
        self.owner.supports_reset_op(code)
    }

    fn reset_op(
        &self,
        code: u32,
        requested_package_name: Option<&str>,
        requested_user_id: i32,
    ) -> Result<(), String> {
        self.owner
            .reset_op(code, requested_package_name, requested_user_id)
    }
}

/// Exact one-way join from DPMS's reset semantic to the published
/// `CrossProfileAppsInternal` endpoint. The numeric AppOps catalog stays in CrossProfileApps;
/// this wrapper owns no mode, package, user, or Binder identity state.
pub struct DevicePolicyAppOpsResetCrossProfileBridge {
    owner: NativeCrossProfileAppsAppOpsResetEndpoint,
}

impl DevicePolicyAppOpsResetCrossProfileBridge {
    pub fn new(owner: NativeCrossProfileAppsAppOpsResetEndpoint) -> Self {
        Self { owner }
    }
}

impl DevicePolicyAppOpsResetCrossProfileSource for DevicePolicyAppOpsResetCrossProfileBridge {
    fn set_interact_across_profiles_app_op(
        &self,
        package_name: &str,
        mode: DevicePolicyInteractAcrossProfilesResetMode,
        user_id: i32,
    ) -> Result<(), String> {
        let user_id =
            u32::try_from(user_id).map_err(|_| format!("negative Android user ID {user_id}"))?;
        let mode = match mode {
            DevicePolicyInteractAcrossProfilesResetMode::Allowed => {
                CrossProfileAppsLocalAppOpResetMode::Allowed
            }
            DevicePolicyInteractAcrossProfilesResetMode::Default => {
                CrossProfileAppsLocalAppOpResetMode::Default
            }
        };
        self.owner
            .set_interact_across_profiles_app_op_for_local_reset(package_name, mode, user_id)
            .map_err(|error| error.to_string())
    }
}

/// DPMS's one API-34 `SetupContentObserver` identity and its three ContentService registrations.
/// Callback Binder delivery is always reposted to the existing system main Handler. The retained
/// registrations own exact unregister/release ordering for the process lifetime.
pub struct DevicePolicySetupContentObserver {
    owner: Arc<NativeDevicePolicySystemServerComposition>,
    users: UserSnapshotAuthority,
    settings: NativeDevicePolicySetupSettingsClient,
    resolver: NativeContentResolver,
    service: Arc<dyn ContentObserverServiceEndpoint>,
    target_sdk: i32,
    registrations: Mutex<Option<Vec<ContentObserverRegistration>>>,
}

impl DevicePolicySetupContentObserver {
    pub fn new(
        owner: Arc<NativeDevicePolicySystemServerComposition>,
        users: UserSnapshotAuthority,
        settings: NativeDevicePolicySetupSettingsClient,
        resolver: NativeContentResolver,
        service: Arc<dyn ContentObserverServiceEndpoint>,
        target_sdk: i32,
    ) -> Result<Arc<Self>, String> {
        if target_sdk < 0 {
            return Err(format!(
                "DevicePolicy ContentObserver has negative target SDK {target_sdk}"
            ));
        }
        Ok(Arc::new(Self {
            owner,
            users,
            settings,
            resolver,
            service,
            target_sdk,
            registrations: Mutex::new(None),
        }))
    }

    /// Registers the same observer Binder at all three non-watch URIs, then performs DPMS's
    /// register-before-initial-read setup-complete synchronization.
    pub fn register_and_synchronize(
        self: &Arc<Self>,
        main_handler: &Handler,
    ) -> Result<(), String> {
        let mut slot = self
            .registrations
            .lock()
            .map_err(|_| "DevicePolicy ContentObserver registration lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DevicePolicy SetupContentObserver registered more than once".to_owned());
        }

        let weak: Weak<Self> = Arc::downgrade(self);
        let callback = Arc::new(move |change: ContentObserverChange| {
            let Some(observer) = weak.upgrade() else {
                return;
            };
            if let Err(error) = observer.on_change(change) {
                log::error!("DevicePolicy SetupContentObserver callback failed: {error}");
            }
        });
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(main_handler))),
            callback,
        )
        .map_err(|error| format!("constructing DevicePolicy ContentObserver: {error}"))?;
        let observer: Arc<dyn ContentObserverTransport> = observer;

        let mut registrations = Vec::with_capacity(3);
        for encoded in [
            USER_SETUP_COMPLETE_URI,
            DEVICE_PROVISIONED_URI,
            DEFAULT_INPUT_METHOD_URI,
        ] {
            let uri = ContentUri::parse(encoded)
                .map_err(|error| format!("parsing DevicePolicy observer URI: {error}"))?;
            let registration = self
                .resolver
                .register_content_observer(
                    Arc::clone(&self.service),
                    &uri,
                    false,
                    Arc::clone(&observer),
                    USER_ALL,
                    self.target_sdk,
                )
                .map_err(|error| {
                    format!("registering DevicePolicy observer for {encoded}: {error}")
                })?
                .ok_or_else(|| {
                    format!("ContentService ignored DevicePolicy observer for {encoded}")
                })?;
            registrations.push(registration);
        }
        *slot = Some(registrations);
        drop(slot);
        self.synchronize_user_setup_complete()
    }

    pub fn synchronize_user_setup_complete(&self) -> Result<(), String> {
        for user_id in self.users.live_user_ids()? {
            let complete = self.settings.user_setup_complete(user_id)?;
            self.owner.observe_user_setup_complete(
                i32::try_from(user_id)
                    .map_err(|_| format!("DevicePolicy user ID {user_id} exceeds signed range"))?,
                complete,
            )?;
        }
        Ok(())
    }

    fn on_change(&self, change: ContentObserverChange) -> Result<(), String> {
        for uri in change.uris {
            match uri.encoded() {
                USER_SETUP_COMPLETE_URI => self.synchronize_user_setup_complete()?,
                DEVICE_PROVISIONED_URI => {
                    self.owner.observe_device_provisioned_for_matched_path()?;
                }
                DEFAULT_INPUT_METHOD_URI => {
                    self.owner
                        .observe_default_input_method_changed_for_matched_path(change.user_id)?;
                }
                other => {
                    return Err(format!(
                        "DevicePolicy SetupContentObserver received unexpected URI {other:?}"
                    ));
                }
            }
        }
        Ok(())
    }
}

fn network_policy_internal() -> Result<NetworkPolicyManagerInternal, SystemServerInitTaskError> {
    NetworkPolicyManagerInternal::get().ok_or_else(|| {
        let failure = native_framework::native_binder_death::failure::status_to_callback_failure(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, None::<&str>));
        SystemServerInitTaskError::from_callback_failure(
            "NetworkPolicyManagerInternal is null".to_owned(), failure)
    })
}

/// The currently attached boot-phase branches. Phase 550 reads live migration inputs; the
/// other matched-path gates remain explicit. This adapter carries no mirrored policy data.
pub struct DevicePolicyMatchedBootPhaseEffects {
    owner: Arc<NativeDevicePolicySystemServerComposition>,
    observer: Arc<DevicePolicySetupContentObserver>,
    main_handler: Handler,
    app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
    usb: Arc<NativeUsbPortCurrentPathOwner>,
    system_user: NativeDevicePolicyUserLifecycleAdapter,
    device_config: SystemServerDeviceConfig,
    migration_users: Arc<DevicePolicyRecoveryUsers>,
}

impl DevicePolicyMatchedBootPhaseEffects {
    // Keep the original boot-phase owner injections and the shared migration inputs together.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        owner: Arc<NativeDevicePolicySystemServerComposition>,
        observer: Arc<DevicePolicySetupContentObserver>,
        main_handler: Handler,
        app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
        usb: Arc<NativeUsbPortCurrentPathOwner>,
        system_user: NativeDevicePolicyUserLifecycleAdapter,
        device_config: SystemServerDeviceConfig,
        migration_users: Arc<DevicePolicyRecoveryUsers>,
    ) -> Arc<Self> {
        Arc::new(Self {
            owner,
            observer,
            main_handler,
            app_standby,
            usb,
            system_user,
            device_config,
            migration_users,
        })
    }
}

impl DevicePolicyBootPhaseEffects for DevicePolicyMatchedBootPhaseEffects {
    fn on_lock_settings_ready_before_owner_mirror(&self) -> Result<(), DevicePolicyUserStartFailure> {
        // `onLockSettingsReady()` calls `handleStartUser(USER_SYSTEM)` before registering the
        // SetupContentObserver. Use the same recovered owner endpoint used by later SystemService
        // user callbacks so its state/effect ordering cannot diverge.
        self.system_user
            .on_user_starting(0)?;
        self.observer
            .register_and_synchronize(&self.main_handler)
            .map_err(|error| environment("SetupContentObserver", error))?;
        self.usb
            .apply_enabled_for_matched_path()
            .map_err(|error| environment("USB data signal", error))?;

        let admin_data = self
            .owner
            .boot_admin_data_for_matched_path()
            .map_err(|error| environment("boot admin data", error))?;

        // `loadAdminDataAsync` is one task on the existing SystemServerInitThreadPool. Preserve
        // AOSP's two reverse-user loops and the latch order; the returned Future is intentionally
        // not awaited, matching DPMS.
        let app_standby = Arc::clone(&self.app_standby);
        let _future = SystemServerInitThreadPool::submit("Load admin data", move || {
            for data in admin_data.iter().rev() {
                app_standby
                    .set_active_admin_apps(data.active_admin_packages.clone(), data.user_id)?;
            }
            app_standby.on_admin_data_available();
            for data in admin_data.iter().rev() {
                // Injector.getNetworkPolicyManagerInternal is a fresh LocalServices lookup
                // at each original call, not a constructor-time NPMS dependency.
                network_policy_internal()?.set_metered_restricted_packages_async(
                    &data.metered_restricted_packages,
                    data.user_id,
                ).map_err(|failure| SystemServerInitTaskError::from_callback_failure(
                    "NetworkPolicy setMeteredRestrictedPackagesAsync".to_owned(), failure))?;
            }
            network_policy_internal()?.on_admin_data_available();
            Ok(())
        })
        .map_err(|error| environment("SystemServerInitThreadPool admin task", error))?;
        Ok(())
    }

    fn on_lock_settings_ready_after_owner_mirror(&self) -> Result<(), DevicePolicyError> {
        if self.owner.has_organization_owned_profile() {
            return Err(DevicePolicyError::Environment(
                "managed-subscriptions phase left the matched no-COPE-profile path".to_owned(),
            ));
        }
        Ok(())
    }

    fn on_activity_manager_ready(&self) -> Result<(), DevicePolicyMigrationFailure> {
        if self.owner.has_organization_owned_profile() {
            return Err(Box::new(DevicePolicyError::Environment(
                "phase-550 profile migration left the matched no-owner path".to_owned(),
            )));
        }
        self.owner
            .migrate_policies_to_device_policy_engine(self)
            .map(|_| ())
    }

    fn on_boot_completed(&self) -> Result<(), DevicePolicyError> {
        self.owner
            .validate_boot_completed_for_matched_path()
            .map_err(|error| environment("boot-completed state", error))
    }
}

impl DevicePolicyMigrationSource for DevicePolicyMatchedBootPhaseEffects {
    fn permission_check_enabled(&self) -> Result<bool, DevicePolicyMigrationFailure> {
        self.device_config
            .get_boolean_snapshot(
                DEVICE_POLICY_NAMESPACE,
                "enable_permission_based_access",
                false,
            )
            .map(|snapshot| snapshot.value)
            .map_err(device_policy_original_status)
    }

    fn policy_engine_for_finance_enabled(&self) -> Result<bool, DevicePolicyMigrationFailure> {
        self.device_config
            .get_boolean_snapshot(DEVICE_POLICY_NAMESPACE, "enable_device_policy_engine", true)
            .map(|snapshot| snapshot.value)
            .map_err(device_policy_original_status)
    }

    fn user_ids(&self) -> Result<Vec<i32>, DevicePolicyMigrationFailure> {
        // Each call queries the original no-argument getUsers through this Context's same
        // cached UserManager. The DPMS owner decides each original query and identity scope.
        self.migration_users.manager
            .users()
            .map(|users| users.into_iter().map(|user| user.id).collect())
            .map_err(device_policy_original_status)
    }
}

/// Only constructor-retained cross-owner handles; no DPMS composition backreference/cycle,
/// copied policy state, lookup-time LPU construction or second UserManager cache.
pub struct DevicePolicyUserStartSource {
    context: native_framework::native_context_impl::NativeApplicationContext,
    lock_pattern_utils: native_framework::native_lock_pattern_utils::LockPatternUtils,
    packages: PackageDevicePolicyMirror,
    // Original DPMS.mIPackageManager: one constructor-captured AppGlobals.mPM lease.
    // The independent PackageManagerInternal protected-packages mirror is not this Binder.
    package_manager: native_framework::native_package_client::NativePackageClient,
    app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
    device_config: SystemServerDeviceConfig,
    migration_users: Arc<DevicePolicyRecoveryUsers>,
    main_handler: Handler,
}

/// The existing PolicyUpdateReceiver package query, without fabricating a receiver or an
/// identifier-only Intent payload. The complete receiver API remains a distinct unported owner.
pub struct DevicePolicyExistingPolicyUpdateSource {
    packages: Arc<crate::native_package_service::NativeDevicePolicyProfileBroadcastPackageAdapter>,
}

impl DevicePolicyExistingPolicyUpdateSource {
    pub fn new(packages: Arc<crate::native_package_service::NativeDevicePolicyProfileBroadcastPackageAdapter>) -> Self {
        Self { packages }
    }
}

impl crate::native_device_policy_state::DevicePolicyPolicyUpdateConsumer for DevicePolicyExistingPolicyUpdateSource {
    fn publish_policy_update(&self, update: &crate::native_device_policy_state::DevicePolicyUpdate)
        -> Result<(), DevicePolicyError> {
        let action = match update.kind {
            crate::native_device_policy_state::POLICY_UPDATE_SET_RESULT => "android.app.action.DEVICE_POLICY_SET_RESULT",
            crate::native_device_policy_state::POLICY_UPDATE_CHANGED_RESULT => "android.app.action.DEVICE_POLICY_CHANGED",
            _ => return Err(DevicePolicyError::IllegalState("Unknown PolicyUpdate action".to_owned())),
        };
        let intent = native_framework::native_intent::Intent::with_action(action);
        let _identity = BinderCallingIdentity::clear();
        // Same setPackage + GET_RECEIVERS + live direct-Boot query as the original Role-holder
        // consumer; this operation does not ask Role or use its holder as a replacement admin.
        let receivers = self.packages.query_role_holder_manifest_receivers_for_current_identity(
            &intent, &update.admin_package_name, update.user_id)?;
        if receivers.is_empty() {
            log::info!("Couldn't find any receivers that handle {action} in package {}", update.admin_package_name);
            return Ok(());
        }
        Err(DevicePolicyError::Environment(format!(
            "PolicyUpdateReceiver Native API payload/callback owner is not ported for {} ({:?})",
            update.admin_package_name, update.policy_key)))
    }
}
impl DevicePolicyUserStartSource {
    pub fn new(context: native_framework::native_context_impl::NativeApplicationContext,
        lock_pattern_utils: native_framework::native_lock_pattern_utils::LockPatternUtils,
        packages: PackageDevicePolicyMirror, app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
        device_config: SystemServerDeviceConfig, migration_users: Arc<DevicePolicyRecoveryUsers>,
        main_handler: Handler)
        -> Result<Arc<Self>, native_framework::native_handler_runtime::CallbackFailure> {
        let package_manager = native_framework::native_package_client::NativePackageClient::connect()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(Self { context, lock_pattern_utils, packages, package_manager, app_standby,
            device_config, migration_users, main_handler }))
    }
}
impl DevicePolicyUserStartReceiver for DevicePolicyUserStartSource {
    fn permission_check_enabled(&self) -> Result<bool, DevicePolicyUserStartFailure> {
        self.device_config.get_boolean_snapshot(DEVICE_POLICY_NAMESPACE,
            "enable_permission_based_access", false).map(|snapshot| snapshot.value)
            .map_err(device_policy_original_status)
    }
    fn policy_engine_for_finance_enabled(&self) -> Result<bool, DevicePolicyUserStartFailure> {
        self.device_config.get_boolean_snapshot(DEVICE_POLICY_NAMESPACE,
            "enable_device_policy_engine", true).map(|snapshot| snapshot.value)
            .map_err(device_policy_original_status)
    }
    fn headless_flag_enabled(&self) -> Result<bool, DevicePolicyUserStartFailure> {
        self.device_config.get_boolean_snapshot(DEVICE_POLICY_NAMESPACE, "headless", true)
            .map(|snapshot| snapshot.value).map_err(device_policy_original_status)
    }
    fn users(&self) -> Result<Vec<DevicePolicyUserStartUser>, DevicePolicyUserStartFailure> {
        self.migration_users.manager.users().map(|users| users.into_iter().map(|user|
            DevicePolicyUserStartUser { id: user.id,
                is_managed_profile: user.userType == "android.os.usertype.profile.MANAGED" }).collect())
            .map_err(device_policy_original_status)
    }
    fn profiles(&self, user: UserId)
        -> Result<Vec<DevicePolicyUserStartUser>, DevicePolicyUserStartFailure> {
        self.migration_users.manager.profiles(user).map(|users|
            users.into_iter().map(|user| DevicePolicyUserStartUser { id: user.id,
                is_managed_profile: user.userType == "android.os.usertype.profile.MANAGED" }).collect())
            .map_err(device_policy_original_status)
    }
    fn main_user_id(&self) -> Result<Option<UserId>, DevicePolicyUserStartFailure> {
        self.migration_users.manager.main_user_id().map_err(device_policy_original_status)
    }
    fn set_maximum_screen_off_timeout(&self, user: UserId, time: i64)
        -> Result<(), DevicePolicyUserStartFailure> {
        let power = crate::native_power::PowerManagerInternal::get()
            .ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure())
                as DevicePolicyUserStartFailure)?;
        power.set_maximum_screen_off_timeout_from_device_admin(user, time)
            .map_err(|failure| Box::new(failure) as DevicePolicyUserStartFailure)
    }
    fn package_installed(&self, package: &str, user: UserId, remote_message: &'static str)
        -> Result<Option<bool>, DevicePolicyUserStartFailure> {
        match self.package_manager.package_info(package, 0, user) {
            Ok(info) => Ok(Some(info.is_some())),
            Err(status) => {
                if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                    return Err(device_policy_original_status(status));
                }
                let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                let cause = native_throwable_sdk::retained_cause(&failure)
                    .ok_or_else(|| Box::new(failure.clone()) as DevicePolicyUserStartFailure)?;
                unsafe { native_framework::native_log_wtf::wtf_exception(
                    native_framework::native_log_output::SYSTEM, "DevicePolicyManager",
                    remote_message, cause) }
                    .map_err(|error| Box::new(error.into_callback_failure())
                        as DevicePolicyUserStartFailure)?;
                Ok(None)
            }
        }
    }
    fn policy_state_changed(&self, user: UserId) -> Result<(), DevicePolicyUserStartFailure> {
        let intent = native_framework::native_intent::Intent {
            action: Some("android.app.action.DEVICE_POLICY_MANAGER_STATE_CHANGED".to_owned()),
            flags: 0x4000_0000, // FLAG_RECEIVER_REGISTERED_ONLY
            ..native_framework::native_intent::Intent::default()
        };
        self.context.send_broadcast_as_user_delivery_options(intent, user, None,
            1, true) // DELIVERY_GROUP_POLICY_MOST_RECENT / DEFERRAL_POLICY_UNTIL_ACTIVE
            .map_err(|failure| Box::new(failure) as DevicePolicyUserStartFailure)
    }
    fn password_expiration_handler(&self) -> Handler { self.main_handler.clone() }
    fn current_time_millis(&self) -> i64 { native_system::current_time_millis() }
    fn update_password_expiration_alarm(&self, user: UserId, alarm_time: i64)
        -> Result<(), DevicePolicyUserStartFailure> {
        // Keep null manager as the original field evaluation result. Its dereference
        // occurs only after getBroadcastAsUser, not before the PendingIntent effects.
        let alarm = self.context.alarm_manager().map_err(device_policy_original_status)?;
        let context = self.context.for_application_attach();
        let operation = native_framework::native_pending_intent_client::get_broadcast_as_user_action(
            &context, 5571, Some("com.android.server.ACTION_EXPIRED_PASSWORD_NOTIFICATION"),
            (1 << 30) | (1 << 27) | (1 << 26), user)
            .map_err(|failure| Box::new(failure) as DevicePolicyUserStartFailure)?;
        let alarm = alarm.ok_or_else(|| Box::new(native_throwable_sdk::null_pointer_failure())
            as DevicePolicyUserStartFailure)?;
        alarm.cancel_pending_intent_nullable(operation.as_ref()).map_err(device_policy_original_status)?;
        if alarm_time != 0 {
            return Err(Box::new(native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "DPMS password expiration AlarmManager.set(RTC) is not paired"))));
        }
        Ok(())
    }
    fn is_managed_profile(&self, user: UserId) -> Result<bool, DevicePolicyUserStartFailure> {
        // DPMS.isManagedProfile uses getUserInfo, not UserManager's profile-type PIC. The
        // owner retains the helper's original cleanCallingIdentity scope around this call.
        self.migration_users.manager.user_info(user).map(|info| info.map_or(false, |info|
            info.userType == "android.os.usertype.profile.MANAGED"))
            .map_err(device_policy_original_status)
    }
    fn profile_parent_id(&self, user: UserId) -> Result<UserId, DevicePolicyUserStartFailure> {
        self.migration_users.manager.get_profile_parent(user)
            .map(|parent| parent.map_or(user, |parent| parent.id))
            .map_err(device_policy_original_status)
    }
    fn local_profile_parent_id(&self, user: UserId) -> Result<UserId, DevicePolicyUserStartFailure> {
        self.migration_users.users.profile_parent_id(user)
            .map_err(|error| Box::new(environment("UserManagerInternal profile parent", error))
                as DevicePolicyUserStartFailure)
    }
    fn separate_profile_challenge_enabled(&self, user: UserId)
        -> Result<bool, DevicePolicyUserStartFailure> {
        native_framework::native_lock_pattern_utils::is_separate_profile_challenge_enabled(
            &self.lock_pattern_utils, user).map_err(|failure| Box::new(failure)
                as DevicePolicyUserStartFailure)
    }
    fn authorize_password_quality_query(&self, user: UserId)
        -> Result<(), DevicePolicyUserStartFailure> {
        if user < 0 {
            return Err(device_policy_original_status(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Invalid userId"))));
        }
        let uid = native_framework::native_binder_process::calling_uid() as i32;
        // Original hasFullCrossUsersPermission short-circuits same user, system appId and root
        // appId before this Context's live calling-or-self permission query.
        if user == native_framework::native_user_handle::get_user_id(uid)
            || uid % 100_000 == 1_000 || uid % 100_000 == 0 {
            return Ok(());
        }
        if self.context.check_calling_or_self_permission(
            "android.permission.INTERACT_ACROSS_USERS_FULL")
            .map_err(device_policy_original_status)? == 0 { return Ok(()); }
        Err(device_policy_original_status(binder::Status::new_exception_str(
            binder::ExceptionCode::SECURITY, Some("Calling identity is not authorized"))))
    }
    fn set_owner_protected_packages(&self, user: UserId, packages: Option<&[String]>)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.packages.set_owner_protected_packages(user, packages)
            .map_err(|error| Box::new(environment("Package protected packages", error))
                as DevicePolicyUserStartFailure)
    }
    fn set_admin_protected_packages(&self, user: UserId, packages: Option<&[String]>)
        -> Result<(), DevicePolicyUserStartFailure> {
        self.app_standby.set_admin_protected_packages(
            packages.map(|packages| packages.iter().cloned().collect()), user);
        Ok(())
    }
    fn update_screen_capture_disabled(&self) -> Result<(), DevicePolicyUserStartFailure> {
        post_screen_capture_refresh(&self.main_handler, "DevicePolicyManager")
            .map_err(|failure| Box::new(failure) as DevicePolicyUserStartFailure)
    }
    fn update_network_preferences(&self, _user: UserId, _configs: Option<&[DevicePolicyBundle]>)
        -> Result<(), DevicePolicyUserStartFailure> {
        Err(Box::new(environment("Connectivity preferential network preferences",
            "original receiver is unfinished")))
    }
    fn update_managed_shortcut_overrides(&self) -> Result<(), DevicePolicyUserStartFailure> {
        Err(Box::new(environment("managed shortcut overrides",
            "original receiver is unfinished")))
    }
}


fn post_screen_capture_refresh(handler: &Handler, tag: &'static str)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    use native_framework::native_handler_runtime::{CallbackFailure, HandlerError};
    let posted = HandlerExecutor::new(handler).execute_fallible(move || {
        let result = (|| {
            // Original non-cached ServiceManager lookup, then Stub.asInterface.
            // ServiceManager owns its own RemoteException catch independently.
            let binder = native_framework::native_framework_service_manager::get_service("window")
                .map_err(CallbackFailure::new)?;
            let service = native_framework::native_window_manager_global_client::WindowManagerInterface::from_binder(binder)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.refresh_screen_capture_disabled()
        })();
        match result {
            Err(failure) => {
                // Membership comes only from this same retained Throwable. The
                // synthetic transport scalar is not consulted when an original
                // lease exists, and opaque/unavailable originals are not caught.
                let status = native_framework::native_binder_death::failure::callback_failure_with_status(
                    failure.clone(), binder::Status::from(binder::StatusCode::UNKNOWN_ERROR));
                if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                    return Err(failure);
                }
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| failure.clone())?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &tag.to_utf16_vec(),
                    &"Unable to notify WindowManager.".to_utf16_vec(), readout) }
                    .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
            }
            Ok(()) => Ok(()),
        }
    });
    // Handler.post's false is ignored by both original writers; it is not
    // HandlerExecutor.execute's RejectedExecutionException contract.
    match posted {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(HandlerError::CallbackFailed(failure)) => Err(failure),
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

fn device_policy_original_status(status: binder::Status) -> DevicePolicyMigrationFailure {
    Box::new(
        native_framework::native_binder_death::failure::status_to_callback_failure(status),
    )
}

fn unavailable<T>(edge: &str) -> Result<T, DevicePolicyError> {
    Err(DevicePolicyError::Environment(format!(
        "DevicePolicy {edge} is outside the attached constructor-recovery path"
    )))
}

fn environment(owner: &str, error: impl std::fmt::Display) -> DevicePolicyError {
    DevicePolicyError::Environment(format!("{owner} projection failed: {error}"))
}

/// The exact live User and Account projections reached by the matched DPMS boot scan.
/// Authenticator feature sessions remain an explicit later branch because the sealed workload
/// has no accounts; encountering one changes the runtime path and must attach Account's real
/// authenticator-session closure before proceeding.
pub struct DevicePolicyAccountCompatibilityBridge {
    users: UserSnapshotAuthority,
    context: native_framework::native_context_impl::NativeApplicationContext,
}

impl DevicePolicyAccountCompatibilityBridge {
    pub fn new(users: UserSnapshotAuthority, context: native_framework::native_context_impl::NativeApplicationContext) -> Self {
        Self { users, context }
    }
}

impl DevicePolicyAccountCompatibilitySource for DevicePolicyAccountCompatibilityBridge {
    fn user_ids_excluding_dying(&self) -> Vec<i32> {
        self.users.users_excluding_dying_ids()
    }

    fn accounts(&self, user_id: i32) -> binder::Result<Vec<DevicePolicyAccount>> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("negative user ID {user_id}"))))?;
        self.context.create_system_context_as_user(user_id).account_manager()
            .and_then(|manager| manager.ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("AccountManager is null"))))
            .and_then(|manager| manager.get_accounts())
            .map(|accounts| {
                accounts
                    .into_iter()
                    .map(|account| DevicePolicyAccount {
                        name: account.name,
                        account_type: account.account_type,
                    })
                    .collect()
            })
    }

    fn has_features(
        &self,
        user_id: i32,
        account: &DevicePolicyAccount,
        features: &[&str],
    ) -> Result<bool, DevicePolicyError> {
        Err(DevicePolicyError::Environment(format!(
            "DevicePolicy Account feature session for user {user_id}, account type {:?}, features {features:?} is outside the matched zero-account boot path",
            account.account_type
        )))
    }
}

/// The Package facts needed by the matched recovery path plus the exact internal-caller check.
///
/// Public Binder readiness intentionally remains closed because Permission-backed checks and
/// receiver resolution have not yet been attached to this adapter.
pub struct DevicePolicyRecoveryIdentity {
    packages: PackageSnapshotAuthority,
    device_config: SystemServerDeviceConfig,
    context: native_framework::native_context_impl::NativeApplicationContext,
    system_server_pid: i32,
}

impl DevicePolicyRecoveryIdentity {
    pub fn new(
        packages: PackageSnapshotAuthority,
        device_config: SystemServerDeviceConfig,
        context: native_framework::native_context_impl::NativeApplicationContext,
        system_server_pid: i32,
    ) -> Self {
        Self {
            packages,
            device_config,
            context,
            system_server_pid,
        }
    }
}

impl DevicePolicyIdentity for DevicePolicyRecoveryIdentity {
    fn validate_package_name(&self, package_name: &str) -> Result<(), DevicePolicyError> {
        self.packages
            .user_validate_package_name(package_name)
            .map_err(|error| environment("Package name", error))
    }

    fn package_belongs_to_uid(
        &self,
        _caller: DevicePolicyCaller,
        _package_name: &str,
        _user_id: UserId,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("caller-sensitive Package UID membership")
    }

    fn uid_for_package(
        &self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<Option<u32>, DevicePolicyError> {
        self.packages
            .user_package_uid(package_name, user_id)
            .map_err(|error| environment("Package UID", error))
    }

    fn packages_for_uid(&self, uid: u32)
        -> Result<Option<Vec<String>>, crate::native_device_policy_state::DevicePolicyPackagesForUidFailure> {
        use crate::native_device_policy_state::DevicePolicyPackagesForUidFailure as Failure;
        fn original(status: binder::Status) -> Failure {
            let remote = status.local_exception().map_or_else(
                || status.is_remote_transport_failure(),
                |original| native_framework::native_binder_death::failure::
                    original_remote_exception_local(original).is_some());
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
            if remote { Failure::Remote(failure) } else { Failure::Original(failure) }
        }
        let package = native_framework::native_package_client::NativePackageClient::connect()
            .map_err(original)?.ok_or_else(|| Failure::Original(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
        native_framework::native_package_client::NativePackageClient::package_names_for_uid_on_binder(
            package.retained_binder(), uid as i32).map_err(original)
    }

    fn has_calling_permission(
        &self,
        _caller: DevicePolicyCaller,
        _permission: &str,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("calling-permission check")
    }

    fn check_calling_or_self_permission_original(&self, permission: &str)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.context.check_calling_or_self_permission(permission).map(|value| value == 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn has_permission_for_pid_uid(
        &self,
        _permission: &str,
        _pid: i32,
        _uid: u32,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("PID/UID permission check")
    }

    fn package_has_permission(
        &self,
        _permission: &str,
        _package_name: &str,
        _user_id: UserId,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("Package permission check")
    }

    fn device_policy_permission_check_enabled(&self) -> Result<bool, DevicePolicyError> {
        self.device_config
            .get_boolean_snapshot(
                DEVICE_POLICY_NAMESPACE,
                "enable_permission_based_access",
                false,
            )
            .map(|snapshot| snapshot.value)
            .map_err(|error| environment("DeviceConfig permission gate", error))
    }

    fn policy_engine_for_finance_enabled(&self) -> Result<bool, DevicePolicyError> {
        self.device_config
            .get_boolean_snapshot(DEVICE_POLICY_NAMESPACE, "enable_device_policy_engine", true)
            .map(|snapshot| snapshot.value)
            .map_err(|error| environment("DeviceConfig policy-engine gate", error))
    }

    fn screen_capture_finance_flags(&self) -> Arc<dyn crate::native_device_policy_state::DevicePolicyFinanceFlags> {
        Arc::new(DevicePolicyScreenCaptureFinanceFlags(self.device_config.clone()))
    }

    fn is_default_device_policy_management_role_holder(
        &self,
        _package_name: &str,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("default management-role qualification")
    }

    fn is_native_system_server(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<bool, DevicePolicyError> {
        Ok(caller.uid == 1_000 && caller.pid == self.system_server_pid)
    }

    fn resolve_device_admin(
        &self,
        _user_id: UserId,
        _component: &ComponentName,
    ) -> Result<Option<ResolvedDeviceAdmin>, DevicePolicyError> {
        unavailable("Package device-admin receiver resolution")
    }

    fn platform_suspended_packages(
        &self,
        _user_id: UserId,
    ) -> Result<Vec<String>, DevicePolicyError> {
        unavailable("Package suspended-package upgrade source")
    }
}

/// Exact UserManagerInternal snapshot reads reached by DevicePolicy's current boot path.
///
/// Unlock state remains owned by D03's UserController and provisioning decisions retain their
/// explicit fail-closed gates below.  This adapter carries no copied User state: every supported
/// query takes one read from User's live registry.
pub struct DevicePolicyRecoveryUsers {
    users: UserSnapshotAuthority,
    manager: native_framework::native_context_impl::NativeContextUserManager,
}

impl DevicePolicyRecoveryUsers {
    pub fn new(users: UserSnapshotAuthority, manager: native_framework::native_context_impl::NativeContextUserManager) -> Self {
        Self { users, manager }
    }
}

impl DevicePolicyUsers for DevicePolicyRecoveryUsers {
    fn managed_profiles_for_subscription_policy(&self) -> Result<Vec<UserId>, DevicePolicyError> {
        self.manager.users().map(|users| users.into_iter()
            .filter(|user| user.userType == "android.os.usertype.profile.MANAGED")
            .map(|user| user.id).collect())
            .map_err(|error| environment("UserManager.getUsers", error))
    }
    fn user_exists(&self, user_id: UserId) -> Result<bool, DevicePolicyError> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| DevicePolicyError::Environment(format!("negative user ID {user_id}")))?;
        self.users
            .exists(user_id)
            .map_err(|error| environment("User existence", error))
    }

    fn user_unlocked(&self, _user_id: UserId) -> Result<bool, DevicePolicyError> {
        unavailable("User unlock query")
    }

    fn is_managed_profile(&self, user_id: UserId) -> Result<bool, DevicePolicyError> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| DevicePolicyError::Environment(format!("negative user ID {user_id}")))?;
        self.users
            .user_record(user_id)
            .map(|record| record.map_or(false, |record| record.is_managed_profile()))
            .map_err(|error| environment("User managed-profile", error))
    }

    fn parent_of(&self, user_id: UserId) -> Result<Option<UserId>, DevicePolicyError> {
        let unsigned_user_id = u32::try_from(user_id)
            .map_err(|_| DevicePolicyError::Environment(format!("negative user ID {user_id}")))?;
        let Some(record) = self
            .users
            .user_record(unsigned_user_id)
            .map_err(|error| environment("User profile-parent", error))?
        else {
            return Ok(None);
        };
        if record.profile_group_id < 0 || record.profile_group_id == user_id {
            return Ok(None);
        }
        let parent_id = record.profile_group_id;
        self.users
            .exists(u32::try_from(parent_id).map_err(|_| {
                DevicePolicyError::Environment(format!(
                    "negative User profile-parent ID {parent_id}"
                ))
            })?)
            .map(|exists| exists.then_some(parent_id))
            .map_err(|error| environment("User profile-parent existence", error))
    }

    fn can_set_device_owner(
        &self,
        _user_id: UserId,
        _admin: &ComponentName,
        _caller_is_adb: bool,
        _admin_test_only: bool,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("device-owner provisioning qualification")
    }

    fn can_set_profile_owner(
        &self,
        _user_id: UserId,
        _admin: &ComponentName,
        _caller_is_adb: bool,
        _admin_test_only: bool,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("profile-owner provisioning qualification")
    }

    fn can_mark_profile_owner_organization_owned(
        &self,
        _user_id: UserId,
        _admin: &ComponentName,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("organization-owned profile qualification")
    }

    fn is_valid_user_restriction(&self, _restriction: &str) -> Result<bool, DevicePolicyError> {
        unavailable("User restriction catalog")
    }

    fn users_affected_by_global_policy(
        &self,
        _user_id: UserId,
    ) -> Result<Vec<UserId>, DevicePolicyError> {
        unavailable("global-policy User topology")
    }

    fn inheriting_profiles_of(
        &self,
        parent_user_id: UserId,
    ) -> Result<Vec<UserId>, DevicePolicyError> {
        let _identity = BinderCallingIdentity::clear();
        let mut result = Vec::new();
        for child in self.manager.profiles(parent_user_id)
            .map_err(|error| environment("UserManager.getProfiles", error))? {
            if child.id == parent_user_id { continue; }
            let parent = self.manager.get_profile_parent(child.id)
                .map_err(|error| environment("UserManager.getProfileParent", error))?;
            if parent.map_or(false, |parent| parent.id == parent_user_id)
                && self.users.inherit_device_policy_from_parent(child.id)
                    .map_err(|error| environment("UserProperties inheritDevicePolicy", error))? == Some(true) {
                result.push(child.id);
            }
        }
        Ok(result)
    }

    fn may_bypass_device_policy_management_role_qualification(
        &self,
    ) -> Result<bool, DevicePolicyError> {
        unavailable("User/Account role qualification")
    }

    fn user_ids_for_financing_state_changed(&self) -> Result<Vec<UserId>, DevicePolicyError> {
        unavailable("financing-state User fanout")
    }

    fn legacy_application_restrictions(
        &self,
        _user_id: UserId,
        _package_name: &str,
    ) -> Result<Option<DevicePolicyBundle>, DevicePolicyError> {
        unavailable("legacy User application restrictions")
    }
}

/// EnforcingAdmin's original live RoleManagerLocal read during persisted-engine recovery.
/// The handle shares Role's existing per-user state; it owns no holder cache or listener.
pub struct DevicePolicyRecoveryRoles {
    local: RoleManagerLocal,
}

impl DevicePolicyRecoveryRoles {
    pub fn new(local: RoleManagerLocal) -> Self {
        Self { local }
    }
}

impl DevicePolicyRoles for DevicePolicyRecoveryRoles {
    fn roles_for_package(
        &self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<BTreeSet<String>, DevicePolicyError> {
        // EnforcingAdmin.getRoles copies RoleManagerLocal.getRolesAndHolders and selects the
        // roles containing this package. No Binder identity change or permission gate occurs.
        self.local.get_roles_and_holders(user_id as u32)
            .map(|roles| roles.into_iter()
                .filter(|role| role.holders().iter().any(|holder| holder == package_name))
                .map(|role| role.name().to_owned()).collect())
            .map_err(|error| environment("persisted Role authority refresh", error))
    }

    fn role_holders(
        &self,
        _role_name: &str,
        _user_id: UserId,
    ) -> Result<Vec<String>, DevicePolicyError> {
        unavailable("Role holder query")
    }

    fn remove_role_holder(
        &self,
        _role_name: &str,
        _package_name: &str,
        _user_id: UserId,
    ) -> Result<(), DevicePolicyError> {
        unavailable("Role holder mutation")
    }
}

// Only a stateless handle to the original DeviceConfig authority is retained by
// an escaping cache. It does not root the DPMS identity's PMS projections and
// never stores a Finance flag value; every query retains the original default.
struct DevicePolicyScreenCaptureFinanceFlags(SystemServerDeviceConfig);
impl crate::native_device_policy_state::DevicePolicyFinanceFlags for DevicePolicyScreenCaptureFinanceFlags {
    fn screen_capture_policy_engine_enabled(&self)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.0.get_boolean_snapshot(DEVICE_POLICY_NAMESPACE, "enable_device_policy_engine", true)
            .map(|snapshot| snapshot.value)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
}

/// The current persisted PolicyEnforcerCallbacks path. Both protection stores remain owned by
/// their original services; no resolved policy or secondary protection registry is retained here.
pub struct DevicePolicyRecoveryEnginePolicies {
    packages: PackageDevicePolicyMirror,
    app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
}

impl DevicePolicyRecoveryEnginePolicies {
    pub fn new(packages: PackageDevicePolicyMirror,
        app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>) -> Self {
        Self { packages, app_standby }
    }
}

impl DevicePolicyEnginePolicyConsumer for DevicePolicyRecoveryEnginePolicies {
    fn enforce_engine_policy(&self, policy: &DevicePolicyResolvedPolicy)
        -> Result<(), crate::native_device_policy_state::DevicePolicyEnginePolicyFailure> {
        if policy.identifier == "screenCaptureDisabled" {
            let disabled = match &policy.value {
                None => false,
                Some(DevicePolicyPropertyValue::Boolean(value)) => *value,
                _ => return Err(Box::new(DevicePolicyError::Environment(
                    "screenCaptureDisabled has a non-Boolean value".to_owned()))),
            };
            let user = if policy.global { -1 } else { policy.user_id };
            let _identity = BinderCallingIdentity::clear();
            let cache = native_framework::native_local_services::device_policy_cache()
                .map_err(|error| Box::new(native_framework::native_handler_runtime::CallbackFailure::new(error))
                    as crate::native_device_policy_state::DevicePolicyEnginePolicyFailure)?;
            if let Some(cache) = cache {
                if let Some(cache) = cache.original_instance()
                    .downcast_ref::<crate::native_device_policy_state::DevicePolicyCache>() {
                    cache.set_screen_capture_disallowed_user_in_policy_engine(user, disabled);
                    let background = native_framework::native_background_thread::BackgroundThread::process_shared()
                        .map_err(|error| Box::new(native_framework::native_handler_runtime::callback_failure_from_io(error))
                            as crate::native_device_policy_state::DevicePolicyEnginePolicyFailure)?;
                    post_screen_capture_refresh(&background.handler(), "PolicyEnforcerCallbacks")
                        .map_err(|error| Box::new(error)
                            as crate::native_device_policy_state::DevicePolicyEnginePolicyFailure)?;
                }
            }
            return Ok(());
        }
        (|| {
        if policy.identifier != "userControlDisabledPackages" {
            return unavailable("persisted policy enforcer");
        }
        let packages = match &policy.value {
            None | Some(DevicePolicyPropertyValue::Strings(None)) => None,
            Some(DevicePolicyPropertyValue::Strings(Some(packages))) => Some(packages.as_slice()),
            _ => return Err(DevicePolicyError::Environment(
                "userControlDisabledPackages has a non-StringSet value".to_owned())),
        };
        let user_id = if policy.global { -1 } else { policy.user_id };
        // PolicyEnforcerCallbacks uses one withCleanCallingIdentity around ordered PMS then
        // UsageStats/AppStandby calls. RAII restores identity even if the first owner fails.
        let _identity = BinderCallingIdentity::clear();
        self.packages.set_owner_protected_packages(user_id, packages)
            .map_err(|error| environment("Package protected packages", error))?;
        self.app_standby.set_admin_protected_packages(
            packages.map(|packages| packages.iter().cloned().collect()), user_id);
        Ok(())
        })().map_err(|error| Box::new(error)
            as crate::native_device_policy_state::DevicePolicyEnginePolicyFailure)
    }
}

pub struct DevicePolicyPackageOwnerBridge {
    mirror: PackageDevicePolicyMirror,
}

impl DevicePolicyPackageOwnerBridge {
    pub fn new(mirror: PackageDevicePolicyMirror) -> Self {
        Self { mirror }
    }
}

impl DevicePolicyPackageOwnerConsumer for DevicePolicyPackageOwnerBridge {
    fn set_device_and_profile_owner_packages(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError> {
        let device_owner = owners
            .device_owner
            .as_ref()
            .map(|owner| (owner.user_id, owner.admin.package_name().to_owned()));
        let profile_owners = owners
            .profile_owners
            .iter()
            .map(|(user_id, owner)| (*user_id, owner.admin.package_name().to_owned()))
            .collect::<BTreeMap<_, _>>();
        self.mirror
            .set_device_and_profile_owner_packages(device_owner, profile_owners)
            .map_err(|error| environment("Package owner mirror", error))
    }
}

pub struct DevicePolicyUserOwnerBridge {
    mirror: NativeUserDevicePolicyMirror,
}

impl DevicePolicyUserOwnerBridge {
    pub fn new(mirror: NativeUserDevicePolicyMirror) -> Self {
        Self { mirror }
    }
}

impl DevicePolicyUserOwnerConsumer for DevicePolicyUserOwnerBridge {
    fn set_device_and_profile_owner_users(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError> {
        self.mirror
            .set_device_and_profile_owner_users(
                owners.device_owner.is_some(),
                &owners.profile_owners.keys().copied().collect(),
            )
            .map_err(|error| environment("User owner mirror", error))
    }
}

fn device_owner_uid(
    packages: &PackageSnapshotAuthority,
    owners: &DevicePolicyOwnerState,
) -> Result<i32, DevicePolicyError> {
    let Some(owner) = owners.device_owner.as_ref() else {
        return Ok(-1);
    };
    packages
        .device_policy_owner_package_uid(owner.admin.package_name(), owner.user_id)
        .map(|uid| uid.unwrap_or(-1))
        .map_err(|error| environment("Package device-owner UID", error))
}

pub struct DevicePolicyActivityManagerOwnerBridge {
    packages: PackageSnapshotAuthority,
    mirror: ActivityManagerDevicePolicyOwnerMirror,
}

impl DevicePolicyActivityManagerOwnerBridge {
    pub fn new(
        packages: PackageSnapshotAuthority,
        mirror: ActivityManagerDevicePolicyOwnerMirror,
    ) -> Self {
        Self { packages, mirror }
    }
}

impl DevicePolicyActivityManagerOwnerConsumer for DevicePolicyActivityManagerOwnerBridge {
    fn set_device_and_profile_owner_uids(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError> {
        let device_owner_uid = device_owner_uid(&self.packages, owners)?;
        let mut profile_owner_uids = BTreeSet::new();
        for owner in owners.profile_owners.values() {
            if let Some(uid) = self
                .packages
                .device_policy_owner_package_uid(owner.admin.package_name(), owner.user_id)
                .map_err(|error| environment("Package profile-owner UID", error))?
            {
                profile_owner_uids.insert(uid);
            }
        }
        self.mirror
            .set_device_and_profile_owner_uids(device_owner_uid, profile_owner_uids)
            .map_err(|error| environment("ActivityManager owner mirror", error))
    }
}

pub struct DevicePolicyActivityTaskManagerOwnerBridge {
    packages: PackageSnapshotAuthority,
    authority: Arc<ActivityTaskManagerAuthority>,
}

impl DevicePolicyActivityTaskManagerOwnerBridge {
    pub fn new(
        packages: PackageSnapshotAuthority,
        authority: Arc<ActivityTaskManagerAuthority>,
    ) -> Self {
        Self {
            packages,
            authority,
        }
    }
}

impl DevicePolicyActivityTaskManagerOwnerConsumer for DevicePolicyActivityTaskManagerOwnerBridge {
    fn set_device_and_profile_owner_uids(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError> {
        let device_owner_uid = device_owner_uid(&self.packages, owners)?;
        let mut profile_owner_uids = BTreeSet::new();
        for owner in owners.profile_owners.values() {
            let uid = self
                .packages
                .device_policy_owner_package_uid(owner.admin.package_name(), owner.user_id)
                .map_err(|error| environment("Package profile-owner UID", error))?
                .unwrap_or(-1);
            profile_owner_uids.insert(uid);
        }
        self.authority
            .set_device_and_profile_owner_uids(device_owner_uid, profile_owner_uids)
            .map_err(|error| environment("ActivityTaskManager owner mirror", error))
    }
}

/// DPMS's single API-34 registered `BroadcastReceiver` identity. Integration registers this one
/// object three times on D03's canonical BroadcastQueue. Only package/account branches whose
/// original owner endpoints already exist are executable here; the remaining actions stay
/// explicit failures until their exact DPMS runtime effects are attached.
pub struct DevicePolicyRegisteredReceiver {
    account: NativeDevicePolicyAccountLifecycleAdapter,
    package: NativeDevicePolicyPackageLifecycleAdapter,
}

impl DevicePolicyRegisteredReceiver {
    pub fn new(
        account: NativeDevicePolicyAccountLifecycleAdapter,
        package: NativeDevicePolicyPackageLifecycleAdapter,
    ) -> Self {
        Self { account, package }
    }

    fn package_facts(delivery: &BroadcastDelivery) -> Result<(String, i32, bool), String> {
        let package_name = delivery
            .intent
            .data
            .scheme_specific_part
            .as_deref()
            .filter(|package_name| !package_name.is_empty())
            .ok_or_else(|| "DevicePolicy package broadcast omitted package: data".to_owned())?
            .to_owned();
        let (user_id, replacing) = if delivery.owner_payload.is_empty() {
            (delivery.sending_user_id, false)
        } else if delivery.owner_payload.starts_with(b"NPIU") {
            let decoded =
                PackageInstallUserBroadcastPayloadCodec::decode_bytes(&delivery.owner_payload)?;
            let replacing = match decoded.extras() {
                PackageInstallDecodedBroadcastExtras::Install(extras) => {
                    extras.replacing().unwrap_or(false)
                }
                PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => {
                    extras.replacing()
                }
                PackageInstallDecodedBroadcastExtras::None => false,
            };
            (decoded.user_id(), replacing)
        } else if delivery.owner_payload.starts_with(b"NPRU") {
            let decoded = PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode_bytes(
                &delivery.owner_payload,
            )?;
            let replacing = match decoded.extras() {
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                    extras.replacing().unwrap_or(false)
                }
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(
                    extras,
                ) => extras.replacing(),
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => false,
            };
            (decoded.user_id(), replacing)
        } else {
            return Err(
                "DevicePolicy package broadcast received an unknown Package-owned extras schema"
                    .to_owned(),
            );
        };
        Ok((package_name, user_id, replacing))
    }
}

impl NativeBroadcastReceiver for DevicePolicyRegisteredReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().unwrap_or("");
        if action == "android.intent.action.USER_SWITCHED" {
            return self.package.on_registered_user_switched().map_err(Into::into);
        }
        if matches!(
            action,
            "android.intent.action.TIME_SET" | "android.intent.action.DATE_CHANGED"
        ) {
            return self.package.on_registered_time_or_date_changed().map_err(Into::into);
        }
        if action == "android.intent.action.BOOT_COMPLETED" {
            let user = delivery.intent.extra_user_handle.unwrap_or(delivery.sending_user_id);
            self.account.on_accounts_changed()
                .map_err(|error| native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original(
                    error.into_callback_failure()))?;
            return self.package.on_registered_boot_completed(user).map_err(Into::into);
        }
        if matches!(action, "android.intent.action.USER_STARTED" | "android.intent.action.USER_UNLOCKED") {
            let user = delivery.intent.extra_user_handle.unwrap_or(delivery.sending_user_id);
            return self.package.on_registered_user_broadcast(user,
                action == "android.intent.action.USER_STARTED").map_err(|failure| {
                    match failure.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
                        Ok(original) => (*original).into(),
                        Err(error) => native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original(
                            native_framework::native_handler_runtime::CallbackFailure::from_boxed(error)),
                    }
                });
        }
        match delivery.intent.action.as_deref().unwrap_or("") {
            // This DPMS adapter still formats its legacy owner failures; the shared receiver
            // interface can now carry originals, but this boundary is not yet migrated.
            "android.accounts.LOGIN_ACCOUNTS_CHANGED" => self.account.on_accounts_changed()
                .map_err(|error| error.to_string()),
            "android.intent.action.PACKAGE_CHANGED" => {
                let (package_name, user_id, _) = Self::package_facts(delivery)?;
                self.package
                    .on_package_changed(&package_name, user_id)
                    .map_err(|error| format!("DevicePolicy PACKAGE_CHANGED failed: {error:?}"))
            }
            "android.intent.action.PACKAGE_ADDED" => {
                let (package_name, user_id, replacing) = Self::package_facts(delivery)?;
                if replacing {
                    self.package
                        .on_package_changed(&package_name, user_id)
                        .map_err(|error| {
                            format!("DevicePolicy replacement PACKAGE_ADDED failed: {error:?}")
                        })
                } else {
                    self.package
                        .on_package_added(&package_name, user_id)
                        .map_err(|error| format!("DevicePolicy PACKAGE_ADDED failed: {error:?}"))
                }
            }
            "android.intent.action.PACKAGE_REMOVED" => {
                let (package_name, user_id, replacing) = Self::package_facts(delivery)?;
                if replacing {
                    Ok(())
                } else {
                    self.package
                        .on_package_removed(&package_name, user_id)
                        .map_err(|error| {
                            format!("DevicePolicy PACKAGE_REMOVED failed: {error:?}")
                        })
                }
            }
            "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE" => self
                .package
                .on_package_inventory_changed(delivery.sending_user_id)
                .map_err(|error| {
                    format!("DevicePolicy external-package reconciliation failed: {error:?}")
                }),
            action => Err(format!(
                "DevicePolicy registered receiver action {action:?} reached before its owner-local runtime semantics were attached"
            )),
        }.map_err(Into::into)
    }
}
