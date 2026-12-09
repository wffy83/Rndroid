// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API 34 AppIntegrityManagerService authority and its original HandlerThread topology.
#![allow(clippy::manual_unwrap_or_default)] // Keep the specified failure-to-empty branches explicit.

use super::model::{
    evaluate, normalize_name, validate_certificate_hashes, Evaluation, EvaluationEffect,
    InstallRequest, LoggingResponse, RuleSet,
};
use super::persistence::IntegrityRuleStore;
use binder::Strong;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityStatusCallback::INativeAppIntegrityStatusCallback;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityInstallRequest::NativeIntegrityInstallRequest;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRule::NativeIntegrityRule;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRuleSet::NativeIntegrityRuleSet;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityVerificationResult::NativeIntegrityVerificationResult;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{
    HandlerError, HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_DEFAULT,
};
use native_framework::native_core_oj::native_regex_sdk_owner::matches as regex_matches;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const APP_INTEGRITY_HANDLER_THREAD: &str = "AppIntegrityManagerServiceHandler";
pub const STATUS_SUCCESS: i32 = 0;
pub const STATUS_FAILURE: i32 = 1;
// PackageManagerInternal.INTEGRITY_VERIFICATION_ALLOW / _REJECT. These are intentionally not a
// Native-local boolean convention: PackageInstaller consumes the API-34 values directly.
pub const VERIFICATION_ALLOW: i32 = 1;
pub const VERIFICATION_REJECT: i32 = 0;
pub const ADB_INSTALLER: &str = "adb";
pub const UNKNOWN_INSTALLER: &str = "";
const PACKAGE_INSTALLER: &str = "com.android.packageinstaller";
const GOOGLE_PACKAGE_INSTALLER: &str = "com.google.android.packageinstaller";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleProviderAuthorizationError {
    Denied,
    Internal(String),
}

/// Private aggregation of the real owner-specific adapters assembled only by system-server
/// composition. It owns no copied Package state: every answer must come from the actual
/// Package/SystemConfig/Settings authority.
pub(crate) trait AppIntegrityEnvironment: Send + Sync {
    /// Equivalent to PackageManager.getPackagesForUid(uid), preserving package-list order.
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String>;
    /// Equivalent to ApplicationInfo.isSystemApp for configured rule providers. A missing package
    /// is `Ok(false)` (API 34's NameNotFoundException path); a real Package failure is `Err`.
    fn is_system_app(&self, package_name: &str) -> Result<bool, String>;
    /// `config_integrityRuleProviderPackages`, in resource declaration order.
    fn configured_rule_providers(&self) -> Result<Vec<String>, String>;
    /// Settings.Global.INTEGRITY_CHECK_INCLUDES_RULE_PROVIDER == 1.
    fn integrity_check_includes_rule_provider(&self) -> Result<bool, String>;
    /// SHA-256 X.509 DER fingerprints for an installed package's active signers. `None` means
    /// Package could not find the installer, which API 34 maps to no installer certificates;
    /// `Some` must contain the actual current signer sequence.
    fn installer_certificate_hashes(
        &self,
        package_name: &str,
    ) -> Result<Option<Vec<String>>, String>;
    /// FrameworkStatsLog.INTEGRITY_RULES_PUSHED. Telemetry failures must be internally contained
    /// by the adapter and must not change the update callback.
    fn report_rules_pushed(&self, success: bool, rule_provider: &str, version: &str);
    /// FrameworkStatsLog.INTEGRITY_CHECK_RESULT_REPORTED for a completed, non-skipped check.
    fn report_integrity_check(
        &self,
        package_name: &str,
        app_certificates: &[String],
        version_code: i64,
        installer_name: &str,
        evaluation: &Evaluation,
    );
}

/// Completion edge for one integrity verification after evaluation has run on the App Integrity
/// Handler. PackageInstaller supplies the production implementation; the Binder transport uses a
/// narrow one-way wrapper when that boundary is required.
pub(crate) trait IntegrityVerificationCompletion: Send + Sync {
    fn complete(&self, result: &NativeIntegrityVerificationResult);
}

enum RuntimeEvent {
    UpdateRuleSet {
        provider: String,
        version: String,
        rule_set: NativeIntegrityRuleSet,
        callback: Strong<dyn INativeAppIntegrityStatusCallback>,
    },
    VerifyInstall {
        request: NativeIntegrityInstallRequest,
        completion: Arc<dyn IntegrityVerificationCompletion>,
    },
    /// A PackageInstaller-owned sealed session set is evaluated as one queued Handler event.
    /// The caller owns session membership, verification-ID allocation, and the atomic install
    /// continuation; App Integrity only receives the already-verified per-package facts and
    /// returns exactly one ordered decision vector.
    VerifyInstallBatch {
        requests: Vec<NativeIntegrityInstallRequest>,
        completion: Box<dyn FnOnce(Vec<NativeIntegrityVerificationResult>) + Send>,
    },
}

struct RuntimeInner {
    store: Arc<IntegrityRuleStore>,
    environment: Arc<dyn AppIntegrityEnvironment>,
}

struct ResolvedInstaller {
    raw_name: String,
    normalized_name: String,
    certificate_hashes: Vec<String>,
}

enum InstallerResolutionError {
    /// Equivalent to the `IllegalArgumentException` path in handleIntegrityVerification.
    InvalidInput,
    /// A Package/configuration implementation failure, handled by the generic allow path.
    Internal,
}

/// The owner has exactly one HandlerThread, the API 34
/// `AppIntegrityManagerServiceHandler`. Binder threads only authorize/copy a request and post it;
/// all writes, rule evaluation, and completion callback dispatch occur on this Handler.
pub(crate) struct NativeAppIntegrityRuntime {
    inner: Arc<RuntimeInner>,
    handler: TypedHandler<RuntimeEvent>,
    thread: Mutex<Option<HandlerThread>>,
}

impl NativeAppIntegrityRuntime {
    pub(crate) fn new(
        store: Arc<IntegrityRuleStore>,
        environment: Arc<dyn AppIntegrityEnvironment>,
    ) -> Result<Self, native_framework::native_handler_runtime::CallbackFailure> {
        let thread = HandlerThread::start(APP_INTEGRITY_HANDLER_THREAD, THREAD_PRIORITY_DEFAULT)
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let inner = Arc::new(RuntimeInner { store, environment });
        let dispatcher:Arc<dyn TypedEventDispatcher<RuntimeEvent>>=
            Arc::new(RuntimeDispatcher(Arc::downgrade(&inner)));
        let handler = thread.thread_handler()?.typed(dispatcher);
        Ok(Self {
            inner,
            handler,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub(crate) fn handler_thread_name(&self) -> &'static str {
        APP_INTEGRITY_HANDLER_THREAD
    }

    /// Binder-path authorization mirrors `getCallerPackageNameOrThrow`: configured package names
    /// are exact matches for callers, whereas the installer skip below uses Java String.matches.
    pub(crate) fn authorize_rule_provider(
        &self,
        calling_uid: i32,
    ) -> Result<String, RuleProviderAuthorizationError> {
        let allowed = self
            .allowed_rule_providers()
            .map_err(RuleProviderAuthorizationError::Internal)?;
        let calling = self
            .inner
            .environment
            .packages_for_uid(calling_uid)
            .map_err(RuleProviderAuthorizationError::Internal)?;
        calling
            .into_iter()
            .find(|package| allowed.contains(package))
            .ok_or(RuleProviderAuthorizationError::Denied)
    }

    pub(crate) fn enqueue_rule_set_update(
        &self,
        provider: String,
        rule_set: &NativeIntegrityRuleSet,
        callback: Strong<dyn INativeAppIntegrityStatusCallback>,
    ) -> Result<(), String> {
        // Binder only authorizes and copies the parcel. Formula conversion, binary serialization,
        // persistence and the status callback all run on AppIntegrityManagerServiceHandler just
        // like AppIntegrityManagerServiceImpl's posted update runnable.
        let version = rule_set.version.clone();
        self.handler
            .send(
                RuntimeEvent::UpdateRuleSet {
                    provider,
                    version,
                    rule_set: rule_set.clone(),
                    callback,
                },
                MessageOptions::default(),
            )
            .map_err(handler_error)
    }

    pub(crate) fn current_rule_set_version(
        &self,
        calling_uid: i32,
    ) -> Result<String, RuleProviderAuthorizationError> {
        self.authorize_rule_provider(calling_uid)?;
        Ok(self
            .inner
            .store
            .metadata()
            .map_or_else(String::new, |metadata| metadata.version))
    }

    pub(crate) fn current_rule_set_provider(
        &self,
        calling_uid: i32,
    ) -> Result<String, RuleProviderAuthorizationError> {
        self.authorize_rule_provider(calling_uid)?;
        Ok(self
            .inner
            .store
            .metadata()
            .map_or_else(String::new, |metadata| metadata.rule_provider))
    }

    /// API 34 intentionally leaves this query ungated and returns an empty slice on parse error.
    pub(crate) fn current_rules(&self) -> Vec<NativeIntegrityRule> {
        let rules = match self.inner.store.read_all_rules() {
            Ok(rules) => rules,
            // AppIntegrityManagerServiceImpl catches an IntegrityFileManager read failure and
            // returns an empty ParceledListSlice. This is a specified public-query result, not a
            // construction fallback.
            Err(_) => return Vec::new(),
        };
        match rules
            .iter()
            .map(super::model::Rule::to_aidl)
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(rules) => rules,
            Err(_) => Vec::new(),
        }
    }

    /// API 34 intentionally leaves this query ungated. A failed Package lookup never creates a
    /// provider privilege, so it is filtered out by `allowed_rule_providers`.
    pub(crate) fn whitelisted_rule_providers(&self) -> Result<Vec<String>, String> {
        self.allowed_rule_providers()
    }

    pub(crate) fn enqueue_install_verification(
        &self,
        request: &NativeIntegrityInstallRequest,
        completion: Arc<dyn IntegrityVerificationCompletion>,
    ) -> Result<(), String> {
        self.handler
            .send(
                RuntimeEvent::VerifyInstall {
                    request: request.clone(),
                    completion,
                },
                MessageOptions::default(),
            )
            .map_err(handler_error)
    }

    /// Queues a complete PackageInstaller verification batch as one event on the sole
    /// `AppIntegrityManagerServiceHandler`.  Sending one event rather than one per request makes
    /// queue acceptance all-or-nothing: a rejected Handler never observes a prefix of a sealed
    /// session set.  Individual evaluation intentionally still follows API 34's per-package
    /// order and error mapping, and the completion receives one result for every input position.
    pub(crate) fn enqueue_install_verification_batch(
        &self,
        requests: Vec<NativeIntegrityInstallRequest>,
        completion: Box<dyn FnOnce(Vec<NativeIntegrityVerificationResult>) + Send>,
    ) -> Result<(), String> {
        if requests.is_empty() {
            return Err(
                "AppIntegrity verification batch must contain at least one request".to_owned(),
            );
        }
        self.handler
            .send(
                RuntimeEvent::VerifyInstallBatch {
                    requests,
                    completion,
                },
                MessageOptions::default(),
            )
            .map_err(handler_error)
    }

    /// SystemServer owns service destruction. It calls this before tearing down Binder so the sole
    /// HandlerThread quits safely and is joined; no replacement service thread is created.
    pub(crate) fn shutdown(&self) -> Result<(), String> {
        let thread = {
            let mut slot = self.thread()?;
            let Some(thread) = slot.as_ref() else {
                return Ok(());
            };
            if thread.is_current_thread() {
                return Err(format!(
                    "{APP_INTEGRITY_HANDLER_THREAD} cannot join itself during shutdown"
                ));
            }
            slot.take()
                .expect("AppIntegrity HandlerThread slot was present")
        };
        stop_handler_thread(thread)
    }

    fn allowed_rule_providers(&self) -> Result<Vec<String>, String> {
        self.inner.allowed_rule_providers()
    }

    fn thread(&self) -> Result<MutexGuard<'_, Option<HandlerThread>>, String> {
        self.thread
            .lock()
            .map_err(|_| "AppIntegrity HandlerThread state lock is poisoned".to_owned())
    }
}

impl Drop for NativeAppIntegrityRuntime {
    fn drop(&mut self) {
        // Normal SystemServer teardown calls `shutdown`; this is the owner-local backstop for a
        // failed construction/test teardown so the one HandlerThread is never silently detached.
        let Ok(slot) = self.thread.get_mut() else {
            return;
        };
        if let Some(thread) = slot.take() {
            if thread.is_current_thread() {
                let _ = thread.quit(true);
            } else {
                let _ = stop_handler_thread(thread);
            }
        }
    }
}

struct RuntimeDispatcher(Weak<RuntimeInner>);
impl TypedEventDispatcher<RuntimeEvent> for RuntimeDispatcher {
    fn dispatch(&self,event:RuntimeEvent){if let Err(e)=self.try_dispatch(event){std::panic::panic_any(e);}}
    fn try_dispatch(&self,event:RuntimeEvent)->Result<(),CallbackFailure>{
        match self.0.upgrade(){Some(inner)=>inner.dispatch(event),None=>Ok(())}
    }
}
enum RuleProviderMatchError { Internal(String), Original(CallbackFailure) }

impl RuntimeInner {
    fn allowed_rule_providers(&self) -> Result<Vec<String>, String> {
        let configured = self.environment.configured_rule_providers()?;
        let mut allowed = Vec::new();
        for package in configured {
            if self.environment.is_system_app(&package)? {
                allowed.push(package);
            }
        }
        Ok(allowed)
    }

    fn dispatch(&self, event: RuntimeEvent)->Result<(),CallbackFailure> {
        // Java Handler callbacks do not retain the inbound Binder identity. Keep that property
        // explicitly around storage, Package adapters and outbound completion binders.
        let _identity = BinderCallingIdentity::clear();
        match event {
            RuntimeEvent::UpdateRuleSet {
                provider,
                version,
                rule_set,
                callback,
            } => {
                let success = RuleSet::from_aidl(&rule_set)
                    .and_then(|rule_set| self.store.write_rule_set(provider.clone(), &rule_set))
                    .is_ok();
                self.environment
                    .report_rules_pushed(success, &provider, &version);
                let _ = callback.r#onRuleSetUpdated(if success {
                    STATUS_SUCCESS
                } else {
                    STATUS_FAILURE
                });
            }
            RuntimeEvent::VerifyInstall {
                request,
                completion,
            } => {
                let result = self.verify_install(&request)?;
                completion.complete(&result);
            }
            RuntimeEvent::VerifyInstallBatch {
                requests,
                completion,
            } => {
                // Do not short-circuit after a reject: every request was emitted from the same
                // sealed PackageInstaller set and needs its own API-34 integrity decision and
                // stats side effect.  PackageInstaller receives the complete ordered vector once
                // and remains the sole owner of batch acceptance/rejection and continuation.
                let results = requests
                    .iter()
                    .map(|request| self.verify_install(request))
                    .collect::<Result<Vec<_>,_>>()?;
                completion(results);
            }
        }
        Ok(())
    }

    fn verify_install(
        &self,
        raw_request: &NativeIntegrityInstallRequest,
    ) -> Result<NativeIntegrityVerificationResult,CallbackFailure> {
        let verification_id = raw_request.verificationId;
        let installer = match self.resolve_installer(raw_request) {
            Ok(installer) => installer,
            Err(InstallerResolutionError::InvalidInput) => return Ok(reject_result(verification_id)),
            Err(InstallerResolutionError::Internal) => return Ok(allow_result(verification_id, false)),
        };
        let skip = match self.should_skip_for_rule_provider(&installer.raw_name) {
            Ok(skip) => skip,
            Err(RuleProviderMatchError::Internal(message))=>{
                log::error!("Error handling integrity verification: {message}");
                return Ok(allow_result(verification_id,false));
            },
            Err(RuleProviderMatchError::Original(error))=>return verification_exception(verification_id,error),
        };
        if skip {
            return Ok(allow_result(verification_id, true));
        }
        if !raw_request.integrityInputValid {
            return Ok(reject_result(verification_id));
        }
        // `getPackageSigningAndMetadata` returning null is an ordinary archive/parse failure in
        // API 34 and deliberately allows the install without a stats result.
        if !raw_request.packageMetadataAvailable {
            return Ok(allow_result(verification_id, false));
        }

        // Invalid PackageInstaller facts correspond to `IllegalArgumentException` in the Java
        // handler and reject. Failures after this point are integrity implementation failures and
        // therefore allow, matching the outer Exception branch.
        let request = match InstallRequest::from_aidl(raw_request) {
            Ok(request) => request,
            Err(_) => return Ok(reject_result(verification_id)),
        };
        let metadata = request.metadata(installer.normalized_name, installer.certificate_hashes);
        let rules = match self.store.read_rules_for_metadata(&metadata) {
            Ok(rules) => rules,
            // RuleEvaluationEngine maps an IntegrityFileManager read/parser failure to no loaded
            // rules, whose normal evaluation result is allow.
            Err(_) => Vec::new(),
        };
        let evaluation = evaluate(&rules, &metadata);
        self.environment.report_integrity_check(
            &request.package_name,
            &request.app_certificate_hashes,
            request.version_code,
            &installer.raw_name,
            &evaluation,
        );
        Ok(NativeIntegrityVerificationResult {
            verificationId: verification_id,
            resultCode: match evaluation.effect {
                EvaluationEffect::Allow => VERIFICATION_ALLOW,
                EvaluationEffect::Deny => VERIFICATION_REJECT,
            },
            loggingResponse: evaluation.logging_response as i32,
            causedByAppCertificateRule: evaluation.caused_by_app_certificate_rule,
            causedByInstallerRule: evaluation.caused_by_installer_rule,
            skippedForRuleProvider: false,
        })
    }

    fn resolve_installer(
        &self,
        request: &NativeIntegrityInstallRequest,
    ) -> Result<ResolvedInstaller, InstallerResolutionError> {
        let raw_name = match request.initiatingPackageName.as_deref() {
            None | Some("com.android.shell") => ADB_INSTALLER.to_owned(),
            Some(_) if request.installerUid < 0 => UNKNOWN_INSTALLER.to_owned(),
            Some(installer) => {
                let installer_packages = self
                    .environment
                    .packages_for_uid(request.installerUid)
                    .map_err(|_| InstallerResolutionError::Internal)?;
                if !installer_packages
                    .iter()
                    .any(|package| package == installer)
                {
                    UNKNOWN_INSTALLER.to_owned()
                } else if installer == PACKAGE_INSTALLER || installer == GOOGLE_PACKAGE_INSTALLER {
                    if request.originatingUid < 0 {
                        UNKNOWN_INSTALLER.to_owned()
                    } else {
                        match self
                            .environment
                            .packages_for_uid(request.originatingUid)
                            .map_err(|_| InstallerResolutionError::Internal)?
                            .into_iter()
                            .next()
                        {
                            Some(package) => package,
                            None => UNKNOWN_INSTALLER.to_owned(),
                        }
                    }
                } else {
                    installer.to_owned()
                }
            }
        };
        let certificate_hashes = if raw_name == ADB_INSTALLER || raw_name.is_empty() {
            Vec::new()
        } else {
            match self
                .environment
                .installer_certificate_hashes(&raw_name)
                .map_err(|_| InstallerResolutionError::Internal)?
            {
                // `getInstallerCertificateFingerprint` accepts a missing Package as an empty
                // list, but `getSignatures` rejects an installed package without a signer.
                None => Vec::new(),
                Some(hashes) if hashes.is_empty() => {
                    return Err(InstallerResolutionError::InvalidInput);
                }
                Some(hashes) => hashes,
            }
        };
        validate_certificate_hashes(&certificate_hashes, "installer certificate")
            .map_err(|_| InstallerResolutionError::InvalidInput)?;
        Ok(ResolvedInstaller {
            normalized_name: normalize_name(&raw_name),
            raw_name,
            certificate_hashes,
        })
    }

    fn should_skip_for_rule_provider(&self,installer:&str)->Result<bool,RuleProviderMatchError>{
        if self.environment.integrity_check_includes_rule_provider()
            .map_err(RuleProviderMatchError::Internal)? {return Ok(false);}
        for provider in self.allowed_rule_providers().map_err(RuleProviderMatchError::Internal)? {
            // String.matches(receiver=provider, regex=installer), at the original loop point.
            let expression:Vec<u16>=installer.encode_utf16().collect();
            let input:Vec<u16>=provider.encode_utf16().collect();
            if regex_matches(Some(&expression), Some(&input))
                .map_err(|(_, failure)| RuleProviderMatchError::Original(failure))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

}

// Original handleIntegrityVerification catch ordering, also shared by the device P0 cases.
fn verification_exception(
    id: i32,
    error: CallbackFailure,
) -> Result<NativeIntegrityVerificationResult, CallbackFailure> {
    if native_framework::native_throwable_sdk::has_catch_membership(
        &error,
        native_framework::native_throwable_sdk::CatchMembership::IllegalArgument,
    ) {
        return Ok(reject_result(id));
    }
    if native_framework::native_throwable_sdk::is_exception(&error) {
        return Ok(allow_result(id, false));
    }
    Err(error)
}

fn allow_result(
    verification_id: i32,
    skipped_for_rule_provider: bool,
) -> NativeIntegrityVerificationResult {
    NativeIntegrityVerificationResult {
        verificationId: verification_id,
        resultCode: VERIFICATION_ALLOW,
        loggingResponse: LoggingResponse::Allowed as i32,
        causedByAppCertificateRule: false,
        causedByInstallerRule: false,
        skippedForRuleProvider: skipped_for_rule_provider,
    }
}

fn reject_result(verification_id: i32) -> NativeIntegrityVerificationResult {
    NativeIntegrityVerificationResult {
        verificationId: verification_id,
        resultCode: VERIFICATION_REJECT,
        loggingResponse: LoggingResponse::Denied as i32,
        causedByAppCertificateRule: false,
        causedByInstallerRule: false,
        skippedForRuleProvider: false,
    }
}

fn handler_error(error: HandlerError) -> String {
    format!("{APP_INTEGRITY_HANDLER_THREAD} queue unavailable: {error}")
}

fn stop_handler_thread(thread: HandlerThread) -> Result<(), String> {
    let name = thread.name().to_owned();
    let quit_error = thread
        .quit(true)
        .err()
        .map(|error| format!("quitting {name}: {error}"));
    let join_error = match thread.join() {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(format!("stopping {name}: {error}")),
        Err(_) => Some(format!("{name} panicked while stopping")),
    };
    match (quit_error, join_error) {
        (None, None) => Ok(()),
        (Some(error), None) | (None, Some(error)) => Err(error),
        (Some(quit), Some(join)) => Err(format!("{quit}; {join}")),
    }
}
