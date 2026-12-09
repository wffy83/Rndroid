// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/Permission/PermissionController/src/com/android/permissioncontroller/permission/utils/PermissionMapping.kt
// Copyright (C) 2022 The Android Open Source Project

//! PermissionMapping's mutable platform additions, shared by this PermissionController process.
//! Static API-34 mappings remain in the existing pure planner; Health does not copy that table.
#[cfg(native_services_image)]
use native_framework::native_log_output;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

const HEALTH_GROUP: &str = "android.permission-group.HEALTH";

#[derive(Default)]
struct Additions {
    by_permission: BTreeMap<String, String>,
    by_group: BTreeMap<String, Vec<String>>,
    health: BTreeSet<String>,
}

/// Original PermissionMapping state, not a Service-local captured set.
#[derive(Default)]
pub struct PermissionMapping {
    additions: Mutex<Additions>,
}

impl PermissionMapping {
    /// One process instance in the PermissionController image, shared by Application/Services.
    pub fn process_shared() -> Arc<Self> {
        static INSTANCE: Mutex<Option<Arc<PermissionMapping>>> = Mutex::new(None);
        let mut instance = INSTANCE.lock().unwrap_or_else(|error| error.into_inner());
        Arc::clone(instance.get_or_insert_with(|| Arc::new(Self::default())))
    }

    /// PermissionMapping.kt315: empty input does not clear prior state; nonempty input replaces
    /// the group's list, but prior permission/group entries and the Health set are cumulative.
    pub fn add_health_permissions(&self, permissions: &[String]) {
        if permissions.is_empty() {
            #[cfg(target_os = "android")]
            native_log_output::warning(native_log_output::MAIN, "PermissionMapping",
                "No health connect permissions found.");
            return;
        }
        let mut state = self.additions.lock().unwrap_or_else(|error| error.into_inner());
        state.by_group.insert(HEALTH_GROUP.to_owned(), Vec::new());
        for permission in permissions {
            state.by_permission.insert(permission.clone(), HEALTH_GROUP.to_owned());
            state.by_group.get_mut(HEALTH_GROUP).unwrap().push(permission.clone());
            state.health.insert(permission.clone());
        }
    }

    /// Current mutable platform membership; no snapshot is captured by AsyncTask/retry objects.
    pub fn contains(&self, permission: &str) -> bool {
        self.additions.lock().unwrap_or_else(|error| error.into_inner())
            .by_permission.contains_key(permission)
    }

    /// Read one original permission-group lookup, releasing the internal guard before owner IPC.
    pub fn group(&self, permission: &str) -> Option<String> {
        self.additions.lock().unwrap_or_else(|error| error.into_inner())
            .by_permission.get(permission).cloned()
    }

    /// Existing pure timeout planner reads the shared mapping; action must not perform IPC.
    pub fn with_groups<T>(&self, action: impl FnOnce(&BTreeMap<String, String>) -> T) -> T {
        action(&self.additions.lock().unwrap_or_else(|error| error.into_inner()).by_permission)
    }
}
