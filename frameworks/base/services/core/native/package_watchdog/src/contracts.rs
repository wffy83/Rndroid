// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/PackageWatchdog.java
// Copyright (C) 2018 The Android Open Source Project

//! Narrow owner-specific edges consumed by PackageWatchdog.

use super::model::{FailureReason, ObserverImpact, VersionedPackage};
use std::sync::Arc;
use super::PackageWatchdogError;

pub const EXPLICIT_HEALTH_CHECK_SERVICE_ACTION: &str =
    "android.service.watchdog.ExplicitHealthCheckService";
pub const BIND_EXPLICIT_HEALTH_CHECK_SERVICE_PERMISSION: &str =
    "android.permission.BIND_EXPLICIT_HEALTH_CHECK_SERVICE";
pub const SYSTEM_USER_ID: i32 = 0;

/// RescueParty and RollbackPackageHealthObserver implement this interface in their own owners.
pub trait PackageHealthObserver: Send + Sync + 'static {
    fn name(&self) -> &str;
    fn is_persistent(&self) -> bool {
        false
    }
    fn may_observe_package(&self, _package_name: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn on_health_check_failed(
        &self,
        package: Option<&VersionedPackage>,
        reason: FailureReason,
        mitigation_count: i32,
    ) -> Result<ObserverImpact, String>;
    fn execute(
        &self,
        package: Option<&VersionedPackage>,
        reason: FailureReason,
        mitigation_count: i32,
    ) -> Result<bool, String>;
    fn on_boot_loop(&self, _mitigation_count: i32)
        -> Result<ObserverImpact, native_framework::native_handler_runtime::CallbackFailure> {
        Ok(ObserverImpact::None)
    }
    fn execute_boot_loop_mitigation(&self, _mitigation_count: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        Ok(false)
    }
}

/// Live PackageManager query. The adapter must try MATCH_ANY_USER and then MATCH_APEX.
pub trait PackageWatchdogPackageAuthority: Send + Sync + 'static {
    fn versioned_package_any_user_then_apex(
        &self,
        package_name: &str,
    ) -> Result<Option<VersionedPackage>, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedHealthCheckService {
    pub package_name: String,
    pub class_name: String,
    pub required_permission: Option<String>,
}

pub trait ExplicitHealthCheckResultCallback<T>: Send + Sync + 'static {
    fn on_result(&self, value: T) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

impl<T, F> ExplicitHealthCheckResultCallback<T> for F
where
    F: Fn(T) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> + Send + Sync + 'static,
{
    fn on_result(&self, value: T) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupportedPackage {
    pub package_name: Option<String>,
    pub health_check_timeout_millis: i64,
}

/// Death-aware Binder proxy for `IExplicitHealthCheckService`.
pub trait ExplicitHealthCheckRemote: Send + Sync + 'static {
    fn set_passed_callback(
        &self,
        callback: Arc<dyn ExplicitHealthCheckResultCallback<Option<String>>>,
    ) -> binder::Result<()>;
    fn get_supported_packages(
        &self,
        callback: Arc<dyn ExplicitHealthCheckResultCallback<Vec<SupportedPackage>>>,
    ) -> binder::Result<()>;
    fn get_requested_packages(
        &self,
        callback: Arc<dyn ExplicitHealthCheckResultCallback<Option<Vec<Option<String>>>>>,
    ) -> binder::Result<()>;
    fn request(&self, package_name: Option<&str>) -> binder::Result<()>;
    fn cancel(&self, package_name: Option<&str>) -> binder::Result<()>;
}

pub trait ExplicitHealthCheckConnectionCallbacks: Send + Sync + 'static {
    fn on_connected(&self, remote: Arc<dyn ExplicitHealthCheckRemote>) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn on_disconnected(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn on_binding_died(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn on_null_binding(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

/// Existing system-server service-binding authority. It must not create a new worker thread.
pub trait ExplicitHealthCheckServiceConnector: Send + Sync + 'static {
    fn bind_as_user(
        &self,
        service: &ResolvedHealthCheckService,
        user_id: i32,
        generation: u64,
        callbacks: Arc<dyn ExplicitHealthCheckConnectionCallbacks>,
    ) -> Result<bool, PackageWatchdogError>;
    fn unbind(&self, generation: u64) -> Result<(), PackageWatchdogError>;
}

pub trait ConnectivityHealthListener: Send + Sync + 'static {
    fn on_network_stack_failure(&self, package_name: String) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

impl<F> ConnectivityHealthListener for F
where
    F: Fn(String) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> + Send + Sync + 'static,
{
    fn on_network_stack_failure(&self, package_name: String) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self(package_name)
    }
}

/// Existing ConnectivityModuleConnector authority.
pub trait ConnectivityModuleHealthAuthority: Send + Sync + 'static {
    fn register_health_listener(
        &self,
        listener: Arc<dyn ConnectivityHealthListener>,
    ) -> Result<Arc<dyn ConnectivityHealthRegistration>, PackageWatchdogError>;
}

pub trait ConnectivityHealthRegistration: Send + Sync + 'static {}

/// Existing Android system-property authority used by BootThreshold and native-crash polling.
pub trait WatchdogSystemProperties: Send + Sync + 'static {
    fn get_i64(&self, name: &str, default_value: i64) -> Result<i64, PackageWatchdogError>;
    fn get_i32(&self, name: &str, default_value: i32) -> Result<i32, PackageWatchdogError>;
    fn get_string(&self, name: &str, default_value: &str) -> Result<String, PackageWatchdogError>;
    fn set(&self, name: &str, value: &str) -> Result<(), PackageWatchdogError>;
}

pub trait WatchdogClock: Send + Sync + 'static {
    fn uptime_millis(&self) -> i64;
}
