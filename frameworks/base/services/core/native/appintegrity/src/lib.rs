// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native API 34 App Integrity owner.
//!
//! The public module surface is built in place under this owner directory so the Soong target
//! declared by `Android.bp` always has a concrete Rust root while the remaining owner components
//! are added.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_app_integrity;

pub mod binder_service;
pub mod client;
pub mod codec;
pub mod model;
pub mod persistence;
pub mod runtime;
pub mod system_server;

#[cfg(not(native_services_image))]
pub use client::NativeAppIntegrityClient;
pub use system_server::{
    AppIntegrityConfigurationEffects,
    AppIntegrityPackageEffects,
    AppIntegrityPackageInstallerEffects,
    PackageInstallerAppIntegrityVerificationSource,
};
#[cfg(not(native_services_image))]
pub use system_server::{
    compose_native_app_integrity,
    AppIntegrityStartFailure,
    AppIntegritySettingsEffects,
    AppIntegrityStatsEffects,
    NativeAppIntegrityStatsLogger,
    NativeAppIntegrityPackageInstallerAdapter,
    NativeAppIntegritySystemServerDependencies,
    UnpublishedNativeAppIntegrityService,
};

/// API 34 `Context.APP_INTEGRITY_SERVICE`; registered once by the real SystemServer host.
pub const APP_INTEGRITY_SERVICE_NAME: &str = "app_integrity";
