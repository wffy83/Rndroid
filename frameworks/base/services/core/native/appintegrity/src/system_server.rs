// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production system-server composition for Android 14 App Integrity.
//!
//! `AppIntegrityManagerServiceImpl.create()` owns one HandlerThread, restores its rule files, and
//! registers a receiver before SystemServer publishes `app_integrity`. In the native graph the
//! receiver's only producer is PackageInstaller's existing integrity-verification lifecycle, so
//! that protected in-process handoff is represented by the narrow adapter below rather than a
//! replacement broadcast dispatcher or a global service-registry lookup.

use crate::native_app_integrity::binder_service::{AppIntegrityLifecycle, NativeAppIntegrityService};
use crate::native_app_integrity::model::Evaluation;
use crate::native_app_integrity::persistence::IntegrityRuleStore;
use crate::native_app_integrity::runtime::{
    AppIntegrityEnvironment, IntegrityVerificationCompletion, NativeAppIntegrityRuntime,
};
use crate::native_app_integrity::APP_INTEGRITY_SERVICE_NAME;
use binder::Strong;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityManager::INativeAppIntegrityManager;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityInstallRequest::NativeIntegrityInstallRequest;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityVerificationResult::NativeIntegrityVerificationResult;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

extern "C" {
    fn native_app_integrity_report_rules_pushed(
        success: bool,
        provider: *const u8,
        provider_size: usize,
        version: *const u8,
        version_size: usize,
    );
    fn native_app_integrity_report_check_result(
        package_name: *const u8,
        package_name_size: usize,
        certificates: *const u8,
        certificates_size: usize,
        version_code: i64,
        installer: *const u8,
        installer_size: usize,
        response: i32,
        caused_by_app_cert_rule: bool,
        caused_by_installer_rule: bool,
    );
}

/// Live Package authority facts consumed by App Integrity.
///
/// Each method is a direct projection of the API-34 PackageManager/PackageManagerInternal read;
/// implementations must query the restored Package authority on every call and must not cache or
/// recreate package, signing, or UID ownership state here.
pub trait AppIntegrityPackageEffects: Send + Sync {
    /// Equivalent to `PackageManager.getPackagesForUid`, preserving Package's list order.
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String>;

    /// Equivalent to `ApplicationInfo.isSystemApp` for an individual configured provider. A
    /// missing package is `Ok(false)` just as `NameNotFoundException` is in API 34.
    fn is_system_app(&self, package_name: &str) -> Result<bool, String>;

    /// SHA-256 X.509 DER fingerprints of the installed package's active signers. `None` is the
    /// `PackageManagerInternal.getPackage(...) == null` path; `Some` is Package's real signer
    /// sequence and must not be synthesized by this owner.
    fn installer_certificate_hashes(
        &self,
        package_name: &str,
    ) -> Result<Option<Vec<String>>, String>;
}

/// System-config/resource lookup owned outside App Integrity.
pub trait AppIntegrityConfigurationEffects: Send + Sync {
    /// `config_integrityRuleProviderPackages`, retaining resource declaration order and regex
    /// values exactly. App Integrity performs the API-34 system-app filtering itself.
    fn configured_rule_providers(&self) -> Result<Vec<String>, String>;
}

/// Live Settings.Global read used for each verification.
pub trait AppIntegritySettingsEffects: Send + Sync {
    /// `Settings.Global.INTEGRITY_CHECK_INCLUDES_RULE_PROVIDER == 1`.
    fn integrity_check_includes_rule_provider(&self) -> Result<bool, String>;
}

/// The two framework stats emissions owned by the actual telemetry authority.
pub trait AppIntegrityStatsEffects: Send + Sync {
    /// `FrameworkStatsLog.INTEGRITY_RULES_PUSHED`.
    ///
    /// The implementation owns the framework logging failure policy; it must not alter the
    /// AppIntegrity status callback outcome.
    fn report_rules_pushed(&self, success: bool, rule_provider: &str, version: &str);

    /// `FrameworkStatsLog.INTEGRITY_CHECK_RESULT_REPORTED` for a completed, non-skipped check.
    fn report_integrity_check(
        &self,
        package_name: &str,
        app_certificates: &[String],
        version_code: i64,
        installer_name: &str,
        evaluation: &Evaluation,
    );
}

/// Stateless projection to AOSP's generated FrameworkStatsLog writer.
pub struct NativeAppIntegrityStatsLogger;

impl AppIntegrityStatsEffects for NativeAppIntegrityStatsLogger {
    fn report_rules_pushed(&self, success: bool, rule_provider: &str, version: &str) {
        // SAFETY: all byte slices remain live for the synchronous bridge call; the bridge copies
        // them before invoking the generated stats writer.
        unsafe {
            native_app_integrity_report_rules_pushed(
                success,
                rule_provider.as_ptr(),
                rule_provider.len(),
                version.as_ptr(),
                version.len(),
            )
        }
    }

    fn report_integrity_check(
        &self,
        package_name: &str,
        app_certificates: &[String],
        version_code: i64,
        installer_name: &str,
        evaluation: &Evaluation,
    ) {
        // Java's `List.toString()` spelling is part of the API-34 atom payload.
        let certificates = format!("[{}]", app_certificates.join(", "));
        // SAFETY: every byte slice remains live for the synchronous bridge call.
        unsafe {
            native_app_integrity_report_check_result(
                package_name.as_ptr(),
                package_name.len(),
                certificates.as_ptr(),
                certificates.len(),
                version_code,
                installer_name.as_ptr(),
                installer_name.len(),
                evaluation.logging_response as i32,
                evaluation.caused_by_app_certificate_rule,
                evaluation.caused_by_installer_rule,
            )
        }
    }
}

/// PackageInstaller's exact completion edge back to PackageManagerInternal.
///
/// The production implementation must invoke
/// `PackageManagerInternal.setIntegrityVerificationResult(verification_id, result_code)` so its
/// existing PackageHandler pending-verification accounting, timeout cancellation, and install
/// continuation/rejection remain authoritative. It is deliberately void like that API; any
/// Package-owned diagnostics stay in PackageInstaller/Package rather than becoming App Integrity
/// policy.
pub trait AppIntegrityPackageInstallerEffects: Send + Sync {
    fn set_integrity_verification_result(&self, verification_id: i32, result_code: i32);
}

/// Narrow App Integrity source consumed by PackageInstaller's production verification stage.
///
/// PackageInstaller must derive every [`NativeIntegrityInstallRequest`] from one sealed
/// `SessionSetWork` using its existing Package parsing, signing, source-stamp and installer fact
/// chain.  It retains the session graph and verification-ID-to-leaf mapping, submits the complete
/// nonempty request sequence once, and consumes the ordered results in one atomic verification
/// completion.  This source does not parse APKs, retain sessions, allocate IDs, or decide whether
/// a multi-package set may continue.
///
/// This is intentionally distinct from [`AppIntegrityPackageInstallerEffects`], which preserves
/// the API-34 `PackageManagerInternal.setIntegrityVerificationResult` callback used by the
/// broadcast-equivalent single-verification path.
pub trait PackageInstallerAppIntegrityVerificationSource: Send + Sync {
    /// Fails closed until the host has attached this exact local App Integrity handoff.
    fn ensure_ready(&self) -> Result<(), String>;

    /// Evaluates a complete, nonempty request batch on App Integrity's sole HandlerThread.
    ///
    /// Completion runs exactly once after every request has been evaluated in input order, with
    /// the same number of results as requests.  It runs with the inbound Binder identity cleared,
    /// matching AppIntegrityManagerServiceImpl's posted receiver runnable.  Queue rejection is a
    /// synchronous error and invokes no completion, so PackageInstaller keeps its existing
    /// failure/timeout path authoritative.
    fn verify_install_batch(
        &self,
        requests: Vec<NativeIntegrityInstallRequest>,
        completion: Box<dyn FnOnce(Vec<NativeIntegrityVerificationResult>) + Send>,
    ) -> Result<(), String>;
}

/// All real dependencies required to construct one App Integrity owner.
///
/// There are no optional/default construction dependencies: Package, resource configuration,
/// Settings, and stats are separate AOSP authorities. PackageInstaller's completion edge is the
/// one API-34 late LocalServices attachment exposed by the unpublished composition below.
pub struct NativeAppIntegritySystemServerDependencies {
    /// Android's `/data` root. Composition restores `/data/system/integrity_rules` before a
    /// HandlerThread or Binder is made observable.
    pub data_root: PathBuf,
    pub package_effects: Arc<dyn AppIntegrityPackageEffects>,
    pub configuration_effects: Arc<dyn AppIntegrityConfigurationEffects>,
    pub settings_effects: Arc<dyn AppIntegritySettingsEffects>,
    pub stats_effects: Arc<dyn AppIntegrityStatsEffects>,
}

struct ProductionAppIntegrityEnvironment {
    package: Arc<dyn AppIntegrityPackageEffects>,
    configuration: Arc<dyn AppIntegrityConfigurationEffects>,
    settings: Arc<dyn AppIntegritySettingsEffects>,
    stats: Arc<dyn AppIntegrityStatsEffects>,
}

impl AppIntegrityEnvironment for ProductionAppIntegrityEnvironment {
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String> {
        self.package.packages_for_uid(uid)
    }

    fn is_system_app(&self, package_name: &str) -> Result<bool, String> {
        self.package.is_system_app(package_name)
    }

    fn configured_rule_providers(&self) -> Result<Vec<String>, String> {
        self.configuration.configured_rule_providers()
    }

    fn integrity_check_includes_rule_provider(&self) -> Result<bool, String> {
        self.settings.integrity_check_includes_rule_provider()
    }

    fn installer_certificate_hashes(
        &self,
        package_name: &str,
    ) -> Result<Option<Vec<String>>, String> {
        self.package.installer_certificate_hashes(package_name)
    }

    fn report_rules_pushed(&self, success: bool, rule_provider: &str, version: &str) {
        self.stats
            .report_rules_pushed(success, rule_provider, version)
    }

    fn report_integrity_check(
        &self,
        package_name: &str,
        app_certificates: &[String],
        version_code: i64,
        installer_name: &str,
        evaluation: &Evaluation,
    ) {
        self.stats.report_integrity_check(
            package_name,
            app_certificates,
            version_code,
            installer_name,
            evaluation,
        )
    }
}

struct PackageInstallerVerificationCompletion {
    package_installer: Arc<dyn AppIntegrityPackageInstallerEffects>,
}

impl IntegrityVerificationCompletion for PackageInstallerVerificationCompletion {
    fn complete(&self, result: &NativeIntegrityVerificationResult) {
        // Runtime dispatch has cleared the inbound Binder identity, matching the posted receiver
        // runnable before it calls PackageManagerInternal in AppIntegrityManagerServiceImpl.
        self.package_installer
            .set_integrity_verification_result(result.verificationId, result.resultCode);
    }
}

/// One-shot process-local replacement for API-34's late `PackageManagerInternal` lookup.
///
/// App Integrity is constructed before PackageInstaller has completed its verifier composition.
/// The slot is owner-local, contains no queue or fallback, and is made observable only together
/// with `AppIntegrityLifecycle::mark_package_installer_attached`.
struct AppIntegrityPackageInstallerEffectsAttachment {
    source: Mutex<Option<Arc<dyn AppIntegrityPackageInstallerEffects>>>,
}

impl AppIntegrityPackageInstallerEffectsAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(&self, source: Arc<dyn AppIntegrityPackageInstallerEffects>) -> Result<(), String> {
        let mut slot = self
            .source
            .lock()
            .map_err(|_| "App Integrity PackageInstaller attachment lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("App Integrity PackageInstaller effects already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }
}

impl AppIntegrityPackageInstallerEffects for AppIntegrityPackageInstallerEffectsAttachment {
    fn set_integrity_verification_result(&self, verification_id: i32, result_code: i32) {
        let source = self.source.lock().ok().and_then(|slot| slot.clone());
        if let Some(source) = source {
            source.set_integrity_verification_result(verification_id, result_code);
        } else {
            // The lifecycle gate prevents this path in a correctly composed process. Dropping a
            // verification decision would otherwise manufacture success, so retain a loud P0
            // diagnostic and let Package's existing timeout reject the install.
            log::error!(
                "App Integrity completed verification {verification_id} before PackageInstaller attachment"
            );
        }
    }
}

/// The only PackageInstaller lifecycle input to this owner.
///
/// PackageInstaller constructs the request after its normal verified APK parsing, signing, source
/// stamp, installer and originating-UID handling. This adapter never reparses an APK or retains a
/// session. It queues evaluation on the original AppIntegrity Handler and completes through the
/// mandatory PackageManagerInternal effect above.
#[derive(Clone)]
pub struct NativeAppIntegrityPackageInstallerAdapter {
    runtime: Arc<NativeAppIntegrityRuntime>,
    lifecycle: Arc<AppIntegrityLifecycle>,
    completion: Arc<dyn IntegrityVerificationCompletion>,
}

impl NativeAppIntegrityPackageInstallerAdapter {
    /// Fails closed until the system-server host has attached this adapter to PackageInstaller's
    /// real verification lifecycle.
    pub fn ensure_ready(&self) -> Result<(), String> {
        self.lifecycle.require_package_installer_attached()
    }

    /// Mirrors delivery of `ACTION_PACKAGE_NEEDS_INTEGRITY_VERIFICATION` after PackageInstaller
    /// has added the integrity-verification state. Until the host has attached this exact local
    /// receiver-equivalent edge, return an explicit error so PackageInstaller keeps its existing
    /// timeout/error path; this adapter never fabricates an allow result or silently queues an
    /// unrouteable verification.
    pub fn on_integrity_verification_requested(
        &self,
        request: &NativeIntegrityInstallRequest,
    ) -> Result<(), String> {
        self.ensure_ready()?;
        self.runtime
            .enqueue_install_verification(request, self.completion.clone())
    }

    /// Local batch handoff for PackageInstaller's sealed session-set verification operation.
    /// Unlike [`Self::on_integrity_verification_requested`], this returns the complete decision
    /// vector to PackageInstaller rather than independently advancing a PackageHandler
    /// verification ID.  That lets PackageInstaller preserve its existing all-or-nothing session
    /// continuation without App Integrity owning or copying session state.
    pub fn verify_install_batch(
        &self,
        requests: Vec<NativeIntegrityInstallRequest>,
        completion: Box<dyn FnOnce(Vec<NativeIntegrityVerificationResult>) + Send>,
    ) -> Result<(), String> {
        self.ensure_ready()?;
        self.runtime
            .enqueue_install_verification_batch(requests, completion)
    }
}

impl PackageInstallerAppIntegrityVerificationSource for NativeAppIntegrityPackageInstallerAdapter {
    fn ensure_ready(&self) -> Result<(), String> {
        self.lifecycle.require_package_installer_attached()
    }

    fn verify_install_batch(
        &self,
        requests: Vec<NativeIntegrityInstallRequest>,
        completion: Box<dyn FnOnce(Vec<NativeIntegrityVerificationResult>) + Send>,
    ) -> Result<(), String> {
        self.lifecycle.require_package_installer_attached()?;
        self.runtime
            .enqueue_install_verification_batch(requests, completion)
    }
}

/// Complete App Integrity owner, ready for host wiring but not globally published.
///
/// The host must pass [`Self::package_installer_adapter`] once to its real PackageInstaller
/// verification lifecycle and then call [`Self::attach_package_installer_effects`] with the
/// resulting Package completion authority.
/// It separately registers the one Binder returned by [`Self::release_binder_for_publication`] as
/// `app_integrity`, then calls [`Self::mark_published`]. Neither operation is a prerequisite for
/// the other: this preserves API 34's service publication order while an unconnected installer
/// event still fails explicitly to its own timeout/error path. No lookup is used to infer either
/// host action.
#[must_use = "the host must attach PackageInstaller, publish the Binder, and acknowledge publication"]
pub struct UnpublishedNativeAppIntegrityService {
    binder: Strong<dyn INativeAppIntegrityManager>,
    package_installer: NativeAppIntegrityPackageInstallerAdapter,
    runtime: Arc<NativeAppIntegrityRuntime>,
    lifecycle: Arc<AppIntegrityLifecycle>,
    package_installer_effects: Arc<AppIntegrityPackageInstallerEffectsAttachment>,
}

impl UnpublishedNativeAppIntegrityService {
    /// API-34 `Context.APP_INTEGRITY_SERVICE` name for the one host registration.
    pub fn service_name() -> &'static str {
        APP_INTEGRITY_SERVICE_NAME
    }

    /// Releases the one Binder handle for host registration under
    /// [`APP_INTEGRITY_SERVICE_NAME`]. The host retains this handle across any registration
    /// retry, then calls `mark_published` only after registration succeeds.
    pub fn release_binder_for_publication(
        &self,
    ) -> Result<Strong<dyn INativeAppIntegrityManager>, String> {
        self.lifecycle.release_binder_for_publication()?;
        Ok(self.binder.clone())
    }

    /// Direct local handoff for PackageInstaller's existing verification lifecycle.
    pub fn package_installer_adapter(&self) -> NativeAppIntegrityPackageInstallerAdapter {
        self.package_installer.clone()
    }

    /// Name of the one HandlerThread created by this owner, for host diagnostics only.
    pub fn handler_thread_name(&self) -> &'static str {
        self.runtime.handler_thread_name()
    }

    /// Attaches Package's exact pending-verification completion and opens the existing adapter
    /// lifecycle gate. The effects slot is written first, so no accepted request can observe a
    /// marked lifecycle without a callable Package authority.
    pub fn attach_package_installer_effects(
        &self,
        source: Arc<dyn AppIntegrityPackageInstallerEffects>,
    ) -> Result<(), String> {
        self.package_installer_effects.attach(source)?;
        self.lifecycle.mark_package_installer_attached()
    }

    /// Records successful Binder registration. Every public Binder method remains fail-closed
    /// until this exact host acknowledgment; the PackageInstaller adapter independently requires
    /// its own real handoff attachment.
    pub fn mark_published(&self) -> Result<(), String> {
        self.lifecycle.mark_published()
    }

    /// Stops and joins the one AOSP `AppIntegrityManagerServiceHandler` off that thread itself.
    /// The retained host composition must call this before releasing its published Binder.
    pub fn shutdown(&self) -> Result<(), String> {
        if self.lifecycle.begin_shutdown()? {
            self.runtime.shutdown()
        } else {
            Ok(())
        }
    }
}

#[derive(Debug)]
pub enum AppIntegrityStartFailure {
    /// Existing owner storage/configuration diagnostic, without a fabricated Throwable class.
    Native(String),
    /// Same Thread/Handler constructor Throwable and its original failure/trace lease.
    Original(native_framework::native_handler_runtime::CallbackFailure),
}
impl From<String> for AppIntegrityStartFailure {
    fn from(error: String) -> Self { Self::Native(error) }
}
impl From<native_framework::native_handler_runtime::CallbackFailure> for AppIntegrityStartFailure {
    fn from(error: native_framework::native_handler_runtime::CallbackFailure) -> Self { Self::Original(error) }
}
/// Builds the only production App Integrity composition.
///
/// The absolute data-root check and `IntegrityRuleStore::open` recovery complete before the
/// HandlerThread starts. There is no fallible work after `NativeAppIntegrityRuntime::new`, so a
/// failed compose call cannot expose a Binder, a PackageInstaller adapter, or a partially started
/// owner thread. This function intentionally creates exactly the one HandlerThread that API 34's
/// `AppIntegrityManagerServiceImpl.create()` owns.
/// Original composition, retaining Thread/Handler failures separately from legacy diagnostics.
pub fn compose_native_app_integrity(
    dependencies: NativeAppIntegritySystemServerDependencies,
) -> Result<UnpublishedNativeAppIntegrityService, AppIntegrityStartFailure> {
    let NativeAppIntegritySystemServerDependencies {
        data_root,
        package_effects,
        configuration_effects,
        settings_effects,
        stats_effects,
    } = dependencies;

    if !data_root.is_absolute() {
        return Err(
            "AppIntegrity production composition requires an absolute Android data root".to_owned().into(),
        );
    }

    let data_system = data_root.join("system");
    let store = Arc::new(
        IntegrityRuleStore::open(data_system)
            .map_err(|error| format!("recover AppIntegrity rule storage: {error}"))?,
    );
    let environment: Arc<dyn AppIntegrityEnvironment> =
        Arc::new(ProductionAppIntegrityEnvironment {
            package: package_effects,
            configuration: configuration_effects,
            settings: settings_effects,
            stats: stats_effects,
        });
    // This is deliberately last among fallible construction steps. It creates the sole API-34
    // owner HandlerThread and its `getThreadHandler()`-equivalent TypedHandler.
    let runtime = Arc::new(NativeAppIntegrityRuntime::new(store, environment)?);
    let lifecycle = Arc::new(AppIntegrityLifecycle::default());
    let binder =
        NativeAppIntegrityService::from_runtime(runtime.clone(), lifecycle.clone()).into_binder();
    let package_installer_effects = Arc::new(AppIntegrityPackageInstallerEffectsAttachment::new());
    let completion: Arc<dyn IntegrityVerificationCompletion> =
        Arc::new(PackageInstallerVerificationCompletion {
            package_installer: package_installer_effects.clone(),
        });

    Ok(UnpublishedNativeAppIntegrityService {
        binder,
        package_installer: NativeAppIntegrityPackageInstallerAdapter {
            runtime: runtime.clone(),
            lifecycle: lifecycle.clone(),
            completion,
        },
        runtime,
        lifecycle,
        package_installer_effects,
    })
}
