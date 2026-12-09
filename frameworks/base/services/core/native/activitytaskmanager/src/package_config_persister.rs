// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/PackageConfigPersister.java
// Copyright (C) 2021 The Android Open Source Project

//! PackageConfigPersister's unstarted constructor state on TaskSupervisor's one queue.

use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use crate::native_wm_persister_queue::PersisterQueue;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::fs;
use native_framework::native_handler_runtime::CallbackFailure;

#[allow(dead_code)]
struct PackageConfigRecord {
    name: String,
    user_id: i32,
    night_mode: Option<i32>,
    // No record is created in the constructor. Later load/update must use Android LocaleList.
    locale_tags: Option<String>,
    grammatical_gender: Option<i32>,
}

#[allow(dead_code)]
struct Records {
    pending_write: BTreeMap<i32, HashMap<String, PackageConfigRecord>>,
    modified: BTreeMap<i32, HashMap<String, PackageConfigRecord>>,
}

/// User-package load/update and XML queue items run only from later reached callbacks.
#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct PackageConfigPersister {
    queue: Arc<PersisterQueue>,
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    // Original mLock protects both SparseArray<HashMap> instances.
    records: Mutex<Records>,
}

impl PackageConfigPersister {
    /// Second USER_UNLOCK_MSG load, under the same ATMS mGlobalLock and this persister's mLock.
    /// `listFiles()==null` is the original empty result; a real configuration XML must not be
    /// skipped until its LocaleList/Configuration owner path is paired.
    pub(in crate::native_activity_task_manager) fn load_user_packages(&self, user_id: i32)
        -> Result<(), CallbackFailure> {
        let _records = self.records.lock().map_err(|_|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "PackageConfigPersister mLock poisoned")))?;
        let dir = native_framework::native_environment_root::data_platform_path()
            .map_err(CallbackFailure::new)?.join("system_ce").join(user_id.to_string())
            .join("package_configs");
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries {
                let entry = entry.map_err(CallbackFailure::new)?;
                if entry.file_name().to_string_lossy().ends_with("_config.xml") {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        format!("PackageConfigPersister.loadUserPackages XML restoration is not paired for {}",
                            entry.path().display()))));
                }
            }
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn construct(queue: Arc<PersisterQueue>) -> Self {
        Self {
            queue,
            service: Mutex::new(Weak::new()),
            records: Mutex::new(Records {
                pending_write: BTreeMap::new(),
                modified: BTreeMap::new(),
            }),
        }
    }

    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service;
    }

    /// Original WPC constructor's final call. At `setSystemProcess` the modified table has not
    /// yet been loaded by `loadRecentTasksForUser`, so lookup under this Persister's own mLock
    /// returns no record. If a later app process reaches a persisted record before the
    /// ConfigurationContainer override path is migrated, fail explicitly rather than silently
    /// dropping its night/locales/gender fields.
    pub(in crate::native_activity_task_manager) fn update_config_if_needed(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), String> {
        let records = self
            .records
            .lock()
            .map_err(|_| "PackageConfigPersister mLock poisoned".to_owned())?;
        if records
            .modified
            .get(&user_id)
            .and_then(|user| user.get(package_name))
            .is_some()
        {
            return Err(
                "PackageConfigPersister app-specific ConfigurationContainer override is unfinished"
                    .to_owned(),
            );
        }
        Ok(())
    }
}
