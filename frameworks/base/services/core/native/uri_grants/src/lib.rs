// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `UriGrantsManagerService` shared Native authority.
//!
//! This owner stores URI grants once for every AMS/ATMS, service, broadcast, clipboard and
//! ContentProvider consumer. Package, Permission, User and provider dynamic-permission facts are
//! injected and are never cached here. Persistence remains `/data/system/urigrants.xml` using
//! Android Binary XML/text-XML compatibility and `AtomicFile` recovery.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_uri_grants;

mod authority;
mod model;
mod persistence;
#[cfg(target_os = "android")]
mod permission_owner;

pub use authority::*;
pub use model::*;
pub use persistence::UriGrantsStore;
#[cfg(target_os = "android")]
pub use permission_owner::{UriPermissionOwner, UriPermissionOwnerReference};
