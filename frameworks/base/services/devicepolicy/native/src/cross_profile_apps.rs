// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DPMS facts consumed by the API-34 CrossProfileApps owner.

#[cfg(target_os = "android")]
use native_framework::native_intent;

use super::app_ops_management::DevicePolicyAppOpsResetDefaultsBinding;
use super::{require_recovered_local_service, ProductionState};
use crate::native_device_policy_state::DevicePolicyAuthority;
use native_intent::ComponentName;
use std::sync::{Arc, Mutex};

/// Live, zero-cache projection of DPMS owner state and framework default package resources.
#[derive(Clone)]
pub struct NativeDevicePolicyCrossProfileAppsProjection {
    authority: Arc<DevicePolicyAuthority>,
    defaults: DevicePolicyAppOpsResetDefaultsBinding,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyCrossProfileAppsProjection {
    pub(in crate::native_device_policy_service) fn new(
        authority: Arc<DevicePolicyAuthority>,
        defaults: DevicePolicyAppOpsResetDefaultsBinding,
        publication: Arc<Mutex<ProductionState>>,
    ) -> Self {
        Self {
            authority,
            defaults,
            publication,
        }
    }

    /// Requires DPMS's recovered local service and a current RRO-resolved default package set.
    pub fn ensure_ready(&self) -> Result<(), String> {
        require_recovered_local_service(&self.publication)?;
        self.defaults.require_available()
    }

    /// `DevicePolicyManagerInternal.getAllCrossProfilePackages` for the reached no-owner boot
    /// state. A later profile-owner state is rejected until its User profile-group projection is
    /// attached; it is never approximated by scanning all DPMS users.
    pub fn all_cross_profile_packages(&self, _user_id: u32) -> Result<Vec<String>, String> {
        self.ensure_ready()?;
        if self.authority.has_profile_owner_for_local_service() {
            return Err(
                "DevicePolicy CrossProfileApps profile-group admin projection is not attached"
                    .to_owned(),
            );
        }
        self.defaults.default_cross_profile_packages()
    }

    /// `DevicePolicyManagerInternal.getDefaultCrossProfilePackages` from current Resources.
    pub fn default_cross_profile_packages(&self) -> Result<Vec<String>, String> {
        self.ensure_ready()?;
        self.defaults.default_cross_profile_packages()
    }

    /// Live profile-owner component lookup under CrossProfileApps' existing cleared identity.
    pub fn profile_owner(&self, user_id: u32) -> Result<Option<ComponentName>, String> {
        self.ensure_ready()?;
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        Ok(self
            .authority
            .profile_owner_component_for_local_service(user_id))
    }
}
