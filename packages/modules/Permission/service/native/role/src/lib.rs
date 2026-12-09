// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Android 14 Role authority state and persistence.
//!
//! This crate stays in the Permission module's Role owner. It models the per-user state and the
//! exact `roles.xml` recovery contract; controller policy, Binder authorization, shared Handler
//! placement, and product consumers are separate Role-owned layers.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_role_state;

pub mod legacy;
pub mod persistence;
pub mod state;

pub use legacy::{
    NativeRoleLegacyPlatformStateSource, RoleLegacyPackageSource, RoleLegacyResourceSource,
    RoleLegacySecureSettingsSource,
};
pub use persistence::{RoleRecord, RolesFiles, RolesReadError, RolesState};
#[cfg(not(native_services_image))]
pub use persistence::{RolesRead, RolesReadSource, RolesWriteReport};
pub use state::{
    LegacyRoleStateSource,
    PlatformLegacyRoleStateAdapter,
    RoleHolderMutation,
    RoleLegacyPlatformStateSource,
    RoleUserState,
    RoleUserStateError,
    RoleUserStateLoadError,
    RoleUserStateMutation,
};
#[cfg(not(native_services_image))]
pub use state::{LegacyRoleFileState, LoadedRoleUserState, VERSION_UNDEFINED};
