// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[path = "owner.rs"]
pub mod owner;

use native_permission_state::state::{
    PermissionDefinition, PermissionPackageIdentity, PermissionStore, PermissionType,
    FLAG_PERMISSION_USER_SET, PERMISSION_INFO_FLAG_HARD_RESTRICTED, PROTECTION_DANGEROUS,
};
use owner::{
    PermissionAutoRevokeAppOps, PermissionCallerAuthorizer, PermissionInstallKind,
    PermissionInstallParams, PermissionInstallUserFacts, PermissionManagerOwner,
    PermissionOwnerEffects, PermissionPackageInstallBatchRequest, PermissionPackageInstallRequest,
    PermissionPackageSnapshot, PermissionPackageSource, PermissionPersistenceScheduler,
    PermissionSoftRestrictedPolicy, PermissionUserSource,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, RwLock};

struct Packages(PermissionPackageSnapshot);

impl PermissionPackageSource for Packages {
    fn grant_query_facts(&self, package_name: &str, user_id: u32)
        -> Result<Option<(u32, bool)>, String>
    {
        if package_name == "query.error" {
            return Err("Package state query failed".to_owned());
        }
        Ok((package_name == self.0.package_name)
            .then_some((self.0.app_id, user_id == 1 || self.0.instant_app)))
    }
    fn permission_policy_package_app_id(
        &self,
        package_name: &str,
        _user_id: u32,
    ) -> Result<Option<u32>, String> {
        Ok((package_name == self.0.package_name).then_some(self.0.app_id))
    }

    fn package_snapshot(
        &self,
        package_name: &str,
        _user_id: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        Ok((package_name == self.0.package_name).then(|| self.0.clone()))
    }

    fn package_snapshot_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        if uid == 10_456 {
            let mut package = self.0.clone();
            package.instant_app = true;
            return Ok(Some(package));
        }
        Ok(None)
    }

    fn packages_for_app_id(
        &self,
        _app_id: u32,
        _user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String> {
        Ok(vec![self.0.clone()])
    }

    fn installed_packages(&self, _user_id: u32) -> Result<Vec<PermissionPackageSnapshot>, String> {
        Ok(vec![self.0.clone()])
    }

    fn installed_packages_in_scan_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        Ok(vec![self.0.clone()])
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        _calling_uid: u32,
        _user_id: u32,
    ) -> Result<bool, String> {
        if package_name == "query.error" {
            return Err("Package visibility query failed".to_owned());
        }
        Ok(package_name == "query.hidden")
    }

}

struct Users;

impl PermissionUserSource for Users {
    fn user_exists(&self, user_id: u32) -> Result<bool, String> {
        Ok(user_id <= 1)
    }

    fn user_ids(&self) -> Result<Vec<u32>, String> {
        Ok(vec![0])
    }

    fn user_ids_including_pre_created(&self) -> Result<Vec<u32>, String> {
        Ok(vec![0])
    }

    fn has_restriction(&self, _user_id: u32, _restriction: &str) -> Result<bool, String> {
        Ok(false)
    }
}

struct Authorizer;

impl PermissionCallerAuthorizer for Authorizer {
    fn uid_has_permission(&self, _uid: u32, _permission_name: &str) -> Result<bool, String> {
        Ok(true)
    }
}

struct AppOps;

impl PermissionAutoRevokeAppOps for AppOps {
    fn check_mode(&self, _op: u32, _uid: u32, _package_name: &str) -> Result<i32, String> {
        Ok(0)
    }

    fn set_mode(&self, _op: u32, _uid: u32, _package_name: &str, _mode: i32) -> Result<(), String> {
        Ok(())
    }
}

struct SoftPolicy;

impl PermissionSoftRestrictedPolicy for SoftPolicy {
    fn may_grant_permission(
        &self,
        _package_name: &str,
        _app_id: u32,
        _user_id: u32,
        _permission_name: &str,
    ) -> Result<bool, String> {
        Ok(true)
    }
}

struct Persistence {
    log: Arc<Mutex<Vec<String>>>,
    fail_user: Arc<Mutex<Option<u32>>>,
}

impl PermissionPersistenceScheduler for Persistence {
    fn schedule_write(&self, user_id: u32) -> Result<(), String> {
        self.log.lock().unwrap().push(format!("async:{user_id}"));
        if self.fail_user.lock().unwrap().is_some() {
            Err("queue rejected".to_owned())
        } else {
            Ok(())
        }
    }

    fn write_sync(&self, user_id: u32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.log.lock().unwrap().push(format!("sync:{user_id}"));
        if *self.fail_user.lock().unwrap() == Some(user_id) {
            Err(native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "write failed")))
        } else {
            Ok(())
        }
    }

    fn ensure_recovered(&self, _user_id: u32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        Ok(())
    }

    fn cancel_user(&self, _user_id: u32) -> Result<(), String> {
        Ok(())
    }
}

struct Effects(Arc<Mutex<Vec<String>>>);

impl PermissionOwnerEffects for Effects {
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push(format!("kill:{app_id}:{user_id}:{reason}"));
        Ok(())
    }

    fn permissions_changed(&self, uid: u32) -> Result<(), String> {
        self.0.lock().unwrap().push(format!("listener:{uid}"));
        Ok(())
    }

    fn permission_definitions_changed(&self, async_write: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0
            .lock()
            .unwrap()
            .push(format!("settings:{async_write}"));
        Ok(())
    }
}

fn definition(flags: u32) -> PermissionDefinition {
    PermissionDefinition::new(
        "permission.TEST",
        "test.package",
        PermissionType::Manifest,
        PROTECTION_DANGEROUS,
        flags,
        10_123,
    )
    .with_gids(vec![3_003], false)
}

fn package(flags: u32) -> PermissionPackageSnapshot {
    PermissionPackageSnapshot {
        package_name: "test.package".to_owned(),
        app_id: 10_123,
        target_sdk_version: 34,
        instant_app: false,
        system_package: false,
        permission_controller: false,
        shared_user_name: Some("shared.test".to_owned()),
        installer_uid: None,
        auto_revoke_policy: 0,
        install_grant_facts: BTreeMap::new(),
        requested_permissions: vec!["permission.TEST".to_owned()],
        permissions: vec![definition(flags)],
        permission_groups: Vec::new(),
        permission_trees: Vec::new(),
    }
}

fn request(current: PermissionPackageSnapshot) -> PermissionPackageInstallRequest {
    PermissionPackageInstallRequest {
        package_generation: 7,
        package_transaction_token: 41,
        kind: PermissionInstallKind::Update,
        previous_package: Some(package(0)),
        previous_app_id: None,
        users: vec![PermissionInstallUserFacts {
            user_id: 0,
            instant_app: false,
            permission_policy_initialized: true,
            uid_requested_permissions: BTreeSet::from(["permission.TEST".to_owned()]),
            uid_implicit_permissions: BTreeSet::new(),
            uid_target_sdk_version: 34,
            previous_uid_survivor_requests: BTreeSet::new(),
            post_commit_package_identities: vec![
                PermissionPackageIdentity::shared("test.package", 10_123, "shared.test").unwrap(),
                PermissionPackageIdentity::shared("peer.package", 10_123, "shared.test").unwrap(),
            ],
        }],
        install_user_ids: BTreeSet::from([0]),
        params: PermissionInstallParams::default(),
        request_legacy_external_storage: false,
        previous_request_legacy_external_storage: Some(false),
        package: current,
    }
}

fn batch_request(request: PermissionPackageInstallRequest) -> PermissionPackageInstallBatchRequest {
    PermissionPackageInstallBatchRequest {
        package_generation: request.package_generation,
        package_transaction_token: request.package_transaction_token,
        expected_package_names: vec![request.package.package_name.clone()],
        leaves: vec![request],
    }
}

fn fixture(
    fail: bool,
) -> (
    Arc<PermissionManagerOwner>,
    Arc<RwLock<PermissionStore>>,
    Arc<Mutex<Vec<String>>>,
) {
    let (owner, store, log, _) = fixture_with_failure_user(fail.then_some(0));
    (owner, store, log)
}

#[test]
fn config_declaration_requires_system_owner_and_retains_gids_on_replacement() {
    use native_permission_state::state::PROTECTION_SIGNATURE;
    let (owner, store, effects) = fixture(false);
    let mut config = PermissionDefinition::new(
        "permission.CONFIG", "android", PermissionType::Config, PROTECTION_SIGNATURE, 0, 0,
    ).with_gids(vec![3003], true);
    config.mark_unreconciled();
    store.write().unwrap().registry_mut().add_permission(config.clone());
    let mut incoming = package(0);
    incoming.permissions = vec![PermissionDefinition::new(
        "permission.CONFIG", &incoming.package_name, PermissionType::Manifest,
        PROTECTION_SIGNATURE, 0, incoming.app_id,
    )];
    owner.register_package_declarations(&incoming, false).unwrap();
    assert_eq!(store.read().unwrap().registry().permission("permission.CONFIG"), Some(&config));
    incoming.system_package = true;
    owner.register_package_declarations(&incoming, false).unwrap();
    // Updating the same package must not discard the configuration's per-user GIDs or type.
    owner.register_package_declarations(&incoming, true).unwrap();
    {
        let state = store.read().unwrap();
        let definition = state.registry().permission("permission.CONFIG").unwrap();
        assert_eq!(definition.package_name(), incoming.package_name);
        assert_eq!(definition.uid(), incoming.app_id);
        assert!(definition.is_reconciled());
        assert_eq!(definition.permission_type(), PermissionType::Config);
        assert_eq!(state.gids_for_permission("permission.CONFIG", 10), vec![1_003_003]);
    }
    incoming.package_name = "another.system.package".to_owned();
    incoming.permissions = vec![PermissionDefinition::new(
        "permission.CONFIG", &incoming.package_name, PermissionType::Manifest,
        PROTECTION_SIGNATURE, 0, incoming.app_id,
    )];
    owner.register_package_declarations(&incoming, false).unwrap();
    assert_eq!(store.read().unwrap().registry().permission("permission.CONFIG")
        .unwrap().package_name(), "test.package");
    assert!(effects.lock().unwrap().is_empty());
}

#[test]
fn granted_query_reads_uid_state_and_preserves_instant_and_missing_semantics() {
    use native_permission_state::state::PROTECTION_FLAG_INSTANT;
    let (owner, store, effects) = fixture(false);
    {
        let mut state = store.write().unwrap();
        for (name, protection) in [
            ("permission.INSTANT", PROTECTION_DANGEROUS | PROTECTION_FLAG_INSTANT),
            ("permission.PEER", PROTECTION_DANGEROUS),
        ] {
            state.registry_mut().add_permission(PermissionDefinition::new(
                name, "peer.package", PermissionType::Manifest, protection, 0, 10_123));
            state.grant_permission(0, 10_123, name).unwrap();
        }
        let uid = state.user_state_mut(0).uid_state_mut(10_123);
        uid.put_permission("permission.UNKNOWN", true, 0);
        uid.put_permission("permission.NOT_GRANTED", false, FLAG_PERMISSION_USER_SET);
        let instant_state = uid.clone();
        state.user_state_mut(1).replace_uid_state(10_123, instant_state);
        state.create_user(3);
    }
    let expected = BTreeSet::from([
        "permission.TEST".to_owned(), "permission.INSTANT".to_owned(),
        "permission.PEER".to_owned(), "permission.UNKNOWN".to_owned(),
    ]);
    // The queried package requests only TEST; PEER and the retained unknown definition belong
    // to the same UID and must not disappear from the ordinary granted-set query.
    assert_eq!(owner.granted_permissions("test.package", 0).unwrap(), expected);
    assert_eq!(owner.granted_permissions("test.package", 1).unwrap(),
        BTreeSet::from(["permission.INSTANT".to_owned()]));
    assert!(owner.granted_permissions("absent", 0).unwrap().is_empty());
    assert!(owner.granted_permissions("test.package", 2).unwrap().is_empty());
    assert!(owner.granted_permissions("test.package", 3).unwrap().is_empty());
    assert!(owner.granted_permissions("query.error", 0).is_err());
    assert!(owner.granted_permissions("test.package", u32::MAX).is_err());
    let state = store.read().unwrap();
    assert!(state.user_state(2).is_none());
    assert!(state.user_state(3).unwrap().uid_state(10_123).is_none());
    assert!(state.permission_state(1, 10_123, "permission.PEER").0);
    assert!(state.permission_state(1, 10_123, "permission.UNKNOWN").0);
    assert!(effects.lock().unwrap().is_empty());
}

#[test]
fn permission_group_query_preserves_nullable_security_and_owner_errors() {
    use native_permission_state::state::PermissionGroupDefinition;
    use owner::{PermissionCaller, PermissionOwnerError};
    let (owner, store, _) = fixture(false);
    {
        let mut state = store.write().unwrap();
        for (name, package) in [("visible", "test.package"), ("hidden", "query.hidden"),
            ("error", "query.error")] {
            state.registry_mut().add_permission_group(
                PermissionGroupDefinition::new(name, package));
        }
    }
    let caller = PermissionCaller { uid: 10_123, pid: 123 };
    assert!(owner.permission_group(caller, "absent").unwrap().is_none());
    assert_eq!(owner.permission_group(caller, "visible").unwrap().unwrap().package_name(),
        "test.package");
    // The hidden-group branch writes through the real liblog client. A missing Host logd is
    // not a reason to turn the nullable query into an error; this does not verify device logs.
    assert!(owner.permission_group(caller, "hidden").unwrap().is_none());
    assert!(matches!(owner.permission_group(caller, "error"),
        Err(PermissionOwnerError::External(_))));
    let instant = PermissionCaller { uid: 10_456, pid: 123 };
    assert!(owner.permission_group(instant, "visible").unwrap().is_none());
    // The instant-app check precedes even the Package visibility lookup which would fail.
    assert!(owner.permission_group(instant, "error").unwrap().is_none());
}

#[test]
fn default_policy_preserves_fixed_flags_and_review_contract() {
    use native_permission_state::state::{
        FLAG_PERMISSION_GRANTED_BY_DEFAULT as DEFAULT,
        FLAG_PERMISSION_POLICY_FIXED as POLICY,
        FLAG_PERMISSION_SYSTEM_FIXED as FIXED,
        FLAG_PERMISSION_USER_FIXED as USER_FIXED,
        FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT as EXEMPT,
        FLAG_PERMISSION_REVIEW_REQUIRED as REVIEW,
    };
    // (old flags, initially granted, grant operation, systemFixed, final grant, final flags)
    for (flags, initial, grant, fixed, expected_grant, expected_flags) in [
        (DEFAULT | POLICY | EXEMPT, true, false, true, true, DEFAULT | POLICY | EXEMPT),
        (DEFAULT | FIXED | EXEMPT, true, false, false, true, DEFAULT | FIXED | EXEMPT),
        (DEFAULT | FIXED | EXEMPT, true, false, true, false, FIXED | EXEMPT),
        (USER_FIXED, true, true, false, true, USER_FIXED),
        (REVIEW, true, true, false, true, DEFAULT),
        (DEFAULT | FIXED, false, true, true, true, DEFAULT | FIXED),
        (DEFAULT | FIXED, true, true, false, true, DEFAULT),
    ] {
        let (owner, store, log) = fixture(false);
        {
            let mut state = store.write().unwrap();
            if !initial {
                state.revoke_permission(0, 10_123, "permission.TEST").unwrap();
            }
            state.update_permission_flags(0, 10_123, "permission.TEST", flags, flags).unwrap();
        }
        owner.apply_default_permission_set(owner::PermissionCaller { uid: owner::SYSTEM_UID, pid: 1 },
            &["test.package".to_owned()], 0,
            &["permission.TEST"], grant, fixed, false, false,
            &["permission.TEST".to_owned()]).unwrap();
        assert_eq!(owner.permission_policy_grant_state("test.package", 0, "permission.TEST").unwrap(),
            (expected_grant, expected_flags), "flags={flags:#x}, grant={grant}, fixed={fixed}");
        if initial && !expected_grant {
            assert!(log.lock().unwrap().windows(3).any(|events|
                events == ["listener:10123", "settings:false", "kill:10123:0:permissions revoked"]),
                "runtime revoke must request the synchronous global Settings write before kill");
        }
    }
    // The public revoke entry preserves null versus empty/custom reasons through the same
    // real mutation and ordered persistence/effect path used by the default policy.
    for (reason, expected) in [(None, "permissions revoked"), (Some(""), ""),
        (Some("policy changed"), "policy changed")]
    {
        let (owner, _, log) = fixture(false);
        assert!(owner.revoke_runtime_permission(
            owner::PermissionCaller { uid: owner::SYSTEM_UID, pid: 1 },
            "test.package", "permission.TEST", 0, reason).unwrap());
        assert!(log.lock().unwrap().windows(3).any(|events| events == [
            "listener:10123".to_owned(), "settings:false".to_owned(),
            format!("kill:10123:0:{expected}")
        ]));
    }
    // Unknown definitions must reach the real grant operation, not become a successful skip.
    let (owner, store, _) = fixture(false);
    {
        let mut state = store.write().unwrap();
        state.revoke_permission(0, 10_123, "permission.TEST").unwrap();
        state.registry_mut().remove_permission("permission.TEST");
    }
    assert!(matches!(owner.apply_default_permission_set(
        owner::PermissionCaller { uid: owner::SYSTEM_UID, pid: 1 },
        &["test.package".to_owned()], 0, &["permission.TEST"], true, false,
        false, false, &["permission.TEST".to_owned()]),
        Err(owner::PermissionOwnerError::InvalidArgument(_))));

    // A default-policy grant must not bypass PermissionManager's hard-restriction check.
    // The allowlisted case also proves that the exemption is applied before that check.
    for allowlist in [false, true] {
        let (owner, store, _) = fixture(false);
        {
            let mut state = store.write().unwrap();
            state.registry_mut().add_permission(definition(PERMISSION_INFO_FLAG_HARD_RESTRICTED));
            state.revoke_permission(0, 10_123, "permission.TEST").unwrap();
        }
        owner.apply_default_permission_set(owner::PermissionCaller { uid: owner::SYSTEM_UID, pid: 1 },
            &["test.package".to_owned()], 0, &["permission.TEST"], true, false,
            allowlist, false, &["permission.TEST".to_owned()]).unwrap();
        assert_eq!(owner.permission_policy_grant_state("test.package", 0, "permission.TEST").unwrap(),
            (allowlist, DEFAULT | if allowlist { EXEMPT } else { 0 }));
    }
}

fn fixture_with_failure_user(
    failed_user: Option<u32>,
) -> (
    Arc<PermissionManagerOwner>,
    Arc<RwLock<PermissionStore>>,
    Arc<Mutex<Vec<String>>>,
    Arc<Mutex<Option<u32>>>,
) {
    let current = package(PERMISSION_INFO_FLAG_HARD_RESTRICTED);
    let mut store = PermissionStore::default();
    store.registry_mut().add_permission(definition(0));
    store
        .grant_permission(0, 10_123, "permission.TEST")
        .unwrap();
    let store = Arc::new(RwLock::new(store));
    let log = Arc::new(Mutex::new(Vec::new()));
    let fail_user = Arc::new(Mutex::new(failed_user));
    let owner = Arc::new(PermissionManagerOwner::new(
        Arc::clone(&store),
        Arc::new(Packages(current)),
        Arc::new(Users),
        Arc::new(Authorizer),
        Arc::new(Persistence {
            log: Arc::clone(&log),
            fail_user: Arc::clone(&fail_user),
        }),
        Arc::new(AppOps),
        Arc::new(SoftPolicy),
        Arc::new(Effects(Arc::clone(&log))),
    ));
    (owner, store, log, fail_user)
}

#[test]
fn install_fails_closed_until_boot_reconciliation_is_complete() {
    let (owner, store, log) = fixture(false);
    assert!(owner
        .prepare_package_install_settings_transaction(request(package(
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
        )))
        .is_err());
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn install_rejects_missing_package_generation_identity_without_effects() {
    let (owner, store, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let mut raw_request = request(package(PERMISSION_INFO_FLAG_HARD_RESTRICTED));
    raw_request.package_generation = 0;
    assert!(owner
        .prepare_package_install_settings_transaction(raw_request)
        .is_err());
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn dropping_prepared_install_has_zero_live_or_external_effects() {
    let (owner, store, log) = fixture(true);
    owner.mark_package_reconciliation_complete().unwrap();
    let mut current = package(PERMISSION_INFO_FLAG_HARD_RESTRICTED);
    current.permissions.push(current.permissions[0].clone());
    current.validate().unwrap();
    let transaction = owner
        .prepare_package_install_settings_transaction(request(current))
        .unwrap();
    assert_eq!(transaction.settings_fragments().package_generation(), 7);
    let package_list = transaction
        .settings_fragments()
        .package_list_projection()
        .get("test.package")
        .unwrap();
    assert_eq!(package_list.app_id(), 10_123);
    assert_eq!(package_list.shared_user_name(), Some("shared.test"));
    assert_eq!(
        package_list.gids_by_user().get(&0).map(Vec::as_slice),
        Some(&[][..])
    );
    assert!(package_list.serialized_gids().is_empty());
    assert_eq!(
        transaction
            .settings_fragments()
            .package_list_projection()
            .get("peer.package")
            .unwrap(),
        package_list
    );
    drop(transaction);
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn package_list_projection_rejects_cross_user_app_id_drift_without_effects() {
    let (owner, store, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let mut install = request(package(PERMISSION_INFO_FLAG_HARD_RESTRICTED));
    let mut second_user = install.users[0].clone();
    second_user.user_id = 1;
    second_user.post_commit_package_identities[1] =
        PermissionPackageIdentity::shared("peer.package", 10_124, "shared.test").unwrap();
    install.users.push(second_user);
    assert!(owner
        .prepare_package_install_settings_transaction(install)
        .is_err());
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn synchronous_permission_write_failure_keeps_live_state_without_callbacks() {
    let (owner, store, log) = fixture(true);
    owner.mark_package_reconciliation_complete().unwrap();
    let transaction = owner
        .prepare_package_install_settings_transaction(request(package(
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
        )))
        .unwrap();
    let receipt = owner.commit_package_install_permission_state(transaction, 7, 41).unwrap();
    assert!(log.lock().unwrap().is_empty());
    assert!(store.read().unwrap().permission_state(0, 10_123, "permission.TEST").0);
    assert!(owner.acknowledge_package_install_settings_transaction(receipt, 7, 41).is_err());
    // PermissionManagerServiceImpl.restorePermissionState modifies live UID state before
    // onPermissionUpdated invokes Package's writer. An injected writer error is not rollback.
    assert!(!store.read().unwrap().permission_state(0, 10_123, "permission.TEST").0);
    assert_eq!(*log.lock().unwrap(), vec!["sync:0"]);
}

#[test]
fn mismatched_ack_token_fails_before_live_publication() {
    let (owner, store, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let transaction = owner
        .prepare_package_install_settings_transaction(request(package(
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
        )))
        .unwrap();
    assert!(owner
        .commit_package_install_permission_state(transaction, 7, 42)
        .is_err());
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn raced_permission_baseline_makes_ack_stale_without_effects() {
    let (owner, store, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let transaction = owner
        .prepare_package_install_settings_transaction(request(package(
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
        )))
        .unwrap();
    store
        .write()
        .unwrap()
        .update_permission_flags(
            0,
            10_123,
            "permission.TEST",
            FLAG_PERMISSION_USER_SET,
            FLAG_PERMISSION_USER_SET,
        )
        .unwrap();
    assert!(owner
        .commit_package_install_permission_state(transaction, 7, 41)
        .is_err());
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn restricted_update_orders_listener_critical_write_and_kill() {
    let (owner, store, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let transaction = owner
        .prepare_package_install_settings_transaction(request(package(
            PERMISSION_INFO_FLAG_HARD_RESTRICTED,
        )))
        .unwrap();
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
    let persisted = owner
        .commit_package_install_permission_state(transaction, 7, 41)
        .unwrap();
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
    let report = owner
        .acknowledge_package_install_settings_transaction(persisted, 7, 41)
        .unwrap();
    assert_eq!(report.synchronously_persisted_user_ids, vec![0]);
    assert_eq!(report.revoked_uids, vec![10_123]);
    assert!(
        !store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert_eq!(
        *log.lock().unwrap(),
        vec!["sync:0", "listener:10123", "settings:false", "kill:10123:0:permissions revoked",]
    );
}

#[test]
fn batch_rejects_partial_session_set_coverage_without_effects() {
    let (owner, store, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let mut batch = batch_request(request(package(PERMISSION_INFO_FLAG_HARD_RESTRICTED)));
    batch
        .expected_package_names
        .push("missing.session.leaf".to_owned());
    assert!(owner
        .prepare_package_install_settings_batch_transaction(batch)
        .is_err());
    assert!(
        store
            .read()
            .unwrap()
            .permission_state(0, 10_123, "permission.TEST")
            .0
    );
    assert!(log.lock().unwrap().is_empty());
}

#[test]
fn batch_has_one_in_flight_generation_and_drop_releases_it() {
    let (owner, _, log) = fixture(false);
    owner.mark_package_reconciliation_complete().unwrap();
    let batch = batch_request(request(package(PERMISSION_INFO_FLAG_HARD_RESTRICTED)));
    let first = owner
        .prepare_package_install_settings_batch_transaction(batch.clone())
        .unwrap();
    assert!(owner
        .prepare_package_install_settings_batch_transaction(batch.clone())
        .is_err());
    assert!(log.lock().unwrap().is_empty());
    drop(first);
    assert!(owner
        .prepare_package_install_settings_batch_transaction(batch)
        .is_ok());
}

#[test]
fn batch_write_failure_keeps_complete_live_state_without_false_acknowledgement() {
    let (owner, store, log, _) = fixture_with_failure_user(Some(1));
    store.write().unwrap().grant_permission(1, 10_123, "permission.TEST").unwrap();
    owner.mark_package_reconciliation_complete().unwrap();
    let mut install = request(package(PERMISSION_INFO_FLAG_HARD_RESTRICTED));
    let mut second_user = install.users[0].clone();
    second_user.user_id = 1;
    install.users.push(second_user);
    install.install_user_ids.insert(1);
    let prepared = owner.prepare_package_install_settings_batch_transaction(batch_request(install)).unwrap();
    let receipt = owner.commit_package_install_batch_permission_state(prepared, 7, 41).unwrap();
    assert!(log.lock().unwrap().is_empty());
    for user in [0, 1] {
        assert!(store.read().unwrap().permission_state(user, 10_123, "permission.TEST").0);
    }
    let error = owner.acknowledge_package_install_settings_batch_transaction(receipt, 7, 41)
        .unwrap_err();
    assert!(error.to_string().contains("write failed"));
    for user in [0, 1] {
        assert!(!store.read().unwrap().permission_state(user, 10_123, "permission.TEST").0);
    }
    // Files are written by Package per user, after the whole UID-state candidate is live.
    // The injected second-user failure neither rolls memory back nor returns a durable success.
    assert_eq!(*log.lock().unwrap(), vec!["sync:0", "sync:1"]);
}
