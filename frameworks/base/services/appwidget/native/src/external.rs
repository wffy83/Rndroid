// Copyright 2026 The Android Open Source Project
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//      http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Narrow contracts to existing Package/User/Policy/Broadcast/AtomicFile/Looper owners.

use crate::model::{ComponentName, HostKey, ProviderKey, Uid, UserId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallerIdentity {
    pub uid: Uid,
    pub pid: u32,
    pub user_id: UserId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    ReadBackup,
    BeginRestore,
    ApplyRestore,
    FinishRestore,
    PackageLifecycle,
    UserLifecycle,
    WidgetMutation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DependencyError {
    Unavailable(&'static str),
    Rejected(&'static str),
    Io(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RestoreBroadcastTarget {
    Provider(ComponentName),
    Host { package: String, host_id: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreBroadcast {
    pub user_id: UserId,
    pub target: RestoreBroadcastTarget,
    pub old_ids: Vec<u32>,
    pub new_ids: Vec<u32>,
    pub interactive: bool,
}

pub trait AppWidgetEnvironment {
    /// Fails unless this call is executing on the existing AppWidget owner sequence.
    fn assert_owner_sequence(&self) -> Result<(), DependencyError>;

    /// Performs the system-only and cross-user decision using the captured Binder identity.
    fn authorize(
        &self,
        caller: CallerIdentity,
        operation: Operation,
        target_user: UserId,
    ) -> Result<(), DependencyError>;

    /// Fails while the user/profile or its parent is unavailable for AppWidget state.
    fn ensure_user_available(&self, user_id: UserId) -> Result<(), DependencyError>;

    /// Mirrors SecurityPolicy.getEnabledGroupProfileIds().
    fn enabled_group_profile_ids(&self, user_id: UserId) -> Result<Vec<UserId>, DependencyError>;

    /// Returns None only when the package is not installed for this user.
    fn package_uid(&self, user_id: UserId, package: &str) -> Result<Option<Uid>, DependencyError>;

    /// Resolves whether this exact receiver is a live AppWidget provider.
    fn provider_available(
        &self,
        user_id: UserId,
        component: &ComponentName,
    ) -> Result<bool, DependencyError>;

    /// Reads the AppWidget owner's per-user AtomicFile payload, including backup recovery.
    fn read_state(&mut self, user_id: UserId) -> Result<Option<Vec<u8>>, DependencyError>;

    /// Atomically replaces the AppWidget owner's per-user state and fsyncs the rename boundary.
    fn write_state_atomic(
        &mut self,
        user_id: UserId,
        payload: &[u8],
    ) -> Result<(), DependencyError>;

    /// Posts the broadcast through the existing D03 broadcast owner. AppWidget marks its in-memory
    /// update record notified immediately before this call, matching AppWidgetServiceImpl.
    fn enqueue_restore_broadcast(
        &mut self,
        broadcast: RestoreBroadcast,
    ) -> Result<(), DependencyError>;

    /// Posts SaveStateRunnable to the existing AppWidget background Handler. No new thread is
    /// created; AtomicFile I/O happens only when that owner event is handled.
    fn schedule_save_state(&mut self, user_id: UserId) -> Result<(), DependencyError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageEvent {
    Unavailable { user_id: UserId, package: String },
    Replacing { user_id: UserId, package: String },
    Available { user_id: UserId, package: String },
    Replaced { user_id: UserId, package: String },
    Removed { user_id: UserId, package: String },
}

impl RestoreBroadcastTarget {
    pub fn from_provider(key: &ProviderKey) -> Self {
        Self::Provider(key.component.clone())
    }

    pub fn from_host(key: &HostKey) -> Self {
        Self::Host {
            package: key.package.as_str().to_owned(),
            host_id: key.host_id,
        }
    }
}
