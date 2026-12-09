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

#![allow(dead_code)]

mod authority;
mod backup_widget_effects;
mod external;
mod model;
mod xml;

use std::collections::{BTreeMap, BTreeSet};

use authority::{AppWidgetBackupRestoreAuthority, AuthorityError};
use backup_widget_effects::{BackupWidgetEffects, BackupWidgetEffectsAdapter};
use external::{
    AppWidgetEnvironment, CallerIdentity, DependencyError, Operation, PackageEvent,
    RestoreBroadcast,
};
use model::{ComponentName, HostKey, PackageName, ProviderKey, UserId, WidgetOptions, SYSTEM_UID};

#[derive(Clone, Default)]
struct FakeEnvironment {
    packages: BTreeMap<(UserId, String), u32>,
    providers: BTreeSet<(UserId, String, String)>,
    available_users: BTreeSet<UserId>,
    profile_groups: BTreeMap<UserId, Vec<UserId>>,
    files: BTreeMap<UserId, Vec<u8>>,
    broadcasts: Vec<RestoreBroadcast>,
    scheduled_saves: Vec<UserId>,
    reject_security: bool,
    wrong_sequence: bool,
    fail_write: bool,
}

impl FakeEnvironment {
    fn install(&mut self, user_id: UserId, package: &str, uid: u32) {
        self.packages.insert((user_id, package.to_owned()), uid);
    }

    fn install_provider(&mut self, user_id: UserId, package: &str, class_name: &str, uid: u32) {
        self.install(user_id, package, uid);
        self.providers
            .insert((user_id, package.to_owned(), class_name.to_owned()));
    }
}

impl AppWidgetEnvironment for FakeEnvironment {
    fn assert_owner_sequence(&self) -> Result<(), DependencyError> {
        if self.wrong_sequence {
            Err(DependencyError::Rejected("wrong owner sequence"))
        } else {
            Ok(())
        }
    }

    fn authorize(
        &self,
        caller: CallerIdentity,
        _operation: Operation,
        _target_user: UserId,
    ) -> Result<(), DependencyError> {
        if self.reject_security || caller.uid != SYSTEM_UID {
            Err(DependencyError::Rejected("system caller required"))
        } else {
            Ok(())
        }
    }

    fn ensure_user_available(&self, user_id: UserId) -> Result<(), DependencyError> {
        if self.available_users.contains(&user_id) {
            Ok(())
        } else {
            Err(DependencyError::Unavailable("user locked"))
        }
    }

    fn enabled_group_profile_ids(&self, user_id: UserId) -> Result<Vec<UserId>, DependencyError> {
        Ok(self
            .profile_groups
            .get(&user_id)
            .cloned()
            .unwrap_or_else(|| vec![user_id]))
    }

    fn package_uid(&self, user_id: UserId, package: &str) -> Result<Option<u32>, DependencyError> {
        Ok(self.packages.get(&(user_id, package.to_owned())).copied())
    }

    fn provider_available(
        &self,
        user_id: UserId,
        component: &ComponentName,
    ) -> Result<bool, DependencyError> {
        Ok(self.providers.contains(&(
            user_id,
            component.package.as_str().to_owned(),
            component.class_name.clone(),
        )))
    }

    fn read_state(&mut self, user_id: UserId) -> Result<Option<Vec<u8>>, DependencyError> {
        Ok(self.files.get(&user_id).cloned())
    }

    fn write_state_atomic(
        &mut self,
        user_id: UserId,
        payload: &[u8],
    ) -> Result<(), DependencyError> {
        if self.fail_write {
            return Err(DependencyError::Io("injected write failure".to_owned()));
        }
        self.files.insert(user_id, payload.to_vec());
        Ok(())
    }

    fn enqueue_restore_broadcast(
        &mut self,
        broadcast: RestoreBroadcast,
    ) -> Result<(), DependencyError> {
        self.broadcasts.push(broadcast);
        Ok(())
    }

    fn schedule_save_state(&mut self, user_id: UserId) -> Result<(), DependencyError> {
        self.scheduled_saves.push(user_id);
        Ok(())
    }
}

fn system_caller() -> CallerIdentity {
    CallerIdentity {
        uid: SYSTEM_UID,
        pid: 42,
        user_id: 0,
    }
}

fn package(value: &str) -> PackageName {
    PackageName::parse(value).unwrap()
}

fn provider(user_id: UserId, package_name: &str, class_name: &str) -> ProviderKey {
    ProviderKey {
        user_id,
        component: ComponentName::parse(package_name, class_name).unwrap(),
    }
}

fn host(user_id: UserId, package_name: &str, host_id: u32) -> HostKey {
    HostKey {
        user_id,
        package: package(package_name),
        host_id,
    }
}

fn populated_authority() -> AppWidgetBackupRestoreAuthority<FakeEnvironment> {
    let mut environment = FakeEnvironment::default();
    environment.available_users.insert(0);
    environment.install(0, "com.host", 10_001);
    environment.install_provider(0, "com.provider", "Widget", 10_002);
    let mut authority = AppWidgetBackupRestoreAuthority::new(environment);
    authority.load_user(system_caller(), 0).unwrap();
    authority
        .register_host(system_caller(), host(0, "com.host", 7))
        .unwrap();
    authority
        .register_provider(system_caller(), provider(0, "com.provider", "Widget"))
        .unwrap();
    authority
        .bind_widget(
            system_caller(),
            host(0, "com.host", 7),
            Some(provider(0, "com.provider", "Widget")),
            Some(23),
            WidgetOptions {
                min_width: Some(100),
                host_category: Some(1),
                ..WidgetOptions::default()
            },
        )
        .unwrap();
    authority
}

#[test]
fn backup_round_trip_remaps_and_broadcasts_provider_then_host_once() {
    let mut source = populated_authority();
    let blob = source
        .get_widget_state(system_caller(), "com.provider", 0)
        .unwrap()
        .unwrap();
    assert!(String::from_utf8(blob.clone())
        .unwrap()
        .contains("<ws version=\"2\" pkg=\"com.provider\">"));

    let mut target_environment = FakeEnvironment::default();
    target_environment.available_users.insert(0);
    target_environment.install(0, "com.host", 10_001);
    target_environment.install_provider(0, "com.provider", "Widget", 10_002);
    let mut target = AppWidgetBackupRestoreAuthority::new(target_environment);
    target.load_user(system_caller(), 0).unwrap();
    target
        .register_provider(system_caller(), provider(0, "com.provider", "Widget"))
        .unwrap();
    target.system_restore_starting(system_caller(), 0).unwrap();
    target
        .restore_widget_state(system_caller(), "com.provider", &blob, 0)
        .unwrap();
    assert!(target.environment().broadcasts.is_empty());
    target.system_restore_finished(system_caller(), 0).unwrap();
    assert_eq!(target.environment().broadcasts.len(), 2);
    assert!(matches!(
        target.environment().broadcasts[0].target,
        external::RestoreBroadcastTarget::Provider(_)
    ));
    assert!(matches!(
        target.environment().broadcasts[1].target,
        external::RestoreBroadcastTarget::Host { .. }
    ));
    assert_eq!(target.environment().broadcasts[0].old_ids, vec![23]);
    assert_eq!(target.environment().broadcasts[0].new_ids, vec![2]);
    target.system_restore_finished(system_caller(), 0).unwrap();
    assert_eq!(target.environment().broadcasts.len(), 2);
}

#[test]
fn participants_exclude_cross_profile_widgets() {
    let mut authority = populated_authority();
    authority.environment_mut().available_users.insert(10);
    authority
        .environment_mut()
        .install_provider(10, "work.provider", "WorkWidget", 1_010_003);
    authority.load_user(system_caller(), 10).unwrap();
    authority
        .register_provider(system_caller(), provider(10, "work.provider", "WorkWidget"))
        .unwrap();
    authority
        .bind_widget(
            system_caller(),
            host(0, "com.host", 7),
            Some(provider(10, "work.provider", "WorkWidget")),
            Some(24),
            WidgetOptions::default(),
        )
        .unwrap();
    assert_eq!(
        authority
            .get_widget_participants(system_caller(), 0)
            .unwrap(),
        vec!["com.host".to_owned(), "com.provider".to_owned()]
    );
}

#[test]
fn malformed_mismatch_unknown_package_and_security_fail_closed() {
    let mut authority = populated_authority();
    let before = authority.state().clone();
    assert!(matches!(
        authority.restore_widget_state(system_caller(), "com.provider", b"<ws", 0),
        Err(AuthorityError::InvalidBlob(_))
    ));
    assert_eq!(authority.state(), &before);

    let mismatch = b"<ws version=\"2\" pkg=\"other\"></ws>";
    assert_eq!(
        authority.restore_widget_state(system_caller(), "com.provider", mismatch, 0),
        Err(AuthorityError::InvalidBlob(xml::XmlError::PackageMismatch))
    );
    authority
        .restore_widget_state(
            system_caller(),
            "missing.package",
            b"<ws version=\"2\" pkg=\"missing.package\"></ws>",
            0,
        )
        .unwrap();

    let untrusted = CallerIdentity {
        uid: 20_000,
        pid: 55,
        user_id: 0,
    };
    assert!(matches!(
        authority.get_widget_participants(untrusted, 0),
        Err(AuthorityError::Dependency(DependencyError::Rejected(_)))
    ));
}

#[test]
fn atomic_write_failure_does_not_roll_back_memory() {
    let mut authority = populated_authority();
    authority
        .system_restore_starting(system_caller(), 0)
        .unwrap();
    let before = authority.state().clone();
    authority.environment_mut().fail_write = true;
    assert!(matches!(
        authority.handle_scheduled_save(system_caller(), 0),
        Err(AuthorityError::Dependency(DependencyError::Io(_)))
    ));
    assert_eq!(authority.state(), &before);
}

#[test]
fn restart_loses_process_local_restore_updates_like_api34() {
    let mut source = populated_authority();
    let blob = source
        .get_widget_state(system_caller(), "com.provider", 0)
        .unwrap()
        .unwrap();
    let mut target_environment = FakeEnvironment::default();
    target_environment.available_users.insert(0);
    target_environment.install(0, "com.host", 10_001);
    target_environment.install_provider(0, "com.provider", "Widget", 10_002);
    let mut target = AppWidgetBackupRestoreAuthority::new(target_environment);
    target.load_user(system_caller(), 0).unwrap();
    target
        .register_provider(system_caller(), provider(0, "com.provider", "Widget"))
        .unwrap();
    target.system_restore_starting(system_caller(), 0).unwrap();
    target
        .restore_widget_state(system_caller(), "com.provider", &blob, 0)
        .unwrap();
    target.handle_scheduled_save(system_caller(), 0).unwrap();
    let restarted_environment = target.environment().clone();
    let mut restarted = AppWidgetBackupRestoreAuthority::new(restarted_environment);
    restarted.load_user(system_caller(), 0).unwrap();
    assert_eq!(restarted.state().widgets.len(), 1);
    restarted
        .system_restore_finished(system_caller(), 0)
        .unwrap();
    assert!(restarted.environment().broadcasts.is_empty());
}

#[test]
fn unavailable_target_is_notified_after_package_returns() {
    let mut source = populated_authority();
    let blob = source
        .get_widget_state(system_caller(), "com.provider", 0)
        .unwrap()
        .unwrap();
    let mut target_environment = FakeEnvironment::default();
    target_environment.available_users.insert(0);
    target_environment.install(0, "com.provider", 10_002);
    let mut target = AppWidgetBackupRestoreAuthority::new(target_environment);
    target.load_user(system_caller(), 0).unwrap();
    target.system_restore_starting(system_caller(), 0).unwrap();
    target
        .restore_widget_state(system_caller(), "com.provider", &blob, 0)
        .unwrap();
    target.system_restore_finished(system_caller(), 0).unwrap();
    assert!(target.environment().broadcasts.is_empty());

    target
        .environment_mut()
        .install_provider(0, "com.provider", "Widget", 10_002);
    target.environment_mut().install(0, "com.host", 10_001);
    target
        .on_package_event(
            system_caller(),
            PackageEvent::Available {
                user_id: 0,
                package: "com.provider".to_owned(),
            },
        )
        .unwrap();
    assert_eq!(target.environment().broadcasts.len(), 1);
    target
        .on_package_event(
            system_caller(),
            PackageEvent::Available {
                user_id: 0,
                package: "com.host".to_owned(),
            },
        )
        .unwrap();
    assert_eq!(target.environment().broadcasts.len(), 2);
}

#[test]
fn backup_adapter_carries_real_blob_for_kv_and_full_paths() {
    let mut authority = populated_authority();
    let mut effects = BackupWidgetEffectsAdapter::new(&mut authority, system_caller());
    assert_eq!(
        effects.get_widget_participants(0).unwrap(),
        vec!["com.host".to_owned(), "com.provider".to_owned()]
    );
    assert!(effects
        .get_widget_state("com.host", 0)
        .unwrap()
        .unwrap()
        .starts_with(b"<?xml"));
}

#[test]
fn owner_atomic_file_uses_only_api34_gs_v1_fields() {
    let mut authority = populated_authority();
    authority.handle_scheduled_save(system_caller(), 0).unwrap();
    let state = String::from_utf8(authority.environment().files[&0].clone()).unwrap();
    assert!(state.contains("<gs version=\"1\">"));
    assert!(state.contains("<p pkg=\"com.provider\" cl=\"Widget\" tag=\"0\"/>"));
    assert!(state.contains("<h pkg=\"com.host\" id=\"7\" tag=\"0\"/>"));
    assert!(state.contains("<g id=\"17\" rid=\"0\" h=\"0\" p=\"0\""));
    assert!(state.contains("restore_completed=\"false\""));
    assert!(!state.contains("checksum"));
    assert!(!state.contains("<rs"));
    assert!(!state.contains("<rp"));
    assert!(!state.contains("<ru"));
}

#[test]
fn malformed_tail_keeps_complete_prefix_mutations_and_schedules_save() {
    let mut source = populated_authority();
    let mut blob = source
        .get_widget_state(system_caller(), "com.provider", 0)
        .unwrap()
        .unwrap();
    let close = b"</ws>\n";
    assert!(blob.ends_with(close));
    blob.truncate(blob.len() - close.len());
    blob.extend_from_slice(b"<broken");
    let prefix = xml::decode_backup_complete_prefix(&blob, &package("com.provider")).unwrap();
    assert_eq!(prefix.widgets.len(), 1);

    let mut environment = FakeEnvironment::default();
    environment.available_users.insert(0);
    environment.install(0, "com.host", 10_001);
    environment.install_provider(0, "com.provider", "Widget", 10_002);
    let mut target = AppWidgetBackupRestoreAuthority::new(environment);
    target.load_user(system_caller(), 0).unwrap();
    target
        .register_provider(system_caller(), provider(0, "com.provider", "Widget"))
        .unwrap();
    target.system_restore_starting(system_caller(), 0).unwrap();
    assert!(matches!(
        target.restore_widget_state(system_caller(), "com.provider", &blob, 0),
        Err(AuthorityError::InvalidBlob(_))
    ));
    assert_eq!(target.state().widgets.len(), 1);
    assert_eq!(target.environment().scheduled_saves.last(), Some(&0));
}

#[test]
fn cross_profile_provider_tag_binds_only_after_group_load() {
    let mut environment = FakeEnvironment::default();
    environment.available_users.extend([0, 10]);
    environment.profile_groups.insert(0, vec![0, 10]);
    environment.install(0, "com.host", 10_001);
    environment.install_provider(10, "work.provider", "WorkWidget", 1_010_003);
    let mut authority = AppWidgetBackupRestoreAuthority::new(environment);
    authority.load_user(system_caller(), 0).unwrap();
    authority
        .register_host(system_caller(), host(0, "com.host", 7))
        .unwrap();
    authority
        .register_provider(system_caller(), provider(10, "work.provider", "WorkWidget"))
        .unwrap();
    authority
        .bind_widget(
            system_caller(),
            host(0, "com.host", 7),
            Some(provider(10, "work.provider", "WorkWidget")),
            Some(23),
            WidgetOptions::default(),
        )
        .unwrap();
    authority.handle_scheduled_save(system_caller(), 0).unwrap();

    let restarted_environment = authority.environment().clone();
    let mut restarted = AppWidgetBackupRestoreAuthority::new(restarted_environment);
    restarted.load_user(system_caller(), 0).unwrap();
    assert_eq!(restarted.state().widgets.len(), 1);
    assert_eq!(
        restarted
            .state()
            .widgets
            .values()
            .next()
            .unwrap()
            .provider
            .as_ref()
            .unwrap()
            .user_id,
        10
    );
    assert!(restarted
        .get_widget_participants(system_caller(), 0)
        .unwrap()
        .is_empty());
}
