// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed Binder boundary and publication state for the Native App Integrity owner.

use crate::native_app_integrity::runtime::{
    IntegrityVerificationCompletion, NativeAppIntegrityRuntime, RuleProviderAuthorizationError,
};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityManager::{
    BnNativeAppIntegrityManager, INativeAppIntegrityManager,
};
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityStatusCallback::INativeAppIntegrityStatusCallback;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityVerificationCallback::INativeAppIntegrityVerificationCallback;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityInstallRequest::NativeIntegrityInstallRequest;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRule::NativeIntegrityRule;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRuleSet::NativeIntegrityRuleSet;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityVerificationResult::NativeIntegrityVerificationResult;
use native_framework::native_binder_process::BinderTransactionContext;
use std::sync::{Arc, Mutex, MutexGuard};

const SYSTEM_UID: i32 = 1_000;

/// The construction/publication boundary of `AppIntegrityManagerService.onStart()`.
///
/// Binder publication and the local PackageInstaller handoff are deliberately independent:
/// API 34 publishes `app_integrity` after constructing the service and registering its receiver,
/// not after a particular install session or PackageManager continuation is ready. The host still
/// records its one real PackageInstaller handoff so an event sent before that wiring exists fails
/// explicitly instead of being silently queued or lost. This state is intentionally owner-local:
/// it neither probes a global service registry nor duplicates PackageInstaller readiness state.
#[derive(Default)]
pub(in crate::native_app_integrity) struct AppIntegrityLifecycle {
    state: Mutex<AppIntegrityLifecycleState>,
}

#[derive(Default)]
struct AppIntegrityLifecycleState {
    package_installer_attached: bool,
    binder_released: bool,
    published: bool,
    shutdown: bool,
}

impl AppIntegrityLifecycle {
    pub(in crate::native_app_integrity) fn mark_package_installer_attached(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("AppIntegrity shutdown has begun".to_owned());
        }
        if state.package_installer_attached {
            return Err(
                "AppIntegrity PackageInstaller handoff was attached more than once".to_owned(),
            );
        }
        state.package_installer_attached = true;
        Ok(())
    }

    pub(in crate::native_app_integrity) fn release_binder_for_publication(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("AppIntegrity shutdown has begun".to_owned());
        }
        if state.binder_released {
            return Err(
                "AppIntegrity Binder was released for publication more than once".to_owned(),
            );
        }
        state.binder_released = true;
        Ok(())
    }

    pub(in crate::native_app_integrity) fn mark_published(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Err("AppIntegrity shutdown has begun".to_owned());
        }
        if !state.binder_released {
            return Err(
                "AppIntegrity Binder publication was marked before its Binder was released"
                    .to_owned(),
            );
        }
        if state.published {
            return Err("AppIntegrity Binder publication was marked more than once".to_owned());
        }
        state.published = true;
        Ok(())
    }

    pub(in crate::native_app_integrity) fn require_published(&self) -> Result<(), String> {
        let state = self.lock()?;
        if state.shutdown {
            return Err("AppIntegrity shutdown has begun".to_owned());
        }
        if !state.published {
            return Err(
                "AppIntegrity Binder has not been published by the system-server host".to_owned(),
            );
        }
        Ok(())
    }

    /// The receiver-equivalent handoff is a real local routing dependency, but not public Binder
    /// readiness. A PackageInstaller event arriving before the host has attached this edge must
    /// be returned to PackageInstaller as an explicit error, leaving its existing timeout/error
    /// handling authoritative.
    pub(in crate::native_app_integrity) fn require_package_installer_attached(&self) -> Result<(), String> {
        let state = self.lock()?;
        if state.shutdown {
            return Err("AppIntegrity shutdown has begun".to_owned());
        }
        if !state.package_installer_attached {
            return Err(
                "AppIntegrity PackageInstaller verification handoff is not attached".to_owned(),
            );
        }
        Ok(())
    }

    /// Begins terminal owner teardown. `false` means a prior teardown already won.
    pub(in crate::native_app_integrity) fn begin_shutdown(&self) -> Result<bool, String> {
        let mut state = self.lock()?;
        if state.shutdown {
            return Ok(false);
        }
        state.shutdown = true;
        Ok(true)
    }

    fn lock(&self) -> Result<MutexGuard<'_, AppIntegrityLifecycleState>, String> {
        self.state
            .lock()
            .map_err(|_| "AppIntegrity publication-state lock is poisoned".to_owned())
    }
}

pub(in crate::native_app_integrity) struct NativeAppIntegrityService {
    runtime: Arc<NativeAppIntegrityRuntime>,
    lifecycle: Arc<AppIntegrityLifecycle>,
}

impl NativeAppIntegrityService {
    /// Wraps the already-restored, owner-thread-backed authority without publishing its Binder.
    pub(in crate::native_app_integrity) fn from_runtime(
        runtime: Arc<NativeAppIntegrityRuntime>,
        lifecycle: Arc<AppIntegrityLifecycle>,
    ) -> Self {
        Self { runtime, lifecycle }
    }

    pub(in crate::native_app_integrity) fn into_binder(self) -> Strong<dyn INativeAppIntegrityManager> {
        BnNativeAppIntegrityManager::new_binder(self, BinderFeatures::default())
    }

    fn transaction(&self) -> binder::Result<BinderTransactionContext> {
        self.lifecycle.require_published().map_err(illegal_state)?;
        Ok(BinderTransactionContext::capture())
    }

    fn calling_uid(&self, transaction: &BinderTransactionContext) -> binder::Result<i32> {
        i32::try_from(transaction.calling_uid())
            .map_err(|_| illegal_state("Binder UID outside Android signed range"))
    }

    fn enforce_system(&self, transaction: &BinderTransactionContext) -> binder::Result<()> {
        let uid = self.calling_uid(transaction)?;
        if uid == SYSTEM_UID {
            Ok(())
        } else {
            Err(security(format!(
                "caller {uid} may not submit PackageInstaller integrity verification"
            )))
        }
    }
}

impl Interface for NativeAppIntegrityService {}

impl INativeAppIntegrityManager for NativeAppIntegrityService {
    fn r#updateRuleSet(
        &self,
        rule_set: &NativeIntegrityRuleSet,
        status_callback: &Strong<dyn INativeAppIntegrityStatusCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        let uid = self.calling_uid(&transaction)?;
        let provider = self
            .runtime
            .authorize_rule_provider(uid)
            .map_err(authorization_error)?;
        self.runtime
            .enqueue_rule_set_update(provider, rule_set, status_callback.clone())
            .map_err(illegal_state)
    }

    fn r#getCurrentRuleSetVersion(&self) -> binder::Result<String> {
        let transaction = self.transaction()?;
        let uid = self.calling_uid(&transaction)?;
        self.runtime
            .current_rule_set_version(uid)
            .map_err(authorization_error)
    }

    fn r#getCurrentRuleSetProvider(&self) -> binder::Result<String> {
        let transaction = self.transaction()?;
        let uid = self.calling_uid(&transaction)?;
        self.runtime
            .current_rule_set_provider(uid)
            .map_err(authorization_error)
    }

    fn r#getCurrentRules(&self) -> binder::Result<Vec<NativeIntegrityRule>> {
        self.transaction()?;
        Ok(self.runtime.current_rules())
    }

    fn r#getWhitelistedRuleProviders(&self) -> binder::Result<Vec<String>> {
        self.transaction()?;
        self.runtime
            .whitelisted_rule_providers()
            .map_err(illegal_state)
    }

    fn r#verifyInstall(
        &self,
        request: &NativeIntegrityInstallRequest,
        verification_callback: &Strong<dyn INativeAppIntegrityVerificationCallback>,
    ) -> binder::Result<()> {
        let transaction = self.transaction()?;
        self.enforce_system(&transaction)?;
        let completion: Arc<dyn IntegrityVerificationCompletion> =
            Arc::new(BinderVerificationCompletion {
                callback: verification_callback.clone(),
            });
        self.runtime
            .enqueue_install_verification(request, completion)
            .map_err(illegal_state)
    }
}

struct BinderVerificationCompletion {
    callback: Strong<dyn INativeAppIntegrityVerificationCallback>,
}

impl IntegrityVerificationCompletion for BinderVerificationCompletion {
    fn complete(&self, result: &NativeIntegrityVerificationResult) {
        // This is a one-way completion mirroring the asynchronous PackageHandler edge. A Binder
        // delivery failure belongs to the caller's existing verification timeout/error handling.
        let _ = self.callback.r#onIntegrityVerificationComplete(result);
    }
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn authorization_error(error: RuleProviderAuthorizationError) -> Status {
    match error {
        RuleProviderAuthorizationError::Denied => security(
            "Only system packages specified in config_integrityRuleProviderPackages are \
             allowed to call this method.",
        ),
        RuleProviderAuthorizationError::Internal(error) => illegal_state(error),
    }
}

#[cfg(test)]
mod tests {
    use super::AppIntegrityLifecycle;

    #[test]
    fn binder_publication_does_not_wait_for_package_installer_handoff() {
        let lifecycle = AppIntegrityLifecycle::default();

        lifecycle.release_binder_for_publication().unwrap();
        lifecycle.mark_published().unwrap();
        lifecycle.require_published().unwrap();
        assert!(lifecycle.require_package_installer_attached().is_err());
        lifecycle.mark_package_installer_attached().unwrap();
        lifecycle.require_package_installer_attached().unwrap();
    }

    #[test]
    fn handoff_is_one_shot_and_rejects_events_after_shutdown() {
        let lifecycle = AppIntegrityLifecycle::default();

        lifecycle.mark_package_installer_attached().unwrap();
        assert!(lifecycle.mark_package_installer_attached().is_err());
        lifecycle.require_package_installer_attached().unwrap();
        assert!(lifecycle.begin_shutdown().unwrap());
        assert!(lifecycle.require_package_installer_attached().is_err());
    }
}
