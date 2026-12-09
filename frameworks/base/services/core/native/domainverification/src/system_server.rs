// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production composition for Android 14's DomainVerification owner.
//!
//! The service is constructed before its Binder is registered, exactly like
//! `DomainVerificationService.onStart()`.  The system-server host owns registration and reports
//! that edge explicitly; this owner never probes ServiceManager to infer it. Package owns the
//! serialized handler and package facts, Permission owns permission checks, User owns user
//! existence, Settings owns the timeout, D06 owns temporary allowlisting, D03 owns broadcast
//! delivery, and ActivityManager owns shell-user translation.

use super::DomainVerificationError;
use super::binder_service::{DomainVerificationLifecycle, NativeDomainVerificationService};
use super::persistence::NativeDomainVerificationSettingsParticipant;
use super::runtime::{
    DomainVerificationEffects, DomainVerificationPackageLifecycleEvent,
    DomainVerificationPackageInstallOperation, DomainVerificationPackageInstallTransaction,
    DomainVerificationPackageProjection, DomainVerificationPackageRemovalTransaction,
    DomainVerificationRuntime, DomainVerificationScheduler, DomainVerificationTemporaryAllowlist,
    DomainVerificationVerifierSnapshot, VerificationBroadcast,
};
use binder::Strong;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::INativeDomainVerificationManager::INativeDomainVerificationManager;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainCandidate::NativeDomainCandidate;
use std::sync::Arc;

/// Package-owned facts and effects required by DomainVerification.
///
/// This is deliberately limited to the facts read through `DomainVerificationConnection` and the
/// existing Package verification configuration.  It must query the live Package/AppsFilter
/// authority; it must not cache or copy Package state in this owner.
pub trait DomainVerificationPackageEffects: Send + Sync {
    /// Mirrors `DomainVerificationProxy.isCallerVerifier` for the effective Package-selected
    /// V1/V2 verifier.
    fn is_approved_verifier(&self, calling_uid: i32) -> Result<bool, String>;
    /// Mirrors `Computer.filterAppAccess(..., filterUninstalled = true)`.
    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        user_id: i32,
    ) -> Result<bool, String>;
    /// Returns the effective exact V1/V2 receiver components after Package has applied
    /// `DomainVerificationProxy.makeProxy`'s same-package rule.
    fn verifier_snapshot(&self) -> Result<DomainVerificationVerifierSnapshot, String>;
    /// Emits an owner diagnostic through Package's real system-server logging path.
    fn diagnostic(&self, message: &str);
}

/// Package-owned fresh projection used whenever DomainVerification evaluates a package. Lifecycle
/// events execute it on the serialized PackageManager handler; Binder, resolver, backup, and
/// shell operations take an equally short-lived snapshot before they acquire Domain state. The
/// implementation must not retain a second snapshot in Domain or read Package while Domain holds
/// its state lock.
pub trait DomainVerificationPackageFactsEffects: Send + Sync {
    fn package_projection(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageProjection, String>;
}

/// SystemConfig owns linked-system-app membership. DomainVerification receives no copied set.
pub trait DomainVerificationSystemConfigEffects: Send + Sync {
    fn is_linked_system_app(&self, package_name: &str) -> Result<bool, String>;
}

/// PlatformCompat owns the per-package RESTRICT_DOMAINS and SETTINGS_API_V2 results.
pub trait DomainVerificationPlatformCompatEffects: Send + Sync {
    fn is_change_enabled(&self, package_name: &str, change_id: i64) -> Result<bool, String>;

    /// Mirrors API-34 `DomainVerificationUtils.isChangeEnabled()` during install, which evaluates
    /// a mock `ApplicationInfo` built from the incoming parsed package name and target SDK. The
    /// implementation must not query Package's old live generation.
    fn is_change_enabled_for_parsed_package(
        &self,
        package_name: &str,
        target_sdk_version: i32,
        change_id: i64,
    ) -> Result<bool, String>;
}

/// Settings.Global owns the verifier timeout. An unavailable source fails broadcast dispatch
/// closed instead of becoming an owner-local timeout default.
pub trait DomainVerificationSettingsEffects: Send + Sync {
    fn verification_broadcast_timeout_millis(&self) -> Result<i64, String>;
}

/// Permission-owned caller permission check.
///
/// The supplied implementation must evaluate the original Binder UID/PID against the restored
/// Permission authority.  DomainVerification does not retain a permission snapshot.
pub trait DomainVerificationPermissionEffects: Send + Sync {
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String>;
}

/// User-owned lookup used by DomainVerification's cross-user enforcement and shell commands.
pub trait DomainVerificationUserEffects: Send + Sync {
    fn user_exists(&self, user_id: i32) -> Result<bool, String>;
    /// Returns the current User authority ordering, not a DomainVerification-owned cache.
    fn all_user_ids(&self) -> Result<Vec<i32>, String>;
}

/// D06 owns DeviceIdle temporary allowlisting. DomainVerification supplies exact V1/V2 reason,
/// caller UID, user, package, duration, `sync = true`, and tag but does not create an allowlist
/// substitute.
pub trait DomainVerificationDeviceIdleEffects: Send + Sync {
    fn add_temporary_allowlist(
        &self,
        request: DomainVerificationTemporaryAllowlist,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

/// D03 owns broadcast delivery. It receives a fully opaque Domain request envelope and must not
/// resolve the verifier, inspect Domain state, or create extras of its own. `Err` means D03 did
/// not accept the request; Domain then invalidates the corresponding V1 callback token.
pub trait DomainVerificationBroadcastEffects: Send + Sync {
    fn send_verification_broadcast(&self, request: VerificationBroadcast) -> Result<(), String>;
}

/// ActivityManager-owned effects used after DomainVerification has cleared Binder identity on the
/// injected Package handler.
pub trait DomainVerificationActivityManagerEffects: Send + Sync {
    /// Mirrors `ActivityManager.handleIncomingUser` for DomainVerification shell commands.
    fn translate_shell_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, String>;
}

/// All mandatory real dependencies for the one production DomainVerification authority.
///
/// `package_scheduler` is the existing serialized PackageManager handler used for verifier work.
/// Package receives the returned settings participant after this service is published, matching
/// AOSP's `DomainVerificationService.onStart()` before Package `Settings` parsing. Package then
/// owns its same-`packages.xml` attachment, persistence scheduling, and transactionality. This
/// composition never creates a thread, Looper, executor, alternate write queue, or standalone
/// settings file.
pub struct NativeDomainVerificationSystemServerDependencies {
    pub package_scheduler: Arc<dyn DomainVerificationScheduler>,
    pub package_effects: Arc<dyn DomainVerificationPackageEffects>,
    pub package_facts_effects: Arc<dyn DomainVerificationPackageFactsEffects>,
    pub system_config_effects: Arc<dyn DomainVerificationSystemConfigEffects>,
    pub platform_compat_effects: Arc<dyn DomainVerificationPlatformCompatEffects>,
    pub permission_effects: Arc<dyn DomainVerificationPermissionEffects>,
    pub user_effects: Arc<dyn DomainVerificationUserEffects>,
    pub settings_effects: Arc<dyn DomainVerificationSettingsEffects>,
    pub device_idle_effects: Arc<dyn DomainVerificationDeviceIdleEffects>,
    pub broadcast_effects: Arc<dyn DomainVerificationBroadcastEffects>,
    pub activity_manager_effects: Arc<dyn DomainVerificationActivityManagerEffects>,
}

/// The local Package lifecycle edge into the same DomainVerification authority.
///
/// It holds no Package state. Boot scan and non-settings lifecycle edges use fresh live Package
/// projections. Runtime install/update/removal instead use synchronous settings transactions so
/// Domain's sibling fragments share Package's one durable commit.
#[derive(Clone)]
pub struct NativeDomainVerificationPackageAdapter {
    runtime: Arc<DomainVerificationRuntime>,
    lifecycle: Arc<DomainVerificationLifecycle>,
}

impl NativeDomainVerificationPackageAdapter {
    /// Confirms that Package's in-process install participant can reach the one published Domain
    /// authority without allocating an ID or mutating Domain state.
    pub fn ensure_package_install_ready(&self) -> Result<(), String> {
        self.require_published()
    }

    /// Allocates `DomainVerificationManagerInternal.generateNewId()` for Package to persist
    /// before it makes a new package visible. This is the only production domain-set UUID edge;
    /// Package must not substitute its own UUID generator.
    pub fn generate_new_id(&self) -> Result<String, String> {
        self.require_published()?;
        Ok(self.runtime.generate_id())
    }

    /// Descriptive alias for adapters that name the value rather than the AOSP internal method.
    /// Both names call the same one DomainVerification UUID authority.
    pub fn generate_domain_set_id(&self) -> Result<String, String> {
        self.generate_new_id()
    }

    /// Queues a non-settings Package lifecycle event after Package has made its generation live.
    /// Runtime add/update/removal variants remain solely to reject stale Integration adapters
    /// before queue acceptance. Recovered boot scan uses the synchronous continuation below.
    pub fn post_package_lifecycle_event(
        &self,
        event: DomainVerificationPackageLifecycleEvent,
    ) -> Result<(), String> {
        self.require_published()?;
        self.runtime.post_package_lifecycle(event)
    }

    /// PMS's real recovered-scan addPackage/setProxy continuation, invoked by the existing
    /// Package Handler synchronous executor after prior boot cleanup. No no-op barrier, separate
    /// queue or fixed startup timeout stands between the caller and these actual operations.
    pub fn complete_boot_inventory(&self, package_names: Vec<String>) -> Result<(), String> {
        self.require_published()?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        for package_name in package_names {
            self.runtime.package_added_from_live_projection(&package_name)
                .map_err(|error| format!("DomainVerification recovered scan {package_name:?} failed: {error}"))?;
        }
        self.runtime.verifier_changed()?;
        self.lifecycle.verifier_changed()?;
        // Only successful real work may release the later activity-manager boot transition.
        self.lifecycle.boot_package_inventory_complete()
    }

    /// Original synchronous clearPackage used while PMS removes an invalid old system
    /// package during boot. It clears the same live Domain authority before the caller's
    /// next Settings mutation, without publication, inventory, or durable-commit gates.
    /// Legacy user state and verifier requests are untouched; the existing Package write
    /// request follows outside the Domain lock and does not roll back a clear on failure.
    pub fn clear_package_for_boot_removal(&self, package_name: &str) -> Result<(), String> {
        self.runtime.clear_package_for_boot_removal(package_name)
    }

    /// Prepares DomainVerification's post-delete sibling fragments for Package's same
    /// `packages.xml` transaction without changing the live authority.
    ///
    /// API-34 calls `DomainVerificationManagerInternal.clearPackage()` while holding the PMS
    /// monitor, before `Settings.removePackageLPw()`, and then serializes both participants in
    /// one outer settings write. Package must call this from that serialized removal transaction,
    /// use the returned fragments for the immediate commit, then pass the token to
    /// [`Self::acknowledge_package_removal_settings_transaction`] before releasing its mutation
    /// lock. If the Package commit fails, it drops the token and both live participants remain.
    /// `PackageRemoved` is rejected by the asynchronous lifecycle method because FIFO acceptance
    /// cannot close the intervening crash window.
    pub fn prepare_package_removal_settings_transaction(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageRemovalTransaction, String> {
        self.require_published()?;
        self.runtime
            .prepare_package_removal_settings_transaction(package_name)
    }

    /// Acknowledges that Package durably committed the prepared fragments and synchronously
    /// applies the matching live Domain clear. Consuming the opaque token prevents an accidental
    /// acknowledgement of a transaction whose post-delete fragment was never prepared.
    pub fn acknowledge_package_removal_settings_transaction(
        &self,
        transaction: DomainVerificationPackageRemovalTransaction,
    ) -> Result<(), String> {
        self.require_published()?;
        self.runtime
            .acknowledge_package_removal_settings_transaction(transaction)
    }

    /// Prepares DomainVerification's post-install sibling fragments without publishing live
    /// state. Package supplies the complete atomic install batch after signing/version/domain-ID
    /// reconciliation, writes the returned fragments in its immediate outer `packages.xml`
    /// commit, and drops the token if any participant or durable write fails.
    pub fn prepare_package_install_settings_transaction(
        &self,
        operations: Vec<DomainVerificationPackageInstallOperation>,
    ) -> Result<DomainVerificationPackageInstallTransaction, DomainVerificationError> {
        self.require_published()?;
        self.runtime
            .prepare_package_install_settings_transaction(operations)
    }

    /// Acknowledges a successful Package outer install commit. This is the only install/update
    /// edge that publishes live Domain state, schedules the coalesced Package settings write, and
    /// releases verification broadcasts/V1 token invalidation.
    pub fn acknowledge_package_install_settings_transaction(
        &self,
        transaction: DomainVerificationPackageInstallTransaction,
    ) -> Result<(), DomainVerificationError> {
        self.require_published()?;
        self.runtime
            .acknowledge_package_install_settings_transaction(transaction)
    }

    /// Package's backup path.  The runtime retains the AOSP settings XML shape and scopes all
    /// user state to `user_id` before serializing.
    pub fn backup_state(&self, user_id: i32) -> Result<Vec<u8>, String> {
        self.require_published()?;
        self.runtime.backup(user_id)
    }

    /// Package's restore path.  The runtime validates the XML before merging and schedules the
    /// resulting authoritative write through the injected Package handler.
    pub fn restore_state(&self, state: &[u8], user_id: i32) -> Result<(), DomainVerificationError> {
        self.require_published()?;
        self.runtime.restore(state, user_id)
    }

    /// Narrow resolver input used by Package's intent-resolution owner.
    pub fn approval_level_for_domain(
        &self,
        package_name: &str,
        host: &str,
        user_id: i32,
        include_negative: bool,
    ) -> Result<i32, DomainVerificationError> {
        self.require_published()?;
        self.runtime
            .approval_level(package_name, host, user_id, include_negative)
    }

    /// Narrow resolver input used by Package's intent-resolution owner.
    pub fn filter_to_approved_candidates(
        &self,
        host: &str,
        candidates: &[NativeDomainCandidate],
        user_id: i32,
    ) -> Result<Vec<NativeDomainCandidate>, DomainVerificationError> {
        self.require_published()?;
        self.runtime.filter_candidates(host, candidates, user_id)
    }

    fn require_published(&self) -> Result<(), String> {
        self.lifecycle.require_published()
    }
}

/// Package Settings' narrow legacy `IntentFilterVerificationInfo` parser callback. Package owns
/// locating the old per-package tag in `packages.xml`; DomainVerification owns the resulting
/// migration status and merges it before the name-only boot inventory reaches the owner queue.
#[derive(Clone)]
pub struct NativeDomainVerificationLegacyAdapter {
    runtime: Arc<DomainVerificationRuntime>,
    lifecycle: Arc<DomainVerificationLifecycle>,
}

impl NativeDomainVerificationLegacyAdapter {
    pub fn on_legacy_verification_status(
        &self,
        package_name: String,
        status: i32,
    ) -> Result<(), String> {
        self.lifecycle.require_published()?;
        self.runtime
            .record_legacy_verification_status(package_name, status)
    }
}

/// The local User lifecycle edge into the same DomainVerification authority.
#[derive(Clone)]
pub struct NativeDomainVerificationUserAdapter {
    runtime: Arc<DomainVerificationRuntime>,
    lifecycle: Arc<DomainVerificationLifecycle>,
}

impl NativeDomainVerificationUserAdapter {
    /// Mirrors only PackageManagerService's `onNewUserCreated` branch that clears inherited
    /// DomainVerification state.  A generic User record creation is not equivalent.
    pub fn on_new_user_created(&self, user_id: i32) -> Result<(), String> {
        self.require_published()?;
        self.runtime.user_created(user_id)
    }

    /// Mirrors User removal before the User owner deletes its persistent state.
    pub fn on_user_removed(&self, user_id: i32) -> Result<(), String> {
        self.require_published()?;
        self.runtime.user_removed(user_id)
    }

    fn require_published(&self) -> Result<(), String> {
        self.lifecycle.require_published()
    }
}

/// The ActivityManager/SystemService lifecycle edge into DomainVerification.
#[derive(Clone)]
pub struct NativeDomainVerificationActivityManagerAdapter {
    runtime: Arc<DomainVerificationRuntime>,
    lifecycle: Arc<DomainVerificationLifecycle>,
}

impl NativeDomainVerificationActivityManagerAdapter {
    /// Delivers Android's SystemService boot phases.  The AOSP activity-manager-ready and boot-
    /// completed actions are explicitly ordered after Binder publication and full Package boot
    /// inventory reconciliation.
    pub fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.lifecycle.begin_boot_phase(phase)?;
        self.runtime.boot_phase(phase);
        Ok(())
    }

    /// Mirrors `DomainVerificationService.onUserUnlocked`.  Reverification intentionally occurs
    /// for every unlock notification, after ActivityManager readiness, because V1 agents need not
    /// be direct-boot aware.
    pub fn on_user_unlocked(&self, user_id: i32) -> Result<(), String> {
        self.lifecycle.user_unlocked()?;
        self.runtime.user_unlocked(user_id);
        Ok(())
    }
}

struct ProductionDomainVerificationEffects {
    package: Arc<dyn DomainVerificationPackageEffects>,
    package_facts: Arc<dyn DomainVerificationPackageFactsEffects>,
    system_config: Arc<dyn DomainVerificationSystemConfigEffects>,
    platform_compat: Arc<dyn DomainVerificationPlatformCompatEffects>,
    permission: Arc<dyn DomainVerificationPermissionEffects>,
    user: Arc<dyn DomainVerificationUserEffects>,
    settings: Arc<dyn DomainVerificationSettingsEffects>,
    device_idle: Arc<dyn DomainVerificationDeviceIdleEffects>,
    broadcast: Arc<dyn DomainVerificationBroadcastEffects>,
    activity_manager: Arc<dyn DomainVerificationActivityManagerEffects>,
}

impl DomainVerificationEffects for ProductionDomainVerificationEffects {
    fn package_projection(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageProjection, String> {
        self.package_facts.package_projection(package_name)
    }

    fn is_linked_system_app(&self, package_name: &str) -> Result<bool, String> {
        self.system_config.is_linked_system_app(package_name)
    }

    fn is_compat_change_enabled(&self, package_name: &str, change_id: i64) -> Result<bool, String> {
        self.platform_compat
            .is_change_enabled(package_name, change_id)
    }

    fn is_compat_change_enabled_for_parsed_package(
        &self,
        package_name: &str,
        target_sdk_version: i32,
        change_id: i64,
    ) -> Result<bool, String> {
        self.platform_compat.is_change_enabled_for_parsed_package(
            package_name,
            target_sdk_version,
            change_id,
        )
    }

    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.permission.has_permission(uid, pid, permission)
    }

    fn is_approved_verifier(&self, uid: i32) -> Result<bool, String> {
        self.package.is_approved_verifier(uid)
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        uid: i32,
        user_id: i32,
    ) -> Result<bool, String> {
        self.package.filter_app_access(package_name, uid, user_id)
    }

    fn user_exists(&self, user_id: i32) -> Result<bool, String> {
        self.user.user_exists(user_id)
    }

    fn all_user_ids(&self) -> Result<Vec<i32>, String> {
        self.user.all_user_ids()
    }

    fn verifier_snapshot(&self) -> Result<DomainVerificationVerifierSnapshot, String> {
        self.package.verifier_snapshot()
    }

    fn verification_broadcast_timeout_millis(&self) -> Result<i64, String> {
        self.settings.verification_broadcast_timeout_millis()
    }

    fn add_temporary_allowlist(
        &self,
        request: DomainVerificationTemporaryAllowlist,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.device_idle.add_temporary_allowlist(request)
    }

    fn send_verification_broadcast(&self, request: VerificationBroadcast) -> Result<(), String> {
        self.broadcast.send_verification_broadcast(request)
    }

    fn translate_shell_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, String> {
        self.activity_manager.translate_shell_user(
            calling_uid,
            calling_pid,
            requested_user_id,
            allow_all,
            operation,
        )
    }

    fn diagnostic(&self, message: &str) {
        self.package.diagnostic(message);
    }
}

/// Complete DomainVerification owner constructed before Binder registration.
///
/// The host must register [`Self::binder`] under
/// [`crate::DOMAIN_VERIFICATION_SERVICE_NAME`] and call [`Self::mark_published`] immediately
/// after registration succeeds.  No ServiceManager lookup occurs here, so a failed or omitted
/// host publication cannot be mistaken for a ready service.
#[must_use = "the host must publish the Binder and drive DomainVerification lifecycle edges"]
pub struct UnpublishedNativeDomainVerificationService {
    binder: Strong<dyn INativeDomainVerificationManager>,
    settings: NativeDomainVerificationSettingsParticipant,
    package: NativeDomainVerificationPackageAdapter,
    legacy: NativeDomainVerificationLegacyAdapter,
    user: NativeDomainVerificationUserAdapter,
    activity_manager: NativeDomainVerificationActivityManagerAdapter,
    lifecycle: Arc<DomainVerificationLifecycle>,
}

impl UnpublishedNativeDomainVerificationService {
    /// Binder to register exactly once as `domain_verification`.
    pub fn binder(&self) -> Strong<dyn INativeDomainVerificationManager> {
        self.binder.clone()
    }

    /// Process-local Package `Settings` participant. The host registers the Binder first, then
    /// supplies this to Package construction so `packages.xml` can be replayed in AOSP order.
    pub fn settings_participant(&self) -> NativeDomainVerificationSettingsParticipant {
        self.settings.clone()
    }

    /// Package's local lifecycle and resolver adapter over the same authority.
    pub fn package_adapter(&self) -> NativeDomainVerificationPackageAdapter {
        self.package.clone()
    }

    /// Package Settings' one narrow parser callback for old per-package legacy verification
    /// status. It carries no Package registry or persistence writer.
    pub fn legacy_adapter(&self) -> NativeDomainVerificationLegacyAdapter {
        self.legacy.clone()
    }

    /// User's local lifecycle adapter over the same authority.
    pub fn user_adapter(&self) -> NativeDomainVerificationUserAdapter {
        self.user.clone()
    }

    /// ActivityManager/SystemService lifecycle adapter over the same authority.
    pub fn activity_manager_adapter(&self) -> NativeDomainVerificationActivityManagerAdapter {
        self.activity_manager.clone()
    }

    /// Records successful Binder registration.  This must be called immediately after the host's
    /// one registration attempt; it is intentionally not inferred through a ServiceManager check.
    /// If registration fails, leave this uncalled: the Binder and every local adapter remain
    /// gated, so the host may retry registration without a partly published authority.
    pub fn mark_published(&self) -> Result<(), String> {
        self.lifecycle.mark_published()
    }
}

/// Constructs the only production DomainVerification owner set.
///
/// This creates the AOSP `onStart()` empty authority before Package `Settings` is parsed. The
/// host registers the returned Binder first, then passes
/// [`UnpublishedNativeDomainVerificationService::settings_participant`] into Package
/// construction. Until Package replays settings and attaches its write request,
/// state-changing calls fail closed and diagnose rather than constructing a second persistence
/// authority. The composition neither creates an execution context nor looks up any service by
/// name.
pub fn compose_native_domain_verification(
    dependencies: NativeDomainVerificationSystemServerDependencies,
) -> Result<UnpublishedNativeDomainVerificationService, native_framework::native_handler_runtime::CallbackFailure> {
    let NativeDomainVerificationSystemServerDependencies {
        package_scheduler,
        package_effects,
        package_facts_effects,
        system_config_effects,
        platform_compat_effects,
        permission_effects,
        user_effects,
        settings_effects,
        device_idle_effects,
        broadcast_effects,
        activity_manager_effects,
    } = dependencies;

    let effects: Arc<dyn DomainVerificationEffects> =
        Arc::new(ProductionDomainVerificationEffects {
            package: package_effects,
            package_facts: package_facts_effects,
            system_config: system_config_effects,
            platform_compat: platform_compat_effects,
            permission: permission_effects,
            user: user_effects,
            settings: settings_effects,
            device_idle: device_idle_effects,
            broadcast: broadcast_effects,
            activity_manager: activity_manager_effects,
        });
    let runtime = DomainVerificationRuntime::new_unattached(package_scheduler, effects.clone())?;
    let settings_participant = NativeDomainVerificationSettingsParticipant::new(runtime.clone());
    let lifecycle = Arc::new(DomainVerificationLifecycle::default());
    let binder =
        NativeDomainVerificationService::from_runtime(runtime.clone(), effects, lifecycle.clone())
            .into_binder();

    Ok(UnpublishedNativeDomainVerificationService {
        binder,
        settings: settings_participant,
        package: NativeDomainVerificationPackageAdapter {
            runtime: runtime.clone(),
            lifecycle: lifecycle.clone(),
        },
        legacy: NativeDomainVerificationLegacyAdapter {
            runtime: runtime.clone(),
            lifecycle: lifecycle.clone(),
        },
        user: NativeDomainVerificationUserAdapter {
            runtime: runtime.clone(),
            lifecycle: lifecycle.clone(),
        },
        activity_manager: NativeDomainVerificationActivityManagerAdapter {
            runtime,
            lifecycle: lifecycle.clone(),
        },
        lifecycle,
    })
}
