// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PlatformCompat's one-change client for Package explicit-intent filtering.
//!
//! Android 14 keeps the caller exemption and change evaluation together in
//! `PackageManagerServiceUtils.applyEnforceIntentFilterMatching`: root, system and the target
//! app bypass enforcement, while every other caller evaluates change 161252188 against the
//! target `ApplicationInfo`. This projection preserves that policy without moving Package's
//! UID/target-SDK facts or PlatformCompat's override state into the resolver.

use super::{
    CompatAuthority, CompatError, ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS, PER_USER_RANGE,
    REPORT_STATE_DISABLED, REPORT_STATE_ENABLED,
};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

const ROOT_APP_ID: i32 = 0;
const SYSTEM_APP_ID: i32 = 1_000;

/// Narrow process-local PlatformCompat edge consumed by Package's explicit component resolver.
///
/// A resolver with the original ApplicationInfo uses its captured Package facts. A caller with
/// only a name and user uses Package's live projection. PlatformCompat owns the change decision.
pub trait ExplicitIntentFilterCompatSource: Send + Sync + 'static {
    /// Returns whether a non-matching explicit intent must be rejected for this caller/target.
    ///
    /// `caller_uid` is the resolver's original `filterCallingUid`, not the UID observed after an
    /// in-process Binder identity clear. An error means the decision is unavailable and must be
    /// treated as enforcement/failure by the resolver, never as the legacy allow result.
    fn should_enforce_explicit_intent_filter(
        &self,
        caller_uid: u32,
        target_package_name: &str,
        target_user_id: i32,
    ) -> Result<bool, String>;

    /// Evaluates the rule with the ApplicationInfo just resolved by the original Computer.
    fn should_enforce_for_application(&self, application: &super::CompatApplication) -> Result<bool, String>;
}

/// Cloneable client for the one in-process PlatformCompat authority.
///
/// It owns no cache or Package facts. Override mutations and package lifecycle rechecks are
/// therefore visible to the next query without a second invalidation protocol.
#[derive(Clone)]
struct ExplicitIntentFilterCompatClient {
    // Compat itself retains Package's live source. Keep the opposite query edge weak.
    authority: Weak<CompatAuthority>,
}

impl ExplicitIntentFilterCompatClient {
    fn new(authority: &Arc<CompatAuthority>) -> Self {
        Self { authority: Arc::downgrade(authority) }
    }

    fn evaluate(
        &self,
        caller_uid: u32,
        target_package_name: &str,
        target_user_id: i32,
    ) -> Result<bool, CompatError> {
        let caller_uid = i32::try_from(caller_uid).map_err(|_| {
            CompatError::InvalidArgument(format!(
                "explicit-intent caller UID {caller_uid} exceeds Android's signed range"
            ))
        })?;
        let caller_app_id = caller_uid.rem_euclid(PER_USER_RANGE);

        // ActivityManager.checkComponentPermission(null, ...) grants root and system before it
        // consults the target ApplicationInfo. These two exemptions therefore remain decidable
        // during PlatformCompat's early bootstrap and must not be converted into false failures.
        if matches!(caller_app_id, ROOT_APP_ID | SYSTEM_APP_ID) {
            return Ok(false);
        }

        let authority = self.reconciled_authority()?;
        let application = authority.application_for_user(target_package_name, target_user_id)?
            .ok_or_else(|| {
                CompatError::Package(format!(
                    "explicit-intent target package {target_package_name:?} is not installed for user {target_user_id}"
                ))
            })?;
        if application.uid < 0 {
            return Err(CompatError::Package(format!(
                "Package authority returned invalid UID {} for explicit-intent target {:?}",
                application.uid, application.package_name
            )));
        }

        // UserHandle.isSameApp intentionally compares appId across users.
        if caller_app_id == application.uid.rem_euclid(PER_USER_RANGE) {
            return Ok(false);
        }

        Ok(Self::evaluate_application(&authority, &application))
    }

    fn reconciled_authority(&self) -> Result<Arc<CompatAuthority>, CompatError> {
        let authority = self.authority.upgrade().ok_or_else(||
            CompatError::NotReady("PlatformCompat authority has been released".to_owned()))?;
        if !authority.package_state_reconciled.load(Ordering::Acquire) {
            return Err(CompatError::NotReady(
                "Package state and persisted overrides have not been reconciled".to_owned(),
            ));
        }
        Ok(authority)
    }

    fn evaluate_application(authority: &CompatAuthority, application: &super::CompatApplication) -> bool {
        // Original isChangeEnabledInternal with its per-package override and target UID report.
        let enabled = authority.is_change_enabled_for_application(
            ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
            application,
        );
        authority.reporter.report(
            application.uid,
            ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
            if enabled {
                REPORT_STATE_ENABLED
            } else {
                REPORT_STATE_DISABLED
            },
        );
        enabled
    }
}

impl CompatAuthority {
    /// Publishes the original component filter gate after Package overrides are reconciled.
    pub(crate) fn explicit_intent_filter_compat_source(self: &Arc<Self>)
        -> Result<Arc<dyn ExplicitIntentFilterCompatSource>, CompatError> {
        if !self.package_state_reconciled.load(Ordering::Acquire) {
            return Err(CompatError::NotReady("persisted Package overrides have not been reconciled".to_owned()));
        }
        Ok(Arc::new(ExplicitIntentFilterCompatClient::new(self)))
    }
}

impl ExplicitIntentFilterCompatSource for ExplicitIntentFilterCompatClient {
    fn should_enforce_explicit_intent_filter(
        &self,
        caller_uid: u32,
        target_package_name: &str,
        target_user_id: i32,
    ) -> Result<bool, String> {
        self.evaluate(caller_uid, target_package_name, target_user_id)
            .map_err(|error| error.to_string())
    }

    fn should_enforce_for_application(&self, application: &super::CompatApplication) -> Result<bool, String> {
        let authority = self.reconciled_authority().map_err(|error| error.to_string())?;
        Ok(Self::evaluate_application(&authority, application))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        CompatApplication, CompatBuildInfo, CompatChangeReportSink, CompatPackageSource,
        CompatPaths,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    const TARGET_PACKAGE: &str = "com.example.loader";
    const TARGET_USER: i32 = 10;
    const TARGET_UID: i32 = 1_010_042;
    const CALLER_UID: u32 = 1_010_043;

    static NEXT_TEST_DIRECTORY: AtomicU64 = AtomicU64::new(1);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            Self::with_change_attributes("disabled=\"true\"")
        }

        fn target_sdk_gated() -> Self {
            Self::with_change_attributes("enableSinceTargetSdk=\"33\"")
        }

        fn with_change_attributes(attributes: &str) -> Self {
            let sequence = NEXT_TEST_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "native-platform-compat-explicit-intent-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(path.join("config")).expect("create compat test directory");
            fs::write(
                path.join("config/services.xml"),
                format!(concat!(
                    "<config><compat-change id=\"161252188\" ",
                    "name=\"ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS\" ",
                    "{attributes}/></config>"
                ),),
            )
            .expect("write compat test config");
            Self(path)
        }

        fn paths(&self) -> CompatPaths {
            CompatPaths {
                config_directories: vec![self.0.join("config")],
                static_overrides_file: self.0.join("static-overrides.xml"),
                dynamic_overrides_file: self.0.join("dynamic-overrides.xml"),
            }
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct TestPackages {
        application: Mutex<Option<CompatApplication>>,
    }

    impl TestPackages {
        fn installed() -> Self {
            Self {
                application: Mutex::new(Some(CompatApplication {
                    uid: TARGET_UID,
                    package_name: TARGET_PACKAGE.to_owned(),
                    target_sdk_version: 34,
                    version_code: 1,
                    debuggable: true,
                })),
            }
        }

        fn set_target_sdk_version(&self, target_sdk_version: i32) {
            self.application
                .lock()
                .expect("lock test Package source")
                .as_mut()
                .expect("test package is installed")
                .target_sdk_version = target_sdk_version;
        }
    }

    impl CompatPackageSource for TestPackages {
        fn application(
            &self,
            package_name: Option<&[u16]>,
            user_id: i32,
        ) -> binder::Result<Option<CompatApplication>> {
            if !package_name.is_some_and(|name| TARGET_PACKAGE.encode_utf16().eq(name.iter().copied()))
                || user_id != TARGET_USER {
                return Ok(None);
            }
            Ok(self
                .application
                .lock()
                .expect("lock test Package source")
                .clone())
        }

        fn application_any_user(
            &self,
            package_name: &str,
        ) -> Result<Option<CompatApplication>, String> {
            if package_name != TARGET_PACKAGE {
                return Ok(None);
            }
            Ok(self
                .application
                .lock()
                .expect("lock test Package source")
                .clone())
        }
    }

    #[derive(Default)]
    struct TestReports(Mutex<Vec<(i32, i64, i32)>>);

    impl CompatChangeReportSink for TestReports {
        fn write_report(&self, uid: i32, change_id: i64, state: i32) {
            self.0
                .lock()
                .expect("lock compat reports")
                .push((uid, change_id, state));
        }
    }

    fn authority(directory: &TestDirectory, reports: Arc<TestReports>) -> Arc<CompatAuthority> {
        // Same setup as CompatConfigTest/PlatformCompatTest: tests do not write system nonces.
        native_compat_changes_client::disable_for_test();
        Arc::new(CompatAuthority::load(
            directory.paths(),
            CompatBuildInfo {
                debuggable_build: true,
                final_build: true,
                platform_target_sdk: 34,
            },
            reports,
        ).expect("load CompatConfig and invalidate its Framework cache"))
    }

    fn attach_and_reconcile(authority: &CompatAuthority) -> Arc<TestPackages> {
        let packages = Arc::new(TestPackages::installed());
        authority
            .attach_package_source(packages.clone())
            .expect("attach Package source");
        authority
            .reconcile_package_overrides_after_restore()
            .expect("reconcile Package state");
        packages
    }

    #[test]
    fn ordinary_caller_fails_closed_until_live_package_state_is_reconciled() {
        let directory = TestDirectory::new();
        let authority = authority(&directory, Arc::new(TestReports::default()));
        let client = ExplicitIntentFilterCompatClient::new(&authority);

        assert!(client
            .should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER)
            .is_err());
        authority
            .attach_package_source(Arc::new(TestPackages::installed()))
            .expect("attach Package source");
        assert!(client
            .should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER)
            .is_err());
    }

    #[test]
    fn caller_exemptions_and_api34_disabled_default_match_aosp() {
        let directory = TestDirectory::new();
        let reports = Arc::new(TestReports::default());
        let authority = authority(&directory, reports.clone());
        let _packages = attach_and_reconcile(authority.as_ref());
        let client = ExplicitIntentFilterCompatClient::new(&authority);

        assert_eq!(
            client.should_enforce_explicit_intent_filter(0, TARGET_PACKAGE, TARGET_USER),
            Ok(false)
        );
        assert_eq!(
            client.should_enforce_explicit_intent_filter(1_001_000, TARGET_PACKAGE, TARGET_USER),
            Ok(false)
        );
        assert_eq!(
            client.should_enforce_explicit_intent_filter(
                u32::try_from(TARGET_UID).unwrap(),
                TARGET_PACKAGE,
                TARGET_USER,
            ),
            Ok(false)
        );
        assert_eq!(
            client.should_enforce_explicit_intent_filter(
                42,
                "com.example.missing",
                TARGET_USER,
            ),
            Err("Package owner failed: explicit-intent target package \"com.example.missing\" is not installed for user 10".to_owned())
        );
        assert_eq!(
            client.should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER),
            Ok(false)
        );
        assert_eq!(
            reports.0.lock().expect("lock reports").as_slice(),
            &[(
                TARGET_UID,
                ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
                REPORT_STATE_DISABLED
            )]
        );
    }

    #[test]
    fn configured_target_sdk_gate_reads_the_live_package_fact() {
        let directory = TestDirectory::target_sdk_gated();
        let reports = Arc::new(TestReports::default());
        let authority = authority(&directory, reports.clone());
        let packages = attach_and_reconcile(authority.as_ref());
        let client = ExplicitIntentFilterCompatClient::new(&authority);

        packages.set_target_sdk_version(32);
        assert_eq!(
            client.should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER),
            Ok(false)
        );
        packages.set_target_sdk_version(33);
        assert_eq!(
            client.should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER),
            Ok(true)
        );
        assert_eq!(
            reports.0.lock().expect("lock reports").as_slice(),
            &[
                (
                    TARGET_UID,
                    ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
                    REPORT_STATE_DISABLED,
                ),
                (
                    TARGET_UID,
                    ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
                    REPORT_STATE_ENABLED,
                ),
            ]
        );
    }

    #[test]
    fn override_mutation_is_live_persisted_and_invalidates_generation() {
        let directory = TestDirectory::new();
        let reports = Arc::new(TestReports::default());
        let authority = authority(&directory, reports.clone());
        let _packages = attach_and_reconcile(authority.as_ref());
        let client = ExplicitIntentFilterCompatClient::new(&authority);
        let before_override = authority.generation();

        authority
            .set_overrides(
                TARGET_PACKAGE,
                [ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS],
                [],
                false,
                false,
            )
            .expect("enable explicit-intent enforcement override");
        assert!(authority.generation() > before_override);
        assert!(directory.0.join("dynamic-overrides.xml").is_file());
        assert_eq!(
            client.should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER),
            Ok(true)
        );

        let before_clear = authority.generation();
        assert!(authority
            .clear_override(
                ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
                TARGET_PACKAGE,
                false,
                false,
            )
            .expect("clear explicit-intent enforcement override"));
        assert!(authority.generation() > before_clear);
        assert_eq!(
            client.should_enforce_explicit_intent_filter(CALLER_UID, TARGET_PACKAGE, TARGET_USER),
            Ok(false)
        );
        assert_eq!(
            reports.0.lock().expect("lock reports").as_slice(),
            &[
                (
                    TARGET_UID,
                    ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
                    REPORT_STATE_ENABLED
                ),
                (
                    TARGET_UID,
                    ENFORCE_INTENTS_TO_MATCH_INTENT_FILTERS,
                    REPORT_STATE_DISABLED
                ),
            ]
        );
    }
}
