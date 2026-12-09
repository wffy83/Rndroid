// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 BackgroundInstallControlService owner.
//!
//! Package remains the source of package facts and PackageInfo projection; UsageStats remains
//! the source of activity events; Permission remains the source of INSTALL_PACKAGES grants.
//! This owner retains only its API-34 foreground-frame and `/data/system/bic/states` authority.

#![allow(missing_docs)]

mod binder_service;
mod persistence;
mod runtime;
mod system_server;

pub use system_server::{
    compose_native_background_install_control, BackgroundInstallBinderCaller,
    BackgroundInstallClock, BackgroundInstallDiagnostics, BackgroundInstallInstallSource,
    BackgroundInstallPackageEffects, BackgroundInstallPackageEventListener,
    BackgroundInstallPackageEventSubscription, BackgroundInstallPermissionEffects,
    BackgroundInstallProperties, BackgroundInstallUsageEvent, BackgroundInstallUsageEventListener,
    BackgroundInstallUsageEventSubscription, BackgroundInstallUsageStatsEffects,
    NativeBackgroundInstallControlSystemServerDependencies,
    UnpublishedNativeBackgroundInstallControlService,
};

/// `Context.BACKGROUND_INSTALL_CONTROL_SERVICE`; this owner replaces the existing authority and
/// does not introduce a Native-only service name.
pub const BACKGROUND_INSTALL_CONTROL_SERVICE_NAME: &str = "background_install_control";
