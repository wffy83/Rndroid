// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Package owner state primitives.
//!
//! This crate deliberately models Android package facts, not the Java `PackageManager` object
//! graph. The package authority can publish immutable snapshots of these values to its Binder
//! implementations while install and user-state transactions build the next snapshot.

#[cfg(not(native_services_image))]
extern crate self as native_package_state;
#[cfg(not(native_services_image))]
extern crate native_system_config;

#[cfg(target_os = "android")]
pub use native_framework::android_binary_xml as abx;
#[cfg(not(target_os = "android"))]
pub use android_binary_xml as abx;
pub mod abi;
pub mod android_collections;
pub mod apps_filter;
pub mod boot;
pub mod component_resolver;
pub mod features;
pub mod install;
pub mod manifest;
#[cfg(target_os = "android")]
pub mod package_boot_facts;
pub mod package_list;
pub mod removal;
#[cfg(not(target_os = "android"))]
pub mod resilient;
#[cfg(all(target_os = "android", not(native_services_image)))]
pub use native_pm_resilient_file as resilient;
#[cfg(native_services_image)]
pub(crate) use crate::native_pm_resilient_file as resilient;
pub mod resources;
pub mod role_state_hash;
pub mod scanner;
pub mod selinux_mmac;
pub mod settings;
pub mod shared_libraries;
pub mod signing;
pub mod staging;
pub mod uid_state;
pub mod user_state;
pub mod visibility;
