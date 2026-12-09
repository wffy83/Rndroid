// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/ChangedPackagesTracker.java
// Copyright (C) 2021 The Android Open Source Project

//! PMS ChangedPackagesTracker's process-local change sequence.
//!
//! One instance belongs to the original PackageManagerService, shared by all of its snapshot
//! handles. This is not a persisted generation, a per-client cache, or a replacement owner.

use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct Changes {
    sequence: i32,
    by_user: BTreeMap<u32, BTreeMap<i32, String>>,
    last_by_package: BTreeMap<u32, BTreeMap<String, i32>>,
}

#[derive(Default)]
pub(crate) struct ChangedPackagesTracker {
    changes: Mutex<Changes>,
}

impl ChangedPackagesTracker {
    /// Original updateSequenceNumber: remove the old entry, insert the current sequence for
    /// each user, then increment once for the whole operation, including an empty user list.
    pub(crate) fn update_sequence_number(&self, package: &str, users: &[u32]) {
        let mut changes = self
            .changes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let sequence = changes.sequence;
        for user in users.iter().rev() {
            let previous = changes
                .last_by_package
                .entry(*user)
                .or_default()
                .insert(package.to_owned(), sequence);
            let packages = changes.by_user.entry(*user).or_default();
            if let Some(previous) = previous {
                packages.remove(&previous);
            }
            packages.insert(sequence, package.to_owned());
        }
        changes.sequence = sequence.wrapping_add(1);
    }
}
