// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 Backup owner.
//!
//! This crate is intentionally rooted in `services/backup`: restore-set tokens, transport
//! sessions and restore-at-install work belong to BackupManagerService. The positive Package
//! install token and the corresponding Backup task are process-local and disappear together when
//! `system_server` dies; API 34 has no install-restore crash journal or completion replay.

#[cfg(not(native_services_image))]
extern crate self as native_backup;
#[cfg(not(native_services_image))]
extern crate native_package_install_effects;

mod backup_data;
mod data_changed;
mod full_restore;
mod metadata;
mod restore_at_install;
mod staging;
mod transport;
mod unified_restore;

#[cfg(not(native_services_image))]
pub use backup_data::*;
pub use data_changed::*;
pub use full_restore::*;
pub use metadata::*;
pub use restore_at_install::*;
#[cfg(not(native_services_image))]
pub use staging::*;
#[cfg(not(native_services_image))]
pub use transport::*;
pub use unified_restore::*;
