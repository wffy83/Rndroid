// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CrossProfileApps' direct DevicePolicyEventLogger-equivalent stats route.

use crate::native_cross_profile_apps_owner::{CrossProfileAppsMetric, CrossProfileAppsMetricsSource};

const GET_TARGET_USER_PROFILES: i32 = 125;
const START_ACTIVITY_AS_USER: i32 = 126;
const SET_INTERACT_ACROSS_PROFILES_APP_OP: i32 = 139;
const START_ACTIVITY_BY_INTENT: i32 = 150;

extern "C" {
    fn native_cross_profile_apps_log_device_policy_event(
        event_id: i32,
        package_name: *const u8,
        package_name_length: usize,
        integer_value: i32,
        boolean_value: bool,
    );
}

/// Stateless projection to the generated `DEVICE_POLICY_EVENT` stats writer.
pub struct NativeCrossProfileAppsMetricsSource;

impl CrossProfileAppsMetricsSource for NativeCrossProfileAppsMetricsSource {
    fn ensure_cross_profile_apps_metrics_ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn log_cross_profile_apps_event(&self, event: CrossProfileAppsMetric) {
        let (event_id, package_name, integer_value, boolean_value) = match event {
            CrossProfileAppsMetric::GetTargetUserProfiles { package_name } => {
                (GET_TARGET_USER_PROFILES, package_name, 0, false)
            }
            CrossProfileAppsMetric::StartActivityAsUser { package_name } => {
                (START_ACTIVITY_AS_USER, package_name, 0, false)
            }
            CrossProfileAppsMetric::StartActivityByIntent {
                package_name,
                calling_user_is_managed_profile,
            } => (
                START_ACTIVITY_BY_INTENT,
                package_name,
                0,
                calling_user_is_managed_profile,
            ),
            CrossProfileAppsMetric::SetInteractAcrossProfilesAppOp {
                package_name,
                new_mode,
                app_declares_cross_profile,
            } => (
                SET_INTERACT_ACROSS_PROFILES_APP_OP,
                package_name,
                new_mode.0,
                app_declares_cross_profile,
            ),
        };
        // SAFETY: the byte slice remains live for the synchronous stats write; the bridge copies
        // it into the protobuf payload and retains no pointer.
        unsafe {
            native_cross_profile_apps_log_device_policy_event(
                event_id,
                package_name.as_ptr(),
                package_name.len(),
                integer_value,
                boolean_value,
            )
        }
    }
}
