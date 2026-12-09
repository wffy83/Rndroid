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

//! Native AppWidget backup/restore authority, mechanically following API 34.

use std::collections::{BTreeMap, BTreeSet};

use crate::external::{
    AppWidgetEnvironment, CallerIdentity, DependencyError, Operation, PackageEvent,
    RestoreBroadcast, RestoreBroadcastTarget,
};
use crate::model::{
    AppWidgetState, HostKey, HostRecord, PackageName, ProviderKey, ProviderRecord, RestoreTarget,
    RestoreUpdate, UserId, WidgetKey, WidgetOptions, WidgetRecord,
};
use crate::xml::{
    decode_backup, decode_backup_complete_prefix, decode_owner_profile, encode_backup,
    encode_owner_state, BackupDocument, BackupHost, BackupProvider, BackupWidget, XmlError,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthorityError {
    Dependency(DependencyError),
    InvalidBlob(XmlError),
    InvalidArgument(String),
    UserNotLoaded(UserId),
    UnknownPackage { user_id: UserId, package: String },
}

impl From<DependencyError> for AuthorityError {
    fn from(value: DependencyError) -> Self {
        Self::Dependency(value)
    }
}

impl From<XmlError> for AuthorityError {
    fn from(value: XmlError) -> Self {
        Self::InvalidBlob(value)
    }
}

/// Restore bookkeeping is intentionally process-local, like API 34
/// BackupRestoreController.mPrunedAppsPerUser/mUpdatesByProvider/mUpdatesByHost.
#[derive(Default)]
struct BackupRestoreRuntime {
    pruned_apps_per_user: BTreeMap<UserId, BTreeSet<PackageName>>,
    updates_by_provider: BTreeMap<ProviderKey, Vec<RestoreUpdate>>,
    updates_by_host: BTreeMap<HostKey, Vec<RestoreUpdate>>,
    has_system_restore_finished: bool,
}

/// The single AppWidget state owner. It creates no thread; entry points assert the existing
/// AppWidget Handler/Looper sequence through `AppWidgetEnvironment`.
pub struct AppWidgetBackupRestoreAuthority<E: AppWidgetEnvironment> {
    state: AppWidgetState,
    restore: BackupRestoreRuntime,
    environment: E,
}

impl<E: AppWidgetEnvironment> AppWidgetBackupRestoreAuthority<E> {
    pub fn new(environment: E) -> Self {
        Self {
            state: AppWidgetState::default(),
            restore: BackupRestoreRuntime::default(),
            environment,
        }
    }

    pub fn environment(&self) -> &E {
        &self.environment
    }

    pub fn environment_mut(&mut self) -> &mut E {
        &mut self.environment
    }

    pub fn state(&self) -> &AppWidgetState {
        &self.state
    }

    fn enter(
        &self,
        caller: CallerIdentity,
        operation: Operation,
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.environment.assert_owner_sequence()?;
        self.environment.authorize(caller, operation, user_id)?;
        Ok(())
    }

    fn ensure_loaded(&self, user_id: UserId) -> Result<(), AuthorityError> {
        if self.state.loaded_users.contains(&user_id) {
            Ok(())
        } else {
            Err(AuthorityError::UserNotLoaded(user_id))
        }
    }

    pub fn load_user(
        &mut self,
        caller: CallerIdentity,
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        let profile_ids = self.environment.enabled_group_profile_ids(user_id)?;
        self.load_group(caller, &profile_ids)
    }

    /// Loads all provider/host tags before binding widgets, matching loadGroupStateLocked().
    pub fn load_group(
        &mut self,
        caller: CallerIdentity,
        profile_ids: &[UserId],
    ) -> Result<(), AuthorityError> {
        if profile_ids.is_empty() {
            return Err(AuthorityError::InvalidArgument(
                "empty profile group".to_owned(),
            ));
        }
        for user_id in profile_ids {
            self.enter(caller, Operation::UserLifecycle, *user_id)?;
            self.environment.ensure_user_available(*user_id)?;
        }
        let mut decoded = Vec::new();
        for user_id in profile_ids {
            if let Some(payload) = self.environment.read_state(*user_id)? {
                match decode_owner_profile(&payload, *user_id) {
                    Ok(profile) => decoded.push(profile),
                    Err(error) => {
                        self.state.widgets.clear();
                        self.state.hosts.clear();
                        return Err(error.into());
                    }
                }
            }
        }
        let group: BTreeSet<_> = profile_ids.iter().copied().collect();
        self.state
            .widgets
            .retain(|_, widget| !group.contains(&widget.host.user_id));
        self.state
            .hosts
            .retain(|key, _| !group.contains(&key.user_id));
        self.state
            .providers
            .retain(|key, _| !group.contains(&key.user_id));
        for user_id in profile_ids {
            self.state.loaded_users.insert(*user_id);
            self.state.next_app_widget_ids.insert(*user_id, 1);
        }

        let mut providers_by_tag = BTreeMap::new();
        let mut hosts_by_tag = BTreeMap::new();
        let mut loaded_widgets = Vec::new();
        for profile in decoded {
            for (tag, mut provider) in profile.providers {
                let uid = self.environment.package_uid(
                    provider.key.user_id,
                    provider.key.component.package.as_str(),
                )?;
                let available = uid.is_some()
                    && self
                        .environment
                        .provider_available(provider.key.user_id, &provider.key.component)?;
                if !available {
                    continue;
                }
                provider.uid = uid;
                provider.available = true;
                providers_by_tag.insert(tag, provider.key.clone());
                self.state.providers.insert(provider.key.clone(), provider);
            }
            for (tag, mut host) in profile.hosts {
                let uid = self
                    .environment
                    .package_uid(host.key.user_id, host.key.package.as_str())?;
                if uid.is_none() {
                    continue;
                }
                host.uid = uid;
                host.available = true;
                hosts_by_tag.insert(tag, host.key.clone());
                self.state.hosts.insert(host.key.clone(), host);
            }
            loaded_widgets.extend(profile.widgets);
        }
        for loaded in loaded_widgets {
            let Some(host) = hosts_by_tag.get(&loaded.host_tag).cloned() else {
                continue;
            };
            let Some(provider_tag) = loaded.provider_tag else {
                continue;
            };
            let Some(provider) = providers_by_tag.get(&provider_tag).cloned() else {
                continue;
            };
            let key = WidgetKey {
                host_user_id: host.user_id,
                app_widget_id: loaded.app_widget_id,
            };
            self.state.widgets.insert(
                key.clone(),
                WidgetRecord {
                    key,
                    restored_id: loaded.restored_id,
                    host,
                    provider: Some(provider),
                    options: loaded.options,
                },
            );
            self.state
                .observe_app_widget_id(loaded.user_id, loaded.app_widget_id);
        }
        Ok(())
    }

    /// Target of API 34 SaveStateRunnable. AtomicFile failures never roll back memory.
    pub fn handle_scheduled_save(
        &mut self,
        caller: CallerIdentity,
        group_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::UserLifecycle, group_id)?;
        let profile_ids = self.environment.enabled_group_profile_ids(group_id)?;
        let mut first_error = None;
        for profile_id in profile_ids {
            let payload = encode_owner_state(&self.state, profile_id);
            if let Err(error) = self.environment.write_state_atomic(profile_id, &payload) {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }

    fn schedule_save(&mut self, group_id: UserId) -> Result<(), AuthorityError> {
        self.environment.schedule_save_state(group_id)?;
        Ok(())
    }

    /// Shared state constructor path for the future normal AppWidget owner surface.
    pub fn register_provider(
        &mut self,
        caller: CallerIdentity,
        key: ProviderKey,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::WidgetMutation, key.user_id)?;
        self.ensure_loaded(key.user_id)?;
        let uid = self
            .environment
            .package_uid(key.user_id, key.component.package.as_str())?
            .ok_or_else(|| AuthorityError::UnknownPackage {
                user_id: key.user_id,
                package: key.component.package.as_str().to_owned(),
            })?;
        if !self
            .environment
            .provider_available(key.user_id, &key.component)?
        {
            return Err(AuthorityError::InvalidArgument(
                "component is not an AppWidget provider".to_owned(),
            ));
        }
        self.state.providers.insert(
            key.clone(),
            ProviderRecord {
                key: key.clone(),
                uid: Some(uid),
                available: true,
                has_provider_info: true,
            },
        );
        self.schedule_save(key.user_id)?;
        self.widget_components_changed(key.user_id)
    }

    pub fn register_host(
        &mut self,
        caller: CallerIdentity,
        key: HostKey,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::WidgetMutation, key.user_id)?;
        self.ensure_loaded(key.user_id)?;
        let uid = self
            .environment
            .package_uid(key.user_id, key.package.as_str())?
            .ok_or_else(|| AuthorityError::UnknownPackage {
                user_id: key.user_id,
                package: key.package.as_str().to_owned(),
            })?;
        self.state.hosts.insert(
            key.clone(),
            HostRecord {
                key: key.clone(),
                uid: Some(uid),
                available: true,
            },
        );
        self.schedule_save(key.user_id)?;
        self.widget_components_changed(key.user_id)
    }

    pub fn bind_widget(
        &mut self,
        caller: CallerIdentity,
        host: HostKey,
        provider: Option<ProviderKey>,
        app_widget_id: Option<u32>,
        options: WidgetOptions,
    ) -> Result<u32, AuthorityError> {
        self.enter(caller, Operation::WidgetMutation, host.user_id)?;
        self.ensure_loaded(host.user_id)?;
        if !self.state.hosts.contains_key(&host) {
            return Err(AuthorityError::InvalidArgument("unknown host".to_owned()));
        }
        if provider
            .as_ref()
            .map(|key| !self.state.providers.contains_key(key))
            .unwrap_or(false)
        {
            return Err(AuthorityError::InvalidArgument(
                "unknown provider".to_owned(),
            ));
        }
        let id = match app_widget_id {
            Some(0) => {
                return Err(AuthorityError::InvalidArgument(
                    "invalid appWidgetId".to_owned(),
                ))
            }
            Some(value) => {
                self.state.observe_app_widget_id(host.user_id, value);
                value
            }
            None => self.state.allocate_app_widget_id(host.user_id),
        };
        let key = WidgetKey {
            host_user_id: host.user_id,
            app_widget_id: id,
        };
        if self.state.widgets.contains_key(&key) {
            return Err(AuthorityError::InvalidArgument(
                "duplicate appWidgetId".to_owned(),
            ));
        }
        self.state.widgets.insert(
            key.clone(),
            WidgetRecord {
                key,
                restored_id: 0,
                host: host.clone(),
                provider,
                options,
            },
        );
        self.schedule_save(host.user_id)?;
        Ok(id)
    }

    pub fn get_widget_participants(
        &mut self,
        caller: CallerIdentity,
        user_id: UserId,
    ) -> Result<Vec<String>, AuthorityError> {
        self.enter(caller, Operation::ReadBackup, user_id)?;
        self.ensure_loaded(user_id)?;
        let mut packages = BTreeSet::new();
        for widget in self.state.widgets.values() {
            if !self.is_provider_and_host_in_user(widget, user_id) {
                continue;
            }
            packages.insert(widget.host.package.as_str().to_owned());
            if let Some(provider) = &widget.provider {
                packages.insert(provider.component.package.as_str().to_owned());
            }
        }
        Ok(packages.into_iter().collect())
    }

    fn is_provider_and_host_in_user(&self, widget: &WidgetRecord, user_id: UserId) -> bool {
        widget.host.user_id == user_id
            && widget
                .provider
                .as_ref()
                .map(|provider| provider.user_id == user_id)
                .unwrap_or(true)
    }

    fn package_needs_widget_backup(&self, package: &PackageName, user_id: UserId) -> bool {
        self.state.widgets.values().any(|widget| {
            self.is_provider_and_host_in_user(widget, user_id)
                && (widget.host.package == *package
                    || widget
                        .provider
                        .as_ref()
                        .map(|provider| provider.component.package == *package)
                        .unwrap_or(false))
        })
    }

    pub fn get_widget_state(
        &mut self,
        caller: CallerIdentity,
        package_name: &str,
        user_id: UserId,
    ) -> Result<Option<Vec<u8>>, AuthorityError> {
        self.enter(caller, Operation::ReadBackup, user_id)?;
        self.ensure_loaded(user_id)?;
        let package = PackageName::parse(package_name).map_err(AuthorityError::InvalidArgument)?;
        if !self.package_needs_widget_backup(&package, user_id) {
            return Ok(None);
        }
        let providers: Vec<_> = self
            .state
            .providers
            .keys()
            .filter(|provider| {
                let referenced = self
                    .state
                    .widgets
                    .values()
                    .any(|widget| widget.provider.as_ref() == Some(*provider));
                referenced
                    && ((provider.user_id == user_id && provider.component.package == package)
                        || self.state.widgets.values().any(|widget| {
                            widget.provider.as_ref() == Some(*provider)
                                && widget.host.user_id == user_id
                                && widget.host.package == package
                        }))
            })
            .cloned()
            .collect();
        let hosts: Vec<_> = self
            .state
            .hosts
            .keys()
            .filter(|host| {
                let hosted: Vec<_> = self
                    .state
                    .widgets
                    .values()
                    .filter(|widget| widget.host == **host)
                    .collect();
                !hosted.is_empty()
                    && ((host.user_id == user_id && host.package == package)
                        || hosted.iter().any(|widget| {
                            widget
                                .provider
                                .as_ref()
                                .map(|provider| {
                                    provider.user_id == user_id
                                        && provider.component.package == package
                                })
                                .unwrap_or(false)
                        }))
            })
            .cloned()
            .collect();
        let provider_index: BTreeMap<_, _> = providers
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, key)| (key, index))
            .collect();
        let host_index: BTreeMap<_, _> = hosts
            .iter()
            .cloned()
            .enumerate()
            .map(|(index, key)| (key, index))
            .collect();
        let widgets = self
            .state
            .widgets
            .values()
            .filter(|widget| {
                (widget.host.user_id == user_id && widget.host.package == package)
                    || widget
                        .provider
                        .as_ref()
                        .map(|provider| {
                            provider.user_id == user_id && provider.component.package == package
                        })
                        .unwrap_or(false)
            })
            .map(|widget| BackupWidget {
                restored_id: widget.key.app_widget_id,
                prior_restored_id: widget.restored_id,
                host_index: host_index[&widget.host],
                provider_index: widget
                    .provider
                    .as_ref()
                    .and_then(|provider| provider_index.get(provider).copied()),
                options: widget.options.clone(),
            })
            .collect();
        Ok(Some(encode_backup(&BackupDocument {
            package,
            providers: providers
                .into_iter()
                .map(|provider| BackupProvider {
                    component: provider.component,
                })
                .collect(),
            hosts: hosts
                .into_iter()
                .map(|host| BackupHost {
                    package: host.package,
                    host_id: host.host_id,
                })
                .collect(),
            widgets,
        })))
    }

    pub fn system_restore_starting(
        &mut self,
        caller: CallerIdentity,
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::BeginRestore, user_id)?;
        self.ensure_loaded(user_id)?;
        self.restore.has_system_restore_finished = false;
        self.restore
            .pruned_apps_per_user
            .entry(user_id)
            .or_default()
            .clear();
        self.restore.updates_by_provider.clear();
        self.restore.updates_by_host.clear();
        Ok(())
    }

    pub fn restore_widget_state(
        &mut self,
        caller: CallerIdentity,
        package_name: &str,
        restored_state: &[u8],
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::ApplyRestore, user_id)?;
        self.ensure_loaded(user_id)?;
        let package = PackageName::parse(package_name).map_err(AuthorityError::InvalidArgument)?;
        let document = match decode_backup(restored_state, &package) {
            Ok(document) => document,
            Err(error) => {
                if let Some(prefix) = decode_backup_complete_prefix(restored_state, &package) {
                    // The Java pull parser has already applied these complete elements.
                    let _ = self.apply_restore_document(prefix, user_id);
                }
                self.schedule_save(user_id)?;
                return Err(error.into());
            }
        };
        let result = self.apply_restore_document(document, user_id);
        let save_result = self.schedule_save(user_id);
        match (result, save_result) {
            (Err(error), _) => Err(error),
            (Ok(()), Err(error)) => Err(error),
            (Ok(()), Ok(())) => Ok(()),
        }
    }

    fn apply_restore_document(
        &mut self,
        document: BackupDocument,
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        let mut providers = Vec::new();
        for provider in document.providers {
            let key = ProviderKey {
                user_id,
                component: provider.component,
            };
            self.state
                .providers
                .entry(key.clone())
                .or_insert(ProviderRecord {
                    key: key.clone(),
                    uid: None,
                    available: false,
                    has_provider_info: true,
                });
            providers.push(key);
        }
        let mut hosts = Vec::new();
        for host in document.hosts {
            let uid = self
                .environment
                .package_uid(user_id, host.package.as_str())?;
            let key = HostKey {
                user_id,
                package: host.package,
                host_id: host.host_id,
            };
            self.state.hosts.entry(key.clone()).or_insert(HostRecord {
                key: key.clone(),
                uid,
                available: uid.is_some(),
            });
            hosts.push(key);
        }
        for widget in document.widgets {
            let host = hosts[widget.host_index].clone();
            let provider = widget.provider_index.map(|index| providers[index].clone());
            self.prune_widget_state(&host.package, user_id);
            if let Some(provider) = &provider {
                self.prune_widget_state(&provider.component.package, user_id);
            }
            let existing = provider.as_ref().and_then(|provider| {
                self.state.widgets.values().find(|candidate| {
                    candidate.restored_id == widget.restored_id
                        && candidate.host == host
                        && candidate.provider.as_ref() == Some(provider)
                })
            });
            let key = match existing {
                Some(existing) => existing.key.clone(),
                None => WidgetKey {
                    host_user_id: user_id,
                    app_widget_id: self.state.allocate_app_widget_id(user_id),
                },
            };
            if !self.state.widgets.contains_key(&key) {
                self.state.widgets.insert(
                    key.clone(),
                    WidgetRecord {
                        key: key.clone(),
                        restored_id: widget.restored_id,
                        host: host.clone(),
                        provider: provider.clone(),
                        options: widget.options,
                    },
                );
            }
            if let Some(provider) = provider {
                self.stash_provider_update(provider, widget.restored_id, key.app_widget_id);
            }
            self.stash_host_update(host, widget.restored_id, key.app_widget_id);
        }
        Ok(())
    }

    /// Mirrors API 34 Host.hostsPackageForUser() pruning semantics.
    fn prune_widget_state(&mut self, package: &PackageName, user_id: UserId) {
        if self
            .restore
            .pruned_apps_per_user
            .entry(user_id)
            .or_default()
            .contains(package)
        {
            return;
        }
        let matching_hosts: BTreeSet<_> = self
            .state
            .widgets
            .values()
            .filter(|widget| {
                widget
                    .provider
                    .as_ref()
                    .map(|provider| {
                        provider.user_id == user_id && provider.component.package == *package
                    })
                    .unwrap_or(false)
            })
            .map(|widget| widget.host.clone())
            .collect();
        let keys: Vec<_> = self
            .state
            .widgets
            .iter()
            .filter(|(_, widget)| {
                matching_hosts.contains(&widget.host)
                    || widget
                        .provider
                        .as_ref()
                        .map(|provider| {
                            provider.user_id == user_id && provider.component.package == *package
                        })
                        .unwrap_or(false)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.state.widgets.remove(&key);
        }
        self.restore
            .pruned_apps_per_user
            .entry(user_id)
            .or_default()
            .insert(package.clone());
    }

    fn stash_provider_update(&mut self, target: ProviderKey, old_id: u32, new_id: u32) {
        let updates = self
            .restore
            .updates_by_provider
            .entry(target.clone())
            .or_default();
        if updates
            .iter()
            .any(|update| update.old_id == old_id && update.new_id == new_id)
        {
            return;
        }
        updates.push(RestoreUpdate {
            target: RestoreTarget::Provider(target),
            old_id,
            new_id,
            notified: false,
        });
    }

    fn stash_host_update(&mut self, target: HostKey, old_id: u32, new_id: u32) {
        let updates = self
            .restore
            .updates_by_host
            .entry(target.clone())
            .or_default();
        if updates
            .iter()
            .any(|update| update.old_id == old_id && update.new_id == new_id)
        {
            return;
        }
        updates.push(RestoreUpdate {
            target: RestoreTarget::Host(target),
            old_id,
            new_id,
            notified: false,
        });
    }

    pub fn system_restore_finished(
        &mut self,
        caller: CallerIdentity,
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::FinishRestore, user_id)?;
        self.ensure_loaded(user_id)?;
        self.restore.has_system_restore_finished = true;
        self.maybe_send_restore_broadcasts(user_id)
    }

    fn widget_components_changed(&mut self, user_id: UserId) -> Result<(), AuthorityError> {
        if self.restore.has_system_restore_finished {
            self.maybe_send_restore_broadcasts(user_id)?;
        }
        Ok(())
    }

    fn maybe_send_restore_broadcasts(&mut self, user_id: UserId) -> Result<(), AuthorityError> {
        let provider_keys: Vec<_> = self.restore.updates_by_provider.keys().cloned().collect();
        for provider_key in provider_keys {
            if !self
                .state
                .providers
                .get(&provider_key)
                .map(|provider| provider.available)
                .unwrap_or(false)
            {
                continue;
            }
            let Some(updates) = self
                .restore
                .updates_by_provider
                .get_mut(&provider_key)
            else {
                continue;
            };
            let pending: Vec<_> = updates
                .iter_mut()
                .filter(|update| !update.notified)
                .map(|update| {
                    update.notified = true;
                    (update.old_id, update.new_id)
                })
                .collect();
            if !pending.is_empty() {
                self.environment
                    .enqueue_restore_broadcast(RestoreBroadcast {
                        user_id,
                        target: RestoreBroadcastTarget::from_provider(&provider_key),
                        old_ids: pending.iter().map(|ids| ids.0).collect(),
                        new_ids: pending.iter().map(|ids| ids.1).collect(),
                        interactive: true,
                    })?;
            }
        }
        let host_keys: Vec<_> = self.restore.updates_by_host.keys().cloned().collect();
        for host_key in host_keys {
            if !self
                .state
                .hosts
                .get(&host_key)
                .map(|host| host.uid.is_some())
                .unwrap_or(false)
            {
                continue;
            }
            let Some(updates) = self.restore.updates_by_host.get_mut(&host_key) else {
                continue;
            };
            let pending: Vec<_> = updates
                .iter_mut()
                .filter(|update| !update.notified)
                .map(|update| {
                    update.notified = true;
                    (update.old_id, update.new_id)
                })
                .collect();
            if !pending.is_empty() {
                self.environment
                    .enqueue_restore_broadcast(RestoreBroadcast {
                        user_id,
                        target: RestoreBroadcastTarget::from_host(&host_key),
                        old_ids: pending.iter().map(|ids| ids.0).collect(),
                        new_ids: pending.iter().map(|ids| ids.1).collect(),
                        interactive: true,
                    })?;
            }
        }
        Ok(())
    }

    pub fn on_package_event(
        &mut self,
        caller: CallerIdentity,
        event: PackageEvent,
    ) -> Result<(), AuthorityError> {
        let (user_id, raw_package) = match &event {
            PackageEvent::Unavailable { user_id, package }
            | PackageEvent::Replacing { user_id, package }
            | PackageEvent::Available { user_id, package }
            | PackageEvent::Replaced { user_id, package }
            | PackageEvent::Removed { user_id, package } => (*user_id, package.as_str()),
        };
        self.enter(caller, Operation::PackageLifecycle, user_id)?;
        self.ensure_loaded(user_id)?;
        let package = PackageName::parse(raw_package).map_err(AuthorityError::InvalidArgument)?;
        if matches!(event, PackageEvent::Replacing { .. }) {
            return Ok(());
        }
        if matches!(
            event,
            PackageEvent::Removed { .. } | PackageEvent::Unavailable { .. }
        ) {
            let widget_keys: Vec<_> = self
                .state
                .widgets
                .iter()
                .filter(|(_, widget)| {
                    (widget.host.user_id == user_id && widget.host.package == package)
                        || widget
                            .provider
                            .as_ref()
                            .map(|provider| {
                                provider.user_id == user_id && provider.component.package == package
                            })
                            .unwrap_or(false)
                })
                .map(|(key, _)| key.clone())
                .collect();
            for key in widget_keys {
                self.state.widgets.remove(&key);
            }
            self.state
                .hosts
                .retain(|key, _| !(key.user_id == user_id && key.package == package));
            self.state
                .providers
                .retain(|key, _| !(key.user_id == user_id && key.component.package == package));
        } else {
            let uid = self.environment.package_uid(user_id, package.as_str())?;
            for provider in self.state.providers.values_mut().filter(|provider| {
                provider.key.user_id == user_id && provider.key.component.package == package
            }) {
                let available = uid.is_some()
                    && self
                        .environment
                        .provider_available(user_id, &provider.key.component)?;
                provider.uid = uid;
                provider.available = available;
                provider.has_provider_info = true;
            }
            // API 34 resolves an UNKNOWN_UID restore host only for a newly added owner package;
            // PACKAGE_ADDED with EXTRA_REPLACING refreshes providers but does not resolve hosts.
            if user_id == 0 && matches!(event, PackageEvent::Available { .. }) {
                if let Some(uid) = uid {
                    for host in
                        self.state.hosts.values_mut().filter(|host| {
                            host.key.user_id == user_id && host.key.package == package
                        })
                    {
                        host.uid = Some(uid);
                        host.available = true;
                    }
                }
            }
        }
        self.schedule_save(user_id)?;
        self.widget_components_changed(user_id)
    }

    pub fn on_user_stopped(
        &mut self,
        caller: CallerIdentity,
        user_id: UserId,
    ) -> Result<(), AuthorityError> {
        self.enter(caller, Operation::UserLifecycle, user_id)?;
        self.ensure_loaded(user_id)?;
        let cross_profile_changed = self.state.widgets.values().any(|widget| {
            widget.host.user_id == user_id
                && widget
                    .provider
                    .as_ref()
                    .map(|provider| provider.user_id != user_id)
                    .unwrap_or(false)
        });
        self.state
            .widgets
            .retain(|_, widget| widget.host.user_id != user_id);
        self.state.hosts.retain(|host, _| host.user_id != user_id);
        self.state.loaded_users.remove(&user_id);
        self.state.next_app_widget_ids.remove(&user_id);
        if cross_profile_changed {
            self.schedule_save(user_id)?;
        }
        Ok(())
    }
}
