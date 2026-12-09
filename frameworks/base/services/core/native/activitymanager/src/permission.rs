// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityManager-owned component and global permission decision path.
//!
//! API-34 keeps the process-PID override and manifest `deniedPermissions` projection in
//! ActivityManager, then delegates only the final UID permission lookup to Package/Permission.
//! The delegate is attached after PackageManager starts; callers before that point fail instead
//! of observing a fabricated permission result.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

const PER_USER_RANGE: i32 = 100_000;
const ROOT_APP_ID: i32 = 0;
const SYSTEM_APP_ID: i32 = 1_000;
const FIRST_APP_ZYGOTE_ISOLATED_UID: i32 = 90_000;
const LAST_ISOLATED_UID: i32 = 99_999;
const BROADCAST_OPTION_INTERACTIVE: &str = "android.permission.BROADCAST_OPTION_INTERACTIVE";
const BROADCAST_STICKY: &str = "android.permission.BROADCAST_STICKY";
const PHONE_APP_ID: i32 = 1_001;
const BLUETOOTH_APP_ID: i32 = 1_002;
const NFC_APP_ID: i32 = 1_027;
const SE_APP_ID: i32 = 1_068;
const NETWORK_STACK_APP_ID: i32 = 1_073;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Package/Permission's narrow implementation of `IPackageManager.checkUidPermission`.
pub trait ActivityManagerUidPermissionSource: Send + Sync {
    /// Returns the permission result for one full Android UID.
    fn check_uid_permission(&self, permission: &str, uid: i32) -> Result<bool, String>;
}

#[derive(Default)]
struct PermissionState {
    uid_permission_source: Option<Arc<dyn ActivityManagerUidPermissionSource>>,
    denied_permissions_by_pid: BTreeMap<i32, BTreeSet<String>>,
}

/// Native mechanical translation of `ActivityManagerService.checkComponentPermission`.
pub struct ActivityManagerPermissionAuthority {
    service_pid: i32,
    state: Mutex<PermissionState>,
}

impl ActivityManagerPermissionAuthority {
    /// Creates the AMS permission projection for the system-server PID.
    pub fn new(service_pid: i32) -> Self {
        Self {
            service_pid,
            state: Mutex::new(PermissionState::default()),
        }
    }

    /// Attaches Package/Permission after its state has been restored.
    ///
    /// A process has one PackageManager authority. Replacing it in place could mix permission
    /// generations across live Binder calls, so a second attachment is rejected.
    pub fn attach_uid_permission_source(
        &self,
        source: Arc<dyn ActivityManagerUidPermissionSource>,
    ) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        if state.uid_permission_source.is_some() {
            return Err("ActivityManager UID-permission source is already attached".to_owned());
        }
        state.uid_permission_source = Some(source);
        Ok(())
    }

    /// Publishes the manifest-denied permissions when ProcessList maps a PID.
    pub fn process_mapped<I, S>(&self, pid: i32, denied_permissions: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let denied_permissions = denied_permissions
            .into_iter()
            .map(Into::into)
            .collect::<BTreeSet<_>>();
        let mut state = lock_unpoisoned(&self.state);
        if denied_permissions.is_empty() {
            state.denied_permissions_by_pid.remove(&pid);
        } else {
            state
                .denied_permissions_by_pid
                .insert(pid, denied_permissions);
        }
    }

    /// Drops the process projection after ProcessList successfully unmaps the matching PID.
    pub fn process_unmapped(&self, pid: i32) {
        lock_unpoisoned(&self.state)
            .denied_permissions_by_pid
            .remove(&pid);
    }

    /// Public `IActivityManager.checkPermission`: a null global permission is always denied.
    pub fn check_permission(
        &self,
        permission: Option<&str>,
        pid: i32,
        uid: i32,
    ) -> Result<bool, String> {
        let Some(permission) = permission else {
            return Ok(false);
        };
        self.check_component_permission(Some(permission), pid, uid, -1, true)
    }

    /// AMS component check with API-34's exact short-circuit order.
    pub fn check_component_permission(
        &self,
        permission: Option<&str>,
        pid: i32,
        uid: i32,
        owning_uid: i32,
        exported: bool,
    ) -> Result<bool, String> {
        if pid == self.service_pid {
            return Ok(true);
        }

        let source = {
            let state = lock_unpoisoned(&self.state);
            if permission.map_or(false, |permission| {
                state
                    .denied_permissions_by_pid
                    .get(&pid)
                    .map_or(false, |denied| denied.contains(permission))
            }) {
                return Ok(false);
            }
            state.uid_permission_source.clone()
        };

        let app_id = uid % PER_USER_RANGE;
        if app_id == ROOT_APP_ID || app_id == SYSTEM_APP_ID {
            return Ok(true);
        }
        if uid > 0 && (FIRST_APP_ZYGOTE_ISOLATED_UID..=LAST_ISOLATED_UID).contains(&app_id) {
            return Ok(false);
        }
        if owning_uid >= 0 && app_id == owning_uid % PER_USER_RANGE {
            return Ok(true);
        }
        if !exported {
            return Ok(false);
        }
        let Some(permission) = permission else {
            return Ok(true);
        };
        source
            .ok_or_else(|| "ActivityManager UID-permission source is not attached".to_owned())?
            .check_uid_permission(permission, uid)
    }
}

impl super::process::ProcessPermissionProjection for ActivityManagerPermissionAuthority {
    fn process_mapped(&self, pid: i32, denied_permissions: &[String]) {
        ActivityManagerPermissionAuthority::process_mapped(
            self,
            pid,
            denied_permissions.iter().cloned(),
        );
    }

    fn process_unmapped(&self, pid: i32) {
        ActivityManagerPermissionAuthority::process_unmapped(self, pid);
    }
}

impl super::services::ServicePermissionSource for ActivityManagerPermissionAuthority {
    fn check_component_permission(
        &self,
        permission: Option<&str>,
        calling_pid: i32,
        calling_uid: u32,
        owning_uid: u32,
        exported: bool,
    ) -> Result<bool, String> {
        let calling_uid = i32::try_from(calling_uid)
            .map_err(|_| format!("Android UID {calling_uid} exceeds the signed range"))?;
        let owning_uid = i32::try_from(owning_uid)
            .map_err(|_| format!("Android UID {owning_uid} exceeds the signed range"))?;
        ActivityManagerPermissionAuthority::check_component_permission(
            self,
            permission,
            calling_pid,
            calling_uid,
            owning_uid,
            exported,
        )
    }

    fn check_uid_permission(&self, permission: &str, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        ActivityManagerPermissionAuthority::check_component_permission(
            self,
            Some(permission),
            -1,
            uid,
            -1,
            true,
        )
    }
}

impl ActivityManagerPermissionAuthority {
    /// Original AMS option provenance gate, shared by Binder ingress and PendingIntent send.
    pub fn enforce_broadcast_option_permissions(&self, sender_pid: i32, sender_uid: u32,
        alarm: bool, interactive: bool) -> Result<(), String>
    {
        if sender_uid == SYSTEM_APP_ID as u32 { return Ok(()); }
        if alarm { return Err("Non-system callers may not flag broadcasts as alarm".to_owned()); }
        if interactive && !self.check_permission(Some(BROADCAST_OPTION_INTERACTIVE), sender_pid,
            i32::try_from(sender_uid).map_err(|_| format!("Android UID {sender_uid} exceeds the signed range"))?)?
        {
            return Err(format!("broadcast option interactive requires {BROADCAST_OPTION_INTERACTIVE}"));
        }
        Ok(())
    }
}

impl super::broadcast::BroadcastPermissionSource for ActivityManagerPermissionAuthority {
    fn can_temporarily_allowlist(&self, real_pid: i32, real_uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(real_uid)
            .map_err(|_| format!("Android UID {real_uid} exceeds the signed range"))?;
        for permission in [
            "android.permission.CHANGE_DEVICE_IDLE_TEMP_WHITELIST",
            "android.permission.START_ACTIVITIES_FROM_BACKGROUND",
            "android.permission.START_FOREGROUND_SERVICES_FROM_BACKGROUND",
        ] {
            if self.check_component_permission(Some(permission), real_pid, uid, -1, true)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn can_send_protected_broadcast(
        &self,
        _calling_pid: i32,
        calling_uid: u32,
        caller_persistent: bool,
        _action: Option<&str>,
    ) -> Result<bool, String> {
        // ActivityManagerService.broadcastIntentLocked treats these platform identities and any
        // live persistent ProcessRecord as system callers. This is deliberately not a manifest
        // permission check: protected-broadcast authority is Package-owned declaration state and
        // the sender class is the fixed AMS rule below.
        let app_id = i32::try_from(calling_uid % PER_USER_RANGE as u32)
            .map_err(|_| format!("Android UID {calling_uid} exceeds the signed range"))?;
        Ok(caller_persistent
            || matches!(
                app_id,
                ROOT_APP_ID
                    | SYSTEM_APP_ID
                    | PHONE_APP_ID
                    | BLUETOOTH_APP_ID
                    | NFC_APP_ID
                    | SE_APP_ID
                    | NETWORK_STACK_APP_ID
            ))
    }

    fn can_send_sticky_broadcast(
        &self,
        calling_pid: i32,
        calling_uid: u32,
    ) -> Result<bool, String> {
        let calling_uid = i32::try_from(calling_uid)
            .map_err(|_| format!("Android UID {calling_uid} exceeds the signed range"))?;
        self.check_permission(Some(BROADCAST_STICKY), calling_pid, calling_uid)
    }
}

impl super::pending_intent::PendingIntentBroadcastOptionsPolicy
    for ActivityManagerPermissionAuthority
{
    fn enforce_broadcast_options(
        &self,
        sender_pid: i32,
        sender_uid: u32,
        options: &super::pending_intent::PendingIntentOptions,
    ) -> Result<(), String> {
        self.enforce_broadcast_option_permissions(sender_pid, sender_uid,
            options.alarm_broadcast, options.interactive_broadcast)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestUidPermissions {
        calls: AtomicUsize,
    }

    impl ActivityManagerUidPermissionSource for TestUidPermissions {
        fn check_uid_permission(&self, permission: &str, uid: i32) -> Result<bool, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(permission == "android.permission.ALLOWED" && uid == 10_042)
        }
    }

    #[test]
    fn component_permission_short_circuits_in_aosp_order() {
        let source = Arc::new(TestUidPermissions {
            calls: AtomicUsize::new(0),
        });
        let authority = ActivityManagerPermissionAuthority::new(42);
        authority
            .attach_uid_permission_source(source.clone())
            .unwrap();
        authority.process_mapped(7, ["android.permission.DENIED"]);
        authority.process_mapped(42, ["android.permission.DENIED"]);

        assert!(!authority.check_permission(None, 42, 10_042).unwrap());
        assert!(authority
            .check_component_permission(None, 42, 10_042, -1, false)
            .unwrap());
        assert!(!authority
            .check_component_permission(Some("android.permission.DENIED"), 7, 0, 0, true,)
            .unwrap());
        assert!(authority
            .check_component_permission(Some("android.permission.DENIED"), 42, 10_042, -1, true,)
            .unwrap());
        assert!(authority
            .check_component_permission(Some("anything"), 8, 1_101_000, -1, false)
            .unwrap());
        assert!(!authority
            .check_component_permission(Some("anything"), 8, 1_099_123, 99_123, true)
            .unwrap());
        assert!(authority
            .check_component_permission(Some("anything"), 8, 210_042, 10_042, false)
            .unwrap());
        assert!(!authority
            .check_component_permission(Some("anything"), 8, 10_042, -1, false)
            .unwrap());
        assert!(authority
            .check_component_permission(None, 8, 10_042, -1, true)
            .unwrap());
        assert!(authority
            .check_permission(Some("android.permission.ALLOWED"), 8, 10_042)
            .unwrap());
        assert!(!authority
            .check_permission(Some("android.permission.OTHER"), 8, 10_042)
            .unwrap());
        assert_eq!(source.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn permission_source_is_required_only_at_the_package_delegate_boundary() {
        let authority = ActivityManagerPermissionAuthority::new(42);
        assert!(authority.check_permission(Some("anything"), 8, 0).unwrap());
        assert!(!authority
            .check_permission(Some("anything"), 8, 99_123)
            .unwrap());
        assert!(authority
            .check_permission(Some("anything"), 8, 10_042)
            .unwrap_err()
            .contains("not attached"));

        authority
            .attach_uid_permission_source(Arc::new(TestUidPermissions {
                calls: AtomicUsize::new(0),
            }))
            .unwrap();
        assert!(authority
            .attach_uid_permission_source(Arc::new(TestUidPermissions {
                calls: AtomicUsize::new(0),
            }))
            .unwrap_err()
            .contains("already attached"));
    }
}
