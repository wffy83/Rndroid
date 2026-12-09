// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for the owner-specific `package` Binder facade.
//!
//! Package facts are cached only in PackageManager's shared Framework DSO, not this rlib.
//! The service reference belongs to the original shared
//! ActivityThread.sPackageManager field; endpoint death is propagated without clearing that field
//! or silently rebinding a later operation to a replacement authority.

#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(all(target_os = "android", native_services_image))]
use native_framework::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use crate::{native_activity_thread_package_manager, native_package_framework_cache};

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "package_home_client.rs"]
pub mod package_home;

use binder::{ExceptionCode, Status, Strong};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    INativePackageManager::INativePackageManager,
    NativePackageIdentity::NativePackageIdentity as AidlPackageIdentity,
};

pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativePackageDeclaredPermissions::NativePackageDeclaredPermissions as PackageDeclaredPermissions;
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeDefaultPermissionPackage::NativeDefaultPermissionPackage as DefaultPermissionPackage;

pub const PACKAGE_SERVICE_NAME: &str = "package";
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeBinderCallsStatsPackage::NativeBinderCallsStatsPackage as BinderCallsStatsPackage,
    NativeServiceComponent::NativeServiceComponent as ServiceComponent,
    NativeApplicationResources::NativeApplicationResources as ApplicationResources,
    NativeSyncAdapterService::NativeSyncAdapterService as SyncAdapterService,
    NativeServiceResolveInfo::NativeServiceResolveInfo as ServiceResolveInfo,
    NativeServiceMetaData::NativeServiceMetaData as ServiceMetaData,
    NativeAppOpsActivityRecognizerService::NativeAppOpsActivityRecognizerService as AppOpsActivityRecognizerService,
    NativeStatsdPackageInfo::NativeStatsdPackageInfo as StatsdPackageInfo,
    NativePackageInfo::NativePackageInfo as PackageInfo,
    NativeApplicationInfo::NativeApplicationInfo as ApplicationInfo,
    NativeShortcutActivity::NativeShortcutActivity as ShortcutActivity,
    NativeProviderComponent::NativeProviderComponent as ProviderComponent,
    NativeKeyboardLayoutReceiver::NativeKeyboardLayoutReceiver as KeyboardLayoutReceiver,
    NativeUsageInstalledPackageInfo::NativeUsageInstalledPackageInfo as UsageInstalledPackageInfo,
    NativeInstalledPackageInfo::NativeInstalledPackageInfo as InstalledPackageInfo,
    NativeResourceActivity::NativeResourceActivity as ResourceActivity,
    NativeAppStandbyInstalledPackage::NativeAppStandbyInstalledPackage as AppStandbyInstalledPackage,
    NativeAppStandbyInstalledApplication::NativeAppStandbyInstalledApplication as AppStandbyInstalledApplication,
    NativeNetworkStackServiceCandidate::NativeNetworkStackServiceCandidate as NetworkStackServiceCandidate,
    NativeSmsApplicationComponent::NativeSmsApplicationComponent as SmsApplicationComponent,
    NativeReceiverResolveInfo::NativeReceiverResolveInfo as ReceiverResolveInfo,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageIdentity {
    pub package_name: String,
    pub uid: u32,
    pub version_code: i64,
    pub target_sdk_version: i32,
    pub code_path: String,
    pub shared_uid: bool,
    pub system_package: bool,
    pub updated_system_package: bool,
    pub debuggable: bool,
    pub profileable: bool,
    pub profileable_from_shell: bool,
    pub installed: bool,
    pub instant_app: bool,
    pub suspended: bool,
    pub virtual_preload: bool,
    pub first_install_time_millis: i64,
}

/// Read-only client for Package identity consumed by the first Native runtime phase.
#[derive(Clone)]
pub struct NativePackageClient {
    service: Strong<dyn INativePackageManager>,
}

impl NativePackageClient {
    /// ApplicationPackageManager's original uncached query on this retained mPM.
    pub fn installer_package_name(&self, package: &str) -> binder::Result<Option<String>> {
        self.service.getInstallerPackageName(package)
    }
    /// Original Searchables mPm call; no new ServiceManager lookup or local adapter.
    pub fn search_activities(&self, action: &str, package: Option<&str>,
        component_package: Option<&str>, component_class: Option<&str>, flags: i64, user: i32)
        -> binder::Result<Vec<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeSearchActivity::NativeSearchActivity>> {
        self.service.querySearchActivities(action, package, component_package,
            component_class, flags, user)
    }
    /// Original PackageManagerService safe-mode field over this same Binder.
    pub fn is_safe_mode(&self) -> binder::Result<bool> { self.service.isSafeMode() }
    /// Original full getInstalledPackages from this same retained Package Binder.
    pub fn installed_package_infos(&self, flags: i64, user: i32) -> binder::Result<Vec<PackageInfo>> {
        self.service.getInstalledPackageInfos(flags, user)
    }
    /// Same original nullable UTF-16 single-package query; no frontend normalization.
    pub fn package_info_original(&self, name: Option<&[u16]>, flags: i64, user: i32)
        -> binder::Result<Option<PackageInfo>> {
        self.service.getPackageInfoOriginal(name, flags, user)
    }
    /// Original captured IPackageManager uid lookup, without a PMI replacement.
    pub fn package_uid_with_flags(&self,name:&str,flags:i64,user:i32)->binder::Result<i32>{
        self.package_uid_nullable_with_flags(Some(name),flags,user)
    }
    /// Original nullable Java String lookup on the same captured package Binder.
    pub fn package_uid_nullable_with_flags(&self,name:Option<&str>,flags:i64,user:i32)->binder::Result<i32>{
        self.service.getPackageUidWithFlags(name,flags,user)
    }
    pub fn shortcut_activities_original(&self,package:&str,class:Option<&str>,main:bool,flags:i64,user:i32)
        ->binder::Result<Vec<ShortcutActivity>>{
        self.service.queryShortcutActivities(package,class,main,flags,user)
    }
    pub fn shortcut_activity_metadata_original(&self,package:&str,class:&str,user:i32)
        ->binder::Result<Option<ShortcutActivity>>{
        self.service.getShortcutActivityMetadata(package,class,user)
    }
    /// Original MATCH_UNINSTALLED_PACKAGES getPackageUid; only -1 is NameNotFound.
    pub fn app_standby_battery_stats_uid(&self, package: Option<&str>, user: i32)
        -> binder::Result<Option<i32>> {
        self.service.getAppStandbyBatteryStatsUid(package, user)
            .map(|uid| (uid >= 0).then_some(uid))
    }
    /// Uncached IPackageManagerBase role query on this same retained mPM.
    pub fn wellbeing_package_name(&self) -> binder::Result<Option<String>> {
        self.service.getWellbeingPackageName()
    }
    /// Original ordered installed-package query for the boot headless cache.
    pub fn app_standby_headless_candidates(&self) -> binder::Result<Vec<String>> {
        self.service.getAppStandbyHeadlessCandidates()
    }
    /// Original separate MAIN/LAUNCHER query, not a cached difference of package sets.
    pub fn app_standby_system_launcher_packages(&self) -> binder::Result<Vec<String>> {
        self.service.queryAppStandbySystemLauncherPackages()
    }
    /// Borrows this Context's actual retained mPM endpoint, without a new
    /// ActivityThread/service lookup or any Framework owner dependency in APPs.
    pub fn retained_binder(&self) -> binder::SpIBinder { self.service.as_binder() }

    /// Original uncached IPackageManager.setPackageStoppedState on the retained mPM.
    /// Package owns the caller checks, mutation and PackageHandler suffix; no AM facade or
    /// client identity clearing replaces this synchronous Binder operation.
    pub fn set_package_stopped_state(&self, package: &str, stopped: bool, user: i32)
        -> binder::Result<()> {
        self.service.setPackageStoppedState(package, stopped, user)
    }

    /// NMS's original IPackageManager.getPackageUid(pkg, 0, user) on its retained Binder.
    /// A missing package remains -1 here; ApplicationPackageManager's checked NameNotFound
    /// translation and per-Context caches do not belong to this direct service call.
    pub fn package_uid_zero_flags(&self, package: &str, user: i32) -> binder::Result<i32> {
        self.service.getPackageUidForUser(Some(package), user)
    }

    /// RoleObserver's MATCH_ALL does not change getPackageUid's matching or flag-update
    /// branches: only MATCH_SYSTEM_ONLY/MATCH_KNOWN_PACKAGES affect this original query.
    /// Use the same retained Binder and the same live user/cross-user checks as zero flags.
    pub fn package_uid_match_all(&self, package: &str, user: i32) -> binder::Result<i32> {
        self.service.getPackageUidForUser(Some(package), user)
    }

    /// Original IPackageManager query on the retained Package Binder, without a Manager cache.
    pub fn is_package_suspended_for_user(&self, package: &str, user: i32) -> binder::Result<bool> {
        self.service.isPackageSuspendedForUser(package, user)
    }
    /// Original Context PackageManager's per-call SmsApplication resolver query. This client
    /// retains the same Package Binder and never caches candidate lists between the seven calls.
    pub fn query_sms_application_components(&self, action: &str, kind: i32,
        data_uri: Option<&str>, mime_type: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Vec<SmsApplicationComponent>> {
        self.service.querySmsApplicationComponents(action, kind, data_uri, mime_type,
            flags, user_id)
    }
    /// Original mPM.getPackageInstaller on this retained PackageManager Binder.
    pub fn get_package_installer(&self) -> binder::Result<Option<binder::SpIBinder>> {
        self.service.getPackageInstaller()
    }
    /// Original application getPropertyAsUser on the retained Package Binder. None is the
    /// checked NameNotFound path; a present non-Boolean property reads false.
    pub fn application_boolean_property(&self, property_name: &str, package_name: &str,
        user_id: i32) -> binder::Result<Option<bool>> {
        match self.service.getApplicationBooleanProperty(property_name, package_name, user_id)? {
            -1 => Ok(None),
            0 => Ok(Some(false)),
            1 => Ok(Some(true)),
            value => Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(format!("Package returned invalid boolean property value {value}")))),
        }
    }
    /// ApplicationPackageManager.resolveActivity's explicit-component query on the retained
    /// ActivityThread PackageManager Binder.  Package owns caller visibility and user matching;
    /// null means no ResolveInfo, not a swallowed Binder or permission failure.
    pub fn resolve_explicit_activity(&self, package_name: &str, class_name: &str,
        flags: i64, user_id: i32) -> binder::Result<Option<String>> {
        self.service.resolveExplicitActivity(package_name, class_name, flags, user_id)
    }

    /// Original resolveActivity on this retained mPM. Extras/identifier do not participate
    /// in filter matching; all original filter fields, flags and the resolved MIME do.
    pub fn resolve_activity(&self, intent: &crate::native_intent::Intent,
        resolved_type: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Option<crate::native_intent::ComponentName>> {
        let categories: Vec<_> = intent.categories.iter().cloned().collect();
        self.service.resolveActivity(intent.action.as_deref(), &categories,
            intent.data_uri.as_deref(), resolved_type, intent.package_name.as_deref(),
            intent.component.as_ref().map(crate::native_intent::ComponentName::package_name),
            intent.component.as_ref().map(crate::native_intent::ComponentName::class_name),
            intent.flags as i32, flags, user_id)?.map(|value| {
                crate::native_intent::ComponentName::unflatten(&value).ok_or_else(||
                    binder::Status::from(binder::StatusCode::BAD_VALUE))
            }).transpose()
    }

    /// Original uncached queryIntentServices on this manager's retained mPM. Filter
    /// facts and resolved MIME are transported; Package alone captures the Binder caller,
    /// applies user/disabled/direct-Boot matching, and projects the same query snapshot.
    pub fn query_intent_services(&self, intent: &crate::native_intent::Intent,
        resolved_type: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Vec<ServiceResolveInfo>> {
        let categories: Vec<_> = intent.categories.iter().cloned().collect();
        self.service.queryIntentServices(intent.action.as_deref(), &categories,
            intent.data_uri.as_deref(), resolved_type, intent.package_name.as_deref(),
            intent.component.as_ref().map(crate::native_intent::ComponentName::package_name),
            intent.component.as_ref().map(crate::native_intent::ComponentName::class_name),
            intent.flags as i32, flags, user_id)
    }

    /// Ordered result of a resource APK's action-only MATCH_SYSTEM_ONLY query, uncached.
    pub fn system_resource_activities(&self, action: &str, user_id: i32)
        -> binder::Result<Vec<ResourceActivity>> {
        self.service.querySystemResourceActivities(action, user_id)
    }
    /// Same retained Package Binder's original ACTION_UPGRADE_SETUP query, uncached.
    pub fn upgrade_setup_activities(&self, flags: i64, user_id: i32)
        -> binder::Result<Vec<String>> {
        self.service.queryUpgradeSetupActivities(flags, user_id)
    }
    /// Original uncached ServiceInfo lookup; null retains the checked NameNotFound outcome.
    pub fn service_info(&self, component: &crate::native_intent::ComponentName, flags: i64, user_id: i32)
        -> binder::Result<Option<ServiceComponent>> {
        self.service_info_facts(component, flags, user_id)
            .map(|info| info.map(|info| info.service))
    }

    /// Complete original getServiceInfo result from one fresh Package Computer.
    /// Application paths and metadata presence belong to this same ServiceInfo,
    /// not a queryIntentServices row or a later ApplicationInfo lookup.
    pub fn service_info_facts(&self, component: &crate::native_intent::ComponentName,
        flags: i64, user_id: i32) -> binder::Result<Option<ServiceResolveInfo>> {
        self.service.getServiceInfo(component.package_name(), component.class_name(), flags, user_id)
    }

    /// Original Widget IPackageManager query on this retained AppGlobals.mPM. The
    /// caller clears identity at its original call site, not in this Framework client.
    pub fn widget_receivers(&self, package: Option<&str>, component: Option<&crate::native_intent::ComponentName>,
        flags: i64, user_id: i32) -> binder::Result<Vec<ReceiverResolveInfo>> {
        self.service.queryWidgetReceivers(package, component.map(|value| value.package_name()),
            component.map(|value| value.class_name()), flags, user_id)
    }

    /// Same IPackageManager query used by Partner's original public receiver
    /// lookup. Only its observed ActivityInfo.packageName values are projected.
    pub fn receiver_package_names(&self, action: Option<&str>, intent_flags: u32,
        flags: i64, user_id: i32) -> binder::Result<Vec<String>> {
        self.service.queryReceiverPackageNames(action, intent_flags as i32, flags, user_id)
    }

    /// Original separate getReceiverInfo(0), not a reused query/old Computer result.
    pub fn widget_receiver_info(&self, component: &crate::native_intent::ComponentName,
        user_id: i32) -> binder::Result<Option<ReceiverResolveInfo>> {
        self.receiver_info(component, 0, user_id)
    }
    /// Original receiver lookup on the same mPM, without an intent-query substitute.
    pub fn receiver_info(&self, component: &crate::native_intent::ComponentName, flags: i64,
        user_id: i32) -> binder::Result<Option<ReceiverResolveInfo>> {
        self.service.getReceiverInfo(component.package_name(), component.class_name(), flags, user_id)
    }
    /// Original IPackageManager.isInstantApp; no APM rethrow/cache policy is added.
    pub fn is_instant_package(&self, package: &str, user: i32) -> binder::Result<bool> {
        self.service.isInstantPackage(package, user)
    }

    /// Uncached original known-package GET_PERMISSIONS query on this manager's retained mPM.
    pub fn installed_package_permissions_as_user(&self, flags: i64, user_id: i32)
        -> binder::Result<Vec<InstalledPackageInfo>> {
        self.service.getInstalledPackagePermissionsAsUser(flags, user_id)
    }
    /// Uncached original getPackagesHoldingPermissions on this same retained Package Binder.
    pub fn packages_holding_permissions(&self, permissions: &[String], flags: i64, user: i32)
        -> binder::Result<Vec<InstalledPackageInfo>> {
        self.service.getPackagesHoldingPermissions(permissions, flags, user)
    }

    /// One named GET_PERMISSIONS query on the retained mPM, not a scan of installed packages.
    pub fn package_permissions_as_user(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<InstalledPackageInfo>> {
        self.service.getPackagePermissionsAsUser(package_name, user_id)
    }

    /// Same ApplicationPackageManager shared UID cache, preserving nullable names.
    pub fn packages_for_uid(&self, uid: i32) -> binder::Result<Option<Vec<String>>> {
        self.package_names_for_uid(uid)
    }

    /// Original uncached Computer.getNameForUid, distinct from package-name-for-UID aliases.
    pub fn name_for_uid(&self, uid: i32) -> binder::Result<Option<String>> {
        self.service.getNameForUid(uid)
    }

    /// AppStandby defaults' uncached getInstalledPackagesAsUser(MATCH_DISABLED_COMPONENTS, 0).
    /// The owner returns all PackageInfo rows in active Package ArrayMap order, including
    /// non-system rows; the caller applies ApplicationInfo.isSystemApp at the original point.
    pub fn app_standby_installed_packages_for_system_user(&self)
        -> binder::Result<Vec<AppStandbyInstalledPackage>> {
        self.service.getAppStandbyInstalledPackagesForSystemUser()
    }

    /// AppStandby phase 500's uncached getInstalledApplications(SYSTEM_PACKAGE_FLAGS).
    /// Duplicate app UIDs and Package Settings order remain observable to the caller.
    pub fn app_standby_installed_system_applications(&self)
        -> binder::Result<Vec<AppStandbyInstalledApplication>> {
        self.service.getAppStandbyInstalledSystemApplications()
    }

    /// Same retained ApplicationPackageManager.mPM, queried by UsageStats H outside mLock.
    /// Package selects the original MATCH_UNINSTALLED_PACKAGES Computer path and returns its
    /// ordered PackageInfo name/install-time fields; this client does not cache the result.
    pub fn usage_stats_installed_packages_as_user(&self, user_id: i32)
        -> binder::Result<Vec<UsageInstalledPackageInfo>> {
        self.service.getUsageInstalledPackagesAsUser(user_id)
    }

    /// This Context's retained PackageManager Binder, called at Input's receiver-visit time.
    /// The owner preserves ResolveInfo order and leaves label/XML resource loading to the caller.
    pub fn query_system_keyboard_layout_receivers(&self) -> binder::Result<Vec<KeyboardLayoutReceiver>> {
        self.service.querySystemKeyboardLayoutReceivers()
    }
    /// ApplicationPackageManager flags=0 query on its retained mPM. None is exclusively the
    /// checked NameNotFoundException outcome; all Framework/remote failures retain their status.
    pub fn package_uid_for_user(&self, package: Option<&str>, user: i32) -> binder::Result<Option<i32>> {
        native_package_framework_cache::package_uid_for_user(
            self.service.as_binder(), package, user)
    }

    /// Uncached ApplicationPackageManager query on this retained mPM, including nullable name.
    pub fn sdk_sandbox_package_name(&self) -> binder::Result<Option<String>> {
        native_package_framework_cache::sdk_sandbox_package_name(
            self.service.as_binder())
    }

    /// ApplicationPackageManager's uncached read of PMS's boot-resolved services library.
    /// The retained mPM remains the authority; an incomplete owner is an error, not null.
    pub fn services_system_shared_library_package_name(&self) -> binder::Result<Option<String>> {
        self.service.getServicesSystemSharedLibraryPackageName()
    }

    /// CacheQuotaStrategy's fixed resolveService(GET_SERVICES | GET_META_DATA) lookup. The
    /// Package owner applies its live user/direct-boot/safe-mode resolver policy and returns
    /// candidates in original order; ResolveIntentHelper selects the first result.
    pub fn resolve_cache_quota_service(&self, package: &str, user: i32)
        -> binder::Result<Option<crate::native_intent::ComponentName>> {
        let package_utf16: Vec<u16> = package.to_utf16_vec();
        Ok(self.service.querySystemServiceComponents(
            "android.app.usage.CacheQuotaService", Some(&package_utf16), user,
        )?.into_iter().next().map(|service| {
            crate::native_intent::ComponentName::new(service.packageName, service.className)
        }))
    }

    /// AppGlobals.getPackageManager: the existing ActivityThread field, without an instance
    /// PackageManager cache or eager typed-proxy association.
    pub fn process_package_manager() -> Option<binder::SpIBinder> {
        native_activity_thread_package_manager::get_package_manager()
    }

    /// Original uncached IPackageManager query on the caller's retained endpoint.
    /// No user/permission filter, identity clear, retry, or RemoteException catch
    /// belongs here. Null and every UTF-16 code unit reach the same PMS authority.
    pub fn is_protected_broadcast_on(service: &binder::SpIBinder, action: Option<&[u16]>)
        -> binder::Result<bool> {
        use native_package_uid_abi::{DESCRIPTOR, IS_PROTECTED_BROADCAST, LocalPackage};
        if let Some(local) = native_framework_binder_client::LocalInterface::query(service, DESCRIPTOR) {
            return unsafe { (local.table::<LocalPackage>().is_protected_broadcast)(
                local.context(), action) };
        }
        if !service.is_remote() {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Package local protected-broadcast table is absent")));
        }
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let transaction = native_binder_death::proxy::transact_with_descriptor_typed(
            service, &descriptor, IS_PROTECTED_BROADCAST, 0, true,
            |mut data| native_binder_death::proxy::write_string16(&mut data, action))?;
        // The original synchronous proxy ignores transact's handled bool and
        // reads its same owned reply, including StrictMode/exception metadata.
        let reply = transaction.parcel.expect("requested original PMS reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }

    /// Direct IPackageManager.checkUidPermission on the caller's retained mIPm. Unlike
    /// ActivityManager's wrapper, this preserves checked RemoteException for the caller's
    /// original catch and neither clears identity nor adds DomainVerification preconditions.
    pub fn check_uid_permission_on(service: &binder::SpIBinder, permission: &str, uid: i32)
        -> binder::Result<i32> {
        if let Some(local) = native_package_uid_abi::local_interface(service) {
            return local.r#checkUidPermission(permission, uid);
        }
        if !service.is_remote() {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Package local UID-permission table is absent")));
        }
        let service: Strong<dyn INativePackageManager> =
            binder::FromIBinder::try_from(service.clone())?;
        service.r#checkUidPermission(permission, uid)
    }

    /// Direct IPackageManager UID query on the selected endpoint. Keeps nullable results and
    /// raw remote errors; ApplicationPackageManager's cache/rethrow policy does not apply.
    pub fn package_names_for_uid_on_binder(service: binder::SpIBinder, uid: i32)
        -> binder::Result<Option<Vec<String>>> {
        let names = if let Some(local) = native_package_uid_abi::local_interface(&service) {
            local.getPackageNamesForUid(uid)?
        } else {
            if !service.is_remote() {
                return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("Package local UID query table is absent")));
            }
            let service: Strong<dyn INativePackageManager> = binder::FromIBinder::try_from(service)?;
            service.getPackageNamesForUid(uid)?
        };
        // Keep the original non-null element decoder for both Binder paths.
        let mut parcel = binder::binder_impl::Parcel::new();
        parcel.write(&names)?;
        let bytes = parcel.marshal()?;
        binder::binder_impl::Parcel::unmarshal(&bytes)?.read().map_err(Status::from)
    }

    /// Original ApplicationPackageManager shared UID cache and ActivityThread recompute.
    pub fn package_names_for_uid(&self, uid: i32) -> binder::Result<Option<Vec<String>>> {
        native_package_framework_cache::cached_package_names_for_uid(uid)
    }
    /// Original uncached ApplicationPackageManager queries on its retained mPM Binder.
    pub fn attention_service_package_name(&self) -> binder::Result<Option<String>> {
        self.service.getAttentionServicePackageName()
    }

    pub fn system_captions_service_package_name(&self) -> binder::Result<Option<String>> {
        self.service.getSystemCaptionsServicePackageName()
    }

    /// ApplicationPackageManager's uncached single-component call, on its retained mPM Binder.
    pub fn set_component_enabled_setting(&self, package: &str, class: &str,
        new_state: i32, flags: i32, user: i32) -> binder::Result<()> {
        self.service.setComponentEnabledSetting(package, class, new_state, flags, user)
    }
    /// Original uncached application-state operations on this same retained mPM.
    pub fn application_enabled_setting(&self, package: &str, user: i32) -> binder::Result<i32> {
        self.service.getApplicationEnabledSetting(package, user)
    }
    pub fn set_application_enabled_setting(&self, package: &str, new_state: i32, flags: i32,
        user: i32, calling_package: Option<&str>) -> binder::Result<()> {
        self.service.setApplicationEnabledSetting(package, new_state, flags, user, calling_package)
    }

    /// AMS's original AppGlobals component-state read. This preserves the retained
    /// ActivityThread Package Binder and its error status; no result cache or effective-state
    /// approximation is involved. The Native endpoint is system/root-only.
    pub fn system_component_enabled_setting(
        &self, package_name: &str, class_name: &str, user_id: i32,
    ) -> binder::Result<i32> {
        self.service.getSystemComponentEnabledSetting(package_name, class_name, user_id)
    }

    /// The shared Signature(String) constructor, before any Context PackageManager lookup.
    pub fn parse_signature(text: &str) -> binder::Result<Vec<u8>> {
        native_package_framework_cache::parse_signature(text)
    }
    /// No result cache or name normalization: original mPM.hasSigningCertificate SHA-256 path.
    pub fn has_sha256_signing_certificate(&self, package: &str, certificate: &[u8]) -> binder::Result<bool> {
        self.service.hasSha256SigningCertificate(package, certificate)
    }
    /// Current ApplicationInfo projection from the original shared Framework cache. Null denotes
    /// NameNotFound; permission/transaction errors do not become absent packages.
    pub fn application_info_system_app(&self, package: &str, user: i32) -> binder::Result<Option<bool>> {
        self.application_info(package, 0x000c_0000, user).map(|info| info.map(|info| info.systemApp))
    }
    /// NetworkPolicy's `getApplicationInfoAsUser(MATCH_SYSTEM_ONLY)` preserves NameNotFound
    /// separately from the returned package's UID and original privileged-app bit.
    pub fn network_policy_system_application(&self, package: &str, user: i32)
        -> binder::Result<Option<(i32, bool)>> {
        self.application_info(package, 0x0010_0000, user)
            .map(|info| info.map(|info| (info.uid, info.privilegedApp)))
    }
    /// Original captured IPackageManager read, not ApplicationPackageManager's
    /// shared cache. ShortcutService retains this exact Binder across calls.
    pub fn application_info_original(&self, package: &str, flags: i64, user: i32) -> binder::Result<Option<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeApplicationInfo::NativeApplicationInfo>> {
        self.service.getApplicationInfo(package, flags, user)
    }
    /// Original PackageManager shared ApplicationInfo cache, keyed by name, flags and user.
    pub fn application_info(&self, package: &str, flags: i64, user: i32) -> binder::Result<Option<
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
            NativeApplicationInfo::NativeApplicationInfo>> {
        native_package_framework_cache::application_info(package, flags, user)
    }

    /// Original uncached IPackageManager splash theme query on the retained sPM Binder.
    /// Keeps nullable UTF-16 and the original status; ActivityRecord owns its Remote catch.
    pub fn splash_screen_theme(&self, package: &str, user: i32)
        -> binder::Result<Option<Vec<u16>>> {
        self.service.getSplashScreenTheme(package, user)
    }

    /// Uncached public IPackageManager query used by ActivityStartInterceptor. Package retains
    /// its Binder caller checks and the per-user restrictions authority.
    pub fn harmful_app_warning(&self, package: &str, user: i32)
        -> binder::Result<Option<String>> {
        self.service.getHarmfulAppWarning(package, user)
    }

    /// ApplicationPackageManager.getPackageInfo(flags=0), retaining the original shared
    /// PackageInfo cache. None is NameNotFound; producer exceptions remain the original status.
    pub fn framework_package_info(&self, package: &str, user: i32)
        -> binder::Result<Option<PackageInfo>> {
        native_package_framework_cache::package_info_facts(package, user, 0)
    }
    /// Original shared PackageInfo cache with MATCH_ANY_USER in the same query key.
    pub fn framework_package_info_match_any_user(&self, package: &str, user: i32)
        -> binder::Result<Option<PackageInfo>> {
        native_package_framework_cache::package_info_facts(package, user, 0x0040_0000)
    }
    /// Same ApplicationPackageManager cache with MATCH_APEX in its original query key.
    pub fn framework_package_info_match_apex(&self, package: &str, user: i32)
        -> binder::Result<Option<PackageInfo>> {
        native_package_framework_cache::package_info_facts(package, user, 0x4000_0000)
    }
    /// AMS's direct AppGlobals PackageInfo(flags=0) read, without a Framework result cache.
    /// The same retained ActivityThread Package Binder supplies identity and remote errors.
    pub fn package_version_info(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<PackageInfo>> {
        self.service.getPackageInfo(Some(package_name), 0, user_id)
    }
    /// Direct original IPackageManager query, for owners which do not use PackageManager's cache.
    pub fn package_info(&self, package_name: &str, flags: i64, user_id: i32)
        -> binder::Result<Option<PackageInfo>> {
        self.service.getPackageInfo(Some(package_name), flags, user_id)
    }
    /// Same raw IPackageManager query with the original nullable package input.
    pub fn package_info_nullable(&self, package_name: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Option<PackageInfo>> {
        self.service.getPackageInfo(package_name, flags, user_id)
    }
    /// Original name projection; ApplicationPackageManager owns Remote-only rethrow.
    pub fn canonical_package_names(&self, names: &[String]) -> binder::Result<Vec<String>> {
        self.service.getCanonicalPackageNames(names)
    }

    /// Fixed system-user UPDATE_DEVICE_STATS trustlist input consumed once at BCS systemReady.
    pub fn binder_calls_stats_trusted_packages(
        &self,
    ) -> binder::Result<Vec<BinderCallsStatsPackage>> {
        self.service.getBinderCallsStatsTrustedPackages()
    }

    /// Exact fixed-flag PackageInfo batch consumed by StatsCompanion's UID-map pipe.
    pub fn statsd_uid_map_packages(
        &self,
        user_ids: &[i32],
    ) -> binder::Result<Vec<StatsdPackageInfo>> {
        self.service.getStatsdUidMapPackages(user_ids)
    }

    /// Exact fixed-flag PackageInfo query for one Package broadcast UID.
    pub fn statsd_package_info(
        &self,
        package_name: &str,
        uid: i32,
    ) -> binder::Result<Option<StatsdPackageInfo>> {
        self.service.getStatsdPackageInfo(package_name, uid)
    }

    /// Original ApplicationInfo(flags=0) projection for system service registration.
    pub fn system_service_application_info(&self, package: &[u16], user: i32)
        -> binder::Result<Option<native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::NativeServiceApplicationInfo::NativeServiceApplicationInfo>> {
        self.service.getSystemServiceApplicationInfo(package, user)
    }
    /// Original PMS controller-name lookup, preserving Binder caller identity and failures.
    pub fn permission_controller_package_name(&self) -> binder::Result<String> {
        self.service.getPermissionControllerPackageName().map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }
    /// Policy Provider metadata through this Context's mPM, not an AMS acquisition or launch.
    pub fn default_permission_provider_package(&self, authority: &str, user_id: i32)
        -> binder::Result<Option<String>> {
        self.service.getDefaultPermissionProviderPackage(authority, user_id)
    }

    /// Original live ApplicationPackageManager queries, never AMS provider acquisition.
    pub fn resolve_content_provider(&self, authority: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Option<ProviderComponent>> {
        self.service.resolveAppContentProvider(authority, flags, user_id)
    }

    pub fn provider_info(&self, package: &str, class_name: &str, flags: i64, user_id: i32)
        -> binder::Result<Option<ProviderComponent>> {
        self.service.getAppProviderInfo(package, class_name, flags, user_id)
    }

    /// Original ordered ProviderInfo query through this same retained Package Binder.
    /// Process/user/permission/visibility selection remains exclusively Package-owned.
    pub fn query_content_providers(&self, process_name: Option<&str>, uid: i32, flags: i64)
        -> binder::Result<Vec<ProviderComponent>> {
        self.query_content_providers_with_metadata(process_name, uid, flags, None)
    }

    /// Original metadata-key overload; selection reads manifest metadata before flags
    /// clear the returned ProviderInfo.metaData, in the same Package Computer.
    pub fn query_content_providers_with_metadata(&self, process_name: Option<&str>, uid: i32,
        flags: i64, metadata_key: Option<&str>) -> binder::Result<Vec<ProviderComponent>> {
        self.service.queryAppContentProviders(process_name, uid, flags, metadata_key)
    }

    pub fn component_enabled_setting(&self, package: &str, class_name: &str, user_id: i32)
        -> binder::Result<i32> {
        self.service.getAppComponentEnabledSetting(package, class_name, user_id)
    }

    /// Policy Activity resolution through this Context's mPM; no launch or result cache.
    pub fn default_permission_activity_component(&self, action: &str, categories: &[String],
        data_uri: Option<&str>, mime_type: Option<&str>, package_name: Option<&str>, user_id: i32)
        -> binder::Result<Option<String>> {
        self.service.resolveDefaultPermissionActivity(action, categories, data_uri, mime_type,
            package_name, user_id)
    }

    /// Original policy service inputs through this Context's mPM, with no query-result cache.
    pub fn default_permission_service_packages(&self, action: &str, default_category: bool,
        user_id: i32) -> binder::Result<Vec<String>> {
        self.service.getDefaultPermissionServicePackages(action, default_category, user_id)
    }

    /// Uncached system service-management candidate query through this retained Package Binder.
    pub fn system_service_components(&self, action: &str, package: Option<&[u16]>, user: i32)
        -> binder::Result<Vec<ServiceComponent>> {
        self.service.querySystemServiceComponents(action, package, user)
    }

    /// ManagedServices.queryPackageForServices' same retained PackageManager query, preserving
    /// its caller-supplied direct-boot flags instead of substituting live unlock state.
    pub fn system_service_components_with_extra_flags(&self, action: &str,
        package: Option<&[u16]>, user: i32, extra_flags: i32)
        -> binder::Result<Vec<ServiceComponent>> {
        self.service.querySystemServiceComponentsWithExtraFlags(
            action, package, user, extra_flags)
    }

    /// RegisteredServicesCache's fixed query, retaining this Context's Package Binder.
    /// Metadata XML is loaded from each returned ApplicationInfo snapshot by the caller.
    pub fn query_sync_adapter_services(&self, user: i32, allow_instant: bool)
        -> binder::Result<Vec<SyncAdapterService>> {
        self.service.querySyncAdapterServices(user, allow_instant)
    }

    /// Fixed flags=0 query through this retained Framework Package Binder at the APP identity.
    pub fn network_stack_services(&self, context_user: i32)
        -> binder::Result<Vec<NetworkStackServiceCandidate>> {
        self.service.queryNetworkStackServices(context_user)
    }

    /// AppOpsPolicy's one package-constrained system-user service resolution, with its own
    /// original flags and first-result semantics; not the generic management candidate query.
    pub fn resolve_appops_activity_recognizer_service(&self, package: &str)
        -> binder::Result<Option<AppOpsActivityRecognizerService>> {
        self.service.resolveAppOpsActivityRecognizerService(package)
    }

    /// Explicit original management ServiceInfo flags, not an implicit resolver request.
    pub fn app_binding_service_components(&self, action: &str, package: &[u16], user: i32)
        -> binder::Result<Vec<ServiceComponent>> {
        self.service.queryAppBindingServiceComponents(action, package, user)
    }

    /// Explicit original management ServiceInfo flags, not an implicit resolver request.
    pub fn system_service_component(&self, package: &[u16], class_name: &[u16], user: i32)
        -> binder::Result<Option<ServiceComponent>> {
        self.service.getSystemServiceComponent(package, class_name, user)
    }

    pub fn has_system_feature(&self, name: Option<&str>, version: i32) -> binder::Result<bool> {
        native_package_framework_cache::has_system_feature(name, version)
    }

    /// NotificationManagerService's retained raw IPackageManager field. This call is not
    /// ApplicationPackageManager.hasSystemFeature and must bypass its property-invalidated cache
    /// so the caller catches only the original synchronous RemoteException at this point.
    pub fn has_system_feature_remote(&self, name: Option<&str>, version: i32)
        -> binder::Result<bool> {
        self.service.hasSystemFeature(name, version)
    }

    /// NotificationManagerService's raw AppGlobals IPackageManager.checkPermission call.
    /// Preserve the explicit user and Binder failure for its one RemoteException catch;
    /// ApplicationPackageManager's current-user wrapper is a different call path.
    pub fn check_permission_remote(&self, permission: &str, package: &str, user: i32)
        -> binder::Result<i32> {
        self.service.checkPermission(Some(permission), Some(package), user)
    }

    /// Deprecated IPackageManagerBase call used by ATMS's system-ready error-dialog check.
    pub fn has_system_uid_errors(&self) -> binder::Result<bool> {
        self.service.r#hasSystemUidErrors()
    }

    /// getInstalledPackagesAsUser uses this ApplicationPackageManager's mPM, not the shared
    /// getPackageInfo cache. The policy itself explicitly requests USER_SYSTEM.
    pub fn default_permission_packages(&self) -> binder::Result<Vec<DefaultPermissionPackage>> {
        self.service.getDefaultPermissionPackages()
    }

    /// Cached GET_PERMISSIONS projection. None is the Framework NameNotFound outcome; an
    /// existing PackageInfo with a null permissions array remains distinct. Errors never become
    /// NameNotFound or cached empty declarations. Recompute uses ActivityThread, not self.mPM.
    pub fn get_declared_permissions(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<PackageDeclaredPermissions>>
    {
        native_package_framework_cache::declared_permissions(package_name, user_id)
    }

    /// Direct IPackageManager.getPackageInfo(GET_PERMISSIONS) projection for server callers.
    /// Unlike ApplicationPackageManager this uses the retained Binder and no Framework cache.
    pub fn package_permissions_uncached(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<PackageDeclaredPermissions>> {
        self.service.getDeclaredPermissions(package_name, user_id)
    }

    pub fn default_permission_package(&self, package_name: &str)
        -> binder::Result<Option<DefaultPermissionPackage>> {
        native_package_framework_cache::default_permission_package(package_name)
    }

    /// ContextImpl.getPackageManager returns null when ActivityThread has no service. A created
    /// ApplicationPackageManager retains that exact reference rather than resolving each query.
    pub fn connect() -> binder::Result<Option<Self>> {
        let Some(service) = native_activity_thread_package_manager::get_package_manager()
            else { return Ok(None); };
        native_package_uid_abi::from_original_binder(service).map(|service| Some(Self { service })).map_err(Status::from)
    }

    /// Wraps the exact original package Binder obtained at the caller's own
    /// ServiceManager lookup point, without using ActivityThread's cached field.
    pub fn from_original_binder(service: binder::SpIBinder) -> binder::Result<Self> {
        native_package_uid_abi::from_original_binder(service)
            .map(|service| Self { service }).map_err(binder::Status::from)
    }

    /// Wraps an exact endpoint for an owner/consumer composition test.
    pub fn new(service: Strong<dyn INativePackageManager>) -> Self {
        Self { service }
    }

    pub fn get_package_identity(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<PackageIdentity>> {
        let identity = self.service.r#getPackageIdentity(package_name)?;
        identity
            .map(|identity| identity_from_aidl(identity, Some(package_name), None))
            .transpose()
    }

    pub fn get_packages_for_uid(&self, uid: u32) -> binder::Result<Vec<PackageIdentity>> {
        let signed_uid = i32::try_from(uid)
            .map_err(|_| illegal_argument("uid exceeds Android's signed UID range"))?;
        self.service
            .r#getPackagesForUid(signed_uid)?
            .into_iter()
            .map(|identity| identity_from_aidl(identity, None, Some(uid)))
            .collect()
    }

}

fn identity_from_aidl(
    identity: AidlPackageIdentity,
    expected_package: Option<&str>,
    expected_uid: Option<u32>,
) -> binder::Result<PackageIdentity> {
    if identity.r#packageName.is_empty() || identity.r#codePath.is_empty() {
        return Err(illegal_state(
            "Package returned an identity with an empty package name or code path",
        ));
    }
    if expected_package.map_or(false, |expected| expected != identity.r#packageName) {
        return Err(illegal_state(
            "Package returned an identity for a different package",
        ));
    }
    let uid = u32::try_from(identity.r#uid)
        .map_err(|_| illegal_state("Package returned a negative UID"))?;
    if expected_uid.map_or(false, |expected| expected != uid) {
        return Err(illegal_state(
            "Package returned an identity owned by a different UID",
        ));
    }
    Ok(PackageIdentity {
        package_name: identity.r#packageName,
        uid,
        version_code: identity.r#versionCode,
        target_sdk_version: identity.r#targetSdkVersion,
        code_path: identity.r#codePath,
        shared_uid: identity.r#sharedUid,
        system_package: identity.r#systemPackage,
        updated_system_package: identity.r#updatedSystemPackage,
        debuggable: identity.r#debuggable,
        profileable: identity.r#profileable,
        profileable_from_shell: identity.r#profileableFromShell,
        installed: identity.r#installed,
        instant_app: identity.r#instantApp,
        suspended: identity.r#suspended,
        virtual_preload: identity.r#virtualPreload,
        first_install_time_millis: identity.r#firstInstallTimeMillis,
    })
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
