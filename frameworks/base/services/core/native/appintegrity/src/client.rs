// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Explicit owner-specific Binder client for the native framework bridge.

use binder::{BinderFeatures, Interface, Strong};
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityManager::INativeAppIntegrityManager;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityStatusCallback::{
    BnNativeAppIntegrityStatusCallback, INativeAppIntegrityStatusCallback,
};
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::INativeAppIntegrityVerificationCallback::{
    BnNativeAppIntegrityVerificationCallback, INativeAppIntegrityVerificationCallback,
};
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityInstallRequest::NativeIntegrityInstallRequest;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRule::NativeIntegrityRule;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityRuleSet::NativeIntegrityRuleSet;
use native_app_integrity_aidl::aidl::com::android::server::integrity::nativeappintegrity::NativeIntegrityVerificationResult::NativeIntegrityVerificationResult;
use std::sync::Arc;

/// This client receives its one Binder directly from the system-server composition. It never
/// looks up `app_integrity` through a global registry, retries publication, or owns a worker
/// thread.
/// A dead Binder is returned to the real caller as its ordinary Binder error.
#[derive(Clone)]
pub struct NativeAppIntegrityClient {
    service: Strong<dyn INativeAppIntegrityManager>,
}

impl NativeAppIntegrityClient {
    pub fn new(service: Strong<dyn INativeAppIntegrityManager>) -> Self {
        Self { service }
    }

    pub fn update_rule_set(
        &self,
        rule_set: &NativeIntegrityRuleSet,
        callback: &Strong<dyn INativeAppIntegrityStatusCallback>,
    ) -> binder::Result<()> {
        self.service.r#updateRuleSet(rule_set, callback)
    }

    pub fn current_rule_set_version(&self) -> binder::Result<String> {
        self.service.r#getCurrentRuleSetVersion()
    }

    pub fn current_rule_set_provider(&self) -> binder::Result<String> {
        self.service.r#getCurrentRuleSetProvider()
    }

    pub fn current_rules(&self) -> binder::Result<Vec<NativeIntegrityRule>> {
        self.service.r#getCurrentRules()
    }

    pub fn whitelisted_rule_providers(&self) -> binder::Result<Vec<String>> {
        self.service.r#getWhitelistedRuleProviders()
    }

    /// The local native PackageInstaller owner uses the composition's direct adapter instead.
    /// This method remains only for an explicit, authenticated Binder transport boundary.
    pub fn verify_install(
        &self,
        request: &NativeIntegrityInstallRequest,
        callback: &Strong<dyn INativeAppIntegrityVerificationCallback>,
    ) -> binder::Result<()> {
        self.service.r#verifyInstall(request, callback)
    }
}

pub trait RuleSetStatusCallback: Send + Sync {
    fn on_rule_set_updated(&self, status: i32);
}

pub fn rule_set_status_callback(
    callback: Arc<dyn RuleSetStatusCallback>,
) -> Strong<dyn INativeAppIntegrityStatusCallback> {
    BnNativeAppIntegrityStatusCallback::new_binder(
        RuleSetStatusCallbackBinder { callback },
        BinderFeatures::default(),
    )
}

struct RuleSetStatusCallbackBinder {
    callback: Arc<dyn RuleSetStatusCallback>,
}

impl Interface for RuleSetStatusCallbackBinder {}

impl INativeAppIntegrityStatusCallback for RuleSetStatusCallbackBinder {
    fn r#onRuleSetUpdated(&self, status: i32) -> binder::Result<()> {
        self.callback.on_rule_set_updated(status);
        Ok(())
    }
}

pub trait IntegrityVerificationCallback: Send + Sync {
    fn on_integrity_verification_complete(&self, result: &NativeIntegrityVerificationResult);
}

pub fn integrity_verification_callback(
    callback: Arc<dyn IntegrityVerificationCallback>,
) -> Strong<dyn INativeAppIntegrityVerificationCallback> {
    BnNativeAppIntegrityVerificationCallback::new_binder(
        IntegrityVerificationCallbackBinder { callback },
        BinderFeatures::default(),
    )
}

struct IntegrityVerificationCallbackBinder {
    callback: Arc<dyn IntegrityVerificationCallback>,
}

impl Interface for IntegrityVerificationCallbackBinder {}

impl INativeAppIntegrityVerificationCallback for IntegrityVerificationCallbackBinder {
    fn r#onIntegrityVerificationComplete(
        &self,
        result: &NativeIntegrityVerificationResult,
    ) -> binder::Result<()> {
        self.callback.on_integrity_verification_complete(result);
        Ok(())
    }
}
