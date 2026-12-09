// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed Binder boundary and Android 14 DomainVerification permission semantics.

use super::DomainVerificationError;
use super::runtime::{
    DomainVerificationEffects, DomainVerificationRuntime, DUMP, DOMAIN_VERIFICATION_AGENT,
    INTERACT_ACROSS_USERS, INTERACT_ACROSS_USERS_FULL, INTENT_FILTER_VERIFICATION_AGENT,
    PHASE_ACTIVITY_MANAGER_READY, PHASE_BOOT_COMPLETED, QUERY_ALL_PACKAGES,
    SET_PREFERRED_APPLICATIONS, UPDATE_DOMAIN_VERIFICATION_USER_SELECTION,
};
use super::state::ERROR_DOMAIN_SET_ID_INVALID;
use super::DOMAIN_VERIFICATION_SERVICE_NAME;
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_framework::native_binder_process::BinderTransactionContext;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::INativeDomainVerificationManager::{BnNativeDomainVerificationManager, INativeDomainVerificationManager};
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainCandidate::NativeDomainCandidate;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainOwner::NativeDomainOwner;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainPackage::NativeDomainPackage;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationInfo::NativeDomainVerificationInfo;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationUserState::NativeDomainVerificationUserState;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeShellResult::NativeShellResult;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const ROOT_UID: i32 = 0;
const SYSTEM_UID: i32 = 1_000;
const SHELL_UID: i32 = 2_000;
const PER_USER_RANGE: i32 = 100_000;

/// Shared production-only publication and boot ordering state.
///
/// It is intentionally not a Binder API. The host receives the narrow Package/User/AMS adapters
/// from the composition boundary, and Binder checks this same state so a direct system UID call
/// cannot bypass the ordering contract.
#[derive(Default)]
pub(crate) struct DomainVerificationLifecycle {
    state: Mutex<DomainVerificationLifecycleState>,
    published: AtomicBool,
}

#[derive(Default)]
struct DomainVerificationLifecycleState {
    published: bool,
    verifier_configured: bool,
    boot_package_inventory_complete: bool,
    activity_manager_ready: bool,
    boot_completed: bool,
}

impl DomainVerificationLifecycle {
    pub(crate) fn is_published(&self) -> bool {
        self.published.load(Ordering::Acquire)
    }

    pub(crate) fn require_published(&self) -> Result<(), String> {
        if self.lock()?.published {
            Ok(())
        } else {
            Err(
                "DomainVerification Binder has not been published by the system-server host"
                    .to_owned(),
            )
        }
    }

    pub(crate) fn mark_published(&self) -> Result<(), String> {
        {
            let mut state = self.lock()?;
            if state.published {
                return Err(
                    "DomainVerification Binder publication was marked more than once".to_owned(),
                );
            }
            if state.activity_manager_ready || state.boot_completed {
                return Err(
                    "DomainVerification Binder publication was marked after lifecycle processing"
                        .to_owned(),
                );
            }
            state.published = true;
        }
        // The lifecycle state becomes visible before Binder calls can pass this release gate.
        self.published.store(true, Ordering::Release);
        Ok(())
    }

    pub(crate) fn verifier_changed(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        require_lifecycle_published(&state)?;
        // AOSP permits replacing the effective proxy repeatedly, including with unavailable.
        state.verifier_configured = true;
        Ok(())
    }

    pub(crate) fn boot_package_inventory_complete(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        require_lifecycle_published(&state)?;
        if !state.verifier_configured {
            return Err(
                "DomainVerification boot package inventory requires Package verifier selection"
                    .to_owned(),
            );
        }
        if state.activity_manager_ready {
            return Err(
                "DomainVerification boot package inventory completed after ActivityManager ready"
                    .to_owned(),
            );
        }
        if state.boot_package_inventory_complete {
            return Err(
                "DomainVerification boot package inventory completed more than once".to_owned(),
            );
        }
        state.boot_package_inventory_complete = true;
        Ok(())
    }

    pub(crate) fn begin_boot_phase(&self, phase: i32) -> Result<(), String> {
        let mut state = self.lock()?;
        require_lifecycle_published(&state)?;
        match phase {
            PHASE_ACTIVITY_MANAGER_READY => {
                if !state.boot_package_inventory_complete {
                    return Err(
                        "DomainVerification ActivityManager ready requires complete Package boot inventory"
                            .to_owned(),
                    );
                }
                if state.activity_manager_ready {
                    return Err(
                        "DomainVerification ActivityManager ready was delivered more than once"
                            .to_owned(),
                    );
                }
                state.activity_manager_ready = true;
            }
            PHASE_BOOT_COMPLETED => {
                if !state.boot_package_inventory_complete {
                    return Err(
                        "DomainVerification boot completed requires complete Package boot inventory"
                            .to_owned(),
                    );
                }
                if !state.activity_manager_ready {
                    return Err(
                        "DomainVerification boot completed requires ActivityManager ready"
                            .to_owned(),
                    );
                }
                if state.boot_completed {
                    return Err(
                        "DomainVerification boot completed was delivered more than once".to_owned(),
                    );
                }
                state.boot_completed = true;
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn user_unlocked(&self) -> Result<(), String> {
        let state = self.lock()?;
        require_lifecycle_published(&state)?;
        if state.activity_manager_ready {
            Ok(())
        } else {
            Err("DomainVerification user unlock requires ActivityManager ready".to_owned())
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, DomainVerificationLifecycleState>, String> {
        self.state
            .lock()
            .map_err(|_| "DomainVerification system-server lifecycle lock is poisoned".to_owned())
    }
}

fn require_lifecycle_published(state: &DomainVerificationLifecycleState) -> Result<(), String> {
    if state.published {
        Ok(())
    } else {
        Err("DomainVerification Binder has not been published by the system-server host".to_owned())
    }
}

pub struct NativeDomainVerificationService {
    runtime: Arc<DomainVerificationRuntime>,
    effects: Arc<dyn DomainVerificationEffects>,
    lifecycle: Arc<DomainVerificationLifecycle>,
}

impl NativeDomainVerificationService {
    /// Wraps the empty authority created by production system-server composition.
    ///
    /// Package restores its `packages.xml` fragments only after the host has registered this
    /// Binder, matching `DomainVerificationService.onStart()` before `Settings.readLPw()`.
    ///
    /// The returned service is deliberately still unpublished.  Only the host may register the
    /// Binder name and then acknowledge that publication through the composition boundary.
    pub(crate) fn from_runtime(
        runtime: Arc<DomainVerificationRuntime>,
        effects: Arc<dyn DomainVerificationEffects>,
        lifecycle: Arc<DomainVerificationLifecycle>,
    ) -> Self {
        Self {
            runtime,
            effects,
            lifecycle,
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeDomainVerificationManager> {
        BnNativeDomainVerificationManager::new_binder(self, BinderFeatures::default())
    }

    pub fn service_name() -> &'static str {
        DOMAIN_VERIFICATION_SERVICE_NAME
    }

    fn transaction(&self) -> binder::Result<BinderTransactionContext> {
        if !self.lifecycle.is_published() {
            return Err(illegal_state(
                "DomainVerification Binder is not published by the system-server host",
            ));
        }
        // Also observe the authoritative lifecycle state. This makes a poisoned lifecycle lock
        // fail closed instead of allowing public Binder calls after a lost ordering boundary.
        self.lifecycle.require_published().map_err(illegal_state)?;
        Ok(BinderTransactionContext::capture())
    }

    fn permission(
        &self,
        transaction: &BinderTransactionContext,
        permission: &str,
    ) -> binder::Result<bool> {
        let uid = binder_uid(transaction)?;
        self.effects
            .has_permission(uid, transaction.calling_pid(), permission)
            .map_err(illegal_state)
    }

    fn enforce_permission(
        &self,
        transaction: &BinderTransactionContext,
        permission: &str,
    ) -> binder::Result<()> {
        if self.permission(transaction, permission)? {
            Ok(())
        } else {
            Err(security(format!("caller does not hold {permission}")))
        }
    }

    fn enforce_internal(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        match binder_uid(transaction)? {
            ROOT_UID | SYSTEM_UID | SHELL_UID => Ok(()),
            uid => Err(security(format!(
                "caller {uid} is not allowed to change internal state"
            ))),
        }
    }

    fn enforce_system(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        if binder_uid(transaction)? == SYSTEM_UID {
            Ok(())
        } else {
            Err(security("may only be called by the system"))
        }
    }

    fn enforce_approved_querent(
        &self,
        transaction: &BinderTransactionContext,
    ) -> binder::Result<()> {
        let uid = binder_uid(transaction)?;
        if is_privileged_uid(uid) {
            return Ok(());
        }
        if self
            .effects
            .is_approved_verifier(uid)
            .map_err(illegal_state)?
        {
            self.enforce_permission(transaction, QUERY_ALL_PACKAGES)
        } else {
            self.enforce_permission(transaction, DUMP)
        }
    }

    fn enforce_approved_verifier(
        &self,
        transaction: &BinderTransactionContext,
    ) -> binder::Result<()> {
        let uid = binder_uid(transaction)?;
        if is_privileged_uid(uid) {
            return Ok(());
        }
        let legacy = if self.permission(transaction, DOMAIN_VERIFICATION_AGENT)? {
            false
        } else if self.permission(transaction, INTENT_FILTER_VERIFICATION_AGENT)? {
            true
        } else {
            return Err(security(format!(
                "caller {uid} does not hold {DOMAIN_VERIFICATION_AGENT}"
            )));
        };
        if !legacy {
            self.enforce_permission(transaction, QUERY_ALL_PACKAGES)?;
        }
        if self
            .effects
            .is_approved_verifier(uid)
            .map_err(illegal_state)?
        {
            Ok(())
        } else {
            Err(security(format!(
                "caller {uid} is not the approved domain verifier"
            )))
        }
    }

    fn enforce_users(
        &self,
        transaction: &BinderTransactionContext,
        target_user_id: i32,
        cross_user_permission: &str,
    ) -> binder::Result<(i32, i32)> {
        let uid = binder_uid(transaction)?;
        let calling_user_id = uid.div_euclid(PER_USER_RANGE);
        if calling_user_id != target_user_id {
            self.enforce_permission(transaction, cross_user_permission)?;
        }
        if !self
            .effects
            .user_exists(calling_user_id)
            .map_err(illegal_state)?
        {
            return Err(security(format!("user {calling_user_id} does not exist")));
        }
        if !self
            .effects
            .user_exists(target_user_id)
            .map_err(illegal_state)?
        {
            return Err(security(format!("user {target_user_id} does not exist")));
        }
        Ok((uid, calling_user_id))
    }

    fn enforce_user_state_querent(
        &self,
        transaction: &BinderTransactionContext,
        package_name: &str,
        target_user_id: i32,
    ) -> binder::Result<()> {
        let (uid, _) = self.enforce_users(transaction, target_user_id, INTERACT_ACROSS_USERS)?;
        if self
            .effects
            .filter_app_access(package_name, uid, target_user_id)
            .map_err(illegal_state)?
        {
            Err(not_found(package_name))
        } else {
            Ok(())
        }
    }

    fn enforce_user_selector(
        &self,
        transaction: &BinderTransactionContext,
        package_name: Option<&str>,
        target_user_id: i32,
    ) -> binder::Result<()> {
        let (uid, _) = self.enforce_users(transaction, target_user_id, INTERACT_ACROSS_USERS)?;
        self.enforce_permission(transaction, UPDATE_DOMAIN_VERIFICATION_USER_SELECTION)?;
        if let Some(package_name) = package_name {
            if self
                .effects
                .filter_app_access(package_name, uid, target_user_id)
                .map_err(illegal_state)?
            {
                return Err(not_found(package_name));
            }
        }
        Ok(())
    }

    fn enforce_owner_querent(
        &self,
        transaction: &BinderTransactionContext,
        target_user_id: i32,
    ) -> binder::Result<()> {
        self.enforce_users(transaction, target_user_id, INTERACT_ACROSS_USERS)?;
        self.enforce_permission(transaction, QUERY_ALL_PACKAGES)?;
        self.enforce_permission(transaction, UPDATE_DOMAIN_VERIFICATION_USER_SELECTION)
    }
}

impl Interface for NativeDomainVerificationService {}

impl INativeDomainVerificationManager for NativeDomainVerificationService {
    fn r#queryValidVerificationPackageNames(&self) -> binder::Result<Vec<String>> {
        let transaction = self.transaction()?;
        self.enforce_approved_verifier(&transaction)?;
        Ok(self.runtime.query_valid_packages())
    }

    fn r#getDomainVerificationInfo(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<NativeDomainVerificationInfo>> {
        let transaction = self.transaction()?;
        self.enforce_approved_querent(&transaction)?;
        self.runtime
            .info(package_name)
            .map_err(|error| domain_status(error,  |_| not_found(package_name)))
    }

    fn r#setDomainVerificationStatus(
        &self,
        domain_set_id: &str,
        domains: &[String],
        state: i32,
    ) -> binder::Result<i32> {
        let transaction = self.transaction()?;
        self.enforce_approved_verifier(&transaction)?;
        self.runtime
            .set_status(domain_set_id, domains, state)
            .map_err(|error| domain_status(error, illegal_argument))
    }

    fn r#setDomainVerificationLinkHandlingAllowed(
        &self,
        package_name: &str,
        allowed: bool,
        user_id: i32,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_user_selector(&transaction, Some(package_name), user_id)?;
        self.runtime
            .set_link_handling(package_name, allowed, user_id)
            .map_err(|_| not_found(package_name))
    }

    fn r#setDomainVerificationUserSelection(
        &self,
        domain_set_id: &str,
        domains: &[String],
        enabled: bool,
        user_id: i32,
    ) -> binder::Result<i32> {
        let transaction = self.transaction()?;
        self.enforce_user_selector(&transaction, None, user_id)?;
        uuid::Uuid::parse_str(domain_set_id)
            .map_err(|error| illegal_argument(format!("invalid domain-set UUID: {error}")))?;
        if domains.is_empty() {
            return Err(illegal_argument("Provided domain set cannot be empty"));
        }
        let uid = binder_uid(&transaction)?;
        if let Some(package) = self.runtime.package_for_id(domain_set_id) {
            if self
                .effects
                .filter_app_access(&package, uid, user_id)
                .map_err(illegal_state)?
            {
                return Ok(ERROR_DOMAIN_SET_ID_INVALID);
            }
        }
        self.runtime
            .set_user_selection(domain_set_id, domains, enabled, user_id)
            .map_err(|error| domain_status(error, illegal_state))
    }

    fn r#getDomainVerificationUserState(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Option<NativeDomainVerificationUserState>> {
        let transaction = self.transaction()?;
        self.enforce_user_state_querent(&transaction, package_name, user_id)?;
        self.runtime
            .user_info(package_name, user_id)
            .map_err(|error| domain_status(error,  |_| not_found(package_name)))
    }

    fn r#getOwnersForDomain(
        &self,
        domain: &str,
        user_id: i32,
    ) -> binder::Result<Vec<NativeDomainOwner>> {
        let transaction = self.transaction()?;
        self.enforce_owner_querent(&transaction, user_id)?;
        self.runtime.owners(domain, user_id).map_err(|error| domain_status(error, illegal_state))
    }

    fn r#setLegacyUserState(
        &self,
        package_name: &str,
        user_id: i32,
        state: i32,
    ) -> binder::Result<bool> {
        let transaction = self.transaction()?;
        self.enforce_permission(&transaction, SET_PREFERRED_APPLICATIONS)?;
        let uid = binder_uid(&transaction)?;
        let calling_user_id = uid.div_euclid(PER_USER_RANGE);
        if calling_user_id != user_id && !self.permission(&transaction, INTERACT_ACROSS_USERS)? {
            // The legacy API intentionally failed cross-user calls silently.
            return Ok(false);
        }
        if !self
            .effects
            .user_exists(calling_user_id)
            .map_err(illegal_state)?
            || !self.effects.user_exists(user_id).map_err(illegal_state)?
        {
            return Err(security("calling or target user does not exist"));
        }
        if self
            .effects
            .filter_app_access(package_name, uid, user_id)
            .map_err(illegal_state)?
        {
            return Ok(false);
        }
        self.runtime
            .set_legacy_user_state(package_name, user_id, state)
            .map_err(illegal_state)?;
        Ok(true)
    }

    fn r#getLegacyUserState(&self, package_name: &str, user_id: i32) -> binder::Result<i32> {
        let transaction = self.transaction()?;
        let uid = binder_uid(&transaction)?;
        let calling_user_id = uid.div_euclid(PER_USER_RANGE);
        if calling_user_id != user_id {
            self.enforce_permission(&transaction, INTERACT_ACROSS_USERS_FULL)?;
        }
        if !self
            .effects
            .user_exists(calling_user_id)
            .map_err(illegal_state)?
            || !self.effects.user_exists(user_id).map_err(illegal_state)?
        {
            return Err(security("calling or target user does not exist"));
        }
        if self
            .effects
            .filter_app_access(package_name, uid, user_id)
            .map_err(illegal_state)?
        {
            return Ok(super::state::LEGACY_UNDEFINED);
        }
        Ok(self.runtime.legacy_user_state(package_name, user_id))
    }

    fn r#generateDomainSetId(&self) -> binder::Result<String> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        Err(illegal_state(
            "Package must obtain DomainVerification IDs through NativeDomainVerificationPackageAdapter::generate_new_id",
        ))
    }

    fn r#onPackageAdded(&self, package_state: &NativeDomainPackage) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        let _ = package_state;
        Err(illegal_state(
            "Package lifecycle must use the local name-only DomainVerification adapter",
        ))
    }

    fn r#onPackageUpdated(&self, package_state: &NativeDomainPackage) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        let _ = package_state;
        Err(illegal_state(
            "Package lifecycle must use the local name-only DomainVerification adapter",
        ))
    }

    fn r#onPackageRemoved(&self, package_name: &str) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        let _ = package_name;
        Err(illegal_state(
            "Package lifecycle must use the local name-only DomainVerification adapter",
        ))
    }

    fn r#onPackageDataCleared(&self, package_name: &str, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        let _ = (package_name, user_id);
        Err(illegal_state(
            "Package lifecycle must use the local name-only DomainVerification adapter",
        ))
    }

    fn r#onUserCreated(&self, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.runtime.user_created(user_id).map_err(illegal_state)
    }

    fn r#onUserRemoved(&self, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.runtime.user_removed(user_id).map_err(illegal_state)
    }

    fn r#onBootPhase(&self, phase: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.lifecycle
            .begin_boot_phase(phase)
            .map_err(illegal_state)?;
        self.runtime.boot_phase(phase);
        Ok(())
    }

    fn r#onUserUnlocked(&self, user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.lifecycle.user_unlocked().map_err(illegal_state)?;
        self.runtime.user_unlocked(user_id);
        Ok(())
    }

    fn r#onVerifierChanged(&self) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        Err(illegal_state(
            "Package verifier changes must use the local DomainVerification lifecycle adapter",
        ))
    }

    fn r#verifyPackages(
        &self,
        package_names: Option<&[Option<String>]>,
        reverify: bool,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_internal(&transaction)?;
        let package_names =
            package_names.map(|names| names.iter().flatten().cloned().collect::<Vec<_>>());
        self.runtime
            .verify_packages(package_names.as_deref(), reverify);
        Ok(())
    }

    fn r#reportLegacyVerification(
        &self,
        verification_id: i32,
        verification_code: i32,
        failed_domains: Option<&[Option<String>]>,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_permission(&transaction, INTENT_FILTER_VERIFICATION_AGENT)?;
        let failed_domains = failed_domains
            .map(|domains| domains.iter().flatten().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        self.runtime.report_legacy(
            binder_uid(&transaction)?,
            verification_id,
            verification_code,
            &failed_domains,
        );
        Ok(())
    }

    fn r#approvalLevelForDomain(
        &self,
        package_name: &str,
        host: &str,
        user_id: i32,
        include_negative: bool,
    ) -> binder::Result<i32> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.runtime
            .approval_level(package_name, host, user_id, include_negative)
            .map_err(|error| domain_status(error, illegal_state))
    }

    fn r#filterToApprovedCandidates(
        &self,
        host: &str,
        candidates: &[NativeDomainCandidate],
        user_id: i32,
    ) -> binder::Result<Vec<NativeDomainCandidate>> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.runtime
            .filter_candidates(host, candidates, user_id)
            .map_err(|error| domain_status(error, illegal_state))
    }

    fn r#executeShell(
        &self,
        command: &str,
        arguments: &[String],
    ) -> binder::Result<NativeShellResult> {
        let transaction = self.transaction()?;
        self.enforce_internal(&transaction)?;
        self.runtime.execute_shell(
            command,
            arguments,
            binder_uid(&transaction)?,
            transaction.calling_pid(),
        ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn r#backupState(&self, user_id: i32) -> binder::Result<Vec<u8>> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.runtime.backup(user_id).map_err(illegal_state)
    }

    fn r#restoreState(&self, state: &[u8], user_id: i32) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        self.runtime
            .restore(state, user_id)
            .map_err(|error| domain_status(error, illegal_argument))
    }
}

fn is_privileged_uid(uid: i32) -> bool {
    matches!(uid, ROOT_UID | SYSTEM_UID | SHELL_UID)
}

fn binder_uid(transaction: &BinderTransactionContext) -> binder::Result<i32> {
    i32::try_from(transaction.calling_uid())
        .map_err(|_| illegal_state("Binder UID outside Android signed range"))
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

fn not_found(package_name: &str) -> Status {
    Status::new_service_specific_error_str(1, Some(format!("Package {package_name} unavailable")))
}

fn domain_status(error: DomainVerificationError, existing: impl FnOnce(String) -> Status) -> Status {
    match error {
        DomainVerificationError::Existing(message) => existing(message),
        DomainVerificationError::Original(failure) =>
            native_framework::native_binder_death::failure::callback_failure_to_status(failure),
    }
}
