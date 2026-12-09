// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager's production component-owner construction boundary.
//!
//! ProcessList is created earlier by [`ActivityManagerProcessOwner`]. This module constructs the
//! real ActiveServices authority at AMS's pre-PMS phase, then attaches Package/Permission/AppOps
//! policy at their later live phases without changing authority or Handler/Looper identity.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::attach_policy::{ActivityManagerConstantsAuthority, ServiceRestartConfigChange};
#[path = "component_alias.rs"]
pub(crate) mod component_alias;
use crate::native_activity_manager_runtime::app_profiler::{
    ActivityManagerCameraAppOpsSource, AppProfiler, ProcessStatsDirectLease};
use super::backup_record::{
    ActivityManagerBackupRecordAuthority, BackupAgentPackageMutationSource,
    BackupAgentPackageSource, BackupAgentStorageSource, BackupJobSchedulerInternalSource,
};
use super::boot_finalization::{
    ActivityManagerBootAnimationCompletionRegistrar, ActivityManagerBootFinalizationDependencies,
    ActivityManagerBootLifecycle, ActivityManagerBootLifecycleError,
    ActivityManagerSystemReadyDependencies,
};
use super::cross_profile_apps::ActivityManagerCrossProfileAppsProjection;
use super::domain_verification::{
    DomainVerificationBroadcastProjection, DomainVerificationShellIncomingUserProjection,
};
use super::package_install_broadcast::ActivityManagerPackageInstallBroadcastEffects;
use super::package_removal::{
    ActivityManagerAppOpsUidLifecycle, ActivityManagerPackageRemovalEffects,
    ActivityManagerPermissionUidLifecycle,
};
use super::package_session_commit_broadcast::ActivityManagerPackageSessionCommitBroadcastConsumer;
use super::process_owner::{ActivityManagerProcessOwner, ProcessStartFailureCleanup};
use super::{
    ActivityManagerApplicationStorageRequest, ActivityManagerApplicationStorageSource,
    ActivityManagerContentProviderAppProcessHandoffError,
    ActivityManagerContentProviderAppProcessHandoffSource,
    ActivityManagerContentProviderProcessTokenSource,
    ActivityManagerPermissionControllerBindersSource, ActivityManagerUsageStatsSource,
    BinderApplicationErrorTransport, BinderApplicationThreadTransport,
    BinderBroadcastApplicationThreadTransport, BinderPendingIntentCallbackTransport,
    BinderServiceConnectionTransport, NativeActivityManagerBinders,
    NativeActivityManagerContentProviderAppProcessHandoff, NativeActivityManagerService,
    NativeExternalStorageServiceActiveServicesRoute, NativeSdkSandboxActiveServicesRoute,
    NativeSystemServiceActiveServicesRoute,
};
use binder::{SpIBinder, Strong};
use crate::native_activity_manager_runtime::app_errors::{
    AnrTraceSource, AnrPolicySource, AnrReport, AnrAction, AppErrorsAuthority, AppErrorsManagedCrashExternalDependencies,
    AppErrorsNativeCrashInfo,
};
use crate::native_activity_manager_runtime::app_exit_info::AppExitInfoAuthority;
use crate::native_activity_manager_runtime::association::{
    ActivityManagerAssociationAuthority, ActivityManagerAssociationPackageSource,
    ActivityManagerServiceSecurityPolicy,
};
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastCompatSource, BroadcastPackageSource, BroadcastQueueAuthority,
};
use crate::native_activity_manager_runtime::broadcast_policy::{
    BroadcastPolicyAppOpsSource, BroadcastPolicyPermissionSource, BroadcastSkipPolicy,
};
use crate::native_activity_manager_runtime::content_provider::{
    ActivityManagerContentProviderAuthority, ActivityManagerContentServiceProjection,
    ContentProviderAccessInfo, ContentProviderAccessSource, ContentProviderBindBatch, ContentProviderCallingIdentitySource,
    ContentProviderEndpointDeathSource, ContentProviderLoadedPackageFacts,
    ContentProviderLoadedPackageSource, ContentProviderPackageFacts, ContentProviderPackageSource,
    ContentProviderPermissionReviewLauncher, ContentProviderPermissionReviewStateSource,
    ContentProviderProcessEffects, ContentProviderRemovalScheduler, ContentProviderSingletonSource,
    ProviderCallingIdentity, ProviderEndpointDeathRegistration, ProviderPathPermission,
    SystemProviderDetachReceipt,
};
use crate::native_activity_manager_runtime::device_idle::{
    ActivityManagerDeviceIdleAuthority, ActivityManagerDeviceIdleBroadcastProjection,
    PendingTempAllowlists,
};
use crate::native_activity_manager_runtime::intent_firewall::{
    IntentFirewallAuthority, IntentFirewallPackageSource,
};
use crate::native_activity_manager_runtime::lifecycle::ActivityManagerLifecycleAuthority;
use crate::native_activity_manager_runtime::native_crash_listener::{
    NativeCrashListenerCrashReport, NativeCrashListenerEventType,
};
use crate::native_activity_manager_runtime::oom_adjuster::{
    OomAdjusterAuthority, OomAdjusterContentProviderAssociationSource,
};
use crate::native_activity_manager_runtime::pending_intent::{
    PendingIntentCompatSource, PendingIntentControllerAuthority, PendingIntentPackageSource,
};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::process::{
    ProcessIsolatedUidSource, ProcessKey, ProcessListAuthority, ProcessPackageVisibilitySource,
    ProcessSnapshot, ProcessStartSpec,
    SYSTEM_PROCESS_CONTENT_PROVIDER_TOKEN_ID,
};
use crate::native_activity_manager_runtime::services::{
    ActiveServicesAuthority, ServiceAppOpsSource, ServiceCompatSource, ServicePackageSource,
    ServicePermissionReviewStateSource,
};
use crate::native_activity_manager_runtime::user_controller::{
    AppOpsResetAllModesIncomingUserProjection, SettingsProviderActivityManagerProjection,
    UserControllerAuthority, UserControllerStateSink,
};
use crate::native_activity_manager_runtime::ActivityManagerRuntime;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_activity_thread_runtime::{
    ContentProviderBindBatch as ActivityThreadContentProviderBindBatch,
    NativeSystemProviderDetachReceipt,
};
use native_framework::native_content_adapter::{
    export_content_provider_lifecycle, export_content_provider_publication,
    BinderContentCallingIdentitySource, ContentProviderAcquireAuthority,
    ContentProviderBinderAdapter, ContentProviderLoadedPackageInfo, ContentProviderMetaDataValue,
    ContentProviderConnectionBinderAdapter,
    ContentProviderPermissionPattern, ContentProviderPublicationFactsAuthority,
    ContentProviderPublicationInfo, ContentProviderPublicationPathPermission,
    ContentProviderPublicationProcessSeed, EmbeddedContentProviderDispatch,
    NativeContentProviderInfoWireCodec,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderLifecycle::INativeContentProviderLifecycle;
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderPublication::INativeContentProviderPublication;
use native_framework::native_content_runtime::{
    ContentProviderEndpoint, ContentProviderLifecycleAuthority, ContentProviderProcessToken,
    ContentProviderPublicationAuthority,
};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use crate::native_package_service::activity_manager_consumer::{
    BackupAgentProcessStartPackageFactsSource, BackupAgentProcessStartQuery,
    BackupAgentSingletonPackageProjection, BackupAgentSingletonPackageQuery,
    BackupAgentSingletonPackageSource,
    ContentProviderPackageFactsSource as PackageContentProviderFactsSource,
    ContentProviderQuery as PackageContentProviderQuery, PackageBackupAgentProcessStartProjection,
    PackageContentProviderInfo, PackageProcessStartabilitySource, SystemProcessStartProjection,
};
use crate::native_package_state::component_resolver::MATCH_DIRECT_BOOT_UNAWARE;
use crate::native_package_state::manifest::ManifestMetaDataValue;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_system_config::SystemConfig;
use crate::native_system_service::{SystemServerInitThreadPoolError, SystemServiceManager};
use crate::native_user_client::UserSnapshotAuthority;
use std::collections::{BTreeMap, BTreeSet};
use std::process;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

const SYSTEM_UID: i32 = 1_000;
const PHONE_UID: u32 = 1_001;
const FIRST_APPLICATION_UID: u32 = 10_000;
const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
const APPLICATION_FLAG_UPDATED_SYSTEM_APP: u32 = 1 << 7;

/// The already-constructed policy handoff used by API-34
/// `ActivityManagerService.setAppOpsPolicy`.
///
/// `SystemServer` evaluates `new AppOpsPolicy(mSystemContext)` before calling AMS. AppOps owns
/// that constructor, its listener registrations and the delegate installed into the same
/// AppOpsService; AMS owns only this synchronous, unlocked delegation. Keeping the prepared
/// policy behind this narrow interface avoids a service-crate dependency cycle or an AMS-local
/// duplicate policy instance.
pub trait ActivityManagerAppOpsPolicyInstall: Send + Sync {
    /// Installs the prepared policy into the original AppOpsService, preserving its error.
    fn install_prepared_policy(&self) -> Result<(), String>;
}

/// The only D03 adapter for ActivityThread's endpoint-scoped system-provider release receipt.
///
/// It carries no provider state or lookup surface. AMS moves this object into the exact published
/// `ContentProviderRecord`, whose generation and Binder endpoint are independently checked before
/// release. The frozen ActivityThread receipt marks itself consumed before running Settings-owned
/// resource release, so an error cannot make it reusable.
struct ActivityThreadSystemProviderDetachReceipt {
    receipt: NativeSystemProviderDetachReceipt,
    published_endpoint_id: u64,
}

impl SystemProviderDetachReceipt for ActivityThreadSystemProviderDetachReceipt {
    fn endpoint_id(&self) -> u64 {
        self.published_endpoint_id
    }

    fn detach_before_provider_death_or_record_removal(&mut self) -> Result<(), String> {
        self.receipt
            .detach_before_provider_death_or_record_removal()
    }
}

/// One exact AMS-to-ActivityThread `installSystemProviders` handoff.
///
/// The inner ProviderInfo values are Package-owned and can only leave through the consuming
/// conversion below. This deliberately has no `Clone` implementation: Integration moves the
/// exact AMS batch into the already-created system ActivityThread and cannot rebuild or replay a
/// provider list from partial facts.
#[must_use = "move this one-shot batch directly into NativeSystemActivityThread::install_system_providers"]
pub struct NativeSystemProviderInstallBatch {
    batch: ContentProviderBindBatch,
}

impl NativeSystemProviderInstallBatch {
    /// Converts only the outer owner carrier while moving the original ordered ProviderInfo
    /// vector unchanged into ActivityThread's corresponding process-local handoff type.
    pub fn into_activity_thread_batch(self) -> ActivityThreadContentProviderBindBatch {
        let ContentProviderBindBatch {
            process_generation,
            package_generation,
            providers,
        } = self.batch;
        ActivityThreadContentProviderBindBatch {
            process_generation,
            package_generation,
            providers,
        }
    }
}

/// Zero-state delegation into the one Package consumer used by every AMS component. This only
/// joins Package's canonical singleton/process projections with its existing stopped-state
/// mutation; it owns no Package facts, cache, generation, or fallback.
struct ActivityManagerBackupAgentPackageAdapter<P> {
    package: Arc<P>,
}

impl<P> BackupAgentProcessStartPackageFactsSource for ActivityManagerBackupAgentPackageAdapter<P>
where
    P: BackupAgentProcessStartPackageFactsSource,
{
    fn resolve_backup_agent_process_start(
        &self,
        query: &BackupAgentProcessStartQuery,
    ) -> Result<Option<PackageBackupAgentProcessStartProjection>, String> {
        self.package.resolve_backup_agent_process_start(query)
    }

    fn backup_agent_process_start_spec(
        &self,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<crate::native_activity_manager_runtime::process::ProcessStartSpec, String> {
        self.package.backup_agent_process_start_spec(projection)
    }

    fn backup_agent_process_start_is_current(
        &self,
        projection: &PackageBackupAgentProcessStartProjection,
    ) -> Result<bool, String> {
        self.package
            .backup_agent_process_start_is_current(projection)
    }
}

impl<P> BackupAgentSingletonPackageSource for ActivityManagerBackupAgentPackageAdapter<P>
where
    P: BackupAgentSingletonPackageSource,
{
    fn resolve_backup_agent_singleton_package(
        &self,
        query: &BackupAgentSingletonPackageQuery,
    ) -> Result<BackupAgentSingletonPackageProjection, String> {
        self.package.resolve_backup_agent_singleton_package(query)
    }

    fn backup_agent_singleton_package_is_current(
        &self,
        projection: &BackupAgentSingletonPackageProjection,
    ) -> Result<bool, String> {
        self.package
            .backup_agent_singleton_package_is_current(projection)
    }
}

impl<P> BackupAgentPackageSource for ActivityManagerBackupAgentPackageAdapter<P> where
    P: BackupAgentProcessStartPackageFactsSource + BackupAgentSingletonPackageSource
{
}

/// Package-to-AMS projection. Ordinary calls read the one Package consumer; the one
/// `installSystemProviders` edge additionally retains only the original
/// `setSystemProcess` projection, never ProviderInfo rows or a reconstructed Package snapshot.
struct ActivityManagerContentProviderPackageAdapter {
    packages: Arc<dyn PackageContentProviderFactsSource>,
    visibility: Arc<dyn ProcessPackageVisibilitySource>,
    processes: ProcessListAuthority,
    system_process_projection: Arc<Mutex<Option<SystemProcessStartProjection>>>,
}

impl ActivityManagerContentProviderPackageAdapter {
    fn package_query(
        user_id: u32,
        expected_package_generation: Option<u64>,
        process: Option<&ProcessSnapshot>,
    ) -> PackageContentProviderQuery {
        // CPH passes STOCK_PM_FLAGS | GET_URI_PERMISSION_PATTERNS, adding AUTO only for
        // generateApplicationProvidersLocked. PMS, not UserController, supplies the two
        // explicit direct-boot bits from UserManagerInternal's own mUserStates.
        let flags = 0x0000_0c00 | if process.is_some() { 0x1000_0000 } else { 0 };
        PackageContentProviderQuery {
            expected_package_generation,
            process_name: process.map(|process| process.key.process_name.clone()),
            uid: process.map(|process| process.package_uid),
            required_meta_data_key: None,
            user_id,
            calling_uid: SYSTEM_UID,
            flags,
            isolated_process: process.map_or(false, |process| process.isolated),
            sdk_sandbox_process: process.map_or(false, |process| process.sdk_sandbox),
        }
    }

    fn process_start_spec(
        &self,
        provider: &PackageContentProviderInfo,
    ) -> Result<ProcessStartSpec, String> {
        let (generation, package_name, process_name, uid, gids) = self
            .packages
            .content_provider_process_gids(provider)?
            .into_parts();
        if generation != provider.package_generation
            || package_name != provider.package_name
            || process_name != provider.process_name
            || uid != provider.uid
            || provider.process.package_name != provider.package_name
            || provider.process.process_name != provider.process_name
            || provider.process.uid != provider.uid
            || provider.process.user_id != provider.user_id
            || provider.process.target_sdk_version != provider.target_sdk_version
        {
            return Err(
                "Package provider process GIDs do not match their generation-bound seed".to_owned(),
            );
        }
        Ok(Self::process_start_spec_from_provider(provider, gids))
    }

    fn process_start_spec_from_provider(
        provider: &PackageContentProviderInfo,
        gids: Vec<u32>,
    ) -> ProcessStartSpec {
        ProcessStartSpec {
            key: ProcessKey::new(provider.process_name.clone(), provider.uid),
            application_info_flags: provider.process.application_info_flags,
            long_version_code: Some(provider.package_version_code),
            start_uid: provider.uid,
            package_uid: provider.uid,
            package_name: provider.package_name.clone(),
            application_code_path: provider.process.application_code_path.clone(),
            application_label_fields: provider.process.application_label_fields.clone(),
            memory_safety_package_name: provider.package_name.clone(),
            memory_safety_uid: provider.uid,
            runtime_path: provider.process.runtime_path.clone(),
            user_id: provider.user_id,
            target_sdk_version: provider.target_sdk_version,
            disabled_compat_changes: Vec::new(),
            gids,
            se_info: provider.process.se_info.clone(),
            mount_external: 0,
            debuggable: provider.process.debuggable,
            profileable_from_shell: provider.process.profileable_from_shell,
            system_app: provider.process.system_app,
            gwp_asan_mode: provider.process.gwp_asan_mode,
            memtag_mode: provider.process.memtag_mode,
            allows_native_heap_pointer_tagging: provider.process.allows_native_heap_pointer_tagging,
            target_instruction_set: provider.process.target_instruction_set.clone(),
            native_heap_zero_initialized: provider.process.native_heap_zero_initialized,
            native_memory_safety_flags: 0,
            denied_permissions: provider.process.denied_permissions.clone(),
            persistent: provider.process.persistent,
            isolated: false,
            sdk_sandbox: false,
        }
    }

    /// A system provider joins the already-installed `system` ProcessRecord. Its Package row
    /// must not trigger a second per-provider GID projection: Package's one-time batch omits
    /// metadata by API-34 flags, while the process credentials are already fixed by the exact
    /// `setSystemProcess` projection. Reuse only that live host's GIDs and retain every other
    /// process field from the Package-owned provider row.
    fn system_provider_process_start_spec(
        &self,
        process: &ProcessSnapshot,
        provider: &PackageContentProviderInfo,
    ) -> Result<ProcessStartSpec, String> {
        let host = self
            .processes
            .content_provider_start_spec_for_attached_generation(process)
            .ok_or_else(|| "system-provider ProcessRecord generation changed".to_owned())?;
        if host.key != process.key
            || host.package_uid != process.package_uid
            || host.user_id != process.user_id
            || provider.process_name != process.key.process_name
            || provider.uid != process.package_uid
            || provider.user_id != process.user_id
            || provider.process.package_name != provider.package_name
            || provider.process.process_name != provider.process_name
            || provider.process.uid != provider.uid
            || provider.process.user_id != provider.user_id
            || provider.process.target_sdk_version != provider.target_sdk_version
        {
            return Err(
                "system-provider Package row does not match the installed ProcessRecord".to_owned(),
            );
        }
        Ok(Self::process_start_spec_from_provider(provider, host.gids))
    }

    fn metadata<'a>(
        values: impl Iterator<Item = (&'a String, &'a ManifestMetaDataValue)>,
    ) -> BTreeMap<String, ContentProviderMetaDataValue> {
        values
            .map(|(key, value)| {
                let value = match value {
                    ManifestMetaDataValue::String(value) => {
                        ContentProviderMetaDataValue::String(value.clone())
                    }
                    ManifestMetaDataValue::Boolean(value) => {
                        ContentProviderMetaDataValue::Boolean(*value)
                    }
                    ManifestMetaDataValue::Integer(value) => {
                        ContentProviderMetaDataValue::Integer(*value)
                    }
                    ManifestMetaDataValue::FloatBits(value) => {
                        ContentProviderMetaDataValue::FloatBits(*value)
                    }
                    ManifestMetaDataValue::Resource(value) => {
                        ContentProviderMetaDataValue::Resource(*value)
                    }
                };
                (key.clone(), value)
            })
            .collect()
    }

    fn publication_info(
        provider: &PackageContentProviderInfo,
    ) -> Result<ContentProviderPublicationInfo, String> {
        let user_id = i32::try_from(provider.user_id).map_err(|_| {
            format!(
                "provider user {} exceeds the signed range",
                provider.user_id
            )
        })?;
        Ok(ContentProviderPublicationInfo {
            package_generation: provider.package_generation,
            application_info: native_framework::native_content_adapter::ContentProviderApplicationInfo {
                native_libraries: provider.native_libraries.clone(),
                shared_uid: provider.loaded_package.shared_uid,
                base_code_path: provider.loaded_package.base_code_path.clone(),
                split_code_paths: provider.loaded_package.split_code_paths.clone(),
                data_dir: provider.loaded_package.data_dir.clone(),
                credential_protected_data_dir: provider.loaded_package.credential_protected_data_dir.clone(),
                device_protected_data_dir: provider.loaded_package.device_protected_data_dir.clone(),
                default_to_device_protected_storage: provider.loaded_package.default_to_device_protected_storage,
            },
            package_name: provider.package_name.clone(),
            class_name: provider.class_name.clone(),
            process_name: provider.process_name.clone(),
            split_name: provider.split_name.clone(),
            attribution_tags: provider.attribution_tags.clone(),
            declared_raw_authority: provider.declared_raw_authority.clone(),
            declared_authority_segments: provider.declared_authority_segments.clone(),
            registered_authority: provider.registered_authority.clone(),
            registered_authority_segments: provider.registered_authority_segments.clone(),
            user_id,
            uid: provider.uid,
            installed: provider.installed,
            hidden: provider.hidden,
            stopped: provider.stopped,
            instant_app: provider.instant_app,
            suspended: provider.suspended,
            virtual_preload: provider.virtual_preload,
            component_manifest_enabled: provider.enabled,
            component_effective_enabled: provider.effective_enabled,
            application_manifest_enabled: provider.application_enabled,
            application_effective_enabled: provider.application_effective_enabled,
            exported: provider.exported,
            direct_boot_aware: provider.direct_boot_aware,
            visible_to_instant_apps: provider.visible_to_instant_apps,
            read_permission: provider.read_permission.clone(),
            write_permission: provider.write_permission.clone(),
            grant_uri_permissions: provider.grant_uri_permissions,
            force_uri_permissions: provider.force_uri_permissions,
            uri_permission_patterns: provider
                .uri_permission_patterns
                .iter()
                .map(|pattern| ContentProviderPermissionPattern {
                    pattern: pattern.value.clone(),
                    kind: pattern.kind as i32,
                })
                .collect(),
            path_permissions: provider
                .path_permissions
                .iter()
                .map(|permission| ContentProviderPublicationPathPermission {
                    pattern: permission.pattern.value.clone(),
                    kind: permission.pattern.kind as i32,
                    read_permission: permission.read_permission.clone(),
                    write_permission: permission.write_permission.clone(),
                })
                .collect(),
            multiprocess: provider.multiprocess,
            init_order: provider.init_order,
            provider_flags: provider.provider_flags,
            single_user: provider.single_user,
            syncable: provider.syncable,
            system_app: provider.system_app,
            updated_system_app: provider.application_flags & APPLICATION_FLAG_UPDATED_SYSTEM_APP
                != 0,
            safe_mode_eligible: provider.safe_mode_eligible,
            target_sdk_version: provider.target_sdk_version,
            application_flags: provider.application_flags,
            application_private_flags: provider.application_private_flags,
            provider_meta_data: Self::metadata(provider.provider_meta_data.iter()),
            application_meta_data: Self::metadata(provider.application_meta_data.iter()),
            loaded_package: None,
            process: ContentProviderPublicationProcessSeed {
                package_name: provider.process.package_name.clone(),
                process_name: provider.process.process_name.clone(),
                uid: provider.process.uid,
                user_id: provider.process.user_id,
                runtime_path: provider.process.runtime_path.clone(),
                target_sdk_version: provider.process.target_sdk_version,
                persistent: provider.process.persistent,
                debuggable: provider.process.debuggable,
                profileable_from_shell: provider.process.profileable_from_shell,
                system_app: provider.process.system_app,
                gwp_asan_mode: provider.process.gwp_asan_mode,
                memtag_mode: provider.process.memtag_mode,
                native_heap_zero_initialized: provider.process.native_heap_zero_initialized,
                denied_permissions: provider.process.denied_permissions.clone(),
                se_info: provider.process.se_info.clone(),
            },
        })
    }

    fn provider_facts_from_process_start(
        provider: &PackageContentProviderInfo,
        process_start: ProcessStartSpec,
    ) -> Result<ContentProviderPackageFacts, String> {
        let publication_info = Self::publication_info(provider)?;
        Ok(ContentProviderPackageFacts {
            package_generation: provider.package_generation,
            package_name: provider.package_name.clone(),
            class_name: provider.class_name.clone(),
            process_name: provider.process_name.clone(),
            authorities: provider.registered_authority_segments.clone(),
            user_id: publication_info.user_id,
            uid: provider.uid,
            exported: provider.exported,
            installed: provider.installed,
            hidden: provider.hidden,
            suspended: provider.suspended,
            component_enabled: provider.effective_enabled,
            application_enabled: provider.application_effective_enabled,
            direct_boot_aware: provider.direct_boot_aware,
            visible_to_instant_apps: provider.visible_to_instant_apps,
            read_permission: provider.read_permission.clone(),
            write_permission: provider.write_permission.clone(),
            path_permissions: provider
                .path_permissions
                .iter()
                .map(|permission| ProviderPathPermission {
                    pattern: permission.pattern.value.clone(),
                    kind: permission.pattern.kind as i32,
                    read_permission: permission.read_permission.clone(),
                    write_permission: permission.write_permission.clone(),
                })
                .collect(),
            multiprocess: provider.multiprocess,
            init_order: provider.init_order,
            system_app: provider.system_app,
            singleton_candidate: provider.single_user,
            loaded_package: ContentProviderLoadedPackageFacts {
                shared_uid: provider.loaded_package.shared_uid,
                base_code_path: provider.loaded_package.base_code_path.clone(),
                split_code_paths: provider.loaded_package.split_code_paths.clone(),
                data_dir: provider.loaded_package.data_dir.clone(),
                credential_protected_data_dir: provider.loaded_package.credential_protected_data_dir.clone(),
                device_protected_data_dir: provider.loaded_package.device_protected_data_dir.clone(),
                default_to_device_protected_storage: provider.loaded_package.default_to_device_protected_storage,
                selected_isa: provider.process.target_instruction_set.instruction_set().to_owned(),
                native_image_path: provider.native_image_path.clone(),
                native_image_id: provider.native_image_id,
                base_resource_path: provider.base_resource_path.clone(),
                split_resource_paths: provider.split_resource_paths.clone(),
                shared_library_resource_paths: provider.shared_library_resource_paths.clone(),
                overlay_paths: provider.overlay_paths.clone(),
                base_configuration_split_indices: provider.base_configuration_split_indices.clone(),
            },
            process_start,
            publication_info,
        })
    }

    fn provider_facts(
        &self,
        provider: &PackageContentProviderInfo,
    ) -> Result<ContentProviderPackageFacts, String> {
        Self::provider_facts_from_process_start(provider, self.process_start_spec(provider)?)
    }

    fn system_provider_facts(
        &self,
        process: &ProcessSnapshot,
        provider: &PackageContentProviderInfo,
    ) -> Result<ContentProviderPackageFacts, String> {
        Self::provider_facts_from_process_start(
            provider,
            self.system_provider_process_start_spec(process, provider)?,
        )
    }

    fn map_provider_bind_batch(
        &self,
        process: &ProcessSnapshot,
        generation: u64,
        providers: Vec<PackageContentProviderInfo>,
        system_provider_batch: bool,
    ) -> Result<
        (
            u64,
            Vec<ContentProviderPackageFacts>,
            Vec<ContentProviderPublicationInfo>,
        ),
        String,
    > {
        if generation == 0 {
            return Err("Package returned a zero-generation provider bind batch".to_owned());
        }
        let mut facts = Vec::with_capacity(providers.len());
        let mut infos = Vec::with_capacity(providers.len());
        for provider in providers {
            if provider.package_generation != generation
                || provider.process_name != process.key.process_name
                || provider.uid != process.package_uid
                || provider.user_id != process.user_id
            {
                return Err(
                    "Package provider bind row does not match the ProcessRecord generation"
                        .to_owned(),
                );
            }
            let stored = self
                .processes
                .content_provider_start_spec_for_attached_generation(process)
                .ok_or_else(|| "provider bind ProcessRecord generation changed".to_owned())?;
            if stored.key != process.key
                || stored.package_uid != process.package_uid
                || stored.user_id != process.user_id
            {
                return Err(
                    "stored provider ProcessRecord spec does not match its live generation"
                        .to_owned(),
                );
            }
            let fact = if system_provider_batch {
                self.system_provider_facts(process, &provider)?
            } else {
                self.provider_facts(&provider)?
            };
            infos.push(fact.publication_info.clone());
            facts.push(fact);
        }
        if !self
            .packages
            .content_provider_generation_is_current(generation)?
        {
            return Err("Package generation changed while mapping provider bind batch".to_owned());
        }
        Ok((generation, facts, infos))
    }
}

/// Zero-state AOSP `getPackageInfoNoCheck` projection join for the cross-package local-provider
/// branch. Package code facts remain on the resolved row; app-data facts are read from the same
/// mandatory Package+Storage application-bind authority used by bindApplication.
struct ActivityManagerContentProviderLoadedPackageAdapter {
    application_storage: Arc<dyn ActivityManagerApplicationStorageSource>,
}

/// AMS-owned write-once edge to Package/AppData and Storage's bind projection.
///
/// API 34 constructs and publishes ActivityManager before the later storage-facing services are
/// available, but it does not permit ordinary application launches until `systemReady`. Keeping
/// the attachment slot here preserves that order without retaining owner facts or substituting a
/// partial projection. Calls which race the real attachment fail closed.
struct ActivityManagerApplicationStorageAttachment {
    source: Mutex<Option<Arc<dyn ActivityManagerApplicationStorageSource>>>,
}

impl ActivityManagerApplicationStorageAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(
        &self,
        source: Arc<dyn ActivityManagerApplicationStorageSource>,
    ) -> Result<(), String> {
        let mut slot = self.source.lock().map_err(|_| {
            "ActivityManager Package/Storage attachment lock is poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err("ActivityManager Package/Storage source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn ActivityManagerApplicationStorageSource>, String> {
        self.source
            .lock()
            .map_err(|_| "ActivityManager Package/Storage attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "ActivityManager Package/Storage source is not attached".to_owned())
    }

    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

impl ActivityManagerApplicationStorageSource for ActivityManagerApplicationStorageAttachment {
    fn snapshot_for_bind(
        &self,
        request: &ActivityManagerApplicationStorageRequest,
    ) -> Result<super::ActivityManagerApplicationStorageProjection, String> {
        let source = self.source()?;
        source.snapshot_for_bind(request)
    }

    fn is_current(
        &self,
        projection: &super::ActivityManagerApplicationStorageProjection,
    ) -> Result<bool, String> {
        let source = self.source()?;
        source.is_current(projection)
    }
}

impl ContentProviderLoadedPackageSource for ActivityManagerContentProviderLoadedPackageAdapter {
    fn loaded_package_for_bind(&self, process: &ProcessSnapshot,
        provider: &ContentProviderPackageFacts) -> Result<ContentProviderLoadedPackageInfo, String> {
        if process.isolated || process.sdk_sandbox
            || provider.package_name == process.package_name
            || !provider.loaded_package.shared_uid
            || provider.uid != process.package_uid
            || provider.process_name != process.key.process_name
            || u32::try_from(provider.user_id) != Ok(process.user_id) {
            return Err("cross-package provider bind lost its same process/UID/user".to_owned());
        }
        self.join_loaded_provider(process, &provider.package_name, provider.uid,
            provider.package_generation, &provider.loaded_package)
    }

    fn loaded_package_for_process(
        &self,
        process: &ProcessSnapshot,
        provider: &ContentProviderPackageFacts,
    ) -> Result<ContentProviderLoadedPackageInfo, String> {
        if process.isolated
            || process.sdk_sandbox
            || provider.package_name == process.package_name
            || !provider.multiprocess
            || !provider.loaded_package.shared_uid
            || provider.uid != process.key.uid
            || provider.user_id < 0
            || u32::try_from(provider.user_id) != Ok(process.user_id)
        {
            return Err(
                "cross-package LoadedPackage request is not an ordinary shared-UID multiprocess"
                    .to_owned(),
            );
        }
        self.join_loaded_provider(process, &provider.package_name, provider.uid,
            provider.package_generation, &provider.loaded_package)
    }

    fn loaded_package_for_unlocked_provider(
        &self,
        process: &ProcessSnapshot,
        candidate: &crate::native_activity_manager_runtime::content_provider::EncryptionUnawareProviderCandidate,
    ) -> Result<ContentProviderLoadedPackageInfo, CallbackFailure> {
        let info = &candidate.publication_info;
        self.join_loaded_provider(process, &info.package_name, info.uid,
            info.package_generation, &candidate.loaded_package)
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))
    }
}

impl ActivityManagerContentProviderLoadedPackageAdapter {
    fn join_loaded_provider(
        &self,
        process: &ProcessSnapshot,
        package_name: &str,
        uid: u32,
        package_generation: u64,
        loaded_package: &ContentProviderLoadedPackageFacts,
    ) -> Result<ContentProviderLoadedPackageInfo, String> {
        let request = ActivityManagerApplicationStorageRequest {
            pid: process.pid,
            start_seq: process.start_seq,
            process_name: process.key.process_name.clone(),
            package_name: package_name.to_owned(),
            process_uid: process.key.uid,
            package_uid: uid,
            expected_package_generation: package_generation,
            user_id: process.user_id,
            selected_isa: process.selected_isa.clone().ok_or_else(||
                "attached ProcessRecord has no Package-selected ISA".to_owned())?,
            isolated: process.isolated,
            sdk_sandbox: process.sdk_sandbox,
        };
        let projection = self.application_storage.snapshot_for_bind(&request)?;
        super::validate_application_storage_projection(&request, &projection)?;
        if projection.package_generation != package_generation {
            return Err(
                "cross-package LoadedPackage Package generation changed during Storage join"
                    .to_owned(),
            );
        }
        if !self.application_storage.is_current(&projection)? {
            return Err(
                "cross-package LoadedPackage Package/Storage projection became stale".to_owned(),
            );
        }
        Ok(ContentProviderLoadedPackageInfo {
            selected_isa: loaded_package.selected_isa.clone(),
            native_image_path: loaded_package.native_image_path.clone()
                .ok_or("cross-package provider has no installed APP image")?,
            native_image_id: loaded_package.native_image_id
                .ok_or("cross-package provider has no build-produced image identity")?,
            base_resource_path: loaded_package.base_resource_path.clone(),
            split_resource_paths: loaded_package.split_resource_paths.clone(),
            shared_library_resource_paths: loaded_package.shared_library_resource_paths.clone(),
            overlay_paths: loaded_package.overlay_paths.clone(),
            base_configuration_split_indices: loaded_package.base_configuration_split_indices.clone(),
            storage_generation: projection.storage_generation,
            base_code_path: loaded_package.base_code_path.clone(),
            split_code_paths: loaded_package.split_code_paths.clone(),
            shared_uid: loaded_package.shared_uid,
            data_dir: projection.data_dir,
            credential_protected_data_dir: projection.credential_protected_data_dir,
            device_protected_data_dir: projection.device_protected_data_dir,
            default_to_device_protected_storage: projection.default_to_device_protected_storage,
            app_data_allowed: projection.app_data_allowed,
            app_data_paths_verified: projection.app_data_paths_verified,
            credential_encrypted_storage_unlocked: projection.credential_encrypted_storage_unlocked,
            credential_protected_data_prepared: projection.credential_protected_data_prepared,
            device_protected_data_prepared: projection.device_protected_data_prepared,
        })
    }
}

impl ContentProviderPackageSource for ActivityManagerContentProviderPackageAdapter {
    fn notify_provider_package_use(&self, package: &str) -> Result<(), String> {
        self.packages.notify_provider_package_use(package)
    }
    fn resolve_provider_for_access(&self, authority: &str, user_id: i32, calling_uid: i32)
        -> Result<Option<ContentProviderAccessInfo>, String> {
        self.packages.resolve_content_provider_for_access(authority, user_id, calling_uid)
            .map(|provider| provider.map(|provider| ContentProviderAccessInfo {
                class_name: provider.class_name,
                authority: provider.authority,
                uid: provider.uid,
                exported: provider.exported,
                read_permission: provider.read_permission,
                write_permission: provider.write_permission,
                path_permissions: provider.path_permissions.into_iter().map(|permission|
                    ProviderPathPermission {
                        pattern: permission.pattern.value,
                        kind: permission.pattern.kind as i32,
                        read_permission: permission.read_permission,
                        write_permission: permission.write_permission,
                    }).collect(),
            }))
    }

    fn encryption_unaware_package_providers(
        &self,
        process: &ProcessSnapshot,
        package_name: &str,
    ) -> Result<Option<Vec<crate::native_activity_manager_runtime::content_provider::EncryptionUnawareProviderCandidate>>,
        crate::native_activity_manager_runtime::content_provider::EncryptionUnawareProviderCallError> {
        use crate::native_activity_manager_runtime::content_provider::{EncryptionUnawareProviderCallError as CallError,
            EncryptionUnawareProviderCandidate};
        let runtime_error = |message: String| CallError::Runtime(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)));
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let providers = self.packages.get_package_info_providers(package_name,
            0x0000_0008 | MATCH_DIRECT_BOOT_UNAWARE, process.user_id,
            caller.calling_uid() as i32).map_err(runtime_error)?;
        providers.map(|providers| providers.iter().map(|provider| {
            // PackageInfo is projected first. Storage/LoadedPackage preparation must wait
            // until ContentProviderHelper has evaluated every original selection predicate.
            Ok(EncryptionUnawareProviderCandidate {
                publication_info: Self::publication_info(provider).map_err(runtime_error)?,
                loaded_package: ContentProviderLoadedPackageFacts {
                    shared_uid: provider.loaded_package.shared_uid,
                    base_code_path: provider.loaded_package.base_code_path.clone(),
                    split_code_paths: provider.loaded_package.split_code_paths.clone(),
                    data_dir: provider.loaded_package.data_dir.clone(),
                    credential_protected_data_dir: provider.loaded_package.credential_protected_data_dir.clone(),
                    device_protected_data_dir: provider.loaded_package.device_protected_data_dir.clone(),
                    default_to_device_protected_storage: provider.loaded_package.default_to_device_protected_storage,
                    selected_isa: provider.process.target_instruction_set.instruction_set().to_owned(),
                    native_image_path: provider.native_image_path.clone(),
                    native_image_id: provider.native_image_id,
                    base_resource_path: provider.base_resource_path.clone(),
                    split_resource_paths: provider.split_resource_paths.clone(),
                    shared_library_resource_paths: provider.shared_library_resource_paths.clone(),
                    overlay_paths: provider.overlay_paths.clone(),
                    base_configuration_split_indices: provider.base_configuration_split_indices.clone(),
                },
            })
        }).collect()).transpose()
    }

    fn resolve_provider(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<ContentProviderPackageFacts>, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("provider user {user_id} is outside the Android user range"))?;
        let query = Self::package_query(user_id, None, None);
        let Some(provider) = self.packages.resolve_content_provider(authority, &query)? else {
            return Ok(None);
        };
        let facts = self.provider_facts(&provider)?;
        if !self
            .packages
            .content_provider_generation_is_current(provider.package_generation)?
        {
            return Err(
                "Package generation changed while resolving ContentProvider facts".to_owned(),
            );
        }
        Ok(Some(facts))
    }

    fn provider_bind_batch(
        &self,
        process: &ProcessSnapshot,
        expected_package_generation: Option<u64>,
    ) -> Result<
        (
            u64,
            Vec<ContentProviderPackageFacts>,
            Vec<ContentProviderPublicationInfo>,
        ),
        String,
    > {
        let query =
            Self::package_query(process.user_id, expected_package_generation, Some(process));
        let (generation, providers) = self.packages.query_content_providers(&query)?.into_parts();
        self.map_provider_bind_batch(process, generation, providers, false)
    }

    fn take_system_provider_bind_batch(
        &self,
        process: &ProcessSnapshot,
    ) -> Result<
        (
            u64,
            Vec<ContentProviderPackageFacts>,
            Vec<ContentProviderPublicationInfo>,
        ),
        String,
    > {
        let projection = self
            .system_process_projection
            .lock()
            .map_err(|_| "system-provider Package projection lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "system-provider Package batch requested before setSystemProcess completed"
                    .to_owned()
            })?;
        if process.start_seq != 0
            || process.key != projection.process.key
            || process.package_name != projection.process.package_name
            || process.package_uid != projection.process.package_uid
            || process.user_id != projection.process.user_id
            || process.launch_package_generation != projection.package_generation
        {
            return Err(
                "installed system ProcessRecord differs from its Package start projection"
                    .to_owned(),
            );
        }

        let batch = self
            .packages
            .take_system_content_provider_batch(&projection)?;
        if batch.package_generation() != projection.package_generation {
            return Err(
                "Package system-provider batch generation differs from setSystemProcess".to_owned(),
            );
        }
        if !self
            .packages
            .system_content_provider_batch_is_current(&batch)?
        {
            return Err(
                "Package system-provider batch became stale before AMS record construction"
                    .to_owned(),
            );
        }
        let (generation, providers) = batch.into_parts();
        self.map_provider_bind_batch(process, generation, providers, true)
    }

    fn system_provider_batch_is_current(
        &self,
        process: &ProcessSnapshot,
        package_generation: u64,
    ) -> Result<bool, String> {
        let projection = self
            .system_process_projection
            .lock()
            .map_err(|_| "system-provider Package projection lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "system-provider Package generation checked before setSystemProcess completed"
                    .to_owned()
            })?;
        if package_generation == 0
            || package_generation != projection.package_generation
            || process.start_seq != 0
            || process.key != projection.process.key
            || process.package_name != projection.process.package_name
            || process.package_uid != projection.process.package_uid
            || process.user_id != projection.process.user_id
            || process.launch_package_generation != projection.package_generation
        {
            return Ok(false);
        }
        self.packages
            .content_provider_generation_is_current(package_generation)
    }

    fn filter_app_access(
        &self,
        provider_package: &str,
        calling_uid: u32,
        user_id: i32,
    ) -> Result<bool, String> {
        let user_id = u32::try_from(user_id)
            .map_err(|_| format!("provider user {user_id} is outside the Android user range"))?;
        self.visibility
            .filter_app_access(provider_package, calling_uid, user_id)
    }
}

enum ProcessRecordContentProviderToken {
    AttachedGeneration(u64),
    SystemProcess,
}

impl ContentProviderProcessToken for ProcessRecordContentProviderToken {
    fn binder_identity(&self) -> u64 {
        match self {
            Self::AttachedGeneration(start_seq) => *start_seq,
            Self::SystemProcess => SYSTEM_PROCESS_CONTENT_PROVIDER_TOKEN_ID,
        }
    }
}

struct ProcessRecordContentProviderTokenSource {
    processes: ProcessListAuthority,
}

impl ProcessRecordContentProviderTokenSource {
    /// Returns the only private token that can publish providers from the ProcessRecord created
    /// by `setSystemProcess`. The ProcessList re-resolves the reserved token identity, so a PID
    /// reuse, record removal, or ordinary process named `system` cannot select this capability.
    fn token_for_installed_system_process(
        &self,
    ) -> Result<
        (
            ProcessSnapshot,
            binder::SpIBinder,
            Arc<dyn ContentProviderProcessToken>,
        ),
        String,
    > {
        let pid = i32::try_from(process::id())
            .map_err(|_| "system_server PID exceeds Android's signed PID range".to_owned())?;
        let process = self
            .processes
            .snapshot_for_pid(pid)
            .ok_or_else(|| "installed system ProcessRecord disappeared".to_owned())?;
        if process.start_seq != 0 {
            return Err(
                "system-provider token request does not name the zero-startSeq system ProcessRecord"
                    .to_owned(),
            );
        }
        let application_thread = process.application_thread.clone().ok_or_else(|| {
            "installed system ProcessRecord has no ApplicationThread Binder".to_owned()
        })?;
        let token = self.token_for_attached_process(&process, &application_thread)?;
        Ok((process, application_thread, token))
    }
}

impl ActivityManagerContentProviderProcessTokenSource for ProcessRecordContentProviderTokenSource {
    fn token_for_attached_process(
        &self,
        process: &ProcessSnapshot,
        application_thread: &binder::SpIBinder,
    ) -> Result<Arc<dyn ContentProviderProcessToken>, String> {
        let token = if process.start_seq == 0 {
            ProcessRecordContentProviderToken::SystemProcess
        } else {
            ProcessRecordContentProviderToken::AttachedGeneration(process.start_seq)
        };
        let current = self
            .processes
            .snapshot_for_pid(process.pid)
            .ok_or_else(|| "attached ContentProvider ProcessRecord disappeared".to_owned())?;
        let token_process = self
            .processes
            .attached_snapshot_for_content_provider_token(token.binder_identity())
            .ok_or_else(|| "attached ContentProvider ProcessRecord token is stale".to_owned())?;
        if current.key != process.key
            || current.pid != process.pid
            || current.start_seq != process.start_seq
            || current.key.uid != process.key.uid
            || (!current.attached && !current.pending_finish_attach)
            || current.application_thread.as_ref() != Some(application_thread)
            || process.application_thread.as_ref() != Some(application_thread)
            || token_process.key != current.key
            || token_process.pid != current.pid
            || token_process.start_seq != current.start_seq
            || token_process.application_thread != current.application_thread
        {
            return Err(
                "ContentProvider token request does not match the attached ProcessRecord generation"
                    .to_owned(),
            );
        }
        Ok(Arc::new(token))
    }
}

/// Write-once edge to the already-composed Package/Permission/User/URI-grant policy.
struct ContentProviderAccessAttachment {
    source: Mutex<Option<Arc<dyn ContentProviderAccessSource>>>,
}

impl ContentProviderAccessAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn ContentProviderAccessSource>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "ContentProvider access attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("ContentProvider access source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn ContentProviderAccessSource>, String> {
        self.source
            .lock()
            .map_err(|_| "ContentProvider access attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "ContentProvider access source is not attached".to_owned())
    }

    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

impl ContentProviderAccessSource for ContentProviderAccessAttachment {
    fn verify_calling_package(&self, uid: u32, package_name: &str) -> Result<bool, String> {
        self.source()?.verify_calling_package(uid, package_name)
    }

    fn reject_isolated(&self, uid: u32) -> Result<(), String> {
        self.source()?.reject_isolated(uid)
    }

    fn sdk_sandbox_may_access(
        &self,
        uid: u32,
        provider: &ContentProviderPackageFacts,
    ) -> Result<bool, String> {
        self.source()?.sdk_sandbox_may_access(uid, provider)
    }

    fn is_instant_app(&self, uid: u32) -> Result<bool, String> {
        self.source()?.is_instant_app(uid)
    }

    fn is_user_unlocked(&self, user_id: i32) -> Result<bool, String> {
        self.source()?.is_user_unlocked(user_id)
    }

    fn enforce_external_provider_access(&self, pid: i32, uid: u32) -> Result<(), String> {
        self.source()?.enforce_external_provider_access(pid, uid)
    }

    fn enforce_provider_anr_access(&self, pid: i32, uid: u32) -> Result<(), String> {
        self.source()?.enforce_provider_anr_access(pid, uid)
    }

    fn unsafe_convert_incoming_user(&self, requested_user_id: i32) -> Result<i32, String> {
        self.source()?
            .unsafe_convert_incoming_user(requested_user_id)
    }

    fn handle_incoming_user(
        &self,
        pid: i32,
        uid: u32,
        requested_user_id: i32,
        authority: &str,
    ) -> Result<i32, String> {
        self.source()?
            .handle_incoming_user(pid, uid, requested_user_id, authority)
    }

    fn is_user_running(&self, user_id: i32) -> Result<bool, String> {
        self.source()?.is_user_running(user_id)
    }

    fn check_component_permission(
        &self,
        permission: Option<&str>,
        calling_pid: i32,
        calling_uid: u32,
        owning_uid: u32,
        exported: bool,
    ) -> Result<bool, String> {
        self.source()?.check_component_permission(
            permission,
            calling_pid,
            calling_uid,
            owning_uid,
            exported,
        )
    }

    fn check_authority_grant(
        &self,
        calling_uid: u32,
        provider: &ContentProviderPackageFacts,
        user_id: i32,
        check_cross_user: bool,
    ) -> Result<bool, String> {
        self.source()?
            .check_authority_grant(calling_uid, provider, user_id, check_cross_user)
    }

    fn check_observer_authority_grant(
        &self,
        calling_uid: u32,
        provider: &ContentProviderAccessInfo,
        user_id: i32,
        check_cross_user: bool,
    ) -> Result<bool, CallbackFailure> {
        let source = self.source().map_err(|message| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message)))?;
        source.check_observer_authority_grant(calling_uid, provider, user_id, check_cross_user)
    }

    fn report_provider_component_used(
        &self,
        provider: &ContentProviderPackageFacts,
        calling_package: Option<&str>,
    ) -> Result<(), CallbackFailure> {
        self.source().map_err(|message| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message)))?
            .report_provider_component_used(provider, calling_package)
    }

    fn ensure_provider_launch_allowed(
        &self,
        provider: &ContentProviderPackageFacts,
        calling_package: Option<&str>,
    ) -> Result<(), CallbackFailure> {
        self.source().map_err(|message| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message)))?
            .ensure_provider_launch_allowed(provider, calling_package)
    }

    fn association_allowed(
        &self,
        calling_uid: u32,
        calling_process: Option<&ProcessSnapshot>,
        provider: &ContentProviderPackageFacts,
    ) -> Result<bool, String> {
        self.source()?
            .association_allowed(calling_uid, calling_process, provider)
    }
}

struct ContentProviderSingletonAttachment {
    source: Mutex<Option<Arc<dyn ContentProviderSingletonSource>>>,
}

/// ActivityManagerService.isSingleton/isValidSingletonCall. The policy stays in AMS;
/// the existing Permission authority supplies only the original UID permission check.
struct ActivityManagerContentProviderSingletonPolicy {
    permissions: Arc<ActivityManagerPermissionAuthority>,
}

impl ActivityManagerContentProviderSingletonPolicy {
    fn uid_has_permission(&self, permission: &str, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("provider UID {uid} exceeds Android's signed range"))?;
        self.permissions
            .check_component_permission(Some(permission), -1, uid, -1, true)
    }
}

impl ContentProviderSingletonSource for ActivityManagerContentProviderSingletonPolicy {
    fn is_singleton_for_unlock(&self, provider: &ContentProviderPublicationInfo)
        -> Result<bool, CallbackFailure> {
        self.singleton_fields(provider.uid, provider.single_user, &provider.process_name,
            &provider.package_name, &provider.class_name, provider.process.persistent)
    }

    fn is_singleton(&self, provider: &ContentProviderPackageFacts) -> Result<bool, String> {
        self.singleton_fields(provider.uid, provider.singleton_candidate, &provider.process_name,
            &provider.package_name, &provider.class_name, provider.process_start.persistent)
            .map_err(|failure| failure.to_string())
    }

    fn is_valid_singleton_call(&self, calling_uid: u32, provider_uid: u32) -> bool {
        let provider_app_id = provider_uid % PER_USER_RANGE;
        calling_uid % PER_USER_RANGE == provider_app_id
            || provider_app_id == SYSTEM_UID as u32
            || provider_app_id == PHONE_UID
            || self
                .uid_has_permission(INTERACT_ACROSS_USERS_FULL, provider_uid)
                .unwrap_or(false)
    }
}

impl ActivityManagerContentProviderSingletonPolicy {
    fn singleton_fields(&self, uid: u32, single_user: bool, process_name: &str,
        package_name: &str, class_name: &str, persistent: bool) -> Result<bool, CallbackFailure> {
        let app_id = uid % PER_USER_RANGE;
        if app_id >= FIRST_APPLICATION_UID {
            if !single_user {
                return Ok(false);
            }
            if !self.uid_has_permission(INTERACT_ACROSS_USERS, uid).map_err(|error|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))? {
                let message = format!(
                    "Permission Denial: Component {}/{} requests FLAG_SINGLE_USER, but app does not hold {INTERACT_ACROSS_USERS}",
                    package_name, class_name);
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(message))));
            }
            return Ok(true);
        }
        if process_name == "system" {
            return Ok(true);
        }
        Ok(single_user && (app_id == PHONE_UID || persistent))
    }
}

impl ContentProviderSingletonAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn ContentProviderSingletonSource>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "ContentProvider singleton attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("ContentProvider singleton source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn ContentProviderSingletonSource>, String> {
        self.source
            .lock()
            .map_err(|_| "ContentProvider singleton attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "ContentProvider singleton source is not attached".to_owned())
    }

    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

impl ContentProviderSingletonSource for ContentProviderSingletonAttachment {
    fn is_singleton_for_unlock(&self, provider: &ContentProviderPublicationInfo)
        -> Result<bool, CallbackFailure> {
        if provider.uid % PER_USER_RANGE < FIRST_APPLICATION_UID
            && provider.process_name == "system" {
            return Ok(true);
        }
        self.source().map_err(|error| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, error)))?.is_singleton_for_unlock(provider)
    }

    fn is_singleton(&self, provider: &ContentProviderPackageFacts) -> Result<bool, String> {
        // ActivityManagerService.isSingleton owns this branch directly in API 34: every
        // predefined-UID component whose process name is exactly `system` is a singleton.  The
        // SettingsProvider installSystemProviders path (UID 1000/process `system`) therefore
        // reaches no Permission owner.  Keep the later application-UID/phone/persistent branches
        // behind their real attached source instead of making that unrelated dependency an
        // eager system-provider publication gate.
        if provider.uid % 100_000 < 10_000 && provider.process_name == "system" {
            return Ok(true);
        }
        self.source()?.is_singleton(provider)
    }

    fn is_valid_singleton_call(&self, calling_uid: u32, provider_uid: u32) -> bool {
        self.source()
            .map(|source| source.is_valid_singleton_call(calling_uid, provider_uid))
            .unwrap_or(false)
    }
}

/// D06 ProcessStats association owner projection. AssociationState/SourceState identity and
/// storage remain wholly in ProcessStats; AMS supplies exact process generations and ordering.
pub trait ContentProviderProcessStatsEffects: Send + Sync + 'static {
    /// Starts ProcessStats' association for a published stable/unstable client connection.
    fn connection_started(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
        client_package: &str,
    );
    /// Stops the exact client/provider ProcessStats association.
    fn connection_stopped(&self, client: &ProcessSnapshot, provider: &ProcessSnapshot);
    /// Starts the token-owner association used by an external acquisition.
    fn external_connection_started(
        &self,
        owner_uid: u32,
        owner_process_name: &str,
        provider: &ProcessSnapshot,
    );
    /// Stops the token-owner association used by an external acquisition.
    fn external_connection_stopped(
        &self,
        owner_uid: u32,
        owner_process_name: &str,
        provider: &ProcessSnapshot,
    );
    /// Tracks OomAdjuster's derived client process state for the association.
    fn track_connection_process_state(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
        process_state: i32,
        adjustment_sequence: i64,
    );
}

struct ContentProviderProcessStatsEffectsAttachment {
    source: Mutex<Option<Arc<dyn ContentProviderProcessStatsEffects>>>,
}

impl ContentProviderProcessStatsEffectsAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn ContentProviderProcessStatsEffects>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "ContentProvider ProcessStats attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("ContentProvider ProcessStats effects are already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn ContentProviderProcessStatsEffects>, String> {
        self.source
            .lock()
            .map_err(|_| "ContentProvider ProcessStats attachment lock is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "D06 ContentProvider ProcessStats effects are not attached".to_owned())
    }

    #[allow(dead_code)] // Retain the D06 attachment check; live readers use source()/AppProfiler readiness.
    fn ensure_attached(&self) -> Result<(), String> {
        self.source().map(|_| ())
    }
}

impl OomAdjusterContentProviderAssociationSource for ContentProviderProcessStatsEffectsAttachment {
    fn track_content_provider_process_state(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
        process_state: i32,
        adjustment_sequence: i64,
    ) {
        match self.source() {
            Ok(source) => source.track_connection_process_state(
                client,
                provider,
                process_state,
                adjustment_sequence,
            ),
            Err(message) => log::error!("{message}"),
        }
    }
}

/// Zero-copy issuer behind the one `activity` Binder extension handoff transaction.
///
/// Dependency attachments are checked before ProcessList commits its generation-local replay bit.
/// The issuer retains only owner handles; PID/startSeq state remains exclusively in ProcessRecord.
struct ActivityManagerContentProviderAppProcessHandoffAuthority {
    processes: ProcessListAuthority,
    application_storage: Arc<ActivityManagerApplicationStorageAttachment>,
    access: Arc<ContentProviderAccessAttachment>,
    singleton: Arc<ContentProviderSingletonAttachment>,
    app_profiler: Arc<AppProfiler>,
    lifecycle: Strong<dyn INativeContentProviderLifecycle>,
    publication: Strong<dyn INativeContentProviderPublication>,
}

impl ActivityManagerContentProviderAppProcessHandoffSource
    for ActivityManagerContentProviderAppProcessHandoffAuthority
{
    fn issue_content_provider_app_process_handoff(
        &self,
        caller_pid: i32,
        caller_uid: u32,
        start_seq: u64,
    ) -> Result<
        NativeActivityManagerContentProviderAppProcessHandoff,
        ActivityManagerContentProviderAppProcessHandoffError,
    > {
        self.application_storage
            .ensure_attached()
            .and_then(|()| self.access.ensure_attached())
            .and_then(|()| self.singleton.ensure_attached())
            .and_then(|()| self.app_profiler.process_stats_ready())
            .map_err(ActivityManagerContentProviderAppProcessHandoffError::OwnerNotReady)?;
        self.processes
            .claim_content_provider_app_process_handoff(caller_pid, caller_uid, start_seq)
            .map_err(ActivityManagerContentProviderAppProcessHandoffError::Process)?;
        Ok(NativeActivityManagerContentProviderAppProcessHandoff::new(
            start_seq,
            self.lifecycle.clone(),
            self.publication.clone(),
        ))
    }
}

/// Concrete provider effects over the exact ProcessList/OomAdjuster/AppErrors instances already
/// composed by AMS. Only D06 ProcessStats remains a typed external gate.
struct ProcessRecordContentProviderEffects {
    processes: ProcessListAuthority,
    oom_adjuster: Arc<OomAdjusterAuthority>,
    app_errors: AppErrorsAuthority,
    provider_binders: ContentProviderBinderAdapter,
    provider_connections: ContentProviderConnectionBinderAdapter,
    process_stats: Arc<ContentProviderProcessStatsEffectsAttachment>,
    app_profiler: Arc<AppProfiler>,
    users: Arc<UserControllerAuthority>,
    boot_flags: crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootFlags,
    activity_usage: crate::native_activity_manager_runtime::activity_usage::ActivityUsageReference,
}

impl ContentProviderProcessEffects for ProcessRecordContentProviderEffects {
    fn update_published_provider_oom(&self,
        provider: &crate::native_activity_manager_runtime::process::ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        self.oom_adjuster.update_target_typed(provider, 7).map(|_| ())
    }
    fn report_published_provider_usage(&self, user_id: u32, package: &str, authority: &str)
        -> Result<(), CallbackFailure> {
        self.users.maybe_report_provider_usage(user_id, authority, || {
            if !self.boot_flags.is_system_ready() { return Ok(()); }
            // Read AMS's original setter slot; do not resolve another LocalService or
            // replace this report with APP_COMPONENT_USED. A failure leaves the old
            // per-authority report time unchanged in UserController.
            self.activity_usage.current_usage_stats_service()
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                .report_content_provider_usage(authority, package, user_id as i32)
        })
    }
    fn update_removed_provider_oom(&self,
        provider: Option<&crate::native_activity_manager_runtime::process::ProcessRecordReportReference>)
        -> Result<(), CallbackFailure> {
        self.oom_adjuster.update_removed_provider_typed(provider)
    }
    fn start_process_stats_association(&self,
        client: &crate::native_activity_manager_runtime::process::ProcessRecordReportReference,
        provider: &crate::native_activity_manager_runtime::process::ProcessRecordReportReference,
        provider_package: &str, provider_class: &str, client_package: &str)
        -> Result<Option<Arc<dyn crate::native_activity_manager_runtime::content_provider::ProviderProcessStatsAssociation>>,
            CallbackFailure> {
        self.app_profiler.start_provider_process_stats_association(client, provider,
            provider_package, provider_class, client_package)
    }
    fn add_provider_package(&self,
        process: &crate::native_activity_manager_runtime::process::ProcessRecordReportReference,
        package: &str, version: i64) -> Result<(), CallbackFailure> {
        self.app_profiler.add_provider_package(process, package, version)
    }
    fn notify_content_provider_publish_status(&self, client: &ProcessSnapshot,
        status: crate::native_activity_manager_runtime::content_provider::ContentProviderPublishStatus)
        -> Result<(), CallbackFailure> {
        let Some(live) = self.processes.snapshot(&client.key).filter(|live|
            live.pid == client.pid && live.start_seq == client.start_seq
                && live.application_thread == client.application_thread) else { return Ok(()); };
        let Some(application_thread) = live.application_thread.as_ref() else { return Ok(()); };
        let thread = application_thread.clone().into_interface::<dyn native_application_thread_aidl::
            aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread>()
            .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::from(error)))?;
        let published = status.holder.is_some();
        let holder = match status.holder {
            Some(holder) => {
                let reference = holder.reference.unwrap_or(
                    native_framework::native_content_runtime::ProviderReference::Stable);
                self.provider_connections.remote_acquired_to_wire(&self.provider_binders,
                    holder, reference).map_err(|error| match error {
                        native_framework::native_content_runtime::ContentError::Original(original) => original,
                        error => CallbackFailure::new(error),
                    })?
            }
            None => ContentProviderConnectionBinderAdapter::unpublished_holder(
                status.authorities.clone(), status.no_release_needed),
        };
        match thread.r#notifyContentProviderPublishStatus(&holder,
            &status.authorities.join(";"), status.user_id, published) {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }
    fn schedule_install_provider_from_unlock(
        &self,
        application_thread: &SpIBinder,
        provider: &ContentProviderPublicationInfo,
    ) -> Result<(), crate::native_activity_manager_runtime::content_provider::EncryptionUnawareProviderCallError> {
        use crate::native_activity_manager_runtime::content_provider::EncryptionUnawareProviderCallError as CallError;
        let wire = NativeContentProviderInfoWireCodec::new().encode(provider)
            .map_err(|error| CallError::Runtime(CallbackFailure::new(error)))?;
        let thread = application_thread.clone().into_interface::<
            dyn native_application_thread_aidl::aidl::android::app::nativeactivitythread::
                INativeApplicationThread::INativeApplicationThread>()
            .map_err(|error| CallError::Runtime(
                native_framework::native_binder_death::failure::status_to_callback_failure(error.into())))?;
        thread.r#scheduleInstallProvider(&wire).map_err(|status| {
            let remote = status.is_remote_transport_failure();
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
            if remote { CallError::Remote(failure) } else { CallError::Runtime(failure) }
        })
    }

    fn process_for_token(
        &self,
        token: &Arc<dyn ContentProviderProcessToken>,
    ) -> Result<Option<ProcessSnapshot>, String> {
        Ok(self
            .processes
            .attached_snapshot_for_content_provider_token(token.binder_identity()))
    }

    fn process_generation(
        &self,
        key: &ProcessKey,
        pid: i32,
        start_seq: u64,
    ) -> Option<ProcessSnapshot> {
        self.processes.snapshot(key).filter(|process| {
            process.pid == pid
                && process.start_seq == start_seq
                && (process.attached || process.pending_finish_attach)
                && process.application_thread.is_some()
        })
    }

    fn schedule_install_provider(
        &self,
        process: &ProcessSnapshot,
        provider: &native_framework::native_content_adapter::ContentProviderPublicationInfo,
    ) -> Result<(), CallbackFailure> {
        let wire = NativeContentProviderInfoWireCodec::new()
            .encode(provider)
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("encoding ContentProvider install callback failed: {error}"))))?;
        // CPH captured this IApplicationThread at the original warm-process branch. A death
        // before the call is handled by that Binder's RemoteException, not a second lookup.
        let application_thread = process
            .application_thread
            .as_ref()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ContentProvider install target has no captured ApplicationThread")))?;
        let thread = application_thread.clone().into_interface::<
            dyn native_application_thread_aidl::aidl::android::app::nativeactivitythread::
                INativeApplicationThread::INativeApplicationThread>()
            .map_err(|status| native_framework::native_binder_death::failure::
                status_to_callback_failure(status.into()))?;
        match thread.r#scheduleInstallProvider(&wire) {
            Ok(()) => Ok(()),
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => Ok(()),
            Err(status) => Err(native_framework::native_binder_death::failure::
                status_to_callback_failure(status)),
        }
    }

    fn notify_unstable_provider_died(
        &self,
        client: &ProcessSnapshot,
        endpoint: Arc<dyn ContentProviderEndpoint>,
    ) -> Result<(), String> {
        let provider = self
            .provider_binders
            .original_provider(&endpoint)
            .map_err(|error| format!("provider endpoint lacks its original Binder: {error}"))?;
        let live = self
            .processes
            .snapshot(&client.key)
            .filter(|live| {
                live.pid == client.pid
                    && live.start_seq == client.start_seq
                    && live.application_thread == client.application_thread
                    && live.attached
            })
            .ok_or_else(|| "unstable provider client generation is no longer live".to_owned())?;
        let application_thread = live
            .application_thread
            .as_ref()
            .ok_or_else(|| "unstable provider client has no ApplicationThread".to_owned())?;
        let thread = BinderApplicationThreadTransport::interface(application_thread)?;
        // API-34 ignores RemoteException; ProcessList's ApplicationThread death edge owns cleanup.
        let _ = thread.r#unstableProviderDied(&provider);
        Ok(())
    }

    fn kill_stable_provider_client(&self, client: &ProcessSnapshot, provider_component: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if client.persistent || u32::try_from(client.pid).ok() == Some(std::process::id()) {
            return Ok(());
        }
        let reason = format!("depends on provider {provider_component} in dying process");
        self
            .processes
            .kill_content_provider_generation(client, &reason)?;
        Ok(())
    }

    fn app_not_responding_via_provider(&self, process_root: crate::native_activity_manager_runtime::process::ProcessAnrReference,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>) -> Result<(), CallbackFailure> {
        let name=process_root.process_name().to_owned();
        self.app_errors.app_not_responding_for_content_provider(process_root, name, timeout)
    }

    fn provider_publish_timed_out(&self, provider_process: &ProcessSnapshot)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.processes.kill_content_provider_generation(
            provider_process,
            "timeout publishing content providers",
        )?;
        Ok(())
    }

    fn connection_started(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
        client_package: &str,
    ) {
        let _ = client_package;
        if !self
            .processes
            .content_provider_connection_started(client, provider)
        {
            log::error!(
                "ContentProvider connection start rejected stale client/provider generation"
            );
        }
    }

    fn connection_stopped(&self, client: &ProcessSnapshot, provider: &ProcessSnapshot) {
        // Host or client death may already have removed the ProcessRecord generation before
        // ProviderMap posts its lock-external connection cleanup. The exact-generation helper
        // therefore intentionally treats that cleanup as an idempotent no-op.
        let _ = self
            .processes
            .content_provider_connection_stopped(client, provider);
    }

    fn external_connection_started(
        &self,
        owner_uid: u32,
        owner_process_name: &str,
        provider: &ProcessSnapshot,
    ) {
        self.process_stats
            .source()
            .map(|source| {
                source.external_connection_started(owner_uid, owner_process_name, provider)
            })
            .unwrap_or_else(|message| log::error!("{message}"));
        if !self.processes.content_provider_external_started(provider) {
            log::error!("ContentProvider external start rejected stale provider generation");
        }
    }

    fn external_connection_stopped(
        &self,
        owner_uid: u32,
        owner_process_name: &str,
        provider: &ProcessSnapshot,
    ) {
        // The hosting ProcessRecord can be gone when provider death drains external handles.
        let _ = self.processes.content_provider_external_stopped(provider);
        self.process_stats
            .source()
            .map(|source| {
                source.external_connection_stopped(owner_uid, owner_process_name, provider)
            })
            .unwrap_or_else(|message| log::error!("{message}"));
    }

    fn update_provider_oom(&self,
        provider: &crate::native_activity_manager_runtime::process::ProcessServiceReference,
        reason: i32) -> Result<bool, CallbackFailure> {
        self.oom_adjuster.update_content_provider_process(provider, reason)
    }
}

struct EmbeddedContentProviderIdentity(BinderContentCallingIdentitySource);

impl ContentProviderCallingIdentitySource for EmbeddedContentProviderIdentity {
    fn calling_identity(&self) -> Result<ProviderCallingIdentity, String> {
        self.0
            .calling_identity()
            .map(|identity| ProviderCallingIdentity {
                pid: identity.pid,
                uid: identity.uid,
            })
    }
}

struct BinderProviderEndpointDeathRegistration {
    binder: SpIBinder,
    recipient: native_framework::native_binder_death::BinderDeathRecipient,
    dead: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for BinderProviderEndpointDeathRegistration {
    fn drop(&mut self) {
        if !self.dead.load(std::sync::atomic::Ordering::Acquire) {
            let _ = self.recipient.unlink(&self.binder);
        }
    }
}

impl ProviderEndpointDeathRegistration for BinderProviderEndpointDeathRegistration {}

struct BinderProviderEndpointDeathSource(ContentProviderBinderAdapter);

impl ContentProviderEndpointDeathSource for BinderProviderEndpointDeathSource {
    fn link_death(
        &self,
        endpoint: Arc<dyn ContentProviderEndpoint>,
        callback: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
    ) -> Result<Option<Box<dyn ProviderEndpointDeathRegistration>>,
        native_framework::native_content_runtime::ContentError> {
        let binder = self.0.original_provider(&endpoint)?.as_binder();
        if !binder.is_remote() { return Ok(None); }
        let dead = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let callback_dead = dead.clone();
        let recipient = native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
            callback_dead.store(true, std::sync::atomic::Ordering::Release);
            callback()
        });
        recipient.link(&binder).map_err(|error|
            native_framework::native_content_runtime::ContentError::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    error.original_link_exception_status())))?;
        Ok(Some(Box::new(BinderProviderEndpointDeathRegistration { binder, recipient, dead })))
    }
}

struct ProviderRemovalTask(Option<Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>>);

struct ProviderRemovalTaskDispatcher;

impl TypedEventDispatcher<ProviderRemovalTask> for ProviderRemovalTaskDispatcher {
    fn dispatch(&self, task: ProviderRemovalTask) {
        if let Err(error) = self.try_dispatch(task) { std::panic::panic_any(error); }
    }
    fn try_dispatch(&self, mut task: ProviderRemovalTask) -> Result<(), CallbackFailure> {
        match task.0.take() { Some(task) => task(), None => Ok(()) }
    }
}

struct BackgroundContentProviderRemovalScheduler {
    handler: TypedHandler<ProviderRemovalTask>,
}

impl BackgroundContentProviderRemovalScheduler {
    fn new(handler: &native_framework::native_handler_runtime::Handler) -> Self {
        Self {
            handler: handler.typed(Arc::new(ProviderRemovalTaskDispatcher)),
        }
    }
}

impl ContentProviderRemovalScheduler for BackgroundContentProviderRemovalScheduler {
    fn schedule(&self, delay_millis: u64,
        task: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>)
        -> Result<bool, CallbackFailure> {
        match self.handler.send_delayed(
                ProviderRemovalTask(Some(task)),
                delay_millis,
                MessageOptions { callback_token: Some(
                    native_framework::native_handler_runtime::CallbackToken::new()),
                    ..MessageOptions::default() },
            ) {
            Ok(()) => Ok(true),
            Err(HandlerError::QueueClosed) => Ok(false),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

/// The API-34 pre-PMS ActiveServices construction phase.
///
/// It owns the same authority later consumed by ActivityManagerComponentOwner and exposes only
/// the early system_server binding route. No Binder readiness is published here.
pub struct ActivityManagerEarlyServicesOwner {
    core_identity: Arc<()>,
    constants: Arc<ActivityManagerConstantsAuthority>,
    component_alias: Arc<component_alias::ComponentAliasResolver>,
    users: Arc<UserControllerAuthority>,
    app_errors: AppErrorsAuthority,
    services: ActiveServicesAuthority,
    pending_intents: PendingIntentControllerAuthority,
    firewall: Option<Arc<IntentFirewallAuthority>>,
    device_idle: ActivityManagerDeviceIdleAuthority,
    pending_temp_allowlists: PendingTempAllowlists,
    system_service_route: Arc<NativeSystemServiceActiveServicesRoute>,
}

impl ActivityManagerEarlyServicesOwner {
    /// Original AMS constructor attaches its already-created ProcessStatsService before any
    /// application ServiceRecord can be resolved. Both consumers retain the same strong lease.
    pub fn attach_process_stats_direct_lease(&self, runtime: &ActivityManagerRuntime,
        lease: ProcessStatsDirectLease) -> Result<(), String> {
        self.services.attach_process_stats_direct_lease(lease.clone())?;
        runtime.app_profiler().attach_process_stats_direct_lease(lease)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start<C>(
        runtime: &ActivityManagerRuntime,
        process_owner: &ActivityManagerProcessOwner,
        compat: Arc<C>,
        anr_traces: Arc<dyn AnrTraceSource>,
    ) -> Result<Self, super::process_owner::ProcessOwnerStartFailure>
    where C: ServiceCompatSource + PendingIntentCompatSource + 'static,
    {
        let core_identity = process_owner.claim_early_services()?;
        let constants = process_owner.constants();
        let users = process_owner.user_controller_before_user_owner();
        let processes = process_owner.processes();
        let app_errors = AppErrorsAuthority::new_before_anr_policy(
            &runtime.main_handler(),
            processes.clone(),
            Arc::new(BinderApplicationErrorTransport::default()),
            anr_traces,
        )?;
        runtime.attach_app_errors_ui(&app_errors)?;
        let services = ActiveServicesAuthority::new_before_post_package_sources(
            processes.clone(),
            &runtime.main_handler(),
            runtime.permission_authority(),
            compat.clone(),
            runtime.uid_state_authority(),
            users.clone(),
            Arc::new(BinderApplicationThreadTransport::default()),
            Arc::new(BinderServiceConnectionTransport::default()),
            Arc::new(app_errors.clone()),
            process_owner.oom_adjuster(),
        )?;
        services.attach_constants(constants.clone())?;
        services.attach_boot_phase(runtime.boot_phase_state())?;
        let service_usage = runtime.activity_usage_reference();
        services.attach_service_usage_reporter(Arc::new(move |package, user| {
            service_usage.current_usage_stats_service()
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                .report_package_event(package, user as i32, 31)
        }))?;
        let task_manager = process_owner.task_manager_binding();
        services.attach_shutting_down_source(Arc::new(move || task_manager.is_shutting_down()))?;
        let weak_constants = Arc::downgrade(&constants);
        let weak_profiler = Arc::downgrade(&runtime.app_profiler());
        services.attach_service_restart_policy(Arc::new(move || {
            let constants = weak_constants.upgrade()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "AMS Constants released before service restart")))?;
            if !constants.enable_extra_service_restart_delay() {
                return Ok((false, [0; 4], 0));
            }
            let profiler = weak_profiler.upgrade()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "AppProfiler released before service restart")))?;
            let memory_factor = profiler.get_last_memory_level_locked();
            Ok((true, constants.extra_service_restart_delays(), memory_factor))
        }))?;
        let weak_services = services.downgrade();
        let weak_constants = Arc::downgrade(&constants);
        runtime.app_profiler().attach_memory_pressure_consumer(Arc::new(move |old, new| {
            let result = weak_services.with_owner_monitor(|services| -> Result<(), String> {
                let constants = weak_constants.upgrade()
                    .ok_or_else(|| "AMS Constants released before memory pressure message".to_owned())?;
                if constants.enable_extra_service_restart_delay() {
                    let delays = constants.extra_service_restart_delays();
                    let old_delay = *delays.get(old as usize)
                        .ok_or_else(|| format!("invalid previous memory factor {old}"))?;
                    let new_delay = *delays.get(new as usize)
                        .ok_or_else(|| format!("invalid current memory factor {new}"))?;
                    services.reschedule_service_restarts_on_memory_pressure_locked(
                        old_delay, new_delay, "mem-pressure-event");
                }
                Ok(())
            });
            result.and_then(|value| value).map_err(|error|
                native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, error)))
        }))?;
        let weak_services = services.downgrade();
        let weak_profiler = Arc::downgrade(&runtime.app_profiler());
        constants.attach_service_restart_config_consumer(Arc::new(move |constants, config, key| {
            let result = weak_services.with_owner_monitor(|services| -> Result<(), String> {
                let change = constants.update_service_restart_property_locked(config, key)?;
                let Some(change) = change else { return Ok(()); };
                let profiler = weak_profiler.upgrade()
                    .ok_or_else(|| "AppProfiler released before restart config callback".to_owned())?;
                let factor = profiler.get_last_memory_level_locked() as usize;
                match change {
                    ServiceRestartConfigChange::Delays { new, old } => {
                        // Preserve the API-34 config callback's actual new/old argument order.
                        let new_delay = *new.get(factor)
                            .ok_or_else(|| format!("invalid memory factor {factor}"))?;
                        let old_delay = *old.get(factor)
                            .ok_or_else(|| format!("invalid memory factor {factor}"))?;
                        services.reschedule_service_restarts_on_memory_pressure_locked(
                            new_delay, old_delay, "config");
                    }
                    ServiceRestartConfigChange::Enabled { old, new } => {
                        let delay = *constants.extra_service_restart_delays().get(factor)
                            .ok_or_else(|| format!("invalid memory factor {factor}"))?;
                        services.reschedule_service_restarts_on_memory_pressure_locked(
                            if old { delay } else { 0 }, if new { delay } else { 0 }, "config");
                    }
                }
                Ok(())
            });
            result.and_then(|value| value).map_err(|error|
                native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, error)))
        }))?;
        let pending_temp_allowlists = PendingTempAllowlists::default();
        let device_idle = ActivityManagerDeviceIdleAuthority::new(process_owner.oom_adjuster(),
            processes.shared_state(), runtime.process_lock(), &runtime.ui_handler(),
            pending_temp_allowlists.clone());
        processes.attach_uid_allowlists(device_idle.clone(), pending_temp_allowlists.clone())?;
        let service_device_idle: Arc<
            dyn crate::native_activity_manager_runtime::services::ServiceDeviceIdleAllowlistSource,
        > = Arc::new(device_idle.clone());
        services.attach_device_idle_allowlist_source(service_device_idle)?;
        let service_pid = i32::try_from(process::id())
            .map_err(|_| "system_server PID exceeds Android's signed range".to_owned())?;
        let system_service_route = Arc::new(NativeSystemServiceActiveServicesRoute::new(
            services.clone(),
            service_pid,
        )?);
        // AMS constructs this controller after its UserController and before
        // AppRestrictionController, not after PMS/BroadcastQueue's Native wiring.
        // Retain the same Constants owner across this early controller and later consumers.
        // ATMS LocalService capture remains unfinished.
        let pending_intents = PendingIntentControllerAuthority::new_before_package_sources(
            &runtime.main_handler(), users.clone(), compat,
            Arc::new(BinderPendingIntentCallbackTransport::default()),
            runtime.permission_authority(), processes, services.clone(),
            constants.clone(),
        );
        Ok(Self {
            core_identity,
            component_alias: Arc::new(component_alias::ComponentAliasResolver::new()),
            constants,
            users,
            app_errors,
            services,
            pending_intents,
            firewall: None,
            device_idle,
            pending_temp_allowlists,
            system_service_route,
        })
    }

    /// Called at the original point after AppRestrictionController and before ATMS initialize.
    /// A later Package attachment must not reload rules or create a second observer/Handler.
    pub fn construct_intent_firewall(
        &mut self, runtime: &ActivityManagerRuntime, process_owner: &ActivityManagerProcessOwner,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !process_owner.owns_core(&self.core_identity) {
            return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"IntentFirewall belongs to a different AMS ProcessList")));
        }
        if self.firewall.is_some() { return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"AMS IntentFirewall already constructed"))); }
        self.firewall = Some(Arc::new(IntentFirewallAuthority::android_before_package_source(
            &runtime.main_handler(), &process_owner.processes(), runtime.permission_authority(),
        ).map_err(crate::native_activity_manager_runtime::intent_firewall::IntentFirewallError::into_callback_failure)?));
        Ok(())
    }

    /// ATMS.initialize retains this same pre-PMS IntentFirewall identity. The Arc is a local
    /// reference to the original AMS authority, not another rule set or a Host-owned proxy.
    pub fn intent_firewall(&self) -> Result<Arc<IntentFirewallAuthority>, String> {
        self.firewall.as_ref().cloned().ok_or_else(||
            "AMS IntentFirewall is not constructed before ATMS.initialize".to_owned())
    }

    /// Returns AMS's one pre-PMS UserController. NativeUser later attaches its paired sources to
    /// this same instance; callers must not construct a replacement authority.
    pub fn users(&self) -> Arc<UserControllerAuthority> {
        Arc::clone(&self.users)
    }

    /// Retains the original pre-PMS AppErrors authority for AMS LocalService queries.
    pub(crate) fn app_errors(&self) -> AppErrorsAuthority {
        self.app_errors.clone()
    }

    /// Returns the real pre-PMS route used by DataLoader and later system_server consumers.
    pub fn system_service_route(&self) -> Arc<NativeSystemServiceActiveServicesRoute> {
        Arc::clone(&self.system_service_route)
    }

    pub fn services(&self) -> ActiveServicesAuthority {
        self.services.clone()
    }

    /// The one PendingIntentController constructed in AMS's pre-PMS owner phase.
    pub fn pending_intents(&self) -> PendingIntentControllerAuthority {
        self.pending_intents.clone()
    }
}

/// Typed original-owner gate for the debuggerd/native variant of
/// `handleApplicationCrashInner`.
///
/// This is intentionally distinct from canonical transaction 13: debuggerd uses a different
/// caller, ProcessList receipt and CriticalEventLog branch. Implementations perform Incremental,
/// EventLog/stats/CriticalEventLog, D04 WPC crash-tag/relaunch and D04 DropBox effects in source
/// order. There is no default implementation; a later debuggerd report fails explicitly until
/// the real host attaches it, without changing the listener's original startup point.
pub trait NativeCrashAmsPreludeEffects: Send + Sync + 'static {
    fn handle_native_crash_prelude(
        &self,
        report: &NativeCrashListenerCrashReport,
    ) -> Result<(), String>;
}

/// AMS's exact post-spawn failure transition.  It holds only the existing lifecycle authority;
/// the Package appId is read from the immutable ProcessStartSpec that Package already supplied to
/// ProcessList, and no Package/Storage/AppErrors state is copied into this endpoint.
struct ActivityManagerProcessStartFailureCleanup {
    lifecycle: ActivityManagerLifecycleAuthority,
}

impl ProcessStartFailureCleanup for ActivityManagerProcessStartFailureCleanup {
    fn force_stop_after_start_failure(&self, package_name: &str, app_id: u32, user_id: u32)
        -> Result<(), CallbackFailure> {
        let user_id = i32::try_from(user_id).map_err(CallbackFailure::new)?;
        self.lifecycle
            .force_stop_package(
                Some(package_name),
                Some(app_id),
                user_id,
                true,
                false,
                false,
                "start failure",
            )
            .map(|_| ())
            .map_err(crate::native_activity_manager_runtime::lifecycle::ActivityManagerLifecycleError::into_callback_failure)
    }
}

/// The D03 authorities which together form ActivityManagerService after the early process owner.
#[derive(Clone, Debug)]
pub enum ActivityManagerComponentStartError {
    /// Existing pre-Package attachment/constructor failure; its prior diagnostic is preserved.
    Existing(String),
    /// Original AppOps.startWatchingActive exception with its producer Throwable lease.
    CameraWatcher(CallbackFailure),
    /// Original constructor-end OOM failure, before android.bg cpuset adjustment.
    Constructor(CallbackFailure),
}

impl From<String> for ActivityManagerComponentStartError {
    fn from(value: String) -> Self { Self::Existing(value) }
}

impl std::fmt::Display for ActivityManagerComponentStartError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Existing(message) => formatter.write_str(message),
            Self::CameraWatcher(error) => write!(formatter, "AMS camera AppOps watcher: {error}"),
            Self::Constructor(error) => write!(formatter, "AMS constructor OOM adjustment: {error}"),
        }
    }
}

impl std::error::Error for ActivityManagerComponentStartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CameraWatcher(error) | Self::Constructor(error) => Some(error),
            Self::Existing(_) => None,
        }
    }
}

// Existing Native composition diagnostics have no Android exception counterpart.
// Only the actual OOM producer above/below supplies an original Throwable carrier.
fn component_native_failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

#[cfg(native_services_image)]
use native_framework::native_future_task as anr_future;
#[cfg(not(native_services_image))]
use native_future_task_client as anr_future;

struct AnrCpuUpdate {
    profiler: Arc<AppProfiler>,
    latency: Arc<native_framework::native_timeout_record::AnrLatencyTracker>,
}

impl AnrCpuUpdate {
    fn complete(&self) -> anr_future::Completion {
        self.latency.update_cpu_stats_now_called();
        match self.profiler.update_cpu_stats_now_for_anr() {
            Ok(()) => {
                self.latency.update_cpu_stats_now_returned();
                anr_future::Completion::normal(anr_future::Value::null())
            }
            Err(error) => error.into_future_completion(),
        }
    }
}

#[cfg(native_services_image)]
impl native_future_task_abi::RustCallable for AnrCpuUpdate {
    unsafe fn call(&self, _: *const std::ffi::c_void) -> anr_future::Completion { self.complete() }
}

// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[cfg(not(native_services_image))]
unsafe extern "C" fn anr_update_cpu(context: *mut std::ffi::c_void, _: *const std::ffi::c_void)
    -> anr_future::Completion {
    (*context.cast::<AnrCpuUpdate>()).complete()
}

// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_anr_cpu(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<AnrCpuUpdate>()));
}

/// Constructor arguments for AMS's existing error-UI fields. This contains
/// original object/field references, no independent UI state or service lookup.
pub struct ActivityManagerAnrUiInputs {
    context: native_framework::native_context_impl::NativeApplicationContext,
    ui_context: native_framework::native_context_impl::NativeApplicationContext,
    resolver: native_framework::native_content_runtime::NativeContentResolver,
    #[cfg(native_services_image)]
    window_manager: Arc<Mutex<Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>>>,
    boot_flags: crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootFlags,
    package_watchdog: Arc<crate::native_package_watchdog::NativePackageWatchdog>,
}
mod managed_crash_effects {
    //! API-34 AMS.handleApplicationCrashInner prelude and the AppErrors managed-crash effects,
    //! implemented by the same production AppErrors policy owner as the ANR route.
    //!
    //! Local deviations (BACKLOG): FrameworkStatsLog APP_CRASH_OCCURRED, CriticalEventLog and the
    //! "*_crash" DropBox entry are not written; AppErrorDialog is not ported, so the crash dialog
    //! resolves as CANT_SHOW; WPC.computeRelaunchReason reports NONE.
    use super::NativeAnrPolicy;
    use crate::native_activity_manager_runtime::app_errors::{
        AppErrorsCrashControllerAction, AppErrorsCrashDialogAction, AppErrorsCrashDialogRequest,
        AppErrorsCrashDialogResult, AppErrorsManagedCrashActivityEffects, AppErrorsManagedCrashBatteryStats,
        AppErrorsManagedCrashCaller, AppErrorsManagedCrashDialogEffects, AppErrorsManagedCrashEventLog,
        AppErrorsManagedCrashInfo, AppErrorsManagedCrashPackageWatchdog, AppErrorsManagedCrashPolicy,
        AppErrorsManagedCrashPolicySource, AppErrorsManagedCrashProcessRecordEffects,
        AppErrorsManagedCrashReport, AppErrorsRelaunchReason,
    };
    use crate::native_activity_manager_runtime::process::{
        ProcessAnrReference, ProcessListManagedCrashReceipt, ProcessSnapshot,
    };
    use native_framework::native_event_log_client::{write_event_array, EventItem};

    fn text(failure: impl std::fmt::Display) -> String { failure.to_string() }

    impl NativeAnrPolicy {
        fn crash_process(&self, process: &ProcessSnapshot) -> Result<ProcessAnrReference, String> {
            self.processes.retained_process_for_snapshot(process).ok_or_else(||
                format!("managed-crash ProcessRecord {} is no longer current", process.key.process_name))
        }
        fn crash_receipt_process(&self, receipt: &ProcessListManagedCrashReceipt)
            -> Result<ProcessAnrReference, String> {
            self.processes.retained_managed_crash_process(receipt).ok_or_else(||
                "managed-crash ProcessRecord receipt is no longer current".to_owned())
        }
    }

    impl super::super::ManagedCrashPreludeEffects for NativeAnrPolicy {
        fn handle_managed_crash_prelude(&self, request: &mut super::super::ManagedCrashPreludeRequest)
            -> Result<(), String> {
            // Incremental loading progress stays 1: no APK on this product is incremental.
            let caller = request.caller();
            let flags = request.process().and_then(|process| process.application_info_flags)
                .map_or(-1, |flags| flags.public as i32);
            let info = request.crash_info().clone();
            let _ = write_event_array(30_039 /* am_crash */, Some(&[
                EventItem::Int32(caller.pid), EventItem::Int32((caller.uid / 100_000) as i32),
                EventItem::String(request.process_name()), EventItem::Int32(flags),
                info.exception_class_name.as_deref().map_or(EventItem::Null, EventItem::String),
                info.exception_message.as_deref().map_or(EventItem::Null, EventItem::String),
                info.throw_file_name.as_deref().map_or(EventItem::Null, EventItem::String),
                EventItem::Int32(info.throw_line_number), EventItem::Int32(0 /* recoverable */),
            ]));
            // relaunchReasonToString(RELAUNCH_REASON_NONE) is null; crashTag is unchanged.
            Ok(())
        }
    }

    impl AppErrorsManagedCrashPolicySource for NativeAnrPolicy {
        fn wall_clock_millis(&self) -> Result<i64, String> {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_millis() as i64).map_err(text)
        }
        fn capture_handle_app_crash_policy(&self) -> Result<AppErrorsManagedCrashPolicy, String> {
            use crate::native_activity_manager_runtime::app_errors::AnrPolicySource;
            Ok(AppErrorsManagedCrashPolicy {
                uptime_millis: native_framework::native_handler_runtime::uptime_millis() as i64,
                minimum_crash_interval_millis: self.minimum_crash_interval().map_err(text)?,
                crash_count_reset_interval_millis: self.crash_count_reset_interval().map_err(text)?,
                crash_count_limit: self.crash_count_limit().map_err(text)?,
                show_background_errors: self.show_background_anr_for_current_user().map_err(text)?,
            })
        }
    }

    impl AppErrorsManagedCrashProcessRecordEffects for NativeAnrPolicy {
        fn has_active_instrumentation(&self, receipt: &ProcessListManagedCrashReceipt) -> Result<bool, String> {
            Ok(self.crash_receipt_process(receipt)?.has_active_instrumentation())
        }
        fn start_problem_after_process_record_mark(&self, receipt: &ProcessListManagedCrashReceipt,
            _report: &AppErrorsManagedCrashReport) -> Result<(), String> {
            use crate::native_activity_manager_runtime::app_errors::AnrPolicySource;
            // startAppProblemLSP: the error-report receiver is resolved for current profiles,
            // then every BroadcastQueue's onApplicationProblemLocked.
            let process = self.crash_receipt_process(receipt)?;
            let (user, package, flags) = process.with_report_fields(|fields|
                (fields.key.uid / 100_000, fields.package_names.first().cloned(), fields.application_info_flags.public));
            if self.current_profile_ids().map_err(text)?.contains(&(user as i32)) {
                if let Some(package) = package { let _ = self.error_report_receiver(&package, flags as i32).map_err(text)?; }
            }
            self.on_application_problem(&process).map_err(text)
        }
        fn post_crash_handler(&self, receipt: &ProcessListManagedCrashReceipt) -> Result<(), String> {
            // handleAppCrashLSPB posts ProcessErrorStateRecord.mCrashHandler; the Android rear
            // policy owns that post, this host-only entry has nothing further to do.
            self.crash_receipt_process(receipt).map(|_| ())
        }
    }

    impl AppErrorsManagedCrashActivityEffects for NativeAnrPolicy {
        fn compute_relaunch_reason(&self, _process: Option<&ProcessSnapshot>) -> Result<AppErrorsRelaunchReason, String> {
            Ok(AppErrorsRelaunchReason::None)
        }
        fn handle_in_activity_controller(&self, _caller: AppErrorsManagedCrashCaller,
            _process: Option<&ProcessSnapshot>, _report: &AppErrorsManagedCrashReport, _wall_clock_millis: i64)
            -> Result<AppErrorsCrashControllerAction, String> {
            // IActivityManager.setActivityController is not ported: mActivityController is null.
            Ok(AppErrorsCrashControllerAction::Continue)
        }
        fn stop_freezing_activities(&self, process: &ProcessSnapshot) -> Result<(), String> {
            self.crash_process(process)?.window().stop_freezing_activities_for_error().map_err(text)
        }
        fn on_handle_app_crash(&self, process: &ProcessSnapshot) -> Result<(), String> {
            self.crash_process(process)?.window().on_handle_app_crash().map_err(text)
        }
        fn finish_top_crashed_activities(&self, process: &ProcessSnapshot, reason: &str) -> Result<i32, String> {
            self.crash_process(process)?.window().finish_top_crashed_activities(reason).map_err(text)
        }
        fn resume_top_activities(&self) -> Result<(), String> {
            self.task_manager.resume_top_activities_after_crash().map_err(text)
        }
        fn clear_non_system_home_preferred_activities_if_needed(&self, process: &ProcessSnapshot) -> Result<(), String> {
            let process = self.crash_process(process)?;
            if process.window().is_home_process() && process.window().has_activities()
                && process.with_report_fields(|fields| fields.application_info_flags.public & 1 == 0) {
                process.window().clear_package_preferred_for_home_activities().map_err(text)?;
            }
            Ok(())
        }
        fn restart_task(&self, _task_id: i32) -> Result<(), String> {
            Err("AppErrors crash-dialog restart (startActivityFromRecents) is not paired".to_owned())
        }
    }

    impl AppErrorsManagedCrashDialogEffects for NativeAnrPolicy {
        fn resolve(&self, _request: AppErrorsCrashDialogRequest,
            _read_owner_state: &mut dyn FnMut() -> Result<crate::native_activity_manager_runtime::app_errors::AppErrorsCrashDialogOwnerState, String>,
            _on_dialog_shown: &mut dyn FnMut(i64) -> Result<(), String>) -> Result<AppErrorsCrashDialogResult, String> {
            // AppErrorDialog is not ported (BACKLOG): no UI is shown, as for AppErrorDialog.CANT_SHOW.
            Ok(AppErrorsCrashDialogResult { action: AppErrorsCrashDialogAction::CannotShow })
        }
        fn note_crash_action(&self, _action: AppErrorsCrashDialogAction) -> Result<(), String> {
            // MetricsLogger ACTION_APP_CRASH_* is not ported.
            Ok(())
        }
        fn launch_application_details(&self, _process: &ProcessSnapshot) -> Result<(), String> {
            Err("AppErrors application-details launch is not paired".to_owned())
        }
        fn launch_error_report(&self, _process: &ProcessSnapshot, _wall_clock_millis: i64,
            _crash_info: &AppErrorsManagedCrashInfo) -> Result<(), String> {
            Err("AppErrors error-report launch is not paired".to_owned())
        }
    }

    impl AppErrorsManagedCrashPackageWatchdog for NativeAnrPolicy {
        fn note_app_crash(&self, process: &ProcessSnapshot) -> Result<(), String> {
            let process = self.crash_process(process)?;
            let Some(packages) = process.versioned_packages().map_err(text)? else { return Ok(()); };
            self.package_watchdog.on_package_failure_original(packages.into_iter().map(|(package_name, version_code)|
                crate::native_package_watchdog::VersionedPackage { package_name, version_code }).collect(),
                crate::native_package_watchdog::FailureReason::AppCrash).map_err(text)
        }
    }

    impl AppErrorsManagedCrashBatteryStats for NativeAnrPolicy {
        fn note_process_crash(&self, process: &ProcessSnapshot) -> Result<(), String> {
            self.battery_stats.note_process_crash(&process.key.process_name, process.key.uid as i32).map_err(text)
        }
    }

    impl AppErrorsManagedCrashEventLog for NativeAnrPolicy {
        fn process_crashed_too_much(&self, process: &ProcessSnapshot, _quick_crash: bool) -> Result<(), String> {
            let _ = write_event_array(30_032, Some(&[EventItem::Int32((process.key.uid / 100_000) as i32),
                EventItem::String(&process.key.process_name), EventItem::Int32(process.pid)]));
            Ok(())
        }
        fn process_marked_bad(&self, process: &ProcessSnapshot) -> Result<(), String> {
            let _ = write_event_array(30_015, Some(&[EventItem::Int32((process.key.uid / 100_000) as i32),
                EventItem::Int32(process.key.uid as i32), EventItem::String(&process.key.process_name)]));
            Ok(())
        }
    }
}

impl ActivityManagerAnrUiInputs {
    pub fn new(runtime: &ActivityManagerRuntime,
        context: native_framework::native_context_impl::NativeApplicationContext,
        ui_context: native_framework::native_context_impl::NativeApplicationContext,
        resolver: native_framework::native_content_runtime::NativeContentResolver,
        package_watchdog: Arc<crate::native_package_watchdog::NativePackageWatchdog>) -> Self {
        Self { context,ui_context,resolver,package_watchdog,
            #[cfg(native_services_image)]
            window_manager: runtime.error_dialog_window_manager_reference(),
            boot_flags: runtime.boot_flags(),
        }
    }
}

struct NativeAnrPolicy {
    owner: std::sync::Weak<ActivityManagerComponentOwner>,
    context: native_framework::native_context_impl::NativeApplicationContext,
    ui_context: native_framework::native_context_impl::NativeApplicationContext,
    #[cfg(native_services_image)]
    window_manager: Arc<Mutex<Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>>>,
    boot_flags: crate::native_activity_manager_runtime::boot_phase::ActivityManagerBootFlags,
    package_watchdog: Arc<crate::native_package_watchdog::NativePackageWatchdog>,
    processes: ProcessListAuthority,
    task_manager: super::process_owner::ActivityManagerTaskManagerBinding,
    app_profiler: Arc<AppProfiler>,
    app_exit_info: AppExitInfoAuthority,
    trace_error_logger: crate::native_trace_error_logger::TraceErrorLogger,
    packages: crate::native_package_service::launcher_apps_consumer::NativeLauncherAppsPackageAdapter,
    settings: native_framework::native_content_settings_client::NativeSettingsIntClient,
    resolver: native_framework::native_content_runtime::NativeContentResolver,
    battery_stats: Arc<crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner>,
    reports: Arc<crate::native_activity_manager_runtime::ActivityManagerSystemServerWtfAuthority>,
}

impl AnrPolicySource for NativeAnrPolicy {
    fn anr_controller(&self, info: Option<&native_framework::native_application_info_client::ApplicationInfoReference>)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::AnrController>>,CallbackFailure> {
        self.task_manager.anr_controller(info)
    }

    fn minimum_crash_interval(&self)->Result<i64,CallbackFailure>{
        Ok(i64::from(self.owner.upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .constants.minimum_crash_interval()))
    }
    fn crash_count_reset_interval(&self)->Result<i64,CallbackFailure>{
        Ok(self.owner.upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .constants.process_crash_count_reset_interval())
    }
    fn crash_count_limit(&self)->Result<i32,CallbackFailure>{
        Ok(self.owner.upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .constants.process_crash_count_limit())
    }
    fn increment_service_crash_count(&self,process:&crate::native_activity_manager_runtime::process::ProcessAnrReference,
        now:i64)->Result<bool,CallbackFailure>{
        self.owner.upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .services.increment_service_crash_count(&process.service_reference(),now)
    }
    fn resume_top_activities_after_crash(&self)->Result<(),CallbackFailure>{
        self.task_manager.resume_top_activities_after_crash()
    }
    fn restrict_buggy_app_after_crash(&self,_process:&crate::native_activity_manager_runtime::process::ProcessAnrReference)
        ->Result<(),CallbackFailure>{
        // Local deviation (BACKLOG): AppStandbyController.restrictApp (RESTRICTED bucket with
        // REASON_SUB_FORCED_SYSTEM_FLAG_BUGGY) is not ported. The bad-process removal and
        // resumeTopActivities that follow in handleAppCrashLSPB still run.
        Ok(())
    }

    fn original_service_root(&self) -> Result<Arc<dyn Send+Sync>,CallbackFailure> {
        self.owner.upgrade().map(|owner|owner as Arc<dyn Send+Sync>).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ANR retained fields lost their original AMS source")))
    }
    fn ensure_boot_completed(&self) -> Result<(),CallbackFailure> {
        let (booting, enable_screen) = self.processes.with_activity_manager_monitor(|| {
            let booting = self.boot_flags.is_booting();
            self.boot_flags.set_booting(false);
            let enable_screen = !self.boot_flags.is_booted();
            self.boot_flags.set_booted(true);
            (booting, enable_screen)
        });
        if booting {
            let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,"AMS retired before ensureBootCompleted")))?;
            owner.boot_lifecycle().map_err(CallbackFailure::new)?.request_finish_booting()
                .map_err(super::boot_finalization::ActivityManagerBootLifecycleError::into_callback_failure)?;
        }
        if enable_screen { self.task_manager.enable_screen_after_boot(self.boot_flags.is_booted())?; }
        Ok(())
    }
    fn can_show_error_dialogs(&self) -> Result<bool,CallbackFailure> {
        self.task_manager.can_show_error_dialogs()
    }
    fn show_background_anr_for_current_user(&self) -> Result<bool,CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"AMS retired before ANR UI current-user read")))?;
        self.settings.secure_for_user("anr_show_background",0,owner.users.current_user_id_for_internal())
            .map(|value|value != 0)
    }
    fn error_dialog_ui_context(&self) -> native_framework::native_context_impl::NativeApplicationContext {
        self.ui_context.clone()
    }
    #[cfg(native_services_image)]
    fn error_dialog_window_manager(&self) -> Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>> {
        super::lock_unpoisoned(&self.window_manager).clone()
    }
    fn note_anr_package_failure(&self, packages: Vec<(String,i64)>) -> Result<(),CallbackFailure> {
        self.package_watchdog.on_package_failure_original(packages.into_iter().map(|(package_name,version_code)|
            crate::native_package_watchdog::VersionedPackage { package_name,version_code }).collect(),
                crate::native_package_watchdog::FailureReason::AppNotResponding)
    }
    fn schedule_anr_service_timeout(&self, process: &crate::native_activity_manager_runtime::process::ProcessAnrReference)
        -> Result<(),CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"AMS retired before scheduleServiceTimeout")))?;
        owner.services.schedule_anr_service_timeout(process)
    }
    fn current_profile_ids(&self) -> Result<Vec<i32>,CallbackFailure> {
        self.owner.upgrade().map(|owner|owner.users.current_profile_ids())
            .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "AMS retired before ANR current-profile read")))
    }
    fn error_report_receiver(&self, package:&str, flags:i32)
        -> Result<Option<native_framework::native_intent::component_reference::ComponentReference>,CallbackFailure> {
        native_framework::native_application_error_report::ApplicationErrorReport::get_error_report_receiver(
            &self.context,&self.settings,package,flags)
    }
    fn on_application_problem(&self, process:&crate::native_activity_manager_runtime::process::ProcessAnrReference)
        -> Result<(),CallbackFailure> {
        let owner=self.owner.upgrade().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"AMS retired before BroadcastQueue.onApplicationProblem")))?;
        owner.broadcasts.on_application_problem(process)
    }
    fn app_early_not_responding(&self, root: &crate::native_activity_manager_runtime::process::ProcessAnrReference,
        reason: &[u16]) -> Result<(), CallbackFailure> {
        root.window().app_early_not_responding(reason)
    }
    fn is_shutting_down(&self) -> Result<bool, CallbackFailure> {
        self.task_manager.is_shutting_down()
    }
    fn is_silent_anr(&self, root: &crate::native_activity_manager_runtime::process::ProcessAnrReference) -> Result<bool, CallbackFailure> {
        if self.settings.secure_for_user("anr_show_background", 0, self.resolver.context_user_id())? != 0 {
            return Ok(false);
        }
        root.is_interesting_for_background_traces().map(|interesting| !interesting)
    }
    fn start_cpu_update(&self, executor: &crate::native_activity_manager_runtime::app_errors::AnrExecutor,
        latency: Arc<native_framework::native_timeout_record::AnrLatencyTracker>)
        -> Result<Option<anr_future::FutureTask>, CallbackFailure> {
        // AppProfiler.MONITOR_CPU_USAGE is the original static final true.
        let call = AnrCpuUpdate { profiler: self.app_profiler.clone(), latency };
        #[cfg(not(native_services_image))]
        let call = anr_future::Callable { context: Box::into_raw(Box::new(call)).cast(),
            invoke: anr_update_cpu, release: release_anr_cpu };
        crate::native_activity_manager_runtime::app_errors::submit_anr_callable(executor, call).map(Some)
    }
    fn anr_marked(&self, process: &crate::native_activity_manager_runtime::process::ProcessAnrFields,
        reason: &[u16]) -> Result<Option<String>, CallbackFailure> {
        let name = &process.key.process_name;
        use native_framework::native_event_log_client::EventItem;
        let _=native_framework::native_event_log_client::write_event_array(30_008,Some(&[
            EventItem::Int32(process.user_id as i32),EventItem::Int32(process.pid),
            EventItem::String(name),
            EventItem::Int32(process.application_info_flags.map_or(0,|flags|flags.public) as i32),
            EventItem::StringUtf16(reason)]));
        let id = if self.trace_error_logger.is_add_error_id_enabled() {
            let id = self.trace_error_logger.generate_error_id();
            self.trace_error_logger.add_process_info_and_error_id_to_trace(name, process.pid, id);
            self.trace_error_logger.add_subject_to_trace_utf16(reason, id);
            Some(id.to_string())
        } else { None };
        native_framework::native_framework_stats_log_job_client::anr_occurred_processing_started(name);
        Ok(id)
    }
    fn on_anr(&self, report: &AnrReport) -> Result<AnrAction, CallbackFailure> {
        let mut text = report.collection.report.clone();
        if let Some(first) = &report.cpu_update {
            if let Err(error) = first.get() {
                super::anr_traces::future_warning(error, "Failed to update the CPU stats",
                    "Interrupted while updating the CPU stats", None)?;
            }
        }
        report.timeout.latency().update_cpu_stats_now_called();
        self.app_profiler.update_cpu_stats_now_for_anr()?;
        report.timeout.latency().update_cpu_stats_now_returned();
        text.push_str(&self.app_profiler.with_anr_cpu_tracker(|tracker| unsafe {
            native_framework::native_process_cpu_tracker::print_current_state_original_with_limit(
                tracker.owner_handle(), report.anr_time, 10)
        })?.map_err(super::anr_traces::date_failure)?);
        let mut info=format!("ANR in {}",report.process.key.process_name).to_utf16_vec();
        if let Some(activity)=report.input_context().and_then(|context|context.activity.as_ref()) {
            info.extend(format!(" ({activity})").encode_utf16());
        }
        info.extend(format!("\nPID: {}\nReason: ",report.process.pid).encode_utf16());
        info.extend_from_slice(&report.reason);info.push(10);
        if let Some(context)=report.input_context() {
            if let Some(parent)=context.parent_activity.as_ref() {
                if Some(parent)==context.activity.as_ref() {info.extend(format!("Parent: {parent}\n").encode_utf16());}
            }
        }
        if let Some(id) = &report.error_id { info.extend(format!("ErrorId: {id}\n").encode_utf16()); }
        let frozen = report.frozen_at_report_header;
        info.extend(format!("Frozen: {frozen}\n").encode_utf16());
        info.extend(unsafe { native_framework::native_process_cpu_tracker::print_current_load(
            report.collection.cpu.owner_handle()) }.encode_utf16());
        info.extend(text.encode_utf16());
        text.push_str(&report.collection.creation_exception);
        info.extend(unsafe { native_framework::native_process_cpu_tracker::print_current_state_original(
            report.collection.cpu.owner_handle(), report.anr_time) }.map_err(super::anr_traces::date_failure)?.encode_utf16());
        native_framework::native_log_output::error_nullable(
            native_framework::native_log_output::SYSTEM,
            Some(&"ActivityManager".to_utf16_vec()),Some(&info))?;
        if let Some(file) = &report.collection.trace {
            if report.collection.first_pid_end > 0 {
                self.app_exit_info.schedule_log_anr_trace(&report.process_root, file,
                    report.collection.first_pid_end)?;
            }
        } else {
            super::anr_traces::dump_primary_to_log(report.process.pid)?;
        }
        let mut loading_progress = 1.0;
        if let Some(state) = self.packages.incremental_states_info(
            &report.process.package_name.to_utf16_vec(), 1000, report.process.user_id as i32)? {
            loading_progress = state.progress;
        }
        let code_path = report.process_root.with_report_fields(|fields| fields.application_code_path.clone());
        if let Some(path) = code_path.filter(|path| !path.is_empty()) {
            if native_framework::native_incremental_manager::is_incremental_path(&path) {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "ActivityManager", &format!("App ANR on incremental package {} which is {}% loaded.",
                        report.process.package_name, (loading_progress * 100.0) as i32));
                if native_framework::native_framework_service_manager::get_service_original("incremental")?.is_some() {
                    return Err(component_native_failure(
                        "Original IncrementalManager.getMetrics ANR positive branch is not paired".to_owned()));
                }
            }
        }
        let flags = report.process.application_info_flags;
        let class = if report.process.pid == std::process::id() as i32 { 3 }
            else if flags.is_none() { 0 } else if flags.unwrap().public & 1 != 0 { 2 } else { 1 };
        native_framework::native_framework_stats_log_job_client::anr_occurred(
            &native_framework::native_framework_stats_log_job_client::AnrOccurred {
                uid: report.process.key.uid as i32, process: &report.process.key.process_name,
                activity: report.input_context().and_then(|context|context.activity.as_deref()).unwrap_or("unknown"), reason: &report.reason,
                instant_app: flags.map_or(0, |flags| if flags.private & (1 << 7) != 0 { 2 } else { 1 }),
                foreground: if report.process_root.is_interesting_to_user()? { 2 } else { 1 },
                process_class: class, package: &report.process.package_name, loading_progress,
            })?;
        self.reports.add_anr_error_to_dropbox(&self.processes, report, &text, loading_progress)?;
        if report.process_root.window().app_not_responding(&info)? { return Ok(AnrAction::Wait); }
        self.processes.with_activity_manager_monitor(|| {
            self.battery_stats.note_process_anr(&report.process.key.process_name,
                report.process.key.uid as i32)?;
            // Original silent predicate is read again after collection/controller callbacks.
            if self.is_silent_anr(&report.process_root)?
                && !report.process_root.is_debugging() {
                return Ok(AnrAction::Kill);
            }
            let owner=self.owner.upgrade().ok_or_else(||CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,"ANR foreground delivery lost its original AMS source")))?;
            owner.app_errors.show_foreground_anr(report,&info)?;
            Ok(AnrAction::Wait)
        })
    }
}

pub struct ActivityManagerComponentOwner {
    core_identity: Arc<()>,
    binder_service: NativeActivityManagerService,
    binders: NativeActivityManagerBinders,
    application_storage: Arc<ActivityManagerApplicationStorageAttachment>,
    content_provider_access: Arc<ContentProviderAccessAttachment>,
    content_provider_singleton: Arc<ContentProviderSingletonAttachment>,
    content_provider_process_stats: Arc<ContentProviderProcessStatsEffectsAttachment>,
    content_provider_authority: ActivityManagerContentProviderAuthority,
    content_provider_binders: ContentProviderBinderAdapter,
    backup_records: ActivityManagerBackupRecordAuthority,
    users: Arc<UserControllerAuthority>,
    associations: ActivityManagerAssociationAuthority,
    firewall: Arc<IntentFirewallAuthority>,
    // The exact ProcessList/AppExitInfo instances created by the preceding AMS process owner.
    // They are retained here solely for `handleApplicationCrashInner` composition; this owner
    // neither mirrors their state nor provides a second crash endpoint.
    processes: ProcessListAuthority,
    app_profiler: Arc<AppProfiler>,
    app_exit_info: AppExitInfoAuthority,
    app_errors: AppErrorsAuthority,
    native_crash_prelude: Mutex<Option<Arc<dyn NativeCrashAmsPreludeEffects>>>,
    services: ActiveServicesAuthority,
    device_idle: ActivityManagerDeviceIdleAuthority,
    pending_temp_allowlists: PendingTempAllowlists,
    broadcast_policy: Arc<BroadcastSkipPolicy>,
    broadcasts: BroadcastQueueAuthority,
    pending_intents: PendingIntentControllerAuthority,
    lifecycle: ActivityManagerLifecycleAuthority,
    // Retains ProcessList's weak start-failure callback for this AMS authority's lifetime.
    _start_failure_cleanup: Arc<dyn ProcessStartFailureCleanup>,
    package_install_broadcast_effects: ActivityManagerPackageInstallBroadcastEffects,
    package_session_commit_broadcast_consumer: ActivityManagerPackageSessionCommitBroadcastConsumer,
    package_removal_effects: ActivityManagerPackageRemovalEffects,
    constants: Arc<ActivityManagerConstantsAuthority>,
    component_alias: Arc<component_alias::ComponentAliasResolver>,
    system_service_route: Arc<NativeSystemServiceActiveServicesRoute>,
    external_storage_service_route: Arc<NativeExternalStorageServiceActiveServicesRoute>,
    sdk_sandbox_route: Arc<NativeSdkSandboxActiveServicesRoute>,
    cross_profile_apps: ActivityManagerCrossProfileAppsProjection,
    device_policy_owner_mirror: ActivityManagerDevicePolicyOwnerMirror,
    system_process_projection: Arc<Mutex<Option<SystemProcessStartProjection>>>,
    system_provider_publication_registered: AtomicBool,
    system_provider_install_batch_issued: AtomicBool,
    boot_lifecycle: Mutex<Option<Arc<ActivityManagerBootLifecycle>>>,
}

pub type CleartextNetworkNotify =
    Arc<dyn Fn(&SpIBinder, &[u8]) -> binder::Result<()> + Send + Sync>;

/// The original AMS mHandler message 49 producer passed to its Binder facade. It retains only
/// the same typed Handler and ProcessList, never the ComponentOwner or Binder service itself.
pub type CleartextNetworkIngress = Arc<dyn Fn(i32, Vec<u8>, CleartextNetworkNotify)
    -> Result<(), CallbackFailure> + Send + Sync>;

struct CleartextNetworkMessage {
    uid: i32,
    first_packet: Vec<u8>,
    notify: CleartextNetworkNotify,
}

struct CleartextNetworkDispatcher {
    processes: ProcessListAuthority,
}

impl TypedEventDispatcher<CleartextNetworkMessage> for CleartextNetworkDispatcher {
    fn dispatch(&self, message: CleartextNetworkMessage) {
        if let Err(error) = self.try_dispatch(message) {
            panic!("AMS cleartext notification failed: {error}");
        }
    }

    fn try_dispatch(&self, message: CleartextNetworkMessage) -> Result<(), CallbackFailure> {
        self.processes
            .notify_cleartext_network(message.uid, |thread| {
                (message.notify)(thread, &message.first_packet)
            })
            .map_err(CallbackFailure::new)
    }
}

struct ActivityManagerDevicePolicyOwnerState {
    device_owner_uid: AtomicI32,
    profile_owner_uids: Mutex<BTreeSet<i32>>,
}

/// ActivityManagerInternal's process-local device/profile-owner UID mirrors.
#[derive(Clone)]
pub struct ActivityManagerDevicePolicyOwnerMirror {
    state: Arc<ActivityManagerDevicePolicyOwnerState>,
}

impl ActivityManagerDevicePolicyOwnerMirror {
    /// Applies `setDeviceOwnerUid` followed by `setProfileOwnerUid`, matching `Owners` fanout.
    pub fn set_device_and_profile_owner_uids(
        &self,
        device_owner_uid: i32,
        profile_owner_uids: BTreeSet<i32>,
    ) -> Result<(), String> {
        self.state
            .device_owner_uid
            .store(device_owner_uid, Ordering::Release);
        *self
            .state
            .profile_owner_uids
            .lock()
            .map_err(|_| "AMS profile-owner UID lock poisoned".to_owned())? = profile_owner_uids;
        Ok(())
    }

    /// Mirrors `ActivityManagerInternal.isDeviceOwner` including INVALID_UID rejection.
    pub fn is_device_owner(&self, uid: i32) -> bool {
        uid >= 0 && self.state.device_owner_uid.load(Ordering::Acquire) == uid
    }

    /// Mirrors `ActivityManagerInternal.isProfileOwner` under AMS's owner-state lock.
    pub fn is_profile_owner(&self, uid: i32) -> Result<bool, String> {
        Ok(self
            .state
            .profile_owner_uids
            .lock()
            .map_err(|_| "AMS profile-owner UID lock poisoned".to_owned())?
            .contains(&uid))
    }
}

struct UserPersistentOwnerRoute(std::sync::Weak<ActivityManagerComponentOwner>);

impl crate::native_activity_manager_runtime::user_bridge::UserControllerPersistentEffects
    for UserPersistentOwnerRoute
{
    fn start_persistent_apps(&self, match_flags: u32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "AMS component owner released")))?;
        owner.boot_lifecycle().map_err(CallbackFailure::new)?
            .start_persistent_apps_for_unlock(match_flags)
    }

    fn install_encryption_unaware_providers(&self, user_id: i32) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "AMS component owner released")))?;
        owner.content_provider_authority.install_encryption_unaware_providers(user_id)
    }
}

impl ActivityManagerComponentOwner {
    pub fn user_persistent_effects(self: &Arc<Self>)
        -> Arc<dyn crate::native_activity_manager_runtime::user_bridge::UserControllerPersistentEffects> {
        Arc::new(UserPersistentOwnerRoute(Arc::downgrade(self)))
    }

    /// API-34 `ActivityManagerService.startObservingNativeCrashes` at the synchronous
    /// `SystemServer` going-callback slot, after phase 550.
    ///
    /// The original method does not take the AMS monitor: it creates one listener thread and
    /// returns without waiting for its debuggerd socket to bind. The concrete listener retains
    /// this same AMS owner, ProcessList and reporter route. Reporter dependencies are used only
    /// when debuggerd delivers a crash; the original startup has no such preflight.
    pub fn start_observing_native_crashes(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        super::native_crash_listener_service::NativeCrashListenerServiceHost::new(Arc::clone(self))
            .start()
    }

    /// API-34 `ActivityManagerService.setAppOpsPolicy` in the same going-callback.
    ///
    /// The policy must have been constructed first by the AppOps owner using the actual system
    /// Context. This call takes no AMS monitor and does not catch failures; `SystemServer` catches
    /// this call independently from native crash observation and reports its own WTF.
    pub fn set_app_ops_policy(
        &self,
        prepared_policy: &dyn ActivityManagerAppOpsPolicyInstall,
    ) -> Result<(), String> {
        prepared_policy.install_prepared_policy()
    }

    /// Completes the same AMS instance after PMS/Permission/AppOps sources become live.
    #[allow(clippy::too_many_arguments)]
    pub fn start_with_early_services<P, A, C, R>(
        runtime: &ActivityManagerRuntime,
        watchdog: Option<&crate::native_watchdog::Watchdog>,
        system_server_main_handler: &Handler,
        process_owner: &ActivityManagerProcessOwner,
        early_services: ActivityManagerEarlyServicesOwner,
        user_snapshot: UserSnapshotAuthority,
        user_state_sink: Arc<dyn UserControllerStateSink>,
        package: Arc<P>,
        permission_state: Arc<R>,
        app_ops: Arc<A>,
        usage_stats: Arc<dyn ActivityManagerUsageStatsSource>,
        compat: Arc<C>,
        system_config: &SystemConfig,
    ) -> Result<Self, ActivityManagerComponentStartError>
    where
        P: ActivityManagerAssociationPackageSource
            + BroadcastPackageSource
            + IntentFirewallPackageSource
            + PendingIntentPackageSource
            + ProcessIsolatedUidSource
            + ProcessPackageVisibilitySource
            + PackageProcessStartabilitySource
            + ServicePackageSource
            + crate::native_activity_manager_runtime::services::ServiceKnownInstallerSource
            + PackageContentProviderFactsSource
            + BackupAgentProcessStartPackageFactsSource
            + BackupAgentSingletonPackageSource
            + Send
            + Sync
            + 'static,
        A: BroadcastPolicyAppOpsSource + ServiceAppOpsSource
            + ActivityManagerCameraAppOpsSource + Send + Sync + 'static,
        C: BroadcastCompatSource
            + PendingIntentCompatSource
            + ServiceCompatSource
            + Send
            + Sync
            + 'static,
        R: BroadcastPolicyPermissionSource + Send + Sync + 'static,
    {
        if !process_owner.owns_core(&early_services.core_identity) {
            return Err(ActivityManagerComponentStartError::Existing(
                "ActivityManager early services belong to a different ProcessList owner".to_owned(),
            ));
        }
        let ActivityManagerEarlyServicesOwner {
            core_identity,
            constants,
            component_alias,
            users,
            app_errors,
            services,
            pending_intents,
            firewall,
            device_idle,
            pending_temp_allowlists,
            system_service_route,
        } = early_services;
        let firewall = firewall.ok_or_else(|| "AMS IntentFirewall was not constructed before PMS".to_owned())?;
        let permissions = runtime.permission_authority();

        users.attach_user_owner_sources(user_snapshot, user_state_sink)?;

        let package_isolated_uids: Arc<dyn ProcessIsolatedUidSource> = package.clone();
        process_owner.attach_isolated_uid_source(package_isolated_uids)?;
        let package_visibility: Arc<dyn ProcessPackageVisibilitySource> = package.clone();
        let package_startability: Arc<dyn PackageProcessStartabilitySource> = package.clone();
        let package_content_provider_facts: Arc<dyn PackageContentProviderFactsSource> =
            package.clone();
        process_owner.attach_package_source(package_visibility.clone())?;
        process_owner.attach_package_startability_source(package_startability)?;
        let backup_packages: Arc<dyn BackupAgentPackageSource> =
            Arc::new(ActivityManagerBackupAgentPackageAdapter {
                package: package.clone(),
            });

        let association_packages: Arc<dyn ActivityManagerAssociationPackageSource> =
            package.clone();
        let associations = ActivityManagerAssociationAuthority::from_system_config(
            system_config,
            association_packages,
        )?;
        let firewall_packages: Arc<dyn IntentFirewallPackageSource> = package.clone();
        firewall.attach_package_source(firewall_packages)?;
        let service_firewall = firewall.clone();
        let service_security = Arc::new(ActivityManagerServiceSecurityPolicy::new(
            associations.clone(),
            service_firewall,
        ));

        let processes = process_owner.processes();
        let app_exit_info = process_owner.app_exit_info();
        // Original AMS constructor registers the OP_CAMERA active watcher on this same
        // AppOpsService; the callback and AppProfiler read one mActiveCameraUids object.
        let camera_active = runtime.app_profiler().camera_active_uids();
        app_ops.start_watching_camera_active(camera_active)
            .map_err(ActivityManagerComponentStartError::CameraWatcher)?;
        let service_package: Arc<dyn ServicePackageSource> = package.clone();
        let service_appops: Arc<dyn ServiceAppOpsSource> = app_ops.clone();
        services.attach_post_package_sources(service_package, service_appops, service_security)?;
        services.attach_known_installer_source(package.clone())?;
        let service_permission_review: Arc<dyn ServicePermissionReviewStateSource> =
            permission_state.clone();
        services.attach_permission_review_state_source(service_permission_review)?;
        let content_provider_permission_review: Arc<
            dyn ContentProviderPermissionReviewStateSource,
        > = permission_state.clone();

        let broadcast_policy = Arc::new(BroadcastSkipPolicy::new_before_later_owners(
            associations.clone(),
            compat.clone(),
            firewall.clone(),
            permissions.clone(),
            permission_state,
            package.clone(),
            app_ops,
            users.clone(),
            processes.clone(),
            runtime.uid_state_authority(),
        ));
        let broadcasts = BroadcastQueueAuthority::new(
            processes.clone(),
            &runtime.main_handler(),
            package.clone(),
            users.clone(),
            permissions.clone(),
            compat,
            broadcast_policy.clone(),
            Arc::new(BinderBroadcastApplicationThreadTransport::default()),
            process_owner.oom_adjuster(),
        )?;
        // BroadcastQueueModernImpl terminates a timed-out receiver under the AMS lock and then
        // hands the generation-bound TimeoutRecord to the existing AppErrors/AnrHelper owner.
        // Attach that concrete D03 route before any package/user consumer can publish a record;
        // D04's final ANR policy remains AppErrors' separate typed attachment.
        broadcasts.attach_anr_source(Arc::new(app_errors.clone()))?;
        broadcasts.attach_temporary_allowlist_source(Arc::new(device_idle.clone()))?;
        let cross_profile_apps =
            ActivityManagerCrossProfileAppsProjection::new(processes.clone(), broadcasts.clone());
        pending_intents.attach_package_sources(package, broadcasts.clone())?;
        let backup_records = ActivityManagerBackupRecordAuthority::new(
            processes.clone(),
            process_owner.oom_adjuster(),
            permissions.clone(),
            users.as_ref().clone(),
            backup_packages,
            &runtime.main_handler(),
        );
        let package_install_broadcast_effects = ActivityManagerPackageInstallBroadcastEffects::new(
            &runtime.main_handler(),
            broadcasts.clone(),
            users.clone(),
            constants.clone(),
        );
        let package_session_commit_broadcast_consumer =
            ActivityManagerPackageSessionCommitBroadcastConsumer::new(
                &runtime.main_handler(),
                broadcasts.clone(),
            );
        let application_storage = Arc::new(ActivityManagerApplicationStorageAttachment::new());
        let content_provider_access = Arc::new(ContentProviderAccessAttachment::new());
        let content_provider_singleton = Arc::new(ContentProviderSingletonAttachment::new());
        content_provider_singleton.attach(Arc::new(ActivityManagerContentProviderSingletonPolicy {
            permissions: permissions.clone(),
        }))?;
        let content_provider_process_stats =
            Arc::new(ContentProviderProcessStatsEffectsAttachment::new());
        let provider_oom_associations: Arc<dyn OomAdjusterContentProviderAssociationSource> =
            content_provider_process_stats.clone();
        process_owner
            .oom_adjuster()
            .attach_content_provider_association_source(provider_oom_associations)?;
        let system_process_projection = Arc::new(Mutex::new(None));
        let content_provider_packages: Arc<dyn ContentProviderPackageSource> =
            Arc::new(ActivityManagerContentProviderPackageAdapter {
                packages: package_content_provider_facts,
                visibility: package_visibility.clone(),
                processes: processes.clone(),
                system_process_projection: system_process_projection.clone(),
            });
        let provider_binders = ContentProviderBinderAdapter::new();
        let provider_connections = ContentProviderConnectionBinderAdapter::default();
        let process_effects: Arc<dyn ContentProviderProcessEffects> =
            Arc::new(ProcessRecordContentProviderEffects {
                processes: processes.clone(),
                oom_adjuster: process_owner.oom_adjuster(),
                app_errors: app_errors.clone(),
                provider_binders: provider_binders.clone(),
                provider_connections: provider_connections.clone(),
                process_stats: content_provider_process_stats.clone(),
                app_profiler: runtime.app_profiler(),
                users: users.clone(),
                boot_flags: runtime.boot_flags(),
                activity_usage: runtime.activity_usage_reference(),
            });
        let embedded_identity = BinderContentCallingIdentitySource::new();
        let loaded_packages: Arc<dyn ContentProviderLoadedPackageSource> =
            Arc::new(ActivityManagerContentProviderLoadedPackageAdapter {
                application_storage: application_storage.clone(),
            });
        let provider_authority = ActivityManagerContentProviderAuthority::new(
            &runtime.main_handler(),
            processes.clone(),
            content_provider_packages,
            permissions.clone(),
            loaded_packages,
            content_provider_access.clone(),
            content_provider_permission_review,
            content_provider_singleton.clone(),
            process_effects,
            Arc::new(EmbeddedContentProviderIdentity(embedded_identity.clone())),
            Arc::new(BinderProviderEndpointDeathSource(provider_binders.clone())),
            Arc::new(BackgroundContentProviderRemovalScheduler::new(
                &runtime.background_handler(),
            )),
        );
        let lifecycle = ActivityManagerLifecycleAuthority::new(
            processes.clone(),
            process_owner.oom_adjuster(),
            services.clone(),
            provider_authority.clone(),
            broadcasts.clone(),
            pending_intents.clone(),
            users.as_ref().clone(),
            app_exit_info.clone(),
            app_errors.clone(),
            runtime.boot_flags(),
            runtime.uri_grants(),
        );
        let start_failure_cleanup: Arc<dyn ProcessStartFailureCleanup> =
            Arc::new(ActivityManagerProcessStartFailureCleanup {
                lifecycle: lifecycle.clone(),
            });
        process_owner.attach_start_failure_cleanup(&start_failure_cleanup)?;
        let package_removal_effects = ActivityManagerPackageRemovalEffects::new(
            &runtime.main_handler(),
            lifecycle.clone(),
            broadcasts.clone(),
            users.clone(),
            constants.clone(),
            app_exit_info.clone(),
        );
        let shared_provider_authority = Arc::new(provider_authority.clone());
        processes.attach_content_provider_lifecycle(Arc::downgrade(&shared_provider_authority));
        let lifecycle_authority: Arc<dyn ContentProviderLifecycleAuthority> =
            shared_provider_authority.clone();
        let acquire_authority: Arc<dyn ContentProviderAcquireAuthority> =
            shared_provider_authority.clone();
        let publication_authority: Arc<dyn ContentProviderPublicationAuthority> =
            shared_provider_authority.clone();
        let publication_facts: Arc<dyn ContentProviderPublicationFactsAuthority> =
            shared_provider_authority;
        // These are not a second ProviderMap or ActivityManager service. They are the two
        // owner-specific Binder views needed by an app-process ActivityThread, both backed by
        // the exact authority and provider-Binder registry used by the `activity` extension.
        // A later launcher transfers clones only as one app-process handoff; client-side proxy
        // and death state is created in that target process, never retained here.
        let content_provider_app_process_lifecycle = export_content_provider_lifecycle(
            lifecycle_authority.clone(),
            acquire_authority.clone(),
            provider_binders.clone(),
            provider_connections.clone(),
            embedded_identity.clone(),
        );
        let content_provider_app_process_publication = export_content_provider_publication(
            publication_authority.clone(),
            publication_facts.clone(),
            provider_binders.clone(),
            provider_authority.publication_process_registry(),
            embedded_identity.clone(),
        );
        let content_provider_app_process_handoff =
            Arc::new(ActivityManagerContentProviderAppProcessHandoffAuthority {
                processes: processes.clone(),
                application_storage: application_storage.clone(),
                access: content_provider_access.clone(),
                singleton: content_provider_singleton.clone(),
                app_profiler: runtime.app_profiler(),
                lifecycle: content_provider_app_process_lifecycle.clone(),
                publication: content_provider_app_process_publication.clone(),
            });
        let provider_dispatch = Arc::new(EmbeddedContentProviderDispatch::new(
            lifecycle_authority,
            acquire_authority,
            publication_authority,
            publication_facts,
            provider_binders.clone(),
            provider_connections,
            provider_authority.publication_process_registry(),
            embedded_identity,
        ));
        let provider_process_tokens: Arc<dyn ActivityManagerContentProviderProcessTokenSource> =
            Arc::new(ProcessRecordContentProviderTokenSource {
                processes: processes.clone(),
            });
        let app_process_handoff_source: Arc<
            dyn ActivityManagerContentProviderAppProcessHandoffSource,
        > = content_provider_app_process_handoff;
        let cleartext_handler = runtime.main_handler().typed(Arc::new(
            CleartextNetworkDispatcher { processes: processes.clone() }));
        let cleartext_ingress: CleartextNetworkIngress = Arc::new(move |uid, first_packet, notify| {
            let message = CleartextNetworkMessage { uid, first_packet, notify };
            let options = MessageOptions { what: 49, ..MessageOptions::default() };
            match cleartext_handler.send(message, options) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(error)) => Err(error),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        });
        let trim_state = processes.shared_state();
        let trim_profiler = runtime.app_profiler();
        let trim_query: Arc<dyn Fn() -> i32 + Send + Sync> = Arc::new(move || {
            let _ams = trim_state.lock_owner();
            trim_profiler.get_last_memory_level_locked()
        });
        let binder_service = NativeActivityManagerService::new(
            runtime.activity_usage_reference(),
            runtime.uid_state_authority(),
            runtime.uid_observer_controller(),
            permissions,
            usage_stats,
            users.clone(),
            users.clone(),
            package_visibility,
            None,
            provider_dispatch,
            provider_authority.clone(),
            provider_process_tokens,
            app_process_handoff_source,
            app_errors.clone(),
            processes.clone(),
            process_owner.oom_adjuster(),
            services.clone(),
            broadcasts.clone(),
            pending_intents.clone(),
            constants.clone(),
            application_storage.clone(),
            backup_records.clone(),
            cleartext_ingress,
            trim_query,
        );
        // Construct the public Binder and its typed extension exactly once. ServiceManager and
        // the already-created system ActivityThread must retain these same Binder identities;
        // recreating stubs on each accessor would silently split the one AMS authority surface.
        let binders = binder_service.clone().into_binders().map_err(|status| {
            format!("constructing ActivityManager Binder pair failed: {status:?}")
        })?;
        let service_pid = i32::try_from(process::id())
            .map_err(|_| "system_server PID exceeds Android's signed range".to_owned())?;
        let sdk_sandbox_route = Arc::new(NativeSdkSandboxActiveServicesRoute::new(
            services.clone(),
            process_owner.processes(),
            process_owner.oom_adjuster(),
            service_pid,
            system_server_main_handler,
        )?);
        let external_storage_service_route =
            Arc::new(NativeExternalStorageServiceActiveServicesRoute::new(
                services.clone(),
                lifecycle.clone(),
                &runtime.main_handler(),
                service_pid,
            )?);
        if let Some(watchdog) = watchdog {
            runtime.register_watchdog(&processes, watchdog);
        }
        process_owner.complete_construction(runtime)
            .map_err(ActivityManagerComponentStartError::Constructor)?;

        let device_policy_owner_mirror = ActivityManagerDevicePolicyOwnerMirror {
            state: Arc::new(ActivityManagerDevicePolicyOwnerState {
                device_owner_uid: AtomicI32::new(-1),
                profile_owner_uids: Mutex::new(BTreeSet::new()),
            }),
        };

        Ok(Self {
            core_identity,
            binder_service,
            binders,
            application_storage,
            content_provider_access,
            content_provider_singleton,
            content_provider_process_stats,
            content_provider_authority: provider_authority,
            content_provider_binders: provider_binders,
            backup_records,
            users,
            associations,
            firewall,
            processes,
            app_profiler: runtime.app_profiler(),
            app_exit_info,
            app_errors,
            native_crash_prelude: Mutex::new(None),
            services,
            device_idle,
            pending_temp_allowlists,
            broadcast_policy,
            broadcasts,
            pending_intents,
            lifecycle,
            _start_failure_cleanup: start_failure_cleanup,
            package_install_broadcast_effects,
            package_session_commit_broadcast_consumer,
            package_removal_effects,
            constants,
            component_alias,
            system_service_route,
            external_storage_service_route,
            sdk_sandbox_route,
            cross_profile_apps,
            device_policy_owner_mirror,
            system_process_projection,
            system_provider_publication_registered: AtomicBool::new(false),
            system_provider_install_batch_issued: AtomicBool::new(false),
            boot_lifecycle: Mutex::new(None),
        })
    }

    /// Constructs and retains AMS's single `systemReady`/`finishBooting` facade.
    ///
    /// Package/Storage and ContentProvider attachment gates, UserController, AppExitInfo,
    /// ProcessList and BroadcastQueue are joined from this exact AMS owner and cannot be
    /// substituted by the host. Later `finishBooting` owners attach separately because API-34
    /// does not make them an eager `systemReady` dependency.
    #[allow(clippy::too_many_arguments)]
    pub fn attach_boot_lifecycle(
        &self,
        context: native_framework::native_context_impl::NativeApplicationContext,
        system_server_main_handler: &Handler,
        runtime: &ActivityManagerRuntime,
        process_owner: &ActivityManagerProcessOwner,
        local_device_idle_controller: Arc<super::boot_finalization::ActivityManagerDeviceIdle>,
        activity_task_manager: Arc<ActivityTaskManagerAuthority>,
        app_ops: Arc<dyn super::boot_finalization::ActivityManagerAppOpsSystemReadyEndpoint>,
        battery_stats: Arc<dyn super::boot_finalization::ActivityManagerBatteryStatsSystemReadyEndpoint>,
        system_user_boot: Arc<dyn super::boot_finalization::ActivityManagerSystemUserBootEndpoint>,
        persistent_package: Arc<crate::native_package_service::activity_manager_consumer::ActivityManagerPackageConsumer>,
        device_config: native_device_config_system_server::SystemServerDeviceConfig,
        settings: crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient,
        content_service: Arc<dyn native_framework::native_content_runtime::ContentObserverServiceEndpoint>,
        target_sdk: i32,
        settings_resources: Arc<dyn super::boot_finalization::ActivityManagerSettingsResources>,
        compat: Arc<crate::native_platform_compat_runtime::CompatAuthority>,
        compat_settings: native_framework::native_content_settings_client::NativeCompatSettingsClient,
    ) -> Result<Arc<ActivityManagerBootLifecycle>, String> {
        if !process_owner.owns_core(&self.core_identity) {
            return Err(
                "ActivityManager boot lifecycle belongs to a different ProcessList owner"
                    .to_owned(),
            );
        }
        let mut slot = self
            .boot_lifecycle
            .lock()
            .map_err(|_| "ActivityManager boot lifecycle attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("ActivityManager boot lifecycle is already attached".to_owned());
        }
        let lifecycle = ActivityManagerBootLifecycle::new(
            system_server_main_handler,
            ActivityManagerSystemReadyDependencies {
                context,
                constants: Arc::clone(&self.constants),
                component_alias: Arc::clone(&self.component_alias),
                activity_manager_main_handler: runtime.main_handler(),
                uri_grants: runtime.uri_grants(),
                settings_resources, compat, compat_settings, app_errors: self.app_errors(),
                app_profiler: runtime.app_profiler(), settings, content_service, target_sdk,
                local_device_idle_controller,
                device_idle: self.device_idle.clone(),
                activity_task_manager,
                users: self.users.clone(),
                app_ops,
                battery_stats,
                system_user_boot,
                persistent_package,
                oom_adjuster: process_owner.oom_adjuster(),
                boot_flags: runtime.boot_flags(),
                app_restriction: runtime.app_restriction_controller()?,
                device_config,
            },
            process_owner.app_exit_info(),
            process_owner.processes(),
        );
        *slot = Some(lifecycle.clone());
        Ok(lifecycle)
    }

    /// Registers the existing WMS callback without requiring unconsumed finishBooting effects.
    pub fn attach_boot_animation_completion(
        &self,
        boot_animation: Arc<dyn ActivityManagerBootAnimationCompletionRegistrar>,
    ) -> Result<(), String> {
        self.boot_lifecycle()
            .map_err(|error| error.to_string())?
            .attach_boot_animation_completion(boot_animation)
    }

    /// Attaches the real owners first reached by `finishBooting`.
    pub fn attach_boot_finalization(
        &self,
        dependencies: ActivityManagerBootFinalizationDependencies,
    ) -> Result<(), String> {
        self.boot_lifecycle()
            .map_err(|error| error.to_string())?
            .attach_finalization(dependencies)
    }

    /// Runs AMS's API-34 `systemReady()` transition synchronously on SystemServer's main Looper.
    ///
    /// The incomplete controller prefix cannot return Ready or publish mProcessesReady. The
    /// normal SystemServer must not advance past it until the remaining original flow exists.
    /// `finishBooting`-only owners are not an entry condition for this transition.
    pub fn system_ready(
        &self,
        system_service_manager: &mut SystemServiceManager,
        t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
    ) -> Result<(), ActivityManagerBootLifecycleError> {
        self.boot_lifecycle()?.system_ready(system_service_manager, t)
    }

    /// Explicitly reduced recovery diagnostic, never used by the normal product entry.
    pub fn system_ready_core_recovery_diagnostic(
        &self,
        system_service_manager: &mut SystemServiceManager,
        user_boot_integration: bool,
        going_callback: &mut dyn FnMut(&mut SystemServiceManager,
            &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog)
            -> Result<(), SystemServerInitThreadPoolError>,
        t: &mut crate::native_timings_trace_and_slog::TimingsTraceAndSlog,
    ) -> Result<(), ActivityManagerBootLifecycleError> {
        self.boot_lifecycle()?.system_ready_core_recovery_diagnostic(
            system_service_manager, user_boot_integration, going_callback, t)
    }

    fn boot_lifecycle(
        &self,
    ) -> Result<Arc<ActivityManagerBootLifecycle>, ActivityManagerBootLifecycleError> {
        self.boot_lifecycle
            .lock()
            .map_err(|_| ActivityManagerBootLifecycleError::OwnerAttachmentPoisoned)?
            .clone()
            .ok_or(ActivityManagerBootLifecycleError::NotAttached)
    }

    /// Returns the real AMS handles consumed by SystemServer's `setSystemProcess` host sequence.
    ///
    /// Integration registers only `activity` through its own ServiceManager authority, then
    /// attaches `components` to the already-created system ActivityThread. Every call returns
    /// clones of the one pair created with this owner, so both consumers retain the same Binder
    /// identities. After Package supplies one current `android` framework-application projection,
    /// the host invokes ActivityThread's framework-loaded application install and passes the
    /// returned ApplicationThread Binder to [`Self::install_system_process`]. This method
    /// intentionally performs neither host registration nor Package queries.
    pub fn binders(&self) -> binder::Result<NativeActivityManagerBinders> {
        Ok(self.binders.clone())
    }

    /// Completes API-34 `ActivityManagerService.setSystemProcess` exactly once.
    ///
    /// The host calls this only after publishing this owner's `activity` Binder and after the
    /// already-created system ActivityThread installed the framework-loaded `android`
    /// Application. `installed_package_generation` is the generation of that exact ActivityThread
    /// install; the AMS start projection must come from the same Package snapshot. The returned
    /// ApplicationThread is checked as this process's live typed Binder before the retained
    /// ProcessList creates the one system ProcessRecord and performs the immediate OOM update.
    pub fn install_system_process(
        &self,
        process_owner: &ActivityManagerProcessOwner,
        projection: SystemProcessStartProjection,
        installed_package_generation: u64,
        application_thread: binder::SpIBinder,
    ) -> Result<(), CallbackFailure> {
        self.cross_profile_apps
            .ensure_cross_profile_apps_activity_manager_ready()
            .map_err(component_native_failure)?;
        if !process_owner.owns_core(&self.core_identity) {
            return Err(component_native_failure(
                "ActivityManager system ProcessRecord target belongs to a different ProcessList"
                    .to_owned(),
            ));
        }
        if installed_package_generation == 0
            || projection.package_generation != installed_package_generation
        {
            return Err(component_native_failure(format!(
                "ActivityThread Package generation {installed_package_generation} does not match AMS system-process generation {}",
                projection.package_generation
            )));
        }
        let typed_application_thread =
            BinderApplicationThreadTransport::interface(&application_thread)
                .map_err(component_native_failure)?;
        let system_application_thread = typed_application_thread.as_binder();
        let system_process_projection = projection.clone();
        process_owner.install_system_process(projection, system_application_thread.clone())?;

        // `setSystemProcess` creates the only ProcessRecord whose API-34 startSeq is zero. Give
        // that exact record its publication registration now, before any later
        // installSystemProviders batch can be handed to ActivityThread. The registry's token is
        // retained by the ProcessRecord and is removed through the same death/restart cleanup.
        let token_source = ProcessRecordContentProviderTokenSource {
            processes: process_owner.processes(),
        };
        let (process, registered_application_thread, process_token) =
            token_source.token_for_installed_system_process().map_err(component_native_failure)?;
        if registered_application_thread != system_application_thread {
            return Err(component_native_failure(
                "installed system ProcessRecord ApplicationThread differs from setSystemProcess"
                    .to_owned(),
            ));
        }
        self.content_provider_authority
            .register_publication_process(
                &registered_application_thread,
                process_token,
                process.start_seq,
                process.pid,
                process.key.uid,
            )
            .map_err(|error| {
                component_native_failure(format!(
                    "registering the system ProcessRecord ContentProvider publication capability: {error}"
                ))
            })?;
        {
            let mut stored_projection = self.system_process_projection.lock().map_err(|_| {
                component_native_failure(
                    "ActivityManager system-provider Package projection lock is poisoned".to_owned())
            })?;
            if stored_projection.is_some() {
                return Err(component_native_failure(
                    "ActivityManager system-provider Package projection was already installed"
                        .to_owned(),
                ));
            }
            *stored_projection = Some(system_process_projection);
        }
        self.system_provider_publication_registered
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Takes the one generation-bound API-34 `installSystemProviders` batch after
    /// [`Self::install_system_process`] has completed. Package remains the sole ProviderInfo
    /// source; AMS consumes Package's exact one-time ordered rows unchanged and marks the
    /// corresponding current ProviderRecords/launch generations before this method returns.
    ///
    /// An empty vector is the explicit authoritative no-provider snapshot. It is still one-shot
    /// so the frozen system ActivityThread can record the matching `installSystemProviders`
    /// lifecycle edge. The Package take is terminal: after AMS starts it, any stale or failed
    /// construction is fail-closed until the system ProcessRecord/Package owner is rebuilt; a
    /// returned batch is intentionally not replayable.
    /// Integration consumes it with `NativeSystemActivityThread::install_system_providers` and
    /// immediately transfers that call's complete successful receipt vector through
    /// [`Self::attach_published_system_provider_detach_receipts`]. ActivityThread performs its
    /// own publish acknowledgement before returning any receipt; an install error returns no
    /// receipt because ActivityThread has already detached its local endpoints.
    pub fn take_system_provider_install_batch(
        &self,
        process_owner: &ActivityManagerProcessOwner,
    ) -> Result<NativeSystemProviderInstallBatch, String> {
        if !process_owner.owns_core(&self.core_identity) {
            return Err(
                "ActivityManager system-provider batch belongs to a different ProcessList owner"
                    .to_owned(),
            );
        }
        // CPH.installSystemProviders holds the original AMS monitor from the
        // ProcessNames lookup through generateApplicationProvidersLocked. In
        // particular, the selected same ProcessRecord gains each provider's
        // package only after its ProviderRecord has been installed.
        process_owner.processes().with_activity_manager_monitor(||
            self.take_system_provider_install_batch_locked(process_owner))
    }

    fn take_system_provider_install_batch_locked(
        &self,
        process_owner: &ActivityManagerProcessOwner,
    ) -> Result<NativeSystemProviderInstallBatch, String> {
        // The API-34 system-process batch does not eagerly resolve ordinary provider-access or
        // ProcessStats owners.  Its direct-boot-aware SettingsProvider row short-circuits the
        // unlock query, predefined UID/process `system` is decided by AMS's owner-local
        // isSingleton branch above, and no client association exists until a later acquisition.
        // Ordinary application handoff and AMS systemReady retain the complete attachment gate.
        if !self
            .system_provider_publication_registered
            .load(Ordering::Acquire)
        {
            return Err(
                "system-provider batch requested before setSystemProcess publication registration"
                    .to_owned(),
            );
        }
        {
            let projection = self.system_process_projection.lock().map_err(|_| {
                "ActivityManager system-provider Package projection lock is poisoned".to_owned()
            })?;
            if projection.is_none() {
                return Err(
                    "system-provider batch requested without its setSystemProcess Package projection"
                        .to_owned(),
                );
            }
        }
        let token_source = ProcessRecordContentProviderTokenSource {
            processes: process_owner.processes(),
        };
        let (_, _, process_token) = token_source.token_for_installed_system_process()?;
        self.system_provider_install_batch_issued
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                "ActivityManager system-provider install batch was already issued".to_owned()
            })?;
        let batch = self
            .content_provider_authority
            .providers_for_system_process_bind(&process_token)
            .map_err(|error| format!("constructing system-provider bind batch: {error}"))?;
        Ok(NativeSystemProviderInstallBatch { batch })
    }

    pub fn binder_service(&self) -> NativeActivityManagerService {
        self.binder_service.clone()
    }

    /// Returns AMS's metadata-only `checkContentProviderAccess` for ContentService observers.
    /// The same Package, ProcessRecord and UserController authorities remain live behind it;
    /// neither host nor ContentService owns a provider/permission cache or a launch candidate.
    pub fn content_service_projection(&self) -> ActivityManagerContentServiceProjection {
        ActivityManagerContentServiceProjection::new(
            self.content_provider_authority.clone(), self.users.clone())
    }

    /// Returns AMS's live CrossProfileApps effects and their `activity` publication gate.
    pub fn cross_profile_apps_activity_manager_projection(
        &self,
    ) -> ActivityManagerCrossProfileAppsProjection {
        self.cross_profile_apps.clone()
    }

    /// Returns AMS's live `ActivityManagerInternal` owner-UID mirror endpoint.
    pub fn device_policy_owner_mirror(&self) -> ActivityManagerDevicePolicyOwnerMirror {
        self.device_policy_owner_mirror.clone()
    }

    /// Attaches the real Package/AppData + Storage generation join exactly once.
    ///
    /// SystemServer performs this after the source's owners are live and before AMS `systemReady`
    /// opens ordinary application process launches. No owner query runs while the attachment
    /// lock is held.
    pub fn attach_application_storage_source(
        &self,
        source: Arc<dyn ActivityManagerApplicationStorageSource>,
    ) -> Result<(), String> {
        self.application_storage.attach(source)
    }

    /// Fail-closed lifecycle gate for the host's AMS `systemReady` transition.
    pub fn ensure_application_storage_attached(&self) -> Result<(), String> {
        self.application_storage.ensure_attached()
    }

    /// Attaches Integration's one narrow source for the real PermissionController application
    /// bind receipt. The Binder facade enforces exact package/process/UID/user/startSeq/Package
    /// generation matching and injects the fixed five-owner capability only at its final bind
    /// boundary; this owner retains no private endpoint registry or fallback.
    pub fn attach_permission_controller_binders_source(
        &self,
        source: Arc<dyn ActivityManagerPermissionControllerBindersSource>,
    ) -> Result<(), String> {
        self.binder_service
            .attach_permission_controller_binders_source(source)
    }

    /// Attaches the real Package/Permission/User/URI-grant access policy exactly once.
    pub fn attach_content_provider_access_source(
        &self,
        source: Arc<dyn ContentProviderAccessSource>,
    ) -> Result<(), String> {
        self.content_provider_access.attach(source)
    }

    /// Attaches D04's permission-review Activity handoff to the canonical AMS ProviderMap.
    pub fn attach_content_provider_permission_review_launcher(
        &self,
        launcher: Arc<dyn ContentProviderPermissionReviewLauncher>,
    ) -> Result<(), String> {
        self.content_provider_authority
            .attach_permission_review_launcher(launcher)
    }

    /// Attaches D06's real ProcessStats association owner exactly once.
    pub fn attach_content_provider_process_stats_effects(
        &self,
        source: Arc<dyn ContentProviderProcessStatsEffects>,
    ) -> Result<(), String> {
        self.content_provider_process_stats.attach(source)
    }

    /// Fail-closed gate before publishing Provider operations or installing system providers.
    pub fn ensure_content_provider_sources_attached(&self) -> Result<(), String> {
        self.content_provider_access.ensure_attached()?;
        self.content_provider_singleton.ensure_attached()?;
        self.app_profiler.process_stats_ready()
    }

    /// Transfers ActivityThread's complete one-shot `installSystemProviders` release batch into
    /// the already-published AMS ProviderMap records.
    ///
    /// Integration calls this immediately after `installSystemProviders` returns its matching
    /// system-provider batch. If a later publication/handoff failure occurs after the batch was
    /// returned, it must still transfer the batch here; an `installSystemProviders` error returns
    /// no receipt because ActivityThread releases its local endpoints itself. AMS accepts every
    /// receipt only after independently matching its endpoint to one current system-provider
    /// record and stores the receipt beside that record's launch generation. On a failed or
    /// mismatched handoff AMS marks a matching record under its lock, consumes the batch outside
    /// it, then rechecks the exact tuple before removal; callers must not retain, retry, or
    /// directly invoke a receipt.
    pub fn attach_published_system_provider_detach_receipts(
        &self,
        receipts: Vec<NativeSystemProviderDetachReceipt>,
    ) -> Result<(), String> {
        self.content_provider_authority
            .attach_published_system_provider_detach_receipts(
                receipts
                    .into_iter()
                    .map(|receipt| {
                        // Publication/acquisition share this Binder registry. Its proxy ID is
                        // not ActivityThread's factory-local ID; match the original Binder,
                        // while the receipt retains its local ID solely for owner release.
                        let published_endpoint_id = self.content_provider_binders
                            .import_provider(receipt.provider_binder())
                            .map(|endpoint| endpoint.endpoint_id())
                            .unwrap_or_else(|error| {
                                log::error!("system-provider receipt Binder import failed: {error}");
                                // Explicitly invalid identity: existing batch rejection consumes
                                // every receipt outside the ProviderMap lock, including this one.
                                0
                            });
                        Box::new(ActivityThreadSystemProviderDetachReceipt {
                            receipt, published_endpoint_id,
                        })
                            as Box<dyn SystemProviderDetachReceipt>
                    })
                    .collect(),
            )
            .map_err(|error| format!("attach published system-provider detach receipts: {error}"))
    }

    pub fn backup_records(&self) -> ActivityManagerBackupRecordAuthority {
        self.backup_records.clone()
    }

    /// Attaches PackageManagerInternal's real stopped-state mutation path exactly once.
    pub fn attach_backup_package_mutation_source(
        &self,
        source: Arc<dyn BackupAgentPackageMutationSource>,
    ) -> Result<(), String> {
        self.backup_records.attach_package_mutation_source(source)
    }

    /// Attaches StorageManager's real user-key/data readiness projection exactly once.
    pub fn attach_backup_storage_source(
        &self,
        source: Arc<dyn BackupAgentStorageSource>,
    ) -> Result<(), String> {
        self.backup_records.attach_storage_source(source)
    }

    /// Attaches JobSchedulerInternal's backing-UID authority exactly once.
    pub fn attach_backup_job_scheduler_source(
        &self,
        source: Arc<dyn BackupJobSchedulerInternalSource>,
    ) -> Result<(), String> {
        self.backup_records.attach_job_scheduler_source(source)
    }

    /// Fail-closed gate for the host immediately before BackupManager starts accepting work.
    pub fn ensure_backup_late_sources_attached(&self) -> Result<(), String> {
        self.backup_records.ensure_late_sources_attached()
    }

    pub fn users(&self) -> Arc<UserControllerAuthority> {
        self.users.clone()
    }

    /// Returns the one fixed-parameter AMS incoming-user projection consumed by AppOps
    /// `resetAllModes`. This exposes neither a generic user gate nor a mutable UserController
    /// dependency to that consumer.
    pub fn appops_reset_all_modes_incoming_user_projection(
        &self,
    ) -> AppOpsResetAllModesIncomingUserProjection {
        self.users.appops_reset_all_modes_incoming_user_projection()
    }

    /// Returns SettingsProvider's two fixed AMS/UserController raw callbacks.
    ///
    /// This can only be obtained from the completed component owner, after the unique
    /// UserManagerInternal read/state pair has attached to the existing UserController.
    pub fn settings_provider_activity_manager_projection(
        &self,
    ) -> Result<SettingsProviderActivityManagerProjection, String> {
        self.users.settings_provider_projection()
    }

    /// Returns the fixed AMS half of DomainVerification shell user translation.
    pub fn domain_verification_shell_incoming_user_projection(
        &self,
    ) -> DomainVerificationShellIncomingUserProjection {
        DomainVerificationShellIncomingUserProjection::new(self.users.clone())
    }

    /// Returns the fixed BroadcastQueue half of DomainVerification verifier delivery.
    pub fn domain_verification_broadcast_projection(
        &self,
    ) -> DomainVerificationBroadcastProjection {
        DomainVerificationBroadcastProjection::new(self.broadcasts.clone())
    }

    /// Returns AMS's one `ActivityManagerInternal` DeviceIdle projection.
    pub fn device_idle_projection(&self) -> ActivityManagerDeviceIdleAuthority {
        self.device_idle.clone()
    }

    /// The original AMS pending-temp entries, separate from DeviceIdle's installed list.
    pub fn pending_temp_allowlists(&self) -> PendingTempAllowlists {
        self.pending_temp_allowlists.clone()
    }

    /// Returns DeviceIdle's dedicated projection into this AMS owner's one BroadcastQueue.
    pub fn device_idle_broadcast_projection(&self) -> ActivityManagerDeviceIdleBroadcastProjection {
        ActivityManagerDeviceIdleBroadcastProjection::new(self.broadcasts.clone())
    }

    pub fn associations(&self) -> ActivityManagerAssociationAuthority {
        self.associations.clone()
    }

    pub fn firewall(&self) -> Arc<IntentFirewallAuthority> {
        self.firewall.clone()
    }

    pub fn app_errors(&self) -> AppErrorsAuthority {
        self.app_errors.clone()
    }

    /// Service-crate-only access for concrete hosts, including NativeCrashListener. Public
    /// construction never accepts a second ProcessList authority.
    pub(crate) fn processes(&self) -> ProcessListAuthority {
        self.processes.clone()
    }

    /// Connects the original ProcessErrorStateRecord/AppErrors dependencies without
    /// changing the ProcessList, ATMS, Settings resolver, BatteryStats or DropBox owner.
    pub fn attach_production_anr_policy(self: &Arc<Self>, process_owner: &ActivityManagerProcessOwner,
        settings: native_framework::native_content_settings_client::NativeSettingsIntClient,
        ui: ActivityManagerAnrUiInputs,
        battery_stats: Arc<crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner>,
        reports: Arc<crate::native_activity_manager_runtime::ActivityManagerSystemServerWtfAuthority>,
        packages: crate::native_package_service::launcher_apps_consumer::NativeLauncherAppsPackageAdapter)
        -> Result<(), String> {
        let policy = Arc::new(NativeAnrPolicy {
            owner:Arc::downgrade(self), context:ui.context,ui_context:ui.ui_context,
            resolver: ui.resolver,
            #[cfg(native_services_image)]
            window_manager: ui.window_manager,
            boot_flags: ui.boot_flags,
            package_watchdog:ui.package_watchdog,
            processes: self.processes.clone(), task_manager: process_owner.task_manager_binding(),
            app_profiler: self.app_profiler.clone(), app_exit_info: self.app_exit_info.clone(),
            trace_error_logger: crate::native_trace_error_logger::TraceErrorLogger, packages,
            settings, battery_stats, reports,
        });
        self.app_errors.attach_anr_policy(policy.clone())?;
        // AMS.handleApplicationCrashInner's prelude and AppErrors' managed-crash effects are the
        // same production policy owner; AppStandby.restrictApp keeps its explicit unpaired branch.
        self.binder_service.attach_managed_crash_prelude(policy.clone())?;
        self.app_errors.attach_managed_crash_dependencies(self.services.clone(),
            AppErrorsManagedCrashExternalDependencies::new(policy.clone(), policy.clone(), policy.clone(),
                policy.clone(), policy.clone(), policy.clone(), policy, None))
    }

    /// Configures AMS's original IoThread and Build edges for StrictMode reporting.
    pub fn configure_strictmode_reporting(&self, io: native_framework::native_handler_runtime::Handler,
        build: Arc<dyn crate::native_activity_manager_runtime::SystemServerWtfBuildFacts>,
        uncaught: fn(&str) -> !) -> Result<(), String> {
        self.binder_service.inner.strict_mode_reporting.configure(io, build, uncaught)
    }

    /// Supplies the same published DropBox authority used by AMS's other error reports.
    pub fn attach_strictmode_dropbox(&self,
        owner: Arc<dyn crate::native_activity_manager_runtime::SystemServerWtfDropBox>) -> Result<(), String> {
        self.binder_service.inner.strict_mode_reporting.attach_dropbox(owner)
    }

    /// Attaches the Package/Incremental/logging/D04 half of the canonical managed-crash route.
    /// Its ProcessList and AppErrors authorities are fixed members of this owner.
    pub fn attach_managed_crash_prelude(
        &self,
        prelude: Arc<dyn super::ManagedCrashPreludeEffects>,
    ) -> Result<(), String> {
        self.binder_service.attach_managed_crash_prelude(prelude)
    }

    /// Attaches D03 instrumentation/problem callbacks plus D04/D06 AppErrors effects. The host
    /// cannot inject ProcessList or ActiveServices: this method always joins the external gate to
    /// this owner's already-live concrete authorities and AppErrors verifies their identity.
    pub fn attach_managed_crash_external_dependencies(
        &self,
        external: AppErrorsManagedCrashExternalDependencies,
    ) -> Result<(), String> {
        self.app_errors
            .attach_managed_crash_dependencies(self.services.clone(), external)
    }

    /// Attaches the debuggerd-specific AMS prelude exactly once. This does not start
    /// NativeCrashListener; a report arriving before attachment fails at its consumer entry.
    pub fn attach_native_crash_prelude(
        &self,
        prelude: Arc<dyn NativeCrashAmsPreludeEffects>,
    ) -> Result<(), String> {
        let mut slot = self
            .native_crash_prelude
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_some() {
            return Err("ActivityManager native-crash prelude is already attached".to_owned());
        }
        *slot = Some(prelude);
        Ok(())
    }

    /// API-34 `ActivityManagerService.handleApplicationCrashInner` entry for the exact typed
    /// report produced by `NativeCrashListener.NativeCrashReporter`.
    ///
    /// The original native AMS prelude runs with the reporter identity still active, before its
    /// `native_recoverable_crash`/`native_crash` branch. It owns Incremental lookup/logging,
    /// AM_CRASH EventLog, APP_CRASH_OCCURRED stats, CriticalEventLog, D04 WPC relaunch/crash-tag
    /// annotation, and DropBox. Those original owners are currently unattached, so this method
    /// fails explicitly when a report arrives before either concrete branch can run.
    ///
    /// Once that prelude is attached at its original owners, recoverable reports take the same
    /// source order as `AppErrors.sendRecoverableCrashToAppExitInfo`: ProcessList turns the
    /// native receipt into its signed raw fact, then AppExitInfo queues the recoverable history.
    /// Non-recoverable reports enter only AppErrors' existing native receipt path. This component
    /// keeps neither crash state nor an alternate Binder/transaction-13 route.
    pub fn handle_application_crash_inner_from_native_listener(
        &self,
        report: NativeCrashListenerCrashReport,
    ) -> Result<(), String> {
        if report.event_type() == NativeCrashListenerEventType::NativeCrash {
            // Check the post-prelude route first. A missing native AppErrors policy must not
            // leave Incremental/EventLog/DropBox side effects from a report that D03 cannot
            // subsequently classify and clean up.
            self.app_errors
                .ensure_nonrecoverable_native_crash_policy_attached()?;
        }
        self.require_native_crash_prelude(&report)?;
        match report.event_type() {
            NativeCrashListenerEventType::NativeRecoverableCrash => {
                self.handle_recoverable_native_crash_after_prelude(&report)
            }
            NativeCrashListenerEventType::NativeCrash => {
                self.handle_nonrecoverable_native_crash_after_prelude(&report)
            }
        }
    }

    /// The API-34 native-crash prelude has no substitute in this component owner. In particular,
    /// the managed transaction-13 prelude has different caller and ProcessList contracts and must
    /// never be reused for debuggerd reports.
    fn require_native_crash_prelude(
        &self,
        report: &NativeCrashListenerCrashReport,
    ) -> Result<(), String> {
        let prelude = self
            .native_crash_prelude
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .ok_or_else(|| {
                format!(
                    "NativeActivityManagerService cannot handle {} for {}: the typed API-34 native AMS prelude (Incremental, EventLog, stats, CriticalEventLog, D04 WPC/relaunch tagging, and DropBox under the original reporter identity) is not attached",
                    report.event_type().as_str(),
                    report.process_name(),
                )
            })?;
        prelude.handle_native_crash_prelude(report)
    }

    /// The post-prelude recoverable branch. AppErrors' source predicate is checked before asking
    /// ProcessList for the raw fact, so an invalid report cannot create a recoverable history
    /// record. The AppExitInfo owner repeats its own receipt/class validation at the final queue
    /// boundary.
    fn handle_recoverable_native_crash_after_prelude(
        &self,
        report: &NativeCrashListenerCrashReport,
    ) -> Result<(), String> {
        if report.crash_info().exception_class_name.as_deref() != Some("Native crash") {
            return Err(
                "recoverable native-crash report requires CrashInfo.exceptionClassName=Native crash"
                    .to_owned(),
            );
        }
        let facts = self
            .processes
            .obtain_recoverable_native_crash_exit_info_facts_from_receipt(report.process())
            .map_err(|error| format!("recoverable native-crash ProcessList facts: {error}"))?;
        self.app_exit_info
            .note_recoverable_native_crash_from_native_listener(report, facts)
            .map(|_| ())
            .map_err(|error| format!("recoverable native-crash AppExitInfo: {error}"))
    }

    /// The post-prelude non-recoverable branch. AppErrors retains its own receipt revalidation,
    /// identity-clear and policy ordering; this composition point only passes the exact three
    /// CrashInfo fields that AppErrors consumes after AMS has used the full report in its prelude.
    /// AppErrors currently fails closed until its ProcessList receipt-preserving local policy
    /// operations are attached; an arrived non-recoverable report fails explicitly here.
    fn handle_nonrecoverable_native_crash_after_prelude(
        &self,
        report: &NativeCrashListenerCrashReport,
    ) -> Result<(), String> {
        let crash_info = report.crash_info();
        self.app_errors
            .crash_nonrecoverable_native_application_after_prelude(
                report.process().clone(),
                report.process_name(),
                AppErrorsNativeCrashInfo {
                    exception_class_name: crash_info.exception_class_name.clone(),
                    exception_message: crash_info.exception_message.clone(),
                    stack_trace: crash_info.stack_trace.clone(),
                },
            )
            .map_err(|error| format!("non-recoverable native-crash AppErrors: {error}"))
    }

    pub fn services(&self) -> ActiveServicesAuthority {
        self.services.clone()
    }

    /// Shares the existing ContentProviderHelper/ProviderMap authority with AMS's query path.
    pub fn content_providers(&self) -> ActivityManagerContentProviderAuthority {
        self.content_provider_authority.clone()
    }

    /// ContentProviderHelper.installSystemProviders invokes Constants.start after the system
    /// ActivityThread installs SettingsProvider and before ATMS provider completion. The
    /// ContentObserver uses AMS.mHandler; DeviceConfig uses ActivityThread H's main executor.
    #[allow(clippy::too_many_arguments)]
    pub fn start_constants(&self,
        process_owner: &ActivityManagerProcessOwner,
        context: &native_framework::native_context_impl::NativeApplicationContext,
        settings: crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient,
        content_service: Arc<dyn native_framework::native_content_runtime::ContentObserverServiceEndpoint>,
        config: &native_device_config_system_server::SystemServerDeviceConfig,
        ams_handler: &Handler, activity_main_handler: &Handler,
        target_sdk: i32,
    ) -> Result<(), CallbackFailure> {
        self.constants.start_settings_prefix(settings.clone(), content_service.clone(),
            self.processes.shared_state(), ams_handler, target_sdk)?;
        let memory=self.constants.start_memory_properties(config, activity_main_handler)?;
        let alias=self.constants.start_component_alias_properties(config, activity_main_handler,
            &self.component_alias)?;
        // Original start registers BOTH listeners before loadDeviceConfigConstants.
        // Replay invokes those same callbacks, including their actual key guards;
        // an empty Properties object does not synthesize an unrelated update.
        let properties=config.read_properties("activity_manager",&[])
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        memory(properties)?;
        let properties=config.read_properties("activity_manager_component_alias",&[])
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        alias(properties)?;
        self.constants.start_settings_suffix(&settings)?;
        self.binder_service.start_core_settings(context, settings.clone(), &content_service,
            config, (ams_handler, activity_main_handler), target_sdk)?;
        #[cfg(target_os = "android")]
        process_owner.oom_adjuster().init_settings(config,
            native_framework::native_handler_runtime::HandlerExecutor::new(activity_main_handler),
            settings, content_service, target_sdk)?;
        Ok(())
    }

    /// AMS.getMemoryTrimLevel's owner-side body. The Binder boundary enforces the original
    /// not-isolated caller check before entering this same AMS monitor.
    pub fn get_memory_trim_level(&self) -> i32 {
        let state = self.processes.shared_state();
        let _ams = state.lock_owner();
        self.app_profiler.get_last_memory_level_locked()
    }

    pub fn broadcast_policy(&self) -> Arc<BroadcastSkipPolicy> {
        self.broadcast_policy.clone()
    }

    pub fn broadcasts(&self) -> BroadcastQueueAuthority {
        self.broadcasts.clone()
    }

    pub fn pending_intents(&self) -> PendingIntentControllerAuthority {
        self.pending_intents.clone()
    }

    pub fn lifecycle(&self) -> ActivityManagerLifecycleAuthority {
        self.lifecycle.clone()
    }

    /// Returns AMS's retained consumer for Package's post-commit install envelope.
    pub fn package_install_broadcast_effects(
        &self,
    ) -> ActivityManagerPackageInstallBroadcastEffects {
        self.package_install_broadcast_effects.clone()
    }

    /// Returns AMS's retained D03 receipt for D02's frozen committed-session projection.
    ///
    /// SystemServer must pass this exact instance to Package's
    /// `session_commit_broadcast_projection_adapter`; it must not construct another queue,
    /// re-resolve targets, or route the PackageInstaller event directly to BroadcastQueue.
    pub fn package_session_commit_broadcast_consumer(
        &self,
    ) -> ActivityManagerPackageSessionCommitBroadcastConsumer {
        self.package_session_commit_broadcast_consumer.clone()
    }

    /// Returns AMS's retained half of Package's system-DataLoader removal effects.
    pub fn package_removal_effects(&self) -> ActivityManagerPackageRemovalEffects {
        self.package_removal_effects.clone()
    }

    /// Late-attaches Permission's process-local `UID_REMOVED` receiver replacement.
    pub fn attach_permission_uid_lifecycle(
        &self,
        lifecycle: Arc<dyn ActivityManagerPermissionUidLifecycle>,
    ) -> Result<(), String> {
        self.package_removal_effects
            .attach_permission_uid_lifecycle(lifecycle)
    }

    /// Late-attaches AppOps' synchronous `UID_REMOVED`/replacement consumer.
    pub fn attach_app_ops_uid_lifecycle(
        &self,
        lifecycle: Arc<dyn ActivityManagerAppOpsUidLifecycle>,
    ) -> Result<(), String> {
        self.package_removal_effects
            .attach_app_ops_uid_lifecycle(lifecycle)
    }

    pub fn constants(&self) -> Arc<ActivityManagerConstantsAuthority> {
        self.constants.clone()
    }

    pub fn system_service_route(&self) -> Arc<NativeSystemServiceActiveServicesRoute> {
        Arc::clone(&self.system_service_route)
    }

    /// Returns the one AMS projection for Storage's API-34 ExternalStorageService bindings.
    ///
    /// Integration must first obtain its move-only reset projection, build Storage's frozen
    /// reset transport from its closer, and attach the returned sink before starting vold. The
    /// route retains only ActiveServices connection records; Package and Storage retain their
    /// respective component facts and session state.
    pub fn external_storage_service_route(
        &self,
    ) -> Arc<NativeExternalStorageServiceActiveServicesRoute> {
        Arc::clone(&self.external_storage_service_route)
    }

    pub fn sdk_sandbox_route(&self) -> Arc<NativeSdkSandboxActiveServicesRoute> {
        Arc::clone(&self.sdk_sandbox_route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::ActivityManagerApplicationStorageProjection;

    struct ReachedApplicationStorageSource;

    impl ActivityManagerApplicationStorageSource for ReachedApplicationStorageSource {
        fn snapshot_for_bind(
            &self,
            _request: &ActivityManagerApplicationStorageRequest,
        ) -> Result<ActivityManagerApplicationStorageProjection, String> {
            Err("real Package/Storage source reached".to_owned())
        }

        fn is_current(
            &self,
            _projection: &ActivityManagerApplicationStorageProjection,
        ) -> Result<bool, String> {
            Err("real Package/Storage generation check reached".to_owned())
        }
    }

    struct TestContentProviderAccess;

    impl ContentProviderAccessSource for TestContentProviderAccess {
        fn verify_calling_package(&self, _uid: u32, _package_name: &str) -> Result<bool, String> {
            Ok(true)
        }

        fn reject_isolated(&self, _uid: u32) -> Result<(), String> {
            Ok(())
        }

        fn sdk_sandbox_may_access(
            &self,
            _uid: u32,
            _provider: &ContentProviderPackageFacts,
        ) -> Result<bool, String> {
            Ok(true)
        }

        fn is_instant_app(&self, _uid: u32) -> Result<bool, String> {
            Ok(false)
        }

        fn is_user_unlocked(&self, _user_id: i32) -> Result<bool, String> {
            Ok(true)
        }

        fn enforce_external_provider_access(&self, _pid: i32, _uid: u32) -> Result<(), String> {
            Ok(())
        }

        fn enforce_provider_anr_access(&self, _pid: i32, _uid: u32) -> Result<(), String> {
            Ok(())
        }

        fn unsafe_convert_incoming_user(&self, requested_user_id: i32) -> Result<i32, String> {
            Ok(requested_user_id)
        }

        fn handle_incoming_user(
            &self,
            _pid: i32,
            _uid: u32,
            requested_user_id: i32,
            _authority: &str,
        ) -> Result<i32, String> {
            Ok(requested_user_id)
        }

        fn is_user_running(&self, _user_id: i32) -> Result<bool, String> {
            Ok(true)
        }

        fn check_component_permission(
            &self,
            _permission: Option<&str>,
            _calling_pid: i32,
            _calling_uid: u32,
            _owning_uid: u32,
            _exported: bool,
        ) -> Result<bool, String> {
            Ok(true)
        }

        fn check_authority_grant(
            &self,
            _calling_uid: u32,
            _provider: &ContentProviderPackageFacts,
            _user_id: i32,
            _check_cross_user: bool,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn check_observer_authority_grant(
            &self,
            _calling_uid: u32,
            _provider: &ContentProviderAccessInfo,
            _user_id: i32,
            _check_cross_user: bool,
        ) -> Result<bool, CallbackFailure> {
            Ok(false)
        }

        fn report_provider_component_used(
            &self,
            _provider: &ContentProviderPackageFacts,
            _calling_package: Option<&str>,
        ) -> Result<(), CallbackFailure> {
            Ok(())
        }

        fn ensure_provider_launch_allowed(
            &self,
            _provider: &ContentProviderPackageFacts,
            _calling_package: Option<&str>,
        ) -> Result<(), CallbackFailure> {
            Ok(())
        }

        fn association_allowed(
            &self,
            _calling_uid: u32,
            _calling_process: Option<&ProcessSnapshot>,
            _provider: &ContentProviderPackageFacts,
        ) -> Result<bool, String> {
            Ok(true)
        }
    }

    struct TestContentProviderSingleton;

    impl ContentProviderSingletonSource for TestContentProviderSingleton {
        fn is_singleton_for_unlock(&self, _provider: &ContentProviderPublicationInfo)
            -> Result<bool, CallbackFailure> {
            Ok(false)
        }

        fn is_singleton(&self, _provider: &ContentProviderPackageFacts) -> Result<bool, String> {
            Ok(false)
        }

        fn is_valid_singleton_call(&self, _calling_uid: u32, _provider_uid: u32) -> bool {
            false
        }
    }

    struct TestContentProviderProcessStatsEffects;

    impl ContentProviderProcessStatsEffects for TestContentProviderProcessStatsEffects {
        fn connection_started(
            &self,
            _client: &ProcessSnapshot,
            _provider: &ProcessSnapshot,
            _client_package: &str,
        ) {
        }

        fn connection_stopped(&self, _client: &ProcessSnapshot, _provider: &ProcessSnapshot) {}

        fn external_connection_started(
            &self,
            _owner_uid: u32,
            _owner_process_name: &str,
            _provider: &ProcessSnapshot,
        ) {
        }

        fn external_connection_stopped(
            &self,
            _owner_uid: u32,
            _owner_process_name: &str,
            _provider: &ProcessSnapshot,
        ) {
        }

        fn track_connection_process_state(
            &self,
            _client: &ProcessSnapshot,
            _provider: &ProcessSnapshot,
            _process_state: i32,
            _adjustment_sequence: i64,
        ) {
        }
    }

    fn storage_request() -> ActivityManagerApplicationStorageRequest {
        ActivityManagerApplicationStorageRequest {
            pid: 42,
            start_seq: 7,
            process_name: "com.example".to_owned(),
            package_name: "com.example".to_owned(),
            process_uid: 10_123,
            package_uid: 10_123,
            expected_package_generation: 9,
            user_id: 0,
            selected_isa: "arm64".to_owned(),
            isolated: false,
            sdk_sandbox: false,
        }
    }

    #[test]
    fn application_storage_attachment_is_fail_closed_and_exactly_once() {
        let attachment = ActivityManagerApplicationStorageAttachment::new();
        assert!(attachment
            .ensure_attached()
            .unwrap_err()
            .contains("not attached"));
        assert!(attachment
            .snapshot_for_bind(&storage_request())
            .unwrap_err()
            .contains("not attached"));

        attachment
            .attach(Arc::new(ReachedApplicationStorageSource))
            .unwrap();
        attachment.ensure_attached().unwrap();
        assert_eq!(
            attachment
                .snapshot_for_bind(&storage_request())
                .unwrap_err(),
            "real Package/Storage source reached"
        );
        assert!(attachment
            .attach(Arc::new(ReachedApplicationStorageSource))
            .unwrap_err()
            .contains("already attached"));
    }

    #[test]
    fn content_provider_attachments_are_independent_and_exactly_once() {
        let access = ContentProviderAccessAttachment::new();
        let singleton = ContentProviderSingletonAttachment::new();
        let process_stats = ContentProviderProcessStatsEffectsAttachment::new();

        assert!(access.source().err().unwrap().contains("not attached"));
        assert!(access
            .verify_calling_package(10_123, "com.example")
            .unwrap_err()
            .contains("not attached"));
        assert!(singleton.source().err().unwrap().contains("not attached"));
        assert!(process_stats
            .source()
            .err()
            .unwrap()
            .contains("not attached"));

        access.attach(Arc::new(TestContentProviderAccess)).unwrap();
        access.ensure_attached().unwrap();
        assert!(singleton.source().err().unwrap().contains("not attached"));
        singleton
            .attach(Arc::new(TestContentProviderSingleton))
            .unwrap();
        singleton.ensure_attached().unwrap();
        assert!(process_stats
            .source()
            .err()
            .unwrap()
            .contains("not attached"));

        process_stats
            .attach(Arc::new(TestContentProviderProcessStatsEffects))
            .unwrap();
        process_stats.ensure_attached().unwrap();

        assert!(access
            .attach(Arc::new(TestContentProviderAccess))
            .unwrap_err()
            .contains("already attached"));
        assert!(singleton
            .attach(Arc::new(TestContentProviderSingleton))
            .unwrap_err()
            .contains("already attached"));
        assert!(process_stats
            .attach(Arc::new(TestContentProviderProcessStatsEffects))
            .unwrap_err()
            .contains("already attached"));
    }

    #[test]
    fn activity_binder_publication_is_not_content_provider_gated() {
        // This source-level regression assertion protects API-34's externally visible ordering:
        // setSystemProcess publishes `activity` before installSystemProviders. Provider readiness
        // is checked by the explicit install/operation boundary, never by `binders()`.
        let source = include_str!("owner.rs");
        let binders = source
            .split("pub fn binders(&self) -> binder::Result<NativeActivityManagerBinders> {")
            .nth(1)
            .unwrap()
            .split("pub fn binder_service")
            .next()
            .unwrap();
        assert!(binders.contains("Ok(self.binders.clone())"));
        assert!(!binders.contains("ensure_content_provider_sources_attached"));
    }
}
