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

//! The only contract Backup KV/full runtimes need from the AppWidget owner.

use crate::authority::{AppWidgetBackupRestoreAuthority, AuthorityError};
use crate::external::{AppWidgetEnvironment, CallerIdentity};
use crate::model::UserId;

pub trait BackupWidgetEffects {
    fn get_widget_participants(&mut self, user_id: UserId) -> Result<Vec<String>, AuthorityError>;

    fn get_widget_state(
        &mut self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<Option<Vec<u8>>, AuthorityError>;

    fn system_restore_starting(&mut self, user_id: UserId) -> Result<(), AuthorityError>;

    fn restore_widget_state(
        &mut self,
        package_name: &str,
        restored_state: &[u8],
        user_id: UserId,
    ) -> Result<(), AuthorityError>;

    fn system_restore_finished(&mut self, user_id: UserId) -> Result<(), AuthorityError>;
}

/// In-process adapter replacing AppWidgetBackupBridge. It captures, rather than clears, the
/// incoming Binder identity and delegates all state to the AppWidget owner.
pub struct BackupWidgetEffectsAdapter<'a, E: AppWidgetEnvironment> {
    authority: &'a mut AppWidgetBackupRestoreAuthority<E>,
    caller: CallerIdentity,
}

impl<'a, E: AppWidgetEnvironment> BackupWidgetEffectsAdapter<'a, E> {
    pub fn new(
        authority: &'a mut AppWidgetBackupRestoreAuthority<E>,
        caller: CallerIdentity,
    ) -> Self {
        Self { authority, caller }
    }
}

impl<E: AppWidgetEnvironment> BackupWidgetEffects for BackupWidgetEffectsAdapter<'_, E> {
    fn get_widget_participants(&mut self, user_id: UserId) -> Result<Vec<String>, AuthorityError> {
        self.authority.get_widget_participants(self.caller, user_id)
    }

    fn get_widget_state(
        &mut self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<Option<Vec<u8>>, AuthorityError> {
        self.authority
            .get_widget_state(self.caller, package_name, user_id)
    }

    fn system_restore_starting(&mut self, user_id: UserId) -> Result<(), AuthorityError> {
        self.authority.system_restore_starting(self.caller, user_id)
    }

    fn restore_widget_state(
        &mut self,
        package_name: &str,
        restored_state: &[u8],
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.authority
            .restore_widget_state(self.caller, package_name, restored_state, user_id)
    }

    fn system_restore_finished(&mut self, user_id: UserId) -> Result<(), AuthorityError> {
        self.authority.system_restore_finished(self.caller, user_id)
    }
}
