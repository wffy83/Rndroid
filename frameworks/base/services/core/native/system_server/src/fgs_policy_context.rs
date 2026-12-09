// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Integration-only references for ForegroundServiceTypePolicy's original query owners.
//! Decisions, flags and custom permission slots remain in the shared Framework library.
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use native_framework::native_fgs_type_policy_client::*;
use crate::native_platform_compat_runtime::CompatAuthority;
use native_settings_client::NativeDeviceConfigClient;
use std::sync::Arc;

pub(crate) struct FgsPolicyContext {
    pub context: NativeApplicationContext,
    pub compat: Arc<CompatAuthority>,
    pub config: NativeDeviceConfigClient,
}
impl crate::native_activity_manager_runtime::services::ActiveServicesSystemContext for FgsPolicyContext {
    fn attention_service_package_name(&self) -> Result<Option<String>, String> {
        self.context.package_manager().map_err(|e| e.to_string())?
            .ok_or_else(|| "AMS Context PackageManager is null".to_owned())?
            .attention_service_package_name().map_err(|e| e.to_string())
    }
    fn system_captions_service_package_name(&self) -> Result<Option<String>, String> {
        self.context.package_manager().map_err(|e| e.to_string())?
            .ok_or_else(|| "AMS Context PackageManager is null".to_owned())?
            .system_captions_service_package_name().map_err(|e| e.to_string())
    }
}
impl Context for FgsPolicyContext {
    fn query(
        &self,
        caller: &Caller<'_>,
        operation: i32,
        number: i64,
        name: &str,
    ) -> Result<i64, String> {
        match operation {
            PREFLIGHT => self
                .context
                .check_permission_preflight(name, caller.pid, caller.uid, Some(caller.package))
                .map(i64::from)
                .map_err(|e| e.to_string()),
            PERMISSION_OP => native_framework::native_appops_framework_client::permission_to_op_code(Some(name))
                .map(i64::from)
                .map_err(|e| e.to_string()),
            CHANGE_ENABLED => self
                .compat
                .is_change_enabled_by_uid(number, caller.uid)
                .map(i64::from)
                .map_err(|e| e.to_string()),
            CONFIG_BOOL => self
                .config
                .get_boolean_snapshot("activity_manager", name, number != 0)
                .map(|snapshot| i64::from(snapshot.value))
                .map_err(|e| e.to_string()),
            ROLE_HOLDER => {
                let role = self
                    .context
                    .role_manager()
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "RoleManager is null".to_owned())?;
                role.role_holders_as_user(name, caller.uid / 100_000)
                    .map(|holders| i64::from(holders.iter().any(|holder| holder == caller.package)))
                    .map_err(|e| e.to_string())
            }
            // Not returned permission denials. Do not replace original Context manager
            // construction/raw-op or USB enumeration/hasPermission with local snapshots.
            RAW_OP => {
                let manager = self
                    .context
                    .appops_manager()
                    .map_err(|e| format!("{e:?}"))?
                    .ok_or_else(|| "AppOpsManager is null".to_owned())?;
                manager
                    .unsafe_check_op_raw_no_throw(
                        i32::try_from(number)
                            .map_err(|_| "AppOps operation exceeds i32".to_owned())?,
                        caller.uid,
                        caller.package,
                    )
                    .map(i64::from)
                    .map_err(|e| format!("{e:?}"))
            }
            USB_DEVICE | USB_ACCESSORY => {
                Err("FGS Context UsbManager permission path unfinished".into())
            }
            _ => unreachable!("FGS Context operation"),
        }
    }
}
