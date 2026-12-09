// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process background-start privileges shared by the ActivityManager component owners.
//!
//! This is the Native value form of API-34 `android.app.BackgroundStartPrivileges`. It remains
//! inside the ActivityManager owner: PendingIntent creates grants, Broadcast and ActiveServices
//! consume them, ProcessRecord retains active grants, and D04's ActivityTaskManager projection may
//! inspect them. It is not an application ABI or a general runtime facility.

#![allow(missing_docs)]

use binder::SpIBinder;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackgroundStartPrivileges {
    None,
    AllowForegroundService,
    AllowBackgroundActivity {
        originating_token: Option<SpIBinder>,
    },
}

impl Default for BackgroundStartPrivileges {
    fn default() -> Self {
        Self::None
    }
}

impl BackgroundStartPrivileges {
    pub fn allow_background_activity_starts(originating_token: Option<SpIBinder>) -> Self {
        Self::AllowBackgroundActivity { originating_token }
    }

    pub fn allows_background_activity_starts(&self) -> bool {
        matches!(self, Self::AllowBackgroundActivity { .. })
    }

    pub fn allows_background_fgs_starts(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn allows_any(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn originating_token(&self) -> Option<&SpIBinder> {
        match self {
            Self::AllowBackgroundActivity { originating_token } => originating_token.as_ref(),
            Self::None | Self::AllowForegroundService => None,
        }
    }

    /// AOSP union semantics retain an origin only when both non-empty grants have the same origin.
    pub fn merge(&self, other: &Self) -> Self {
        if matches!(other, Self::None) {
            return self.clone();
        }
        if matches!(self, Self::None) {
            return other.clone();
        }
        if !self.allows_background_activity_starts() && !other.allows_background_activity_starts() {
            return Self::AllowForegroundService;
        }
        let originating_token = if self.originating_token() == other.originating_token() {
            self.originating_token().cloned()
        } else {
            None
        };
        Self::AllowBackgroundActivity { originating_token }
    }
}

#[derive(Clone)]
pub(crate) enum BackgroundStartPrivilegeEntity {
    Broadcast(u64),
    // Original ServiceRecord is the Binder entity itself. Retain the whole same
    // record allocation as the key, not an ID that could route to a replacement.
    Service(std::sync::Arc<super::services::ServiceRecordAllocation>),
}

impl BackgroundStartPrivilegeEntity {
    fn identity_hash(&self) -> i32 {
        match self {
            Self::Broadcast(id) => *id as i32,
            Self::Service(record) => std::sync::Arc::as_ptr(record) as usize as i32,
        }
    }
    fn ordering_key(&self) -> (u8, u64) {
        match self { Self::Broadcast(id) => (0, *id),
            Self::Service(record) => (1, std::sync::Arc::as_ptr(record) as usize as u64) }
    }
}
impl std::fmt::Debug for BackgroundStartPrivilegeEntity {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Broadcast(id) => output.debug_tuple("Broadcast").field(id).finish(),
            Self::Service(record) => output.debug_tuple("Service").field(&std::sync::Arc::as_ptr(record)).finish() }
    }
}
impl PartialEq for BackgroundStartPrivilegeEntity {
    fn eq(&self, other: &Self) -> bool { self.ordering_key() == other.ordering_key() }
}
impl Eq for BackgroundStartPrivilegeEntity {}
impl PartialOrd for BackgroundStartPrivilegeEntity {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) }
}
impl Ord for BackgroundStartPrivilegeEntity {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering { self.ordering_key().cmp(&other.ordering_key()) }
}

/// ProcessRecord's original ArrayMap and its lazily invalidated merged value.
/// Signed identity-hash order and insertion order for collisions match ArrayMap.
#[derive(Default)]
pub(crate) struct ProcessBackgroundStartPrivileges {
    entries: Vec<(BackgroundStartPrivilegeEntity, BackgroundStartPrivileges)>,
    merged: Option<BackgroundStartPrivileges>,
}

impl ProcessBackgroundStartPrivileges {
    pub(crate) fn insert(&mut self, entity: BackgroundStartPrivilegeEntity,
        privileges: BackgroundStartPrivileges)
        -> Option<(BackgroundStartPrivilegeEntity, BackgroundStartPrivileges)> {
        self.merged = None;
        if let Some(index) = self.entries.iter().position(|entry| entry.0 == entity) {
            Some(std::mem::replace(&mut self.entries[index], (entity, privileges)))
        } else {
            let hash = entity.identity_hash();
            let index = self.entries.iter().position(|entry| entry.0.identity_hash() > hash)
                .unwrap_or(self.entries.len());
            self.entries.insert(index, (entity, privileges));
            None
        }
    }

    pub(crate) fn remove_entry(&mut self, entity: &BackgroundStartPrivilegeEntity)
        -> Option<(BackgroundStartPrivilegeEntity, BackgroundStartPrivileges)> {
        let index = self.entries.iter().position(|entry| &entry.0 == entity)?;
        self.merged = None;
        Some(self.entries.remove(index))
    }

    pub(crate) fn merged(&mut self) -> BackgroundStartPrivileges {
        if self.merged.is_none() {
            self.merged = Some(self.entries.iter().rev().fold(BackgroundStartPrivileges::None,
                |merged, entry| merged.merge(&entry.1)));
        }
        self.merged.as_ref().unwrap().clone()
    }
}
