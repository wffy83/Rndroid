// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 LauncherAppsService owner.
//!
//! This crate owns LauncherApps policy, callback filtering, Binder transport, and its exact
//! SystemServer composition. Package/User/Permission/Shortcut/PackageInstaller/D03/D04 remain
//! separate authorities and are consumed solely through narrow typed owner edges.

#![allow(missing_docs)]

mod authority;
mod binder_service;
mod model;
mod system_server;
mod wire;
#[cfg(target_os = "android")]
mod shortcut_callbacks;
#[cfg(target_os = "android")]
pub use shortcut_callbacks::LauncherAppsShortcutAdapter;
#[cfg(target_os = "android")]
mod user_policy;
#[cfg(target_os = "android")]
pub use user_policy::{LauncherAppsUserAdapter, LauncherAppsDevicePolicyAdapter};
#[cfg(target_os = "android")]
mod broadcasts;
#[cfg(target_os = "android")]
pub use broadcasts::LauncherAppsBroadcastAdapter;
#[cfg(target_os = "android")]
mod package_access;
#[cfg(target_os = "android")]
pub use package_access::LauncherAppsPackageAdapter;
#[cfg(target_os = "android")]
mod context_reads;
#[cfg(target_os = "android")]
pub use context_reads::{LauncherAppsPermissionAdapter, LauncherAppsSettingsAdapter};
#[cfg(target_os = "android")]
mod installer_access;
#[cfg(target_os = "android")]
pub use installer_access::LauncherAppsInstallerAdapter;
#[cfg(target_os = "android")]
mod production;
#[cfg(target_os = "android")]
pub use production::LauncherAppsLifecycle;

pub use model::*;
pub use system_server::NativeLauncherAppsSystemServer;
