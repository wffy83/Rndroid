// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DevicePolicy persistence using the original shared file owners.
//!
//! `device_policies.xml` uses the same real/`.tmp` recovery rule as `JournaledFile`; owner,
//! policy-engine, and transfer records use the Android `AtomicFile` `.new`/`.bak` rule.  XML is
//! written as Android Binary XML and accepts legacy text XML during recovery.

#![allow(missing_docs)]

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::android_binary_xml;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_services_image)]
use native_framework::native_atomic_file;
use native_utf16::EncodeUtf16 as _;
use super::policy;
use super::{
    ActiveAdmin, AdminPolicy, AuthorityState, DevicePolicyBundle, DevicePolicyData,
    DevicePolicyEngineState, DevicePolicyError, DevicePolicyLoadReport, DevicePolicyOwner,
    DevicePolicyMigrationFailure, DevicePolicyMigrationReceiver,
    DevicePolicyPersistableBundle, DevicePolicyPersistableValue, DevicePolicyPropertyValue,
    DevicePolicyTrustAgent, DevicePolicyValue, EnforcingAdmin, EnforcingAuthority,
    EnginePolicyValue, OwnersData, PolicyState, TransferMetadata, UserId,
};
use android_binary_xml::{
    AttributeValue, Event as AbxEvent, Reader as AbxReader, Writer as AbxWriter,
};
use native_atomic_file::{open_atomic_read, start_atomic_write, finish_atomic_write,
    fail_atomic_write, is_io_error};
use native_file_path_client::FilePath;
use file_stream::{FileInputStream, ScopedInput};
#[cfg(target_os = "android")]
use native_framework::native_journaled_file::{JournaledFile, FilePath as JournalPath};
#[cfg(not(target_os = "android"))]
use native_journaled_file::{JournaledFile, FilePath as JournalPath};
#[cfg(target_os = "android")]
use native_core_oj::{native_file_input_stream as journal_input,
    native_file_output_stream as journal_output};
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as journal_input;
#[cfg(not(target_os = "android"))]
use native_file_output_stream_client as journal_output;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use native_intent::ComponentName;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use xml::reader::{EventReader, XmlEvent};
#[cfg(target_os = "android")]
use native_framework::native_log_output as owner_log;
#[cfg(not(target_os = "android"))]
use native_log_output as owner_log;

const DEVICE_POLICIES_XML: &str = "device_policies.xml";
const DEVICE_OWNER_XML: &str = "device_owner_2.xml";
const PROFILE_OWNER_XML: &str = "profile_owner.xml";
const ENGINE_XML: &str = "device_policy_state.xml";
const TRANSFER_XML: &str = "owner-transfer-metadata.xml";
const TRANSFER_PARAMETERS_XML: &str = "transfer-ownership-parameters.xml";
const POLICIES_VERSION_FILE: &str = "device_policies_version";
const JOURNAL_SUFFIX: &str = ".tmp";
const DPMS_VERSION: i32 = 5;

const BUNDLE_BOOLEAN: &str = "boolean";
const BUNDLE_INTEGER: &str = "integer";
const BUNDLE_STRING: &str = "string";
const BUNDLE_STRING_ARRAY: &str = "string-array";
const BUNDLE_BUNDLE: &str = "bundle";
const BUNDLE_BUNDLE_ARRAY: &str = "bundle-array";

#[derive(Clone, Debug)]
pub struct DevicePolicyStore {
    data_root: PathBuf,
}

impl DevicePolicyStore {
    /// `data_root` is Android `/data`; records are placed below `/data/system` and
    /// `/data/system/users/<id>` exactly like `PolicyPathProvider`.
    pub fn new(data_root: impl Into<PathBuf>) -> Self {
        Self {
            data_root: data_root.into(),
        }
    }

    pub fn android_data() -> Self {
        Self::new("/data")
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    /// Runs Android 14's `PolicyVersionUpgrader` before the live `Owners`/per-user authority is
    /// constructed.  The version journal advances only after every policy/owner file commits;
    /// an interrupted multi-file upgrade therefore repeats idempotently at the next boot.
    pub(crate) fn upgrade_policy(
        &self,
        known_users: &[UserId],
        mut platform_suspended_packages: impl FnMut(UserId) -> Result<Vec<String>, DevicePolicyError>,
    ) -> Result<Vec<String>, DevicePolicyError> {
        let (old_version, version_diagnostic) = self.read_policy_version()?;
        if old_version >= DPMS_VERSION {
            return Ok(version_diagnostic.into_iter().collect());
        }

        let (mut state, mut load_report) = self.load(known_users)?;
        if let Some(diagnostic) = version_diagnostic {
            load_report.recovered_files.push(diagnostic);
        }
        let mut version = old_version;

        // Version 0 -> 1 rewrites the policy files so the obsolete `active-password` record is
        // discarded.  The native parser intentionally never imports that derived cache.
        if version == 0 {
            version = 1;
        }

        // Existing fully managed devices retained the pre-S sensor-permission grant authority.
        if version == 1 {
            if let Some(owner) = state.owners.device_owner.as_ref() {
                if let Some(admin) = state
                    .users
                    .get_mut(&owner.user_id)
                    .and_then(|data| data.admins.get_mut(&owner.admin))
                {
                    admin.properties.insert(
                        "admin-can-grant-sensors-permissions".to_owned(),
                        DevicePolicyPropertyValue::Boolean(true),
                    );
                }
            }
            version = 2;
        }

        // Move either historical protected-package location to the device-owner ActiveAdmin.
        if version == 2 {
            if let Some(owner) = state.owners.device_owner.clone() {
                let protected = take_legacy_owner_protected_packages(&mut state, &owner);
                if let Some(packages) = protected {
                    if let Some(admin) = state
                        .users
                        .get_mut(&owner.user_id)
                        .and_then(|data| data.admins.get_mut(&owner.admin))
                    {
                        admin.properties.insert(
                            "protected_packages".to_owned(),
                            DevicePolicyPropertyValue::Strings(Some(packages)),
                        );
                    }
                }
            }
            version = 3;
        }

        // Package is sampled before writing any upgraded record.  A failed Package authority
        // leaves the old version and all previous files authoritative, so boot cannot publish a
        // silently incomplete owner suspension set.
        if version == 3 {
            let mut owners = Vec::new();
            if let Some(owner) = state.owners.device_owner.as_ref() {
                if state
                    .users
                    .get(&owner.user_id)
                    .map(|data| data.admins.contains_key(&owner.admin))
                    .unwrap_or(false)
                {
                    owners.push((owner.user_id, owner.admin.clone()));
                }
            }
            owners.extend(
                state
                    .owners
                    .profile_owners
                    .values()
                    .filter(|owner| {
                        state
                            .users
                            .get(&owner.user_id)
                            .map(|data| data.admins.contains_key(&owner.admin))
                            .unwrap_or(false)
                    })
                    .map(|owner| (owner.user_id, owner.admin.clone())),
            );
            let mut suspended = Vec::with_capacity(owners.len());
            for (user_id, component) in owners {
                suspended.push((user_id, component, platform_suspended_packages(user_id)?));
            }
            for (user_id, component, packages) in suspended {
                if let Some(admin) = state
                    .users
                    .get_mut(&user_id)
                    .and_then(|data| data.admins.get_mut(&component))
                {
                    admin.properties.insert(
                        "suspended-packages".to_owned(),
                        DevicePolicyPropertyValue::Strings(Some(packages)),
                    );
                }
            }
            version = 4;
        }

        if version == 4 {
            if let Some(system) = state.users.get_mut(&0) {
                system.properties.insert(
                    "keep-profiles-running".to_owned(),
                    DevicePolicyPropertyValue::Boolean(false),
                );
            }
            version = 5;
        }

        if self.save_policy_upgrade(&state)? {
            self.write_policy_version(version)
                .map_err(|error| environment("device policy version", error))?;
        } else {
            owner_log::error(owner_log::SYSTEM, "DevicePolicyManager",
                &format!("Error: Failed upgrading policies to version {version}"));
        }
        Ok(load_report.recovered_files)
    }

    pub(crate) fn load(&self, known_users: &[UserId]) -> Result<(AuthorityState, DevicePolicyLoadReport), DevicePolicyError> {
        let mut state = AuthorityState::default();
        let mut report = DevicePolicyLoadReport::default();
        let mut users = BTreeSet::new();
        users.extend(known_users.iter().copied());
        users.insert(0);

        // OwnersData reads `device_owner_2.xml` and each known user's `profile_owner.xml`
        // independently.  A corrupt device-owner record must not erase valid profile-owner
        // authority (and a corrupt profile record must not hide another user's owner), matching
        // Android's separate OwnerData read-writers.
        let owners = self.read_owners(&users, &mut report)
            .map_err(|e| environment("device/profile owner read", e))?;
        if let Some(owner) = owners.device_owner.as_ref() {
            users.insert(owner.user_id);
        }
        users.extend(owners.profile_owners.keys().copied());
        state.owners = owners;

        for user_id in users {
            let (data, diagnostic) = self.read_user_data(user_id)
                .map_err(DevicePolicyError::PersistenceFailure)?;
            if let Some(diagnostic) = diagnostic { report.recovered_files.push(diagnostic); }
            state.users.insert(user_id, data.unwrap_or_else(|| DevicePolicyData {
                user_id, ..DevicePolicyData::default()
            }));
        }

        match self.read_engine() {
            Ok(engine) => state.engine = engine,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) if !is_io_error(&error) => return Err(environment("device policy engine read", error)),
            Err(error) => report
                .recovered_files
                .push(format!("{}: {error}", self.engine_path().display())),
        }

        match self.read_transfer() {
            Ok(transfer) => state.transfer = transfer,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) if !is_io_error(&error) => return Err(environment("owner transfer read", error)),
            Err(error) => report
                .recovered_files
                .push(format!("{}: {error}", self.transfer_path().display())),
        }

        Ok((state, report))
    }

    /// Individual Android authority files remain atomic independently, as in AOSP.  The transfer
    /// metadata file is written before a transfer and removed only after all owner records commit.
    pub(crate) fn save(&self, state: &AuthorityState) -> Result<(), DevicePolicyError> {
        for data in state.users.values() {
            self.write_user_data(data)
                .map_err(|error| environment("device policy user data", error))?;
        }
        self.write_owners(&state.owners)
            .map_err(|error| environment("device/profile owners", error))?;
        self.write_engine(&state.engine)
            .map_err(|error| environment("device policy engine", error))?;
        match state.transfer.as_ref() {
            Some(transfer) => self
                .write_transfer(transfer)
                .map_err(|error| environment("owner transfer metadata", error))?,
            None => {
                delete_file(&self.transfer_path()).map_err(|e| environment("owner transfer delete", e))?;
            }
        }
        Ok(())
    }

    /// `Owners.markMigrationToPolicyEngine` writes only DeviceOwnerReadWriter.
    pub(crate) fn write_migration_marker(&self, owners: &OwnersData,
        receiver: &mut impl DevicePolicyMigrationReceiver) -> Result<(), DevicePolicyMigrationFailure> {
        // Owners.markMigrationToPolicyEngine ignores the shared writer's boolean, but not
        // an unchecked failure of its log/cleanup. Do not fork its shouldWrite decision.
        self.write_device_owner(owners, &mut MigrationOwnerWriter(receiver)).map(|_| ())
    }

    pub(crate) fn write_migration_engine(&self, engine: &DevicePolicyEngineState,
        receiver: &mut impl DevicePolicyMigrationReceiver) -> Result<(), DevicePolicyMigrationFailure> {
        write_migration_atomic(&self.engine_path(), || serialize_engine(engine),
            "DevicePolicyEngine", receiver)
    }

    fn save_policy_upgrade(&self, state: &AuthorityState) -> Result<bool, DevicePolicyError> {
        for data in state.users.values() {
            if !self.write_user_data(data)
                .map_err(|error| environment("upgraded device policy user data", error))? {
                return Ok(false);
            }
        }
        // PolicyVersionUpgrader uses the DO boolean in allWritesSuccessful. A caught
        // IOException must stop the later owner writes/version marker, not become success.
        if !self.write_device_owner(&state.owners, &mut OwnerIoWriter("DevicePolicyManagerService"))
            .map_err(|error| environment("upgraded device owner", error))? {
            return Ok(false);
        }
        self.write_profile_owners(&state.owners)
            .map_err(|error| environment("upgraded profile owners", error))?;
        Ok(true)
    }

    pub(crate) fn save_transfer_before_owner_change(&self, transfer: &TransferMetadata) -> Result<(), DevicePolicyError> {
        // `TransferOwnershipMetadataManager.saveMetadataFile()` reports failures only to the
        // system log and deletes a partial journal; it does not fail the public transfer call.
        // Preserve that AOSP contract here rather than exposing a native-only error.
        if let Err(error) = self.write_transfer(transfer) {
            if !is_io_error(&error) { return Err(environment("owner transfer write", error)); }
        }
        Ok(())
    }

    /// The transfer extras are a distinct Android AtomicFile, written before the ownership
    /// journal exactly as DPMS does.  They intentionally outlive the journal after a successful
    /// transfer so the incoming owner can retrieve them through `getTransferOwnershipBundle`.
    pub(crate) fn save_transfer_bundle_before_owner_change(
        &self,
        user_id: UserId,
        bundle: &DevicePolicyPersistableBundle,
    ) -> Result<(), DevicePolicyError> {
        let path = self.transfer_parameters_path(user_id);
        // DPMS intentionally treats this auxiliary handoff file as best-effort: a failed write
        // is logged and removed, but does not leave the ownership journal or transfer half-done.
        // Keep that observable transfer result while ensuring a stale prior bundle is never
        // exposed to the incoming owner.
        let result = write_atomic(&path, || serialize_transfer_bundle(bundle), true);
        if let Err(error) = result {
            if !is_io_error(&error) { return Err(environment("owner transfer bundle write", error)); }
        }
        Ok(())
    }

    pub(crate) fn read_transfer_bundle(
        &self,
        user_id: UserId,
    ) -> Result<Option<DevicePolicyPersistableBundle>, DevicePolicyError> {
        let path = self.transfer_parameters_path(user_id);
        if !file_exists(&path).map_err(|e| environment("owner transfer bundle exists", e))? {
            return Ok(None);
        }
        // Android returns null rather than surfacing a corrupt or unreadable transfer handoff
        // file to the current owner.  The ownership record remains authoritative.
        match read_plain(&path).and_then(|bytes| parse_transfer_bundle(&bytes)) {
            Ok(bundle) => Ok(Some(bundle)),
            Err(error) if is_io_error(&error) => Ok(None),
            Err(error) => Err(environment("owner transfer bundle read", error)),
        }
    }

    pub(crate) fn delete_transfer_bundle(&self, user_id: UserId) -> Result<(), DevicePolicyError> {
        let path = self.transfer_parameters_path(user_id);
        // `deleteTransferOwnershipBundleLocked` is a best-effort File.delete() in AOSP.  It
        // must not make an already-committed owner clear or boot repair look failed to Binder.
        delete_file(&path).map_err(|e| environment("owner transfer bundle delete", e))
    }

    /// Deletes only the in-progress ownership journal.  The incoming owner's parameter bundle is
    /// a separate handoff record and intentionally survives a successful transfer.
    pub(crate) fn delete_transfer_metadata(&self) -> Result<(), DevicePolicyError> {
        delete_file(&self.transfer_path()).map_err(|e| environment("owner transfer delete", e))
    }

    /// Mirrors `removeUserData` after the remaining owner/engine records have committed.  A stale
    /// per-user journal must not revive an old administrator if Android reuses the numeric id.
    pub(crate) fn delete_user_data(&self, user_id: UserId) -> Result<(), DevicePolicyError> {
        let path = self.user_policy_path(user_id);
        // DPMS.removeUserData deletes only DEVICE_POLICIES_XML, not journal/Atomic siblings.
        delete_file(&path).map_err(|e| environment("removed-user device policy", e))
    }

    fn system_dir(&self) -> PathBuf {
        self.data_root.join("system")
    }

    fn user_system_dir(&self, user_id: UserId) -> PathBuf {
        self.system_dir().join("users").join(user_id.to_string())
    }

    fn user_policy_path(&self, user_id: UserId) -> PathBuf {
        if user_id == 0 {
            self.system_dir().join(DEVICE_POLICIES_XML)
        } else {
            self.user_system_dir(user_id).join(DEVICE_POLICIES_XML)
        }
    }

    fn device_owner_path(&self) -> PathBuf {
        self.system_dir().join(DEVICE_OWNER_XML)
    }

    fn profile_owner_path(&self, user_id: UserId) -> PathBuf {
        self.user_system_dir(user_id).join(PROFILE_OWNER_XML)
    }

    fn engine_path(&self) -> PathBuf {
        self.system_dir().join(ENGINE_XML)
    }

    fn transfer_path(&self) -> PathBuf {
        self.system_dir().join(TRANSFER_XML)
    }

    fn transfer_parameters_path(&self, user_id: UserId) -> PathBuf {
        self.user_system_dir(user_id).join(TRANSFER_PARAMETERS_XML)
    }

    fn policy_version_path(&self) -> PathBuf {
        self.system_dir().join(POLICIES_VERSION_FILE)
    }

    fn read_policy_version(&self) -> Result<(i32, Option<String>), DevicePolicyError> {
        let path = self.policy_version_path();
        // chooseForRead precedes PolicyVersionUpgrader's three-class catch.
        let file = journal(&path).map_err(|error| environment("device policy version", error))?
            .choose_for_read().map_err(DevicePolicyError::PersistenceFailure)?;
        let bytes = match read_journal_file(&file) {
            Ok(bytes) => bytes,
            Err(error) if is_io_error(&error) => {
                policy_io_log(6, "Error reading version", &error)
                    .map_err(|error| DevicePolicyError::PersistenceFailure(policy_callback_failure(
                        io::Error::new(io::ErrorKind::Other, error))))?;
                return Ok((0, Some(format!("{}: {error}", path.display()))));
            }
            Err(error) => return Err(environment("device policy version", error)),
        };
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(error) => {
                let error = io::Error::new(io::ErrorKind::InvalidData, error);
                policy_io_log(6, "Error reading version", &error)
                    .map_err(|error| DevicePolicyError::PersistenceFailure(policy_callback_failure(
                        io::Error::new(io::ErrorKind::Other, error))))?;
                return Ok((0, Some(format!("{}: {error}", path.display()))));
            }
        };
        let version = if text.is_empty() {
            Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &"Index 0 out of bounds for length 0".to_utf16_vec())))
        } else {
            let line = text.split(['\r', '\n']).next().expect("nonempty version text has a first line");
            #[cfg(target_os = "android")]
            { native_core_oj::native_integer_sdk_owner::parse_int(Some(&line.to_utf16_vec())) }
            #[cfg(not(target_os = "android"))]
            { line.parse::<i32>().map_err(|_| native_throwable_sdk::number_format_message(Some(
                &format!("For input string: \"{line}\"").to_utf16_vec()))) }
        };
        match version {
            Ok(version) => Ok((version, None)),
            Err(error) => {
                use native_throwable_sdk::CatchMembership as C;
                if ![C::NumberFormat, C::IndexOutOfBounds].iter().any(|kind|
                    native_throwable_sdk::has_catch_membership(&error, *kind)) {
                    return Err(DevicePolicyError::PersistenceFailure(error));
                }
                let error = journal_failure(error);
                policy_io_log(6, "Error reading version", &error)
                    .map_err(|error| DevicePolicyError::PersistenceFailure(policy_callback_failure(
                        io::Error::new(io::ErrorKind::Other, error))))?;
                Ok((0, Some(format!("{}: {error}", path.display()))))
            }
        }
    }

    fn write_policy_version(&self, version: i32) -> io::Result<()> {
        let mut journal = journal(&self.policy_version_path())?;
        // Like writeVersion, chooseForWrite is outside the IOException catch.
        let file = journal.choose_for_write().map_err(journal_failure)?;
        let result = (|| {
            let mut output = journal_output::ScopedOutput(
                journal_output::FileOutputStream::open(file.as_utf16(), false)
                    .map_err(|error| error.into_io())?);
            let result = output.write_all(version.to_string().as_bytes());
            let close = output.close().map_err(|error| error.into_io());
            finish_version_io(result, close)
                .and_then(|()| journal.commit().map_err(journal_failure))
        })();
        if let Err(error) = result {
            if !is_io_error(&error) { return Err(error); }
            policy_io_log(6, &format!("Writing version {version} failed"), &error)
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
            journal.rollback().map_err(journal_failure)?;
        }
        Ok(())
    }

    fn read_user_data(&self, user_id: UserId)
        -> Result<(Option<DevicePolicyData>, Option<String>), CallbackFailure> {
        let path = self.user_policy_path(user_id);
        // DevicePolicyData.load chooses before the original read catch. Its
        // stream stays owned through the caught log and the subsequent close.
        // An unchecked exit releases the local stream at Native scope end in
        // both bootstrap and registered-user consumers instead of eventual GC;
        // caught and successful reads keep their explicit close boundary.
        let file = journal(&path).map_err(policy_callback_failure)?.choose_for_read()?;
        let mut input = None;
        let bytes = (|| {
            input = Some(journal_input::ScopedInput(journal_input::FileInputStream::open(
                file.as_utf16()).map_err(|error| error.into_io())?));
            let mut bytes = Vec::new();
            input.as_mut().expect("same opened policy input").read_to_end(&mut bytes)?;
            Ok(bytes)
        })();
        let (data, diagnostic) = match bytes {
            Ok(bytes) => {
                // The existing parser cannot preserve an original caught XML
                // failure's partially loaded state. Keep that unsupported case
                // explicit for both callers instead of publishing empty authority.
                (Some(parse_user_data(&bytes, user_id).map_err(policy_callback_failure)?), None)
            }
            Err(error) if is_io_error(&error) => {
                if native_atomic_file::is_file_not_found(&error) { (None, None) }
                else {
                    registered_policy_io_log(&format!("failed parsing {}", path.display()), &error)
                        .map_err(|error| policy_callback_failure(io::Error::new(io::ErrorKind::Other, error)))?;
                    (None, Some(format!("{}: {error}", path.display())))
                }
            }
            Err(error) => return Err(policy_callback_failure(error)),
        };
        if let Some(input) = input.as_ref() {
            if let Err(error) = input.close() {
                if !error.is_io() { return Err(policy_callback_failure(error.into_io())); }
            }
        }
        Ok((data, diagnostic))
    }

    pub(crate) fn write_user_data(&self, data: &DevicePolicyData) -> io::Result<bool> {
        write_journal(&self.user_policy_path(data.user_id), || serialize_user_data(data))
    }

    pub(super) fn load_registered_user(&self, user: UserId)
        -> Result<Option<DevicePolicyData>, super::DevicePolicyUserStartFailure> {
        self.read_user_data(user).map(|(data, _)| data)
            .map_err(|error| Box::new(error) as super::DevicePolicyUserStartFailure)
    }

    /// saveSettingsLocked stores only this user's JournaledFile, not Owners/engine or
    /// another cached user. DevicePolicyData.store catches IO and returns false.
    pub(super) fn save_registered_user(&self, data: &DevicePolicyData)
        -> Result<bool, super::DevicePolicyUserStartFailure> {
        self.write_user_data(data).map_err(registered_policy_io_failure)
    }

    fn read_owners(
        &self,
        known_users: &BTreeSet<UserId>,
        report: &mut DevicePolicyLoadReport,
    ) -> io::Result<OwnersData> {
        let mut owners = OwnersData::default();
        if file_exists(&self.device_owner_path())? {
            if let Err(error) = read_atomic(&self.device_owner_path())
                .and_then(|bytes| parse_device_owner(&bytes, &mut owners))
            {
                if !is_io_error(&error) { return Err(error); }
                report
                    .recovered_files
                    .push(format!("{}: {error}", self.device_owner_path().display()));
            }
        }

        for user_id in known_users {
            let path = self.profile_owner_path(*user_id);
            if !file_exists(&path)? {
                continue;
            }
            if let Err(error) = read_atomic(&path)
                .and_then(|bytes| parse_profile_owner(&bytes, *user_id, &mut owners))
            {
                if !is_io_error(&error) { return Err(error); }
                report
                    .recovered_files
                    .push(format!("{}: {error}", path.display()));
            }
        }
        Ok(owners)
    }

    fn write_owners(&self, owners: &OwnersData) -> io::Result<()> {
        // Owners.writeDeviceOwner is void and ignores a caught IOException's false result.
        self.write_device_owner(owners, &mut OwnerIoWriter("DevicePolicyManagerService"))?;

        self.write_profile_owners(owners)
    }

    fn write_device_owner<R: OwnerFileWriter>(
        &self, owners: &OwnersData, receiver: &mut R,
    ) -> Result<bool, R::Error> {
        // DeviceOwnerReadWriter.shouldWrite excludes the migration bit, owner types, freeze
        // record and deprecated fields. These validated Bundle slots represent its actual
        // non-null SystemUpdatePolicy/SystemUpdateInfo, not arbitrary non-empty properties.
        let should_write = owners.device_owner.is_some()
            || matches!(owners.properties.get("system-update-policy"),
                Some(DevicePolicyPropertyValue::Bundle(_)))
            || matches!(owners.properties.get("pending-ota-info"),
                Some(DevicePolicyPropertyValue::Bundle(_)));
        if should_write {
            write_owner_atomic(&self.device_owner_path(), || serialize_device_owner(owners),
                "Owners", receiver)
        } else {
            // This branch precedes AtomicFile and its IOException catch. File.delete false
            // logs and returns true; it is not a thrown I/O failure or a reason to serialize.
            let file = FilePath::from_native_path(&self.device_owner_path())
                .map_err(|error| receiver.io_failure(error))?;
            if file.exists().map_err(io::Error::from).map_err(|error| receiver.io_failure(error))?
                && !file.delete().map_err(io::Error::from).map_err(|error| receiver.io_failure(error))? {
                receiver.removal_failed(file.as_utf16());
            }
            Ok(true)
        }
    }

    fn write_profile_owners(&self, owners: &OwnersData) -> io::Result<()> {
        let mut profile_users = BTreeSet::new();
        profile_users.extend(owners.profile_owners.keys().copied());
        let users_root = self.system_dir().join("users");
        if users_root.is_dir() {
            for entry in fs::read_dir(users_root)? {
                let entry = entry?;
                if let Some(user_id) = entry
                    .file_name()
                    .to_str()
                    .and_then(|value| value.parse().ok())
                {
                    let path = self.profile_owner_path(user_id);
                    if file_exists(&path)? {
                        profile_users.insert(user_id);
                    }
                }
            }
        }
        for user_id in profile_users {
            let path = self.profile_owner_path(user_id);
            if let Some(owner) = owners.profile_owners.get(&user_id) {
                write_atomic(&path, || serialize_profile_owner(owner), false)?;
            } else if file_exists(&path)? {
                delete_file(&path)?;
            }
        }
        Ok(())
    }

    fn read_engine(&self) -> io::Result<DevicePolicyEngineState> {
        let bytes = read_atomic(&self.engine_path())?;
        parse_engine(&bytes)
    }

    fn write_engine(&self, engine: &DevicePolicyEngineState) -> io::Result<()> {
        write_atomic(&self.engine_path(), || serialize_engine(engine), false)
    }

    /// DevicePolicyEngine.write: only the engine AtomicFile, after the live policy callbacks.
    /// The original IOException log/failWrite branch continues; unchecked/log/cleanup failures
    /// escape through the same owner writer. No Authority candidate or rollback is introduced.
    pub(crate) fn write_removed_admin_engine(&self, engine: &DevicePolicyEngineState)
        -> Result<(), DevicePolicyError> {
        write_owner_atomic(&self.engine_path(), || serialize_engine(engine),
            "device policy engine", &mut OwnerIoWriter("DevicePolicyEngine"))
            .map(|_| ()).map_err(|error| environment("device policy engine", error))
    }

    fn read_transfer(&self) -> io::Result<Option<TransferMetadata>> {
        if !file_exists(&self.transfer_path())? {
            return Ok(None);
        }
        parse_transfer(&read_plain(&self.transfer_path())?).map(Some)
    }

    fn write_transfer(&self, transfer: &TransferMetadata) -> io::Result<()> {
        write_atomic(&self.transfer_path(), || serialize_transfer(transfer), true)
    }
}

fn take_legacy_owner_protected_packages(
    state: &mut AuthorityState,
    owner: &DevicePolicyOwner,
) -> Option<Vec<String>> {
    if let Some(value) = state
        .owners
        .properties
        .remove("device-owner-protected-packages")
    {
        // AOSP consults DevicePolicyData only when the entire deprecated Owners map is null.  A
        // present map without this owner package is still authoritative and yields no migration.
        return match value {
            DevicePolicyPropertyValue::Bundles(records) => records.into_iter().find_map(|record| {
                let package = bundle_string(&record, "package")?;
                (package == owner.admin.package_name()).then(|| {
                    bundle_strings(&record, "packages")
                        .unwrap_or_default()
                        .into_iter()
                        .map(str::to_owned)
                        .collect()
                })
            }),
            _ => None,
        };
    }
    state
        .users
        .get_mut(&owner.user_id)
        .and_then(|data| data.properties.remove("protected-packages"))
        .and_then(|value| match value {
            DevicePolicyPropertyValue::Strings(packages) => packages,
            _ => None,
        })
}

fn environment(label: &str, error: io::Error) -> DevicePolicyError {
    if !is_io_error(&error) {
        return DevicePolicyError::PersistenceFailure(policy_callback_failure(error));
    }
    DevicePolicyError::Environment(format!("failed persisting {label}: {error}"))
}

pub(crate) fn policy_callback_failure(error: io::Error) -> CallbackFailure {
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<CallbackFailure>()) {
        return original.clone();
    }
    // A File stream may throw IOException again while closing a failed write.
    // Its own canonical producer/readout supplies the try-with-resources cause.
    if error.get_ref().is_some_and(|error| error.is::<journal_output::Error>()) {
        let original = *error.into_inner().expect("same output error source")
            .downcast::<journal_output::Error>().expect("same output error type");
        return match original.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        };
    }
    if error.get_ref().is_some_and(|error| error.is::<file_stream::Error>()) {
        let original = *error.into_inner().expect("same input error source")
            .downcast::<file_stream::Error>().expect("same input error type");
        return match original.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        };
    }
    match native_atomic_file::into_policy_uncaught(error) {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn registered_policy_io_failure(error: io::Error) -> super::DevicePolicyUserStartFailure {
    Box::new(policy_callback_failure(error))
}

fn registered_policy_io_log(message: &str, error: &io::Error)
    -> Result<(), super::DevicePolicyUserStartFailure> {
    policy_io_log(5, message, error)
}

fn policy_io_log(priority: i32, message: &str, error: &io::Error)
    -> Result<(), super::DevicePolicyUserStartFailure> {
    if let Some(readout) = native_atomic_file::exception_readout(error) {
        let result = unsafe { owner_log::write_exception_utf16(owner_log::SYSTEM, priority,
            &"DevicePolicyManager".to_utf16_vec(),
            &message.to_utf16_vec(), readout) };
        #[cfg(target_os = "android")]
        { result.map(|_| ()).map_err(|error| Box::new(
            owner_log::LogPrintFailure::into_callback_failure(error)) as super::DevicePolicyUserStartFailure) }
        #[cfg(not(target_os = "android"))]
        { result.map(|_| ()).map_err(|error| Box::new(native_handler_runtime::CallbackFailure::new(
            native_log_wtf::LogPrintFailure::from(error))) as super::DevicePolicyUserStartFailure) }
    } else {
        // Native serializer/OS errors may have no Throwable. Preserve their real
        // diagnostic without inventing an Android type, cause, or stack.
        let text = format!("{message}: {error}");
        if priority == 6 { owner_log::error(owner_log::SYSTEM, "DevicePolicyManager", &text); }
        else { owner_log::warning(owner_log::SYSTEM, "DevicePolicyManager", &text); }
        Ok(())
    }
}

fn journal(path: &Path) -> io::Result<JournaledFile> {
    let real = Arc::new(JournalPath::from_native_path(path)?);
    let mut temporary = real.as_utf16().to_vec();
    temporary.extend(JOURNAL_SUFFIX.encode_utf16());
    let temporary = Arc::new(JournalPath::new(Some(&temporary))?);
    Ok(JournaledFile::new(Some(real), Some(temporary)))
}

fn journal_failure(error: CallbackFailure) -> io::Error {
    io::Error::new(io::ErrorKind::Other, error)
}

/// The returned alias is the shared JournaledFile's original choice, including
/// its temporary File after a successful recovery rename. Do not reopen real.
fn read_journal_file(file: &JournalPath) -> io::Result<Vec<u8>> {
    let mut input = journal_input::ScopedInput(
        journal_input::FileInputStream::open(file.as_utf16()).map_err(|error| error.into_io())?);
    let mut bytes = Vec::new();
    let result = input.read_to_end(&mut bytes).map(|_| bytes);
    finish_version_io(result, input.close().map_err(|error| error.into_io()))
}

/// Only an opaque Native policy lacking Throwable suppression capability uses
/// this flat holder. Both original payloads stay owned; no Android class or
/// successful catch membership is invented.
/// - primary / member / exact failed operation / final propagated error holder.
/// - close / member / actual suppressed close failure / same final holder.
#[derive(Debug)]
struct VersionCloseFailure { primary: CallbackFailure, close: CallbackFailure }
impl std::fmt::Display for VersionCloseFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "{}; suppressed: {}", self.primary, self.close)
    }
}
impl std::error::Error for VersionCloseFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.primary) }
}

/// The two original Files operations close before their catch and suppress a
/// second failure on the same primary. A Cause is issued only when consumed.
fn finish_version_io<T>(result: io::Result<T>, close: io::Result<()>) -> io::Result<T> {
    match (result, close) {
        (Err(primary), Err(close)) => {
            let primary = policy_callback_failure(primary);
            let close = policy_callback_failure(close);
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&primary) {
                if let Some(cause) = native_throwable_sdk::retained_cause(&close) {
                    unsafe { native_throwable_sdk::add_suppressed(readout, cause) }
                        .map_err(journal_failure)?;
                    return Err(journal_failure(primary));
                }
            }
            Err(journal_failure(CallbackFailure::new(VersionCloseFailure { primary, close })))
        }
        (Err(error), _) | (_, Err(error)) => Err(error),
        (Ok(value), Ok(())) => Ok(value),
    }
}

/// DevicePolicyData.store's write scope. The journal owns only File aliases and
/// writing state; this caller owns the stream through catch/close/rollback.
/// ScopedOutput releases an unclosed stream on an unchecked exit instead of
/// Java GC; explicit close, caught-IO cleanup and journal transitions keep their
/// original order, with no automatic rollback on the final Native scope exit.
fn write_journal(path: &Path, serialize: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<bool> {
    let mut journal = journal(path)?;
    let mut output = None;
    let mut serializer_failed = false;
    let mut target = None;
    let write_result = (|| {
        let file = journal.choose_for_write().map_err(journal_failure)?;
        target = Some(file.clone());
        output = Some(journal_output::ScopedOutput(
            journal_output::FileOutputStream::open(file.as_utf16(), false)
                .map_err(|error| error.into_io())?));
        let output = output.as_mut().expect("same just-opened journal output");
        let bytes = serialize().map_err(|error| { serializer_failed = true; error })?;
        output.write_all(&bytes)?;
        output.flush()?;
        let _ = output.sync(); // FileUtils.sync returns false on IOException.
        output.close().map_err(|error| error.into_io())?;
        journal.commit().map_err(journal_failure)
    })();
    if let Err(error) = write_result {
        if !serializer_failed && is_io_error(&error) {
            let target = target.as_ref().map(|file| String::from_utf16_lossy(file.as_utf16()))
                .unwrap_or_else(|| "null".to_owned());
            registered_policy_io_log(&format!("failed writing file {target}"), &error)
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
            if let Some(output) = output.as_ref() {
                if let Err(close) = output.close() {
                    if !close.is_io() { return Err(close.into_io()); }
                }
            }
            journal.rollback().map_err(journal_failure)?;
            return Ok(false);
        }
        return Err(error);
    }
    Ok(true)
}

fn read_atomic(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_atomic_read(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn file_exists(path: &Path) -> io::Result<bool> {
    FilePath::from_native_path(path)?.exists().map_err(io::Error::from)
}
fn delete_file(path: &Path) -> io::Result<()> {
    let _ = FilePath::from_native_path(path)?.delete()?;
    Ok(())
}
fn read_plain(path: &Path) -> io::Result<Vec<u8>> {
    let file = FilePath::from_native_path(path)?;
    let mut input = ScopedInput(FileInputStream::open(file.as_utf16()).map_err(|e| e.into_io())?);
    let mut bytes = Vec::new();
    input.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn write_atomic(
    path: &Path,
    serialize: impl FnOnce() -> io::Result<Vec<u8>>,
    delete_base_on_io_error: bool,
) -> io::Result<()> {
    // OwnersData/DevicePolicyEngine catch IOException only. Transfer metadata/bundle have
    // an additional plain File.delete BEFORE failWrite, including when startWrite fails.
    // Keep the same stream alive until the catch has completed; ScopedOutput owns close on
    // an unchecked exit, but must not turn that exit into a rollback.
    let (stream, result) = atomic_write_attempt(path, serialize);
    if let Err(error) = result {
        if is_io_error(&error) {
            if delete_base_on_io_error { delete_file(path)?; }
            if let Some(file) = stream.as_ref() { fail_atomic_write(path, file)?; }
        }
        return Err(error);
    }
    Ok(())
}

fn write_migration_atomic(path: &Path, serialize: impl FnOnce() -> io::Result<Vec<u8>>,
    owner: &str, receiver: &mut impl DevicePolicyMigrationReceiver)
    -> Result<(), DevicePolicyMigrationFailure> {
    write_owner_atomic(path, serialize, owner, &mut MigrationOwnerWriter(receiver)).map(|_| ())
}

// Both entrypoints borrow the same owner-file implementation. Adapters only preserve their
// existing error boundary; they do not own policy state or choose a different shouldWrite.
trait OwnerFileWriter {
    type Error;
    fn io_failure(&self, error: io::Error) -> Self::Error;
    fn write_failed(&mut self, owner: &str, error: &io::Error) -> Result<(), Self::Error>;
    fn removal_failed(&mut self, path: &[u16]);
}

struct MigrationOwnerWriter<'a, R>(&'a mut R);
impl<R: DevicePolicyMigrationReceiver> OwnerFileWriter for MigrationOwnerWriter<'_, R> {
    type Error = DevicePolicyMigrationFailure;
    fn io_failure(&self, error: io::Error) -> Self::Error { self.0.io_failure(error) }
    fn write_failed(&mut self, owner: &str, error: &io::Error) -> Result<(), Self::Error> {
        self.0.write_failed(owner, error)
    }
    fn removal_failed(&mut self, path: &[u16]) { self.0.removal_failed(path); }
}

struct OwnerIoWriter(&'static str);
impl OwnerFileWriter for OwnerIoWriter {
    type Error = io::Error;
    fn io_failure(&self, error: io::Error) -> Self::Error { error }
    fn write_failed(&mut self, _owner: &str, error: &io::Error) -> Result<(), Self::Error> {
        if let Some(readout) = native_atomic_file::exception_readout(error) {
            // Borrow the same IOException through Slog.e before touching this write's stream.
            let result = unsafe { owner_log::write_exception_utf16(owner_log::SYSTEM, 6,
                &self.0.to_utf16_vec(),
                &"Exception when writing".to_utf16_vec(), readout) };
            #[cfg(target_os = "android")]
            { result.map(|_| ()).map_err(|error| io::Error::new(io::ErrorKind::Other,
                owner_log::LogPrintFailure::into_callback_failure(error))) }
            #[cfg(not(target_os = "android"))]
            { result.map(|_| ()).map_err(|error| io::Error::new(io::ErrorKind::Other,
                native_log_wtf::LogPrintFailure::from(error))) }
        } else {
            // Existing native serializer/OS errors may have no Throwable readout. Preserve
            // that actual diagnostic, without inventing a Java exception or its stack.
            owner_log::error(owner_log::SYSTEM, self.0,
                &format!("Exception when writing: {error}"));
            Ok(())
        }
    }
    fn removal_failed(&mut self, path: &[u16]) {
        let mut message: Vec<u16> = "Failed to remove ".to_utf16_vec();
        message.extend_from_slice(path);
        owner_log::record_utf16(owner_log::SYSTEM, 6,
            &self.0.to_utf16_vec(), &message);
    }
}

fn write_owner_atomic<R: OwnerFileWriter>(path: &Path,
    serialize: impl FnOnce() -> io::Result<Vec<u8>>, owner: &str, receiver: &mut R)
    -> Result<bool, R::Error> {
    let (stream, result) = atomic_write_attempt(path, serialize);
    match result {
        Ok(()) => Ok(true),
        Err(error) if is_io_error(&error) => {
            // OwnersData/DevicePolicyEngine log first. A thrown log failure must escape
            // without failWrite; retain this same stream through the entire catch.
            receiver.write_failed(owner, &error)?;
            if let Some(file) = stream.as_ref() {
                fail_atomic_write(path, file).map_err(|error| receiver.io_failure(error))?;
            }
            Ok(false) // The caller, not the shared writer, decides whether to ignore this.
        }
        Err(error) => Err(receiver.io_failure(error)),
    }
}

fn atomic_write_attempt(path: &Path, serialize: impl FnOnce() -> io::Result<Vec<u8>>)
    -> (Option<native_atomic_file::ScopedOutput>, io::Result<()>) {
    let mut stream = None;
    let result = (|| {
        stream = Some(start_atomic_write(path)?.0);
        let file = stream.as_mut().unwrap();
        file.write_all(&serialize()?)?;
        finish_atomic_write(path, file)
    })();
    (stream, result)
}

#[derive(Clone, Debug)]
struct Node {
    name: String,
    attributes: BTreeMap<String, AttributeValue>,
    children: Vec<Node>,
    text: String,
}

impl Node {
    fn string(&self, name: &str) -> Option<String> {
        self.attributes.get(name)?.as_string()
    }

    fn integer(&self, name: &str) -> Option<i32> {
        self.attributes.get(name)?.as_i32()
    }

    fn boolean(&self, name: &str) -> Option<bool> {
        self.attributes.get(name)?.as_bool()
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }
}

fn parse_tree(bytes: &[u8]) -> io::Result<Node> {
    let mut nodes = parse_nodes(bytes)?;
    if nodes.len() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "XML does not contain exactly one root",
        ));
    }
    Ok(nodes.pop().expect("checked XML root count"))
}

/// Android's `DevicePolicyEngine.DevicePoliciesReaderWriter` deliberately writes a sequence of
/// top-level records rather than inventing a document wrapper.  The rest of DevicePolicy uses one
/// root, so parsing exposes both forms and lets each owner record impose its own shape.
fn parse_nodes(bytes: &[u8]) -> io::Result<Vec<Node>> {
    if bytes.starts_with(b"ABX\0") {
        parse_abx_nodes(bytes)
    } else {
        parse_text_nodes(bytes)
    }
}

fn parse_abx_nodes(bytes: &[u8]) -> io::Result<Vec<Node>> {
    let mut reader = AbxReader::new(Cursor::new(bytes))?;
    let mut stack = Vec::new();
    let mut roots = Vec::new();
    loop {
        match reader.next_event()? {
            AbxEvent::Start(element) => stack.push(Node {
                name: element.name,
                attributes: element.attributes,
                children: Vec::new(),
                text: String::new(),
            }),
            AbxEvent::Text(text) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&text);
                }
            }
            AbxEvent::End { .. } => finish_node(&mut stack, &mut roots)?,
            AbxEvent::EndDocument => break,
        }
    }
    finish_nodes(stack, roots)
}

fn parse_text_nodes(bytes: &[u8]) -> io::Result<Vec<Node>> {
    let source = std::str::from_utf8(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let source = source.trim_start();
    // `Xml.resolveSerializer` emits a normal XML declaration before the engine's sibling
    // records.  XML-rs correctly rejects declarations nested below our temporary wrapper, so
    // remove only that optional leading declaration before parsing the record sequence.
    let source = if source.starts_with("<?xml") {
        let declaration_end = source.find("?>").ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "unterminated XML declaration")
        })?;
        &source[declaration_end + 2..]
    } else {
        source
    };
    let wrapped =
        format!("<native-device-policy-document>{source}</native-device-policy-document>");
    let document = parse_text_single(wrapped.as_bytes())?;
    Ok(document.children)
}

fn parse_text_single(bytes: &[u8]) -> io::Result<Node> {
    let mut stack = Vec::new();
    let mut roots = Vec::new();
    for event in EventReader::new(Cursor::new(bytes)) {
        match event.map_err(xml_error)? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => stack.push(Node {
                name: name.local_name,
                attributes: attributes
                    .into_iter()
                    .map(|attribute| {
                        (
                            attribute.name.local_name,
                            AttributeValue::String(attribute.value),
                        )
                    })
                    .collect(),
                children: Vec::new(),
                text: String::new(),
            }),
            XmlEvent::Characters(text) | XmlEvent::CData(text) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&text);
                }
            }
            XmlEvent::EndElement { .. } => finish_node(&mut stack, &mut roots)?,
            _ => {}
        }
    }
    let mut nodes = finish_nodes(stack, roots)?;
    if nodes.len() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "wrapped XML does not contain exactly one root",
        ));
    }
    Ok(nodes.pop().expect("checked wrapped XML root count"))
}

fn xml_error(error: xml::reader::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

fn finish_node(stack: &mut Vec<Node>, roots: &mut Vec<Node>) -> io::Result<()> {
    let node = stack
        .pop()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "XML tag stack underflow"))?;
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else {
        roots.push(node);
    }
    Ok(())
}

fn finish_nodes(stack: Vec<Node>, roots: Vec<Node>) -> io::Result<Vec<Node>> {
    if !stack.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "XML ended inside an open tag",
        ));
    }
    Ok(roots)
}

fn writer() -> io::Result<AbxWriter<Vec<u8>>> {
    let mut writer = AbxWriter::new(Vec::new())?;
    writer.start_document()?;
    Ok(writer)
}

fn completed(mut writer: AbxWriter<Vec<u8>>) -> io::Result<Vec<u8>> {
    writer.end_document()?;
    writer.into_inner()
}

fn serialize_user_data(data: &DevicePolicyData) -> io::Result<Vec<u8>> {
    let mut writer = writer()?;
    writer.start_tag("policies")?;
    if let Some(provider) = data.restrictions_provider.as_ref() {
        writer.attribute_string("permission-provider", &provider.flatten_to_string())?;
    }
    if data.user_setup_complete {
        writer.attribute_boolean("setup-complete", true)?;
    }
    if data.paired {
        writer.attribute_boolean("device-paired", true)?;
    }
    if data.provisioning_state != 0 {
        writer.attribute_int("provisioning-state", data.provisioning_state)?;
    }
    if data.permission_policy != 0 {
        writer.attribute_int("permission-policy", data.permission_policy)?;
    }
    if let Some(DevicePolicyPropertyValue::Boolean(value)) =
        data.properties.get("device-provisioning-config-applied")
    {
        writer.attribute_boolean("device-provisioning-config-applied", *value)?;
    }
    if let Some(DevicePolicyPropertyValue::String(Some(value))) =
        data.properties.get("new-user-disclaimer")
    {
        writer.attribute_string("new-user-disclaimer", value)?;
    }
    if let Some(DevicePolicyPropertyValue::Integer(value)) =
        data.properties.get("factory-reset-flags")
    {
        writer.attribute_int("factory-reset-flags", *value)?;
    }
    if let Some(DevicePolicyPropertyValue::String(Some(value))) =
        data.properties.get("factory-reset-reason")
    {
        writer.attribute_string("factory-reset-reason", value)?;
    }

    for (package, scopes) in data.delegations.iter() {
        for scope in scopes {
            writer.start_tag("delegation")?;
            writer.attribute_string("delegatePackage", package)?;
            writer.attribute_string("scope", scope)?;
            writer.end_tag("delegation")?;
        }
    }
    for component in &data.admin_order {
        if let Some(admin) = data.admins.get(component) {
            write_admin(&mut writer, "admin", admin)?;
        }
    }
    if let Some(admin) = data.permission_based_admin.as_ref() {
        write_admin(&mut writer, "permission-based-admin", admin)?;
    }
    for component in &data.removing_admins {
        writer.start_tag("removing-admin")?;
        writer.attribute_string("name", &component.flatten_to_string())?;
        writer.end_tag("removing-admin")?;
    }
    if data.password_owner >= 0 {
        writer.start_tag("password-owner")?;
        writer.attribute_int("value", data.password_owner)?;
        writer.end_tag("password-owner")?;
    }
    if data.failed_password_attempts != 0 {
        writer.start_tag("failed-password-attempts")?;
        writer.attribute_int("value", data.failed_password_attempts)?;
        writer.end_tag("failed-password-attempts")?;
    }
    if data.secondary_lockscreen_enabled {
        writer.start_tag("secondary-lock-screen")?;
        writer.attribute_boolean("value", true)?;
        writer.end_tag("secondary-lock-screen")?;
    }
    for affiliation_id in &data.affiliation_ids {
        writer.start_tag("affiliation-id")?;
        writer.attribute_string("id", affiliation_id)?;
        writer.end_tag("affiliation-id")?;
    }
    write_data_properties(&mut writer, data)?;
    writer.end_tag("policies")?;
    completed(writer)
}

fn write_admin<W: Write>(
    writer: &mut AbxWriter<W>,
    tag: &str,
    admin: &ActiveAdmin,
) -> io::Result<()> {
    writer.start_tag(tag)?;
    if tag != "parent-admin" && !admin.permission_based {
        writer.attribute_string("name", &admin.component.flatten_to_string())?;
    }
    if !admin.permission_based && !admin.uses_policies.is_empty() {
        writer.start_tag("policies")?;
        for policy in &admin.uses_policies {
            if let Some(policy_tag) = device_admin_policy_tag(*policy) {
                writer.start_tag(policy_tag)?;
                writer.end_tag(policy_tag)?;
            }
        }
        writer.end_tag("policies")?;
    }
    if admin.test_only {
        write_scalar_property(
            writer,
            "test-only-admin",
            &DevicePolicyPropertyValue::Boolean(true),
        )?;
    }
    write_admin_properties(writer, &admin.properties)?;
    if let Some(parent) = admin.parent.as_ref() {
        write_admin(writer, "parent-admin", parent)?;
    }
    writer.end_tag(tag)
}

fn parse_user_data(bytes: &[u8], user_id: UserId) -> io::Result<DevicePolicyData> {
    let root = parse_tree(bytes)?;
    if root.name != "policies" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "device policies root is not policies",
        ));
    }
    let mut data = DevicePolicyData {
        user_id,
        restrictions_provider: root
            .string("permission-provider")
            .as_deref()
            .and_then(ComponentName::unflatten),
        user_setup_complete: root.boolean("setup-complete").unwrap_or(false),
        paired: root.boolean("device-paired").unwrap_or(false),
        provisioning_state: root.integer("provisioning-state").unwrap_or(0),
        permission_policy: root.integer("permission-policy").unwrap_or(0),
        apps_suspended: root.boolean("apps-suspended").unwrap_or(false),
        ..DevicePolicyData::default()
    };
    for (name, value) in [
        (
            "device-provisioning-config-applied",
            root.boolean("device-provisioning-config-applied")
                .map(DevicePolicyPropertyValue::Boolean),
        ),
        (
            "new-user-disclaimer",
            root.string("new-user-disclaimer")
                .map(|value| DevicePolicyPropertyValue::String(Some(value))),
        ),
        (
            "factory-reset-flags",
            root.integer("factory-reset-flags")
                .map(DevicePolicyPropertyValue::Integer),
        ),
        (
            "factory-reset-reason",
            root.string("factory-reset-reason")
                .map(|value| DevicePolicyPropertyValue::String(Some(value))),
        ),
    ] {
        if let Some(value) = value {
            data.properties.insert(name.to_owned(), value);
        }
    }
    for node in &root.children {
        match node.name.as_str() {
            "admin" => {
                let admin = parse_admin(node, false)?;
                data.admin_order.push(admin.component.clone());
                data.admins.insert(admin.component.clone(), admin);
            }
            "permission-based-admin" => {
                data.permission_based_admin = Some(parse_admin_with_component(
                    node,
                    true,
                    permission_based_admin_component(),
                )?)
            }
            "removing-admin" => {
                let component = parse_component_attribute(node, "name")?;
                data.removing_admins.insert(component);
            }
            "delegation" => {
                let package = required_attribute(node, "delegatePackage")?.to_owned();
                let scope = required_attribute(node, "scope")?.to_owned();
                if let Some(scopes) = data.delegations.get_mut(&package) {
                    scopes.insert(scope);
                } else {
                    data.delegations.insert(package, BTreeSet::from([scope]));
                }
            }
            "password-owner" => data.password_owner = node.integer("value").unwrap_or(-1),
            "failed-password-attempts" => {
                data.failed_password_attempts = node.integer("value").unwrap_or(0)
            }
            "secondary-lock-screen" => {
                data.secondary_lockscreen_enabled = node.boolean("value").unwrap_or(false);
            }
            "affiliation-id" => {
                if let Some(id) = node.string("id") {
                    data.affiliation_ids.insert(id);
                }
            }
            "apps-suspended" => {
                data.apps_suspended = node.boolean("value").unwrap_or(false);
            }
            _ => {
                if let Some((name, value)) = parse_data_property(node)? {
                    merge_data_property(&mut data.properties, name, value);
                }
            }
        }
    }
    Ok(data)
}

fn parse_admin(node: &Node, permission_based: bool) -> io::Result<ActiveAdmin> {
    let component = node
        .string("name")
        .as_deref()
        .and_then(ComponentName::unflatten)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "admin lacks component name"))?;
    parse_admin_with_component(node, permission_based, component)
}

/// AOSP's permission-based admin is structurally an ActiveAdmin without DeviceAdminInfo or a
/// ComponentName.  The native record keeps an unexported sentinel solely so it can share the
/// ActiveAdmin persistence machinery; Binder callers can never address it as an app component.
fn permission_based_admin_component() -> ComponentName {
    ComponentName::new(
        "android",
        "com.android.server.devicepolicy.PermissionBasedAdmin",
    )
}

/// Original ActiveAdmin(userId, true): no DeviceAdminInfo, component authority or app UID.
/// Reuse the existing unaddressable storage tag used by the XML reader for this same variant.
/// Its user identity remains the containing DevicePolicyData.user_id, never this raw UID slot.
pub(super) fn new_permission_based_admin() -> ActiveAdmin {
    ActiveAdmin {
        component: permission_based_admin_component(),
        uid: 0,
        uses_policies: BTreeSet::new(),
        test_only: false,
        supports_transfer_ownership: false,
        permission_based: true,
        parent: None,
        properties: BTreeMap::new(),
    }
}

fn parse_admin_with_component(
    node: &Node,
    permission_based: bool,
    component: ComponentName,
) -> io::Result<ActiveAdmin> {
    let uid = u32::try_from(node.integer("uid").unwrap_or(0))
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "negative admin UID"))?;
    let mut uses_policies = BTreeSet::new();
    for policy in node.children_named("uses-policy") {
        if let Some(id) = policy.integer("id") {
            uses_policies.insert(id);
        }
    }
    if let Some(policies) = node.child("policies") {
        for policy in &policies.children {
            if let Some(id) = device_admin_policy_id(&policy.name) {
                uses_policies.insert(id);
            }
        }
    }
    let mut properties = BTreeMap::new();
    let mut test_only = node.boolean("test-only").unwrap_or(false);
    for child in &node.children {
        if child.name == "test-only-admin" {
            test_only = child.boolean("value").unwrap_or(false);
            continue;
        }
        if matches!(
            child.name.as_str(),
            "policies" | "uses-policy" | "parent-admin"
        ) {
            continue;
        }
        if let Some((name, value)) = parse_admin_property(child)? {
            properties.insert(name, value);
        } else if child.name == "managed_subscriptions_policy" {
            // ActiveAdmin assigns readFromXml's null even after an earlier occurrence.
            properties.remove("managed_subscriptions_policy");
        }
    }
    let parent = node
        .child("parent-admin")
        .map(|parent| parse_admin_with_component(parent, false, component.clone()))
        .transpose()?
        .map(Box::new);
    Ok(ActiveAdmin {
        component,
        uid,
        uses_policies,
        test_only,
        supports_transfer_ownership: node.boolean("supports-transfer-ownership").unwrap_or(false),
        permission_based: permission_based || node.boolean("permission-based").unwrap_or(false),
        parent,
        properties,
    })
}

fn device_admin_policy_tag(policy: i32) -> Option<&'static str> {
    match policy {
        0 => Some("limit-password"),
        1 => Some("watch-login"),
        2 => Some("reset-password"),
        3 => Some("force-lock"),
        4 => Some("wipe-data"),
        5 => Some("set-global-proxy"),
        6 => Some("expire-password"),
        7 => Some("encrypted-storage"),
        8 => Some("disable-camera"),
        9 => Some("disable-keyguard-features"),
        _ => None,
    }
}

fn device_admin_policy_id(tag: &str) -> Option<i32> {
    match tag {
        "limit-password" => Some(0),
        "watch-login" => Some(1),
        "reset-password" => Some(2),
        "force-lock" => Some(3),
        "wipe-data" => Some(4),
        "set-global-proxy" => Some(5),
        "expire-password" => Some(6),
        "encrypted-storage" => Some(7),
        "disable-camera" => Some(8),
        "disable-keyguard-features" => Some(9),
        _ => None,
    }
}

fn write_admin_properties<W: Write>(
    writer: &mut AbxWriter<W>,
    properties: &BTreeMap<String, DevicePolicyPropertyValue>,
) -> io::Result<()> {
    for (name, value) in properties {
        // `testOnlyAdmin` comes from package metadata and is written from the structural field.
        if name != "test-only-admin" {
            write_admin_property(writer, name, value)?;
        }
    }
    Ok(())
}

fn write_data_properties<W: Write>(
    writer: &mut AbxWriter<W>,
    data: &DevicePolicyData,
) -> io::Result<()> {
    for (name, value) in &data.properties {
        // These values are root attributes or structural fields and are emitted by
        // `serialize_user_data`/the explicit loops above.
        if !matches!(
            name.as_str(),
            "setup-complete"
                | "device-paired"
                | "provisioning-state"
                | "permission-policy"
                | "permission-provider"
                | "apps-suspended"
                | "affiliation-id"
        ) {
            write_data_property(writer, name, value)?;
        }
    }
    if data.apps_suspended && !data.properties.contains_key("apps-suspended") {
        write_data_property(
            writer,
            "apps-suspended",
            &DevicePolicyPropertyValue::Boolean(true),
        )?;
    }
    Ok(())
}

fn write_admin_property<W: Write>(
    writer: &mut AbxWriter<W>,
    name: &str,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    match name {
        "cross-profile-calendar-packages"
            if matches!(value, DevicePolicyPropertyValue::Strings(None)) =>
        {
            writer.start_tag("cross-profile-calendar-packages-null")?;
            writer.end_tag("cross-profile-calendar-packages-null")
        }
        "user-restrictions" => write_user_restrictions(writer, value),
        "is_network_logging_enabled" => write_network_logging(writer, value),
        "manage-trust-agent-features" => write_trust_agents(writer, value),
        "preferential_network_service_configs" => write_preferential_network_configs(writer, value),
        "factory_reset_protection_policy" => write_factory_reset_protection(writer, value),
        "caller-id-policy" | "contacts-policy" | "credential-manager-policy" => {
            write_package_policy(writer, name, value)
        }
        "managed_subscriptions_policy" => write_managed_subscriptions_policy(writer, value),
        _ => write_scalar_property(writer, name, value),
    }
}

fn write_data_property<W: Write>(
    writer: &mut AbxWriter<W>,
    name: &str,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    if name == "initialization-bundle" {
        let DevicePolicyPropertyValue::PersistableBundle(bundle) = value else {
            return invalid_property_shape(name);
        };
        writer.start_tag(name)?;
        write_persistable_bundle(writer, bundle)?;
        return writer.end_tag(name);
    }
    if policy::data_property_is_repeated(name) {
        let DevicePolicyPropertyValue::Strings(Some(values)) = value else {
            return Ok(());
        };
        for value in values {
            writer.start_tag(name)?;
            writer.attribute_string(policy::repeated_data_attribute(name), value)?;
            writer.end_tag(name)?;
        }
        return Ok(());
    }
    if policy::data_property_is_presence_boolean(name) {
        if matches!(value, DevicePolicyPropertyValue::Boolean(true)) {
            writer.start_tag(name)?;
            writer.end_tag(name)?;
        }
        return Ok(());
    }
    match (name, value) {
        ("statusbar", DevicePolicyPropertyValue::Boolean(value)) => {
            writer.start_tag(name)?;
            writer.attribute_boolean("disabled", *value)?;
            writer.end_tag(name)
        }
        ("bypass-role-qualifications", DevicePolicyPropertyValue::String(Some(value))) => {
            writer.start_tag(name)?;
            writer.attribute_string("value", value)?;
            writer.end_tag(name)
        }
        _ => write_scalar_property(writer, name, value),
    }
}

fn write_scalar_property<W: Write>(
    writer: &mut AbxWriter<W>,
    name: &str,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    writer.start_tag(name)?;
    match value {
        DevicePolicyPropertyValue::Boolean(value) => writer.attribute_boolean("value", *value)?,
        DevicePolicyPropertyValue::Integer(value) => writer.attribute_int("value", *value)?,
        DevicePolicyPropertyValue::Long(value) => writer.attribute_long("value", *value)?,
        DevicePolicyPropertyValue::String(value) => match value {
            Some(value) if policy::property_uses_text(name) => writer.text(value)?,
            Some(value) => writer.attribute_string("value", value)?,
            None => writer.attribute_null("value")?,
        },
        DevicePolicyPropertyValue::Strings(values) => {
            if let Some(values) = values {
                let item_tag = property_item_tag(name);
                for value in values {
                    writer.start_tag(item_tag)?;
                    writer.attribute_string("value", value)?;
                    writer.end_tag(item_tag)?;
                }
            } else {
                writer.attribute_boolean("null", true)?;
            }
        }
        // Components are valid only as a DevicePolicyEngine value.  No ActiveAdmin,
        // DevicePolicyData, or OwnersData XML field uses this shape.
        DevicePolicyPropertyValue::Component(_) => return invalid_property_shape(name),
        DevicePolicyPropertyValue::Bundle(value) => write_bundle(writer, value)?,
        DevicePolicyPropertyValue::Bundles(values) => {
            for value in values {
                writer.start_tag("entry")?;
                write_bundle(writer, value)?;
                writer.end_tag("entry")?;
            }
        }
        // `initialization-bundle` is handled by `write_data_property` above.  Do not accidentally
        // serialize it with the application-restrictions Bundle encoding.
        DevicePolicyPropertyValue::TrustAgents(_)
        | DevicePolicyPropertyValue::PersistableBundle(_) => return invalid_property_shape(name),
    }
    writer.end_tag(name)
}

fn write_user_restrictions<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(restrictions) = value else {
        return invalid_property_shape("user-restrictions");
    };
    writer.start_tag("user-restrictions")?;
    for (name, value) in restrictions {
        if let DevicePolicyValue::Boolean(true) = value {
            writer.attribute_boolean(name, true)?;
        }
    }
    writer.end_tag("user-restrictions")
}

fn write_network_logging<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(logging) = value else {
        return invalid_property_shape("is_network_logging_enabled");
    };
    writer.start_tag("is_network_logging_enabled")?;
    if let Some(value) = bundle_boolean(logging, "enabled") {
        writer.attribute_boolean("value", value)?;
    }
    if let Some(value) = bundle_integer(logging, "num-notifications") {
        writer.attribute_int("num-notifications", value)?;
    }
    if let Some(value) = bundle_long_like(logging, "last-notification") {
        writer.attribute_long("last-notification", value)?;
    }
    writer.end_tag("is_network_logging_enabled")
}

fn write_trust_agents<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::TrustAgents(agents) = value else {
        return invalid_property_shape("manage-trust-agent-features");
    };
    writer.start_tag("manage-trust-agent-features")?;
    for agent in agents {
        writer.start_tag("component")?;
        writer.attribute_string("value", &agent.component.flatten_to_string())?;
        if let Some(options) = agent.options.as_ref() {
            writer.start_tag("trust-agent-component-options")?;
            write_persistable_bundle(writer, options)?;
            writer.end_tag("trust-agent-component-options")?;
        }
        writer.end_tag("component")?;
    }
    writer.end_tag("manage-trust-agent-features")
}

fn write_preferential_network_configs<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundles(configs) = value else {
        return invalid_property_shape("preferential_network_service_configs");
    };
    writer.start_tag("preferential_network_service_configs")?;
    for config in configs {
        writer.start_tag("preferential_network_service_config")?;
        write_bundle_scalar_child(
            writer,
            config,
            "preferential_network_service_config_enabled",
        )?;
        write_bundle_scalar_child(writer, config, "preferential_network_service_network_id")?;
        write_bundle_scalar_child(writer, config, "allow_fallback_to_default_connection")?;
        write_bundle_scalar_child(writer, config, "block_non_matching_networks")?;
        write_bundle_string_children(writer, config, "included_uids", "uid")?;
        write_bundle_string_children(writer, config, "excluded_uids", "uid")?;
        writer.end_tag("preferential_network_service_config")?;
    }
    writer.end_tag("preferential_network_service_configs")
}

fn write_factory_reset_protection<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(policy_value) = value else {
        return invalid_property_shape("factory_reset_protection_policy");
    };
    writer.start_tag("factory_reset_protection_policy")?;
    if let Some(value) = bundle_boolean(policy_value, "factory_reset_protection_enabled") {
        writer.attribute_boolean("factory_reset_protection_enabled", value)?;
    }
    if let Some(values) = bundle_strings(policy_value, "factory_reset_protection_account") {
        for value in values {
            writer.start_tag("factory_reset_protection_account")?;
            writer.attribute_string("value", value)?;
            writer.end_tag("factory_reset_protection_account")?;
        }
    }
    writer.end_tag("factory_reset_protection_policy")
}

fn write_package_policy<W: Write>(
    writer: &mut AbxWriter<W>,
    name: &str,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(policy_value) = value else {
        return invalid_property_shape(name);
    };
    writer.start_tag(name)?;
    if let Some(value) = bundle_integer(policy_value, "package-policy-type") {
        writer.attribute_int("package-policy-type", value)?;
    }
    write_bundle_string_children(writer, policy_value, "package-policy-packages", "item")?;
    writer.end_tag(name)
}

fn write_managed_subscriptions_policy<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(policy_value) = value else {
        return invalid_property_shape("managed_subscriptions_policy");
    };
    writer.start_tag("managed_subscriptions_policy")?;
    if let Some(value) = bundle_integer(policy_value, "policy_type") {
        writer.attribute_int("policy_type", value)?;
    }
    writer.end_tag("managed_subscriptions_policy")
}

fn write_bundle_scalar_child<W: Write>(
    writer: &mut AbxWriter<W>,
    bundle: &DevicePolicyBundle,
    name: &str,
) -> io::Result<()> {
    let Some(value) = bundle.get(name) else {
        return Ok(());
    };
    writer.start_tag(name)?;
    match value {
        DevicePolicyValue::Boolean(value) => writer.attribute_boolean("value", *value)?,
        DevicePolicyValue::Integer(value) => writer.attribute_int("value", *value)?,
        DevicePolicyValue::String(Some(value)) => writer.attribute_string("value", value)?,
        _ => return invalid_property_shape(name),
    }
    writer.end_tag(name)
}

fn write_bundle_string_children<W: Write>(
    writer: &mut AbxWriter<W>,
    bundle: &DevicePolicyBundle,
    name: &str,
    child_name: &str,
) -> io::Result<()> {
    let Some(values) = bundle_strings(bundle, name) else {
        return Ok(());
    };
    writer.start_tag(name)?;
    for value in values {
        writer.start_tag(child_name)?;
        writer.attribute_string("value", value)?;
        writer.end_tag(child_name)?;
    }
    writer.end_tag(name)
}

fn invalid_property_shape<T>(name: &str) -> io::Result<T> {
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        format!("invalid DevicePolicy property shape for {name}"),
    ))
}

fn bundle_boolean(bundle: &DevicePolicyBundle, name: &str) -> Option<bool> {
    match bundle.get(name) {
        Some(DevicePolicyValue::Boolean(value)) => Some(*value),
        _ => None,
    }
}

fn bundle_integer(bundle: &DevicePolicyBundle, name: &str) -> Option<i32> {
    match bundle.get(name) {
        Some(DevicePolicyValue::Integer(value)) => Some(*value),
        _ => None,
    }
}

fn bundle_long_like(bundle: &DevicePolicyBundle, name: &str) -> Option<i64> {
    match bundle.get(name) {
        Some(DevicePolicyValue::Integer(value)) => Some(i64::from(*value)),
        Some(DevicePolicyValue::String(Some(value))) => value.parse().ok(),
        _ => None,
    }
}

fn bundle_string<'a>(bundle: &'a DevicePolicyBundle, name: &str) -> Option<&'a str> {
    match bundle.get(name) {
        Some(DevicePolicyValue::String(Some(value))) => Some(value),
        _ => None,
    }
}

fn bundle_strings<'a>(bundle: &'a DevicePolicyBundle, name: &str) -> Option<Vec<&'a str>> {
    match bundle.get(name) {
        Some(DevicePolicyValue::StringArray(Some(values))) => values
            .iter()
            .map(|value| value.as_deref())
            .collect::<Option<Vec<_>>>(),
        _ => None,
    }
}

fn property_item_tag(name: &str) -> &'static str {
    match name {
        "disable-account-management" => "account-type",
        "cross-profile-widget-providers" => "provider",
        "default-enabled-user-restrictions" => "restriction",
        "ssid-allowlist" | "ssid-denylist" => "ssid",
        "accepted-ca-certificate" => "accepted-ca-certificate",
        "lock-task-component" => "lock-task-component",
        "affiliation-id" => "affiliation-id",
        "owner-installed-ca-cert" => "owner-installed-ca-cert",
        _ => "item",
    }
}

fn parse_admin_property(node: &Node) -> io::Result<Option<(String, DevicePolicyPropertyValue)>> {
    match node.name.as_str() {
        "cross-profile-calendar-packages-null" => Ok(Some((
            "cross-profile-calendar-packages".to_owned(),
            DevicePolicyPropertyValue::Strings(None),
        ))),
        "user-restrictions" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_user_restrictions(node)),
        ))),
        "is_network_logging_enabled" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_network_logging(node)),
        ))),
        "manage-trust-agent-features" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::TrustAgents(parse_trust_agents(node)?),
        ))),
        "preferential_network_service_configs" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundles(parse_preferential_network_configs(node)),
        ))),
        "factory_reset_protection_policy" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_factory_reset_protection(node)),
        ))),
        "caller-id-policy" | "contacts-policy" | "credential-manager-policy" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_package_policy(node)),
        ))),
        "managed_subscriptions_policy" => Ok(parse_managed_subscriptions_policy(node)
            .map(|value| (node.name.clone(), DevicePolicyPropertyValue::Bundle(value)))),
        // Initial native snapshots used readable aliases.  Restore them once, then all future
        // writes use the exact Android 14 spelling in `admin_property_kind`.
        "disable-bluetooth-contact-sharing" => parse_property_as(
            node,
            "disable-bt-contacts-sharing",
            policy::admin_property_kind,
        ),
        "permitted-accessibility-services" => parse_property_as(
            node,
            "permitted-accessiblity-services",
            policy::admin_property_kind,
        ),
        "metered-data-disabled-packages" => parse_property_as(
            node,
            "metered_data_disabled_packages",
            policy::admin_property_kind,
        ),
        "start-user-session-message" => parse_property_as(
            node,
            "start_user_session_message",
            policy::admin_property_kind,
        ),
        "end-user-session-message" => parse_property_as(
            node,
            "end_user_session_message",
            policy::admin_property_kind,
        ),
        "factory-reset-protection-policy" => parse_property_as(
            node,
            "factory_reset_protection_policy",
            policy::admin_property_kind,
        ),
        "managed-subscriptions-policy" => parse_property_as(
            node,
            "managed_subscriptions_policy",
            policy::admin_property_kind,
        ),
        "preferential-network-service-configs" => parse_property_as(
            node,
            "preferential_network_service_configs",
            policy::admin_property_kind,
        ),
        _ => parse_property(node, policy::admin_property_kind),
    }
}

fn parse_data_property(node: &Node) -> io::Result<Option<(String, DevicePolicyPropertyValue)>> {
    if node.name == "initialization-bundle" {
        return Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::PersistableBundle(parse_persistable_bundle(node)?),
        )));
    }
    if policy::data_property_is_repeated(&node.name) {
        return Ok(node
            .string(policy::repeated_data_attribute(&node.name))
            .map(|value| {
                (
                    node.name.clone(),
                    DevicePolicyPropertyValue::Strings(Some(vec![value])),
                )
            }));
    }
    if policy::data_property_is_presence_boolean(&node.name) {
        return Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Boolean(true),
        )));
    }
    if node.name == "statusbar" {
        return Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Boolean(node.boolean("disabled").unwrap_or(false)),
        )));
    }
    parse_property(node, policy::data_property_kind)
}

fn merge_data_property(
    properties: &mut BTreeMap<String, DevicePolicyPropertyValue>,
    name: String,
    value: DevicePolicyPropertyValue,
) {
    match (properties.get_mut(&name), value) {
        (
            Some(DevicePolicyPropertyValue::Strings(Some(existing))),
            DevicePolicyPropertyValue::Strings(Some(mut values)),
        ) => existing.append(&mut values),
        (_, value) => {
            properties.insert(name, value);
        }
    }
}

fn parse_property_as(
    node: &Node,
    canonical_name: &str,
    schema: fn(&str) -> Option<policy::PropertyKind>,
) -> io::Result<Option<(String, DevicePolicyPropertyValue)>> {
    let mut canonical = node.clone();
    canonical.name = canonical_name.to_owned();
    parse_property(&canonical, schema)
}

fn parse_property(
    node: &Node,
    schema: fn(&str) -> Option<policy::PropertyKind>,
) -> io::Result<Option<(String, DevicePolicyPropertyValue)>> {
    let Some(kind) = schema(&node.name) else {
        return Ok(None);
    };
    let value = match kind {
        policy::PropertyKind::Boolean => {
            DevicePolicyPropertyValue::Boolean(node.boolean("value").unwrap_or(false))
        }
        policy::PropertyKind::Integer => {
            DevicePolicyPropertyValue::Integer(node.integer("value").unwrap_or(0))
        }
        policy::PropertyKind::Long => DevicePolicyPropertyValue::Long(
            node.attributes
                .get("value")
                .and_then(AttributeValue::as_i64)
                .unwrap_or(0),
        ),
        policy::PropertyKind::String => DevicePolicyPropertyValue::String(
            node.string("value")
                .or_else(|| (!node.text.is_empty()).then(|| node.text.clone())),
        ),
        policy::PropertyKind::Strings => {
            let values = if node.boolean("null").unwrap_or(false) {
                None
            } else {
                Some(
                    node.children
                        .iter()
                        .filter_map(|child| {
                            child
                                .string("value")
                                .or_else(|| child.string("name"))
                                .or_else(|| child.string("id"))
                                .or_else(|| (!child.text.is_empty()).then(|| child.text.clone()))
                        })
                        .collect(),
                )
            };
            DevicePolicyPropertyValue::Strings(values)
        }
        policy::PropertyKind::Component => {
            DevicePolicyPropertyValue::Component(ComponentName::new(
                required_attribute(node, "package-name")?,
                required_attribute(node, "class-name")?,
            ))
        }
        policy::PropertyKind::Bundle => {
            let bundle = if let Some(bundle) = node.child("bundle") {
                parse_bundle(bundle)?
            } else {
                parse_property_bundle(node)?
            };
            DevicePolicyPropertyValue::Bundle(bundle)
        }
        policy::PropertyKind::Bundles => DevicePolicyPropertyValue::Bundles(
            if node.children.iter().any(|child| child.name == "entry") {
                node.children_named("entry")
                    .filter_map(|entry| entry.child("bundle"))
                    .map(parse_bundle)
                    .collect::<io::Result<Vec<_>>>()?
            } else {
                node.children
                    .iter()
                    .map(parse_property_bundle)
                    .collect::<io::Result<Vec<_>>>()?
            },
        ),
        policy::PropertyKind::TrustAgents => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "trust-agent XML must be parsed through ActiveAdmin's dedicated record",
            ));
        }
        policy::PropertyKind::PersistableBundle => {
            DevicePolicyPropertyValue::PersistableBundle(parse_persistable_bundle(node)?)
        }
    };
    Ok(Some((node.name.clone(), value)))
}

fn parse_user_restrictions(node: &Node) -> DevicePolicyBundle {
    node.attributes
        .iter()
        .filter_map(|(name, value)| {
            value
                .as_bool()
                .filter(|value| *value)
                .map(|value| (name.clone(), DevicePolicyValue::Boolean(value)))
        })
        .collect()
}

fn parse_network_logging(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    result.insert(
        "enabled".to_owned(),
        DevicePolicyValue::Boolean(node.boolean("value").unwrap_or(false)),
    );
    if let Some(value) = node.integer("num-notifications") {
        result.insert(
            "num-notifications".to_owned(),
            DevicePolicyValue::Integer(value),
        );
    }
    if let Some(value) = node
        .attributes
        .get("last-notification")
        .and_then(AttributeValue::as_i64)
    {
        result.insert(
            "last-notification".to_owned(),
            DevicePolicyValue::String(Some(value.to_string())),
        );
    }
    result
}

fn parse_trust_agents(node: &Node) -> io::Result<Vec<DevicePolicyTrustAgent>> {
    node.children_named("component")
        .map(|component_node| {
            let value = required_attribute(component_node, "value")?;
            let component = ComponentName::unflatten(&value).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "trust-agent component has an invalid ComponentName",
                )
            })?;
            let options = component_node
                .child("trust-agent-component-options")
                .map(parse_persistable_bundle)
                .transpose()?;
            Ok(DevicePolicyTrustAgent { component, options })
        })
        .collect::<io::Result<Vec<_>>>()
}

fn parse_preferential_network_configs(node: &Node) -> Vec<DevicePolicyBundle> {
    node.children_named("preferential_network_service_config")
        .map(|config| {
            let mut result = DevicePolicyBundle::new();
            for child in &config.children {
                match child.name.as_str() {
                    "preferential_network_service_config_enabled"
                    | "allow_fallback_to_default_connection"
                    | "block_non_matching_networks" => {
                        result.insert(
                            child.name.clone(),
                            DevicePolicyValue::Boolean(child.boolean("value").unwrap_or(false)),
                        );
                    }
                    "preferential_network_service_network_id" => {
                        result.insert(
                            child.name.clone(),
                            DevicePolicyValue::Integer(child.integer("value").unwrap_or(0)),
                        );
                    }
                    "included_uids" | "excluded_uids" => {
                        result.insert(
                            child.name.clone(),
                            DevicePolicyValue::StringArray(Some(
                                child
                                    .children_named("uid")
                                    .map(|uid| uid.string("value"))
                                    .collect(),
                            )),
                        );
                    }
                    _ => {}
                }
            }
            result
        })
        .collect()
}

fn parse_factory_reset_protection(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    result.insert(
        "factory_reset_protection_enabled".to_owned(),
        DevicePolicyValue::Boolean(
            node.boolean("factory_reset_protection_enabled")
                .unwrap_or(false),
        ),
    );
    result.insert(
        "factory_reset_protection_account".to_owned(),
        DevicePolicyValue::StringArray(Some(
            node.children_named("factory_reset_protection_account")
                .map(|account| account.string("value"))
                .collect(),
        )),
    );
    result
}

fn parse_package_policy(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    if let Some(value) = node.integer("package-policy-type") {
        result.insert(
            "package-policy-type".to_owned(),
            DevicePolicyValue::Integer(value),
        );
    }
    if let Some(packages) = node.child("package-policy-packages") {
        result.insert(
            "package-policy-packages".to_owned(),
            DevicePolicyValue::StringArray(Some(
                packages
                    .children_named("item")
                    .map(|package| package.string("value"))
                    .collect(),
            )),
        );
    }
    result
}

fn parse_managed_subscriptions_policy(node: &Node) -> Option<DevicePolicyBundle> {
    let Some(value @ (0 | 1)) = node.integer("policy_type") else {
        native_log_output::warning(native_log_output::MAIN, "ManagedSubscriptionsPolicy",
            "Load xml failed: Invalid policy type");
        return None;
    };
    let mut result = DevicePolicyBundle::new();
    result.insert("policy_type".to_owned(), DevicePolicyValue::Integer(value));
    Some(result)
}

fn parse_property_bundle(node: &Node) -> io::Result<DevicePolicyBundle> {
    let mut bundle = DevicePolicyBundle::new();
    for child in &node.children {
        let key = child
            .string("key")
            .or_else(|| child.string("name"))
            .unwrap_or_else(|| child.name.clone());
        let value = if let Some(boolean) = child.boolean("value") {
            DevicePolicyValue::Boolean(boolean)
        } else if let Some(integer) = child.integer("value") {
            DevicePolicyValue::Integer(integer)
        } else {
            DevicePolicyValue::String(
                child
                    .string("value")
                    .or_else(|| (!child.text.is_empty()).then(|| child.text.clone())),
            )
        };
        bundle.insert(key, value);
    }
    Ok(bundle)
}

fn serialize_device_owner(owners: &OwnersData) -> io::Result<Vec<u8>> {
    let mut writer = writer()?;
    writer.start_tag("root")?;
    if let Some(owner) = owners.device_owner.as_ref() {
        write_owner(&mut writer, "device-owner", owner)?;
        writer.start_tag("device-owner-context")?;
        writer.attribute_int("userId", owner.user_id)?;
        writer.end_tag("device-owner-context")?;
    }
    for (package, owner_type) in &owners.device_owner_types {
        writer.start_tag("device-owner-type")?;
        writer.attribute_string("package", package)?;
        writer.attribute_int("value", *owner_type)?;
        writer.end_tag("device-owner-type")?;
    }
    write_owner_properties(&mut writer, &owners.properties)?;
    writer.start_tag("policy-engine-migration")?;
    writer.attribute_boolean("migratedToPolicyEngine", owners.migrated_to_policy_engine)?;
    writer.end_tag("policy-engine-migration")?;
    writer.end_tag("root")?;
    completed(writer)
}

fn serialize_profile_owner(owner: &DevicePolicyOwner) -> io::Result<Vec<u8>> {
    let mut writer = writer()?;
    writer.start_tag("root")?;
    write_owner(&mut writer, "profile-owner", owner)?;
    writer.end_tag("root")?;
    completed(writer)
}

fn write_owner_properties<W: Write>(
    writer: &mut AbxWriter<W>,
    properties: &BTreeMap<String, DevicePolicyPropertyValue>,
) -> io::Result<()> {
    for (name, value) in properties {
        match name.as_str() {
            "system-update-policy" => write_system_update_policy(writer, value)?,
            "pending-ota-info" => write_pending_ota_info(writer, value)?,
            "freeze-record" => write_freeze_record(writer, value)?,
            "device-owner-protected-packages" => {
                write_device_owner_protected_packages(writer, value)?
            }
            _ => {}
        }
    }
    Ok(())
}

fn write_system_update_policy<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(policy_value) = value else {
        return invalid_property_shape("system-update-policy");
    };
    writer.start_tag("system-update-policy")?;
    for name in ["policy_type", "install_window_start", "install_window_end"] {
        if let Some(value) = bundle_integer(policy_value, name) {
            writer.attribute_int(name, value)?;
        }
    }
    if let Some(DevicePolicyValue::BundleArray(periods)) = policy_value.get("freeze") {
        for period in periods {
            let (Some(start), Some(end)) = (bundle_string(period, "start"), bundle_string(period, "end")) else {
                continue;
            };
            writer.start_tag("freeze")?;
            writer.attribute_string("start", start)?;
            writer.attribute_string("end", end)?;
            writer.end_tag("freeze")?;
        }
    }
    writer.end_tag("system-update-policy")
}

fn write_pending_ota_info<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(info) = value else {
        return invalid_property_shape("pending-ota-info");
    };
    writer.start_tag("pending-ota-info")?;
    if let Some(value) = bundle_long_like(info, "received-time") {
        writer.attribute_long("received-time", value)?;
    }
    if let Some(value) = bundle_integer(info, "security-patch-state") {
        writer.attribute_int("security-patch-state", value)?;
    }
    if let Some(value) = bundle_string(info, "original-build") {
        writer.attribute_string("original-build", value)?;
    }
    writer.end_tag("pending-ota-info")
}

fn write_freeze_record<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundle(record) = value else {
        return invalid_property_shape("freeze-record");
    };
    writer.start_tag("freeze-record")?;
    for name in ["start", "end"] {
        if let Some(value) = bundle_string(record, name) {
            writer.attribute_string(name, value)?;
        }
    }
    writer.end_tag("freeze-record")
}

fn write_device_owner_protected_packages<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let DevicePolicyPropertyValue::Bundles(records) = value else {
        return invalid_property_shape("device-owner-protected-packages");
    };
    for record in records {
        let Some(package) = bundle_string(record, "package") else {
            continue;
        };
        let values = bundle_strings(record, "packages").unwrap_or_default();
        writer.start_tag("device-owner-protected-packages")?;
        writer.attribute_string("package", package)?;
        writer.attribute_int("size", i32::try_from(values.len()).unwrap_or(i32::MAX))?;
        for (index, value) in values.into_iter().enumerate() {
            writer.attribute_string(&format!("name{index}"), value)?;
        }
        writer.end_tag("device-owner-protected-packages")?;
    }
    Ok(())
}

fn write_owner<W: Write>(
    writer: &mut AbxWriter<W>,
    tag: &str,
    owner: &DevicePolicyOwner,
) -> io::Result<()> {
    writer.start_tag(tag)?;
    writer.attribute_string("component", &owner.admin.flatten_to_string())?;
    if let Some(uri) = owner.remote_bugreport_uri.as_ref() {
        writer.attribute_string("remoteBugreportUri", uri)?;
    }
    if let Some(hash) = owner.remote_bugreport_hash.as_ref() {
        writer.attribute_string("remoteBugreportHash", hash)?;
    }
    if owner.organization_owned {
        writer.attribute_boolean("isPoOrganizationOwnedDevice", true)?;
    }
    writer.end_tag(tag)
}

fn parse_device_owner(bytes: &[u8], owners: &mut OwnersData) -> io::Result<()> {
    let root = parse_tree(bytes)?;
    if root.name != "root" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid device owner root",
        ));
    }
    let mut device_owner = None;
    let mut owner_user_id = 0;
    for child in &root.children {
        match child.name.as_str() {
            "device-owner" => device_owner = Some(parse_owner(child, 0)?),
            "device-owner-context" => owner_user_id = child.integer("userId").unwrap_or(0),
            "device-owner-type" => {
                if let Some(package) = child.string("package") {
                    owners
                        .device_owner_types
                        .insert(package, child.integer("value").unwrap_or(0));
                }
            }
            "policy-engine-migration" => {
                owners.migrated_to_policy_engine =
                    child.boolean("migratedToPolicyEngine").unwrap_or(false)
            }
            _ => {
                if let Some((name, value)) = parse_owner_property(child)? {
                    merge_owner_property(&mut owners.properties, name, value);
                }
            }
        }
    }
    if let Some(mut owner) = device_owner {
        owner.user_id = owner_user_id;
        owners.device_owner = Some(owner);
    }
    Ok(())
}

fn parse_profile_owner(bytes: &[u8], user_id: UserId, owners: &mut OwnersData) -> io::Result<()> {
    let root = parse_tree(bytes)?;
    if root.name != "root" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid profile owner root",
        ));
    }
    if let Some(node) = root.child("profile-owner") {
        owners
            .profile_owners
            .insert(user_id, parse_owner(node, user_id)?);
    }
    Ok(())
}

fn parse_owner(node: &Node, user_id: UserId) -> io::Result<DevicePolicyOwner> {
    Ok(DevicePolicyOwner {
        admin: parse_component_attribute(node, "component")?,
        user_id,
        // `OwnersData.OwnerInfo` has no name field.  An early native snapshot wrote one; ignore
        // it during the one-way upgrade instead of perpetuating a non-AOSP owner attribute.
        name: None,
        remote_bugreport_uri: node.string("remoteBugreportUri"),
        remote_bugreport_hash: node.string("remoteBugreportHash"),
        organization_owned: node
            .boolean("isPoOrganizationOwnedDevice")
            .unwrap_or_else(|| node.boolean("canAccessDeviceIds").unwrap_or(false)),
        device_owner_type: 0,
    })
}

fn parse_owner_property(node: &Node) -> io::Result<Option<(String, DevicePolicyPropertyValue)>> {
    match node.name.as_str() {
        "system-update-policy" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_system_update_policy(node)),
        ))),
        "pending-ota-info" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_pending_ota_info(node)),
        ))),
        "freeze-record" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundle(parse_freeze_record(node)),
        ))),
        "device-owner-protected-packages" => Ok(Some((
            node.name.clone(),
            DevicePolicyPropertyValue::Bundles(vec![parse_device_owner_protected_packages(node)]),
        ))),
        _ => Ok(None),
    }
}

fn merge_owner_property(
    properties: &mut BTreeMap<String, DevicePolicyPropertyValue>,
    name: String,
    value: DevicePolicyPropertyValue,
) {
    match (properties.get_mut(&name), value) {
        (
            Some(DevicePolicyPropertyValue::Bundles(existing)),
            DevicePolicyPropertyValue::Bundles(mut values),
        ) => {
            existing.append(&mut values);
        }
        (_, value) => {
            properties.insert(name, value);
        }
    }
}

fn parse_system_update_policy(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    for name in ["policy_type", "install_window_start", "install_window_end"] {
        if let Some(value) = node.integer(name) {
            result.insert(name.to_owned(), DevicePolicyValue::Integer(value));
        }
    }
    let periods = node
        .children_named("freeze")
        .map(|freeze| {
            let mut period = DevicePolicyBundle::new();
            period.insert(
                "start".to_owned(),
                DevicePolicyValue::String(freeze.string("start")),
            );
            period.insert(
                "end".to_owned(),
                DevicePolicyValue::String(freeze.string("end")),
            );
            period
        })
        .collect::<Vec<_>>();
    if !periods.is_empty() {
        result.insert("freeze".to_owned(), DevicePolicyValue::BundleArray(periods));
    }
    result
}

fn parse_pending_ota_info(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    if let Some(value) = node
        .attributes
        .get("received-time")
        .and_then(AttributeValue::as_i64)
    {
        result.insert(
            "received-time".to_owned(),
            DevicePolicyValue::String(Some(value.to_string())),
        );
    }
    if let Some(value) = node.integer("security-patch-state") {
        result.insert(
            "security-patch-state".to_owned(),
            DevicePolicyValue::Integer(value),
        );
    }
    if let Some(value) = node.string("original-build") {
        result.insert(
            "original-build".to_owned(),
            DevicePolicyValue::String(Some(value)),
        );
    }
    result
}

fn parse_freeze_record(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    for name in ["start", "end"] {
        if let Some(value) = node.string(name) {
            result.insert(name.to_owned(), DevicePolicyValue::String(Some(value)));
        }
    }
    result
}

fn parse_device_owner_protected_packages(node: &Node) -> DevicePolicyBundle {
    let mut result = DevicePolicyBundle::new();
    if let Some(package) = node.string("package") {
        result.insert(
            "package".to_owned(),
            DevicePolicyValue::String(Some(package)),
        );
    }
    let count = node.integer("size").unwrap_or(0).max(0) as usize;
    let values = (0..count)
        .filter_map(|index| node.string(&format!("name{index}")))
        .map(Some)
        .collect::<Vec<_>>();
    result.insert(
        "packages".to_owned(),
        DevicePolicyValue::StringArray(Some(values)),
    );
    result
}

fn serialize_engine(engine: &DevicePolicyEngineState) -> io::Result<Vec<u8>> {
    let mut writer = writer()?;
    // Android 14 `DevicePoliciesReaderWriter.writeInner` writes sibling local/global records.
    // Do not add a native wrapper: the on-disk sequence is part of the recovery contract.
    for (user_id, policies) in &engine.local {
        for (key, state) in policies {
            writer.start_tag("local-policy-entry")?;
            writer.attribute_int("user-id", *user_id)?;
            write_policy_entry(&mut writer, key, state)?;
            writer.end_tag("local-policy-entry")?;
        }
    }
    for (key, state) in &engine.global {
        writer.start_tag("global-policy-entry")?;
        write_policy_entry(&mut writer, key, state)?;
        writer.end_tag("global-policy-entry")?;
    }
    for admins in engine.enforcing_admins.values() {
        for admin in admins {
            writer.start_tag("enforcing-admins-entry")?;
            write_enforcing_admin(&mut writer, admin)?;
            writer.end_tag("enforcing-admins-entry")?;
        }
    }
    completed(writer)
}

fn write_policy_entry<W: Write>(
    writer: &mut AbxWriter<W>,
    key: &str,
    state: &PolicyState,
) -> io::Result<()> {
    let (identifier, key_argument) = policy::split_engine_storage_key(key);
    writer.start_tag("policy-key-entry")?;
    write_engine_policy_key(writer, &identifier, key_argument.as_deref())?;
    writer.end_tag("policy-key-entry")?;
    writer.start_tag("policy-state-entry")?;
    // `PolicyState.saveToXml` persists a canonical policy-definition key with each state; the
    // definition's resolution mechanism is reconstructed from that key on recovery.
    writer.start_tag("policy-definition-entry")?;
    write_engine_policy_key(writer, &identifier, key_argument.as_deref())?;
    writer.end_tag("policy-definition-entry")?;
    if let Some(EnginePolicyValue::Property(value)) = state.resolved.as_ref() {
        writer.start_tag("resolved-value-entry")?;
        write_engine_policy_value(writer, &identifier, value)?;
        writer.end_tag("resolved-value-entry")?;
    }
    for policy in &state.policies {
        writer.start_tag("admin-policy-entry")?;
        // Android writes the policy value before its enforcing-admin record.
        if let EnginePolicyValue::Property(value) = &policy.value {
            write_policy_value(writer, &identifier, value)?;
        }
        writer.start_tag("enforcing-admin-entry")?;
        write_enforcing_admin(writer, &policy.admin)?;
        writer.end_tag("enforcing-admin-entry")?;
        writer.end_tag("admin-policy-entry")?;
    }
    writer.end_tag("policy-state-entry")
}

fn write_enforcing_admin<W: Write>(
    writer: &mut AbxWriter<W>,
    admin: &EnforcingAdmin,
) -> io::Result<()> {
    writer.attribute_string("package-name", &admin.package_name)?;
    writer.attribute_int("user-id", admin.user_id)?;
    let is_role = admin.is_role_authority();
    writer.attribute_boolean("is-role", is_role)?;
    if !is_role {
        if let Some(component) = admin.component.as_ref() {
            writer.attribute_string("class-name", component.class_name())?;
        }
        writer.attribute_string("authorities", &non_role_authority_string(&admin.authority))?;
    }
    Ok(())
}

fn non_role_authority_string(authority: &EnforcingAuthority) -> String {
    match authority {
        EnforcingAuthority::Enterprise => "enterprise".to_owned(),
        EnforcingAuthority::DeviceAdmin => "device_admin".to_owned(),
        // Permission-based admins are reconstructed through the existing owner adapter.  The
        // AOSP persisted spelling for a non-role fallback authority is `default`.
        EnforcingAuthority::Permission => "default".to_owned(),
        EnforcingAuthority::Unknown(authorities) => {
            authorities.iter().cloned().collect::<Vec<_>>().join(";")
        }
        EnforcingAuthority::Role(_) => unreachable!("role authority has no saved authority set"),
    }
}

fn write_policy_value<W: Write>(
    writer: &mut AbxWriter<W>,
    identifier: &str,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    writer.start_tag("policy-value-entry")?;
    write_engine_policy_value(writer, identifier, value)?;
    writer.end_tag("policy-value-entry")
}

fn write_engine_policy_key<W: Write>(
    writer: &mut AbxWriter<W>,
    identifier: &str,
    key_argument: Option<&str>,
) -> io::Result<()> {
    let definition = policy::engine_definition(identifier).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown Android policy definition {identifier}"),
        )
    })?;
    policy::validate_engine_value(definition, key_argument, None)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    writer.attribute_string("policy-identifier", identifier)?;
    match definition.key_argument_kind {
        policy::EngineKeyArgumentKind::None => {}
        policy::EngineKeyArgumentKind::Package => {
            writer
                .attribute_string("package-name", key_argument.expect("validated package key"))?;
        }
        policy::EngineKeyArgumentKind::AccountType => {
            writer
                .attribute_string("account-type", key_argument.expect("validated account key"))?;
        }
        policy::EngineKeyArgumentKind::PackagePermission => {
            let (package, permission) = policy::split_package_permission_key_argument(
                key_argument.expect("validated package/permission key"),
            )
            .expect("validated package/permission key");
            writer.attribute_string("package-name", package)?;
            writer.attribute_string("permission-name", permission)?;
        }
        policy::EngineKeyArgumentKind::IntentFilter => {
            let filter = parse_tree(
                key_argument
                    .expect("validated intent-filter key")
                    .as_bytes(),
            )?;
            if filter.name != "filter" {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "persistent-preferred-activity key is not an IntentFilter XML fragment",
                ));
            }
            write_node(writer, &filter)?;
        }
    }
    Ok(())
}

fn write_engine_policy_value<W: Write>(
    writer: &mut AbxWriter<W>,
    identifier: &str,
    value: &DevicePolicyPropertyValue,
) -> io::Result<()> {
    let definition = policy::engine_definition(identifier).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown Android policy definition {identifier}"),
        )
    })?;
    policy::validate_engine_value_shape(definition, Some(value))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    match value {
        DevicePolicyPropertyValue::Boolean(value) => {
            writer.attribute_boolean("value", *value)?;
        }
        DevicePolicyPropertyValue::Integer(value) => {
            writer.attribute_int("value", *value)?;
        }
        DevicePolicyPropertyValue::Long(value) => {
            writer.attribute_long("value", *value)?;
        }
        DevicePolicyPropertyValue::String(value) => {
            writer.attribute_string("value", value.as_deref().unwrap_or_default())?;
        }
        DevicePolicyPropertyValue::Strings(values) => {
            writer.attribute_string("strings", &values.as_deref().unwrap_or_default().join(";"))?;
        }
        DevicePolicyPropertyValue::Component(value) => {
            writer.attribute_string("package-name", value.package_name())?;
            writer.attribute_string("class-name", value.class_name())?;
        }
        DevicePolicyPropertyValue::Bundle(value) => {
            if identifier == policy::LOCK_TASK {
                write_lock_task_policy_value(writer, value)?;
            } else {
                write_engine_bundle(writer, value)?;
            }
        }
        DevicePolicyPropertyValue::Bundles(_)
        | DevicePolicyPropertyValue::TrustAgents(_)
        | DevicePolicyPropertyValue::PersistableBundle(_) => {
            return invalid_property_shape(identifier)
        }
    }
    Ok(())
}

/// Exact `LockTaskPolicySerializer` field names.  The owner-local Bundle is used only as the
/// typed Rust transport for the two framework values; it is not written as a generic Bundle.
fn write_lock_task_policy_value<W: Write>(
    writer: &mut AbxWriter<W>,
    value: &DevicePolicyBundle,
) -> io::Result<()> {
    let packages = bundle_strings(value, "packages").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "LockTaskPolicy lacks its package set",
        )
    })?;
    let flags = bundle_integer(value, "flags").ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "LockTaskPolicy lacks its flags")
    })?;
    writer.attribute_string("packages", &packages.join(";"))?;
    writer.attribute_int("flags", flags)
}

/// Mechanical `BundlePolicySerializer.writeBundle`, used solely by the
/// `applicationRestrictions` policy definition.  DevicePolicyData's other Bundle-shaped XML has
/// its own serializer above and must not be folded into this format.
fn write_engine_bundle<W: Write>(
    writer: &mut AbxWriter<W>,
    bundle: &DevicePolicyBundle,
) -> io::Result<()> {
    for (key, value) in bundle {
        writer.start_tag("entry")?;
        writer.attribute_string("key", key)?;
        match value {
            DevicePolicyValue::Boolean(value) => {
                writer.attribute_string("type", "b")?;
                writer.text(&value.to_string())?;
            }
            DevicePolicyValue::Integer(value) => {
                writer.attribute_string("type", "i")?;
                writer.text(&value.to_string())?;
            }
            DevicePolicyValue::String(value) => {
                writer.attribute_string("type", "s")?;
                writer.text(value.as_deref().unwrap_or_default())?;
            }
            DevicePolicyValue::StringArray(values) => {
                let values = values.as_deref().unwrap_or_default();
                writer.attribute_string("type", "sa")?;
                writer.attribute_int(
                    "m",
                    i32::try_from(values.len()).map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "Bundle string array too long")
                    })?,
                )?;
                for value in values {
                    writer.start_tag("value")?;
                    writer.text(value.as_deref().unwrap_or_default())?;
                    writer.end_tag("value")?;
                }
            }
            DevicePolicyValue::Bundle(value) => {
                writer.attribute_string("type", "B")?;
                write_engine_bundle(writer, value)?;
            }
            DevicePolicyValue::BundleArray(values) => {
                writer.attribute_string("type", "BA")?;
                for value in values {
                    writer.start_tag("entry")?;
                    writer.attribute_string("type", "B")?;
                    write_engine_bundle(writer, value)?;
                    writer.end_tag("entry")?;
                }
            }
        }
        writer.end_tag("entry")?;
    }
    Ok(())
}

/// Copies a recovered Android `IntentFilter` node back to ABX without interpreting it.  Intent
/// filters remain their framework owner's complex schema; DevicePolicy merely persists the key
/// exactly as `IntentFilterPolicyKey` does.
fn write_node<W: Write>(writer: &mut AbxWriter<W>, node: &Node) -> io::Result<()> {
    writer.start_tag(&node.name)?;
    for (name, value) in &node.attributes {
        writer.attribute_value(name, value)?;
    }
    if !node.text.is_empty() {
        writer.text(&node.text)?;
    }
    for child in &node.children {
        write_node(writer, child)?;
    }
    writer.end_tag(&node.name)
}

/// Mechanical `PersistableBundle.saveToXml`: unlike `BundlePolicySerializer`, XmlUtils writes
/// typed map entries directly below the caller's enclosing tag and represents nested bundles as
/// `pbundle_as_map`.  Keeping this codec local prevents its broader type set from leaking into
/// application restrictions.
fn write_persistable_bundle<W: Write>(
    writer: &mut AbxWriter<W>,
    bundle: &DevicePolicyPersistableBundle,
) -> io::Result<()> {
    for (key, value) in bundle {
        if key.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PersistableBundle contains an empty key",
            ));
        }
        write_persistable_value(writer, key, value)?;
    }
    Ok(())
}

fn write_persistable_value<W: Write>(
    writer: &mut AbxWriter<W>,
    key: &str,
    value: &DevicePolicyPersistableValue,
) -> io::Result<()> {
    match value {
        DevicePolicyPersistableValue::Null => {
            writer.start_tag("null")?;
            writer.attribute_string("name", key)?;
            writer.end_tag("null")
        }
        DevicePolicyPersistableValue::Boolean(value) => {
            writer.start_tag("boolean")?;
            writer.attribute_string("name", key)?;
            writer.attribute_boolean("value", *value)?;
            writer.end_tag("boolean")
        }
        DevicePolicyPersistableValue::Integer(value) => {
            writer.start_tag("int")?;
            writer.attribute_string("name", key)?;
            writer.attribute_int("value", *value)?;
            writer.end_tag("int")
        }
        DevicePolicyPersistableValue::Long(value) => {
            writer.start_tag("long")?;
            writer.attribute_string("name", key)?;
            writer.attribute_long("value", *value)?;
            writer.end_tag("long")
        }
        DevicePolicyPersistableValue::Double(value) => {
            writer.start_tag("double")?;
            writer.attribute_string("name", key)?;
            writer.attribute_double("value", f64::from_bits(*value))?;
            writer.end_tag("double")
        }
        DevicePolicyPersistableValue::String(value) => {
            writer.start_tag("string")?;
            writer.attribute_string("name", key)?;
            writer.text(value)?;
            writer.end_tag("string")
        }
        DevicePolicyPersistableValue::BooleanArray(values) => {
            writer.start_tag("boolean-array")?;
            writer.attribute_string("name", key)?;
            writer.attribute_int("num", persistable_array_length(values.len())?)?;
            for value in values {
                writer.start_tag("item")?;
                writer.attribute_boolean("value", *value)?;
                writer.end_tag("item")?;
            }
            writer.end_tag("boolean-array")
        }
        DevicePolicyPersistableValue::IntegerArray(values) => {
            writer.start_tag("int-array")?;
            writer.attribute_string("name", key)?;
            writer.attribute_int("num", persistable_array_length(values.len())?)?;
            for value in values {
                writer.start_tag("item")?;
                writer.attribute_int("value", *value)?;
                writer.end_tag("item")?;
            }
            writer.end_tag("int-array")
        }
        DevicePolicyPersistableValue::LongArray(values) => {
            writer.start_tag("long-array")?;
            writer.attribute_string("name", key)?;
            writer.attribute_int("num", persistable_array_length(values.len())?)?;
            for value in values {
                writer.start_tag("item")?;
                writer.attribute_long("value", *value)?;
                writer.end_tag("item")?;
            }
            writer.end_tag("long-array")
        }
        DevicePolicyPersistableValue::DoubleArray(values) => {
            writer.start_tag("double-array")?;
            writer.attribute_string("name", key)?;
            writer.attribute_int("num", persistable_array_length(values.len())?)?;
            for value in values {
                writer.start_tag("item")?;
                writer.attribute_double("value", f64::from_bits(*value))?;
                writer.end_tag("item")?;
            }
            writer.end_tag("double-array")
        }
        DevicePolicyPersistableValue::StringArray(values) => {
            writer.start_tag("string-array")?;
            writer.attribute_string("name", key)?;
            writer.attribute_int("num", persistable_array_length(values.len())?)?;
            for value in values {
                writer.start_tag("item")?;
                writer.attribute_string("value", value)?;
                writer.end_tag("item")?;
            }
            writer.end_tag("string-array")
        }
        DevicePolicyPersistableValue::PersistableBundle(values) => {
            writer.start_tag("pbundle_as_map")?;
            writer.attribute_string("name", key)?;
            write_persistable_bundle(writer, values)?;
            writer.end_tag("pbundle_as_map")
        }
    }
}

fn persistable_array_length(length: usize) -> io::Result<i32> {
    i32::try_from(length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "PersistableBundle array exceeds Android XML length range",
        )
    })
}

fn parse_persistable_bundle(node: &Node) -> io::Result<DevicePolicyPersistableBundle> {
    let mut bundle = BTreeMap::new();
    for entry in &node.children {
        let key = required_attribute(entry, "name")?;
        if key.is_empty() || bundle.contains_key(&key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PersistableBundle has an empty or duplicate key",
            ));
        }
        let value =
            match entry.name.as_str() {
                "null" => DevicePolicyPersistableValue::Null,
                "boolean" => DevicePolicyPersistableValue::Boolean(
                    entry.boolean("value").ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "PersistableBundle boolean lacks value",
                        )
                    })?,
                ),
                "int" => DevicePolicyPersistableValue::Integer(entry.integer("value").ok_or_else(
                    || {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "PersistableBundle int lacks value",
                        )
                    },
                )?),
                "long" => {
                    DevicePolicyPersistableValue::Long(persistable_long_attribute(entry, "value")?)
                }
                "double" => DevicePolicyPersistableValue::Double(
                    persistable_double_attribute(entry, "value")?.to_bits(),
                ),
                "string" => DevicePolicyPersistableValue::String(entry.text.clone()),
                "boolean-array" => DevicePolicyPersistableValue::BooleanArray(
                    parse_persistable_array(entry, |item| {
                        item.boolean("value").ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "PersistableBundle boolean-array item lacks value",
                            )
                        })
                    })?,
                ),
                "int-array" => DevicePolicyPersistableValue::IntegerArray(parse_persistable_array(
                    entry,
                    |item| {
                        item.integer("value").ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "PersistableBundle int-array item lacks value",
                            )
                        })
                    },
                )?),
                "long-array" => DevicePolicyPersistableValue::LongArray(parse_persistable_array(
                    entry,
                    |item| persistable_long_attribute(item, "value"),
                )?),
                "double-array" => DevicePolicyPersistableValue::DoubleArray(
                    parse_persistable_array(entry, |item| {
                        Ok(persistable_double_attribute(item, "value")?.to_bits())
                    })?,
                ),
                "string-array" => DevicePolicyPersistableValue::StringArray(
                    parse_persistable_array(entry, |item| {
                        item.string("value").ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "PersistableBundle string-array item lacks value",
                            )
                        })
                    })?,
                ),
                "pbundle_as_map" => DevicePolicyPersistableValue::PersistableBundle(
                    parse_persistable_bundle(entry)?,
                ),
                name => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("unsupported PersistableBundle XML value {name}"),
                    ))
                }
            };
        bundle.insert(key, value);
    }
    Ok(bundle)
}

fn parse_persistable_array<T>(
    node: &Node,
    parse_item: impl Fn(&Node) -> io::Result<T>,
) -> io::Result<Vec<T>> {
    let declared = node.integer("num").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "PersistableBundle array lacks length",
        )
    })?;
    if declared < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PersistableBundle array has a negative length",
        ));
    }
    let values = node
        .children_named("item")
        .map(parse_item)
        .collect::<io::Result<Vec<_>>>()?;
    if usize::try_from(declared).ok() != Some(values.len())
        || node.children.iter().any(|child| child.name != "item")
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PersistableBundle array length or item shape is invalid",
        ));
    }
    Ok(values)
}

fn persistable_long_attribute(node: &Node, name: &str) -> io::Result<i64> {
    node.attributes
        .get(name)
        .and_then(AttributeValue::as_i64)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PersistableBundle long value is invalid",
            )
        })
}

fn persistable_double_attribute(node: &Node, name: &str) -> io::Result<f64> {
    let value = node.attributes.get(name).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "PersistableBundle double lacks value",
        )
    })?;
    match value {
        AttributeValue::Double(value) => Ok(*value),
        AttributeValue::Float(value) => Ok(f64::from(*value)),
        AttributeValue::String(value) => match value.as_str() {
            "NaN" => Ok(f64::NAN),
            "Infinity" => Ok(f64::INFINITY),
            "-Infinity" => Ok(f64::NEG_INFINITY),
            _ => value.parse().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "PersistableBundle double value is invalid",
                )
            }),
        },
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PersistableBundle double value is invalid",
        )),
    }
}

fn write_bundle<W: Write>(
    writer: &mut AbxWriter<W>,
    bundle: &DevicePolicyBundle,
) -> io::Result<()> {
    writer.start_tag("bundle")?;
    for (key, value) in bundle {
        writer.start_tag("entry")?;
        writer.attribute_string("key", key)?;
        match value {
            DevicePolicyValue::Boolean(value) => {
                writer.attribute_string("type", BUNDLE_BOOLEAN)?;
                writer.attribute_boolean("value", *value)?;
            }
            DevicePolicyValue::Integer(value) => {
                writer.attribute_string("type", BUNDLE_INTEGER)?;
                writer.attribute_int("value", *value)?;
            }
            DevicePolicyValue::String(value) => {
                writer.attribute_string("type", BUNDLE_STRING)?;
                match value {
                    Some(value) => writer.attribute_string("value", value)?,
                    None => writer.attribute_null("value")?,
                }
            }
            DevicePolicyValue::StringArray(values) => {
                writer.attribute_string("type", BUNDLE_STRING_ARRAY)?;
                if let Some(values) = values {
                    for value in values {
                        writer.start_tag("value")?;
                        match value {
                            Some(value) => writer.attribute_string("string", value)?,
                            None => writer.attribute_null("string")?,
                        }
                        writer.end_tag("value")?;
                    }
                } else {
                    writer.attribute_boolean("null", true)?;
                }
            }
            DevicePolicyValue::Bundle(value) => {
                writer.attribute_string("type", BUNDLE_BUNDLE)?;
                write_bundle(writer, value)?;
            }
            DevicePolicyValue::BundleArray(values) => {
                writer.attribute_string("type", BUNDLE_BUNDLE_ARRAY)?;
                for value in values {
                    writer.start_tag("value")?;
                    write_bundle(writer, value)?;
                    writer.end_tag("value")?;
                }
            }
        }
        writer.end_tag("entry")?;
    }
    writer.end_tag("bundle")
}

fn parse_engine(bytes: &[u8]) -> io::Result<DevicePolicyEngineState> {
    let nodes = parse_nodes(bytes)?;
    let mut engine = DevicePolicyEngineState::default();
    // Accept the first native snapshot's wrapper solely for interrupted-upgrade recovery.  New
    // writes above are the exact Android sibling-record form.
    for node in nodes.iter().flat_map(|node| {
        if node.name == "device-policy-state" {
            node.children.iter().collect::<Vec<_>>()
        } else {
            vec![node]
        }
    }) {
        match node.name.as_str() {
            "local-policy-entry" => {
                let user_id = node.integer("user-id").ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "local policy lacks user-id")
                })?;
                let (key, state) = parse_policy_entry(node)?;
                engine.local.entry(user_id).or_default().insert(key, state);
            }
            "global-policy-entry" => {
                let (key, state) = parse_policy_entry(node)?;
                engine.global.insert(key, state);
            }
            "enforcing-admins-entry" => {
                let admin = parse_enforcing_admin(node)?;
                let admins = engine.enforcing_admins.entry(admin.user_id).or_default();
                if !admins.contains(&admin) {
                    admins.push(admin);
                }
            }
            _ => {}
        }
    }
    Ok(engine)
}

fn parse_policy_entry(node: &Node) -> io::Result<(String, PolicyState)> {
    let key_node = node
        .child("policy-key-entry")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "policy entry lacks key"))?;
    let identifier = key_node
        .string("policy-identifier")
        .or_else(|| key_node.string("identifier"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "policy entry lacks key"))?;
    let key_argument = parse_engine_policy_key_argument(&identifier, key_node)?;
    let key = policy::engine_storage_key(&identifier, key_argument.as_deref());
    let definition = policy::engine_definition(&identifier).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown Android policy definition {identifier}"),
        )
    })?;
    policy::validate_engine_value(definition, key_argument.as_deref(), None)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let state_node = node.child("policy-state-entry").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "policy entry lacks policy state",
        )
    })?;
    let mut state = PolicyState {
        // Android reconstructs this immutable definition flag rather than serializing it.
        non_coexistable: definition.non_coexistable(),
        ..PolicyState::default()
    };
    if let Some(definition_node) = state_node.child("policy-definition-entry") {
        let state_identifier = definition_node
            .string("policy-identifier")
            .or_else(|| definition_node.string("identifier"))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "policy definition lacks policy identifier",
                )
            })?;
        let state_argument = parse_engine_policy_key_argument(&state_identifier, definition_node)?;
        if state_identifier != identifier || state_argument != key_argument {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "policy state definition does not match its policy key",
            ));
        }
    }
    if let Some(value_node) = state_node.child("resolved-value-entry") {
        state.resolved = Some(EnginePolicyValue::Property(parse_engine_policy_value(
            &identifier,
            value_node,
        )?));
    }
    for policy_node in state_node.children_named("admin-policy-entry") {
        let admin_node = policy_node.child("enforcing-admin-entry").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "admin policy lacks enforcing admin",
            )
        })?;
        let admin = parse_enforcing_admin(admin_node)?;
        let value = policy_node
            .child("policy-value-entry")
            .map(|value_node| {
                parse_engine_policy_value(&identifier, value_node).map(EnginePolicyValue::Property)
            })
            .transpose()?
            .unwrap_or(EnginePolicyValue::None);
        state.policies.push(AdminPolicy { admin, value });
    }
    Ok((key, state))
}

fn parse_engine_policy_key_argument(identifier: &str, node: &Node) -> io::Result<Option<String>> {
    // Preserve the early native format once so an interrupted upgrade does not discard policy.
    if let Some(argument) = node.string("key-argument") {
        return Ok(Some(argument));
    }
    let definition = policy::engine_definition(identifier).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown Android policy definition {identifier}"),
        )
    })?;
    match definition.key_argument_kind {
        policy::EngineKeyArgumentKind::None => Ok(None),
        policy::EngineKeyArgumentKind::Package => {
            Ok(Some(required_attribute(node, "package-name")?))
        }
        policy::EngineKeyArgumentKind::AccountType => {
            Ok(Some(required_attribute(node, "account-type")?))
        }
        policy::EngineKeyArgumentKind::PackagePermission => {
            let package_name = required_attribute(node, "package-name")?;
            let permission_name = required_attribute(node, "permission-name")?;
            Ok(Some(policy::package_permission_key_argument(
                &package_name,
                &permission_name,
            )))
        }
        policy::EngineKeyArgumentKind::IntentFilter => {
            let filter = node.child("filter").ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "persistent-preferred-activity key lacks its IntentFilter",
                )
            })?;
            Ok(Some(node_to_xml(filter)))
        }
    }
}

fn parse_enforcing_admin(node: &Node) -> io::Result<EnforcingAdmin> {
    let package = required_attribute(node, "package-name")?;
    let is_role = node.boolean("is-role").unwrap_or(false);
    let component = node
        .string("class-name")
        .map(|class_name| ComponentName::new(package.clone(), class_name));
    let authority = if is_role {
        // Android intentionally omits the role set from disk and asks RoleManager again after
        // load.  Keep the role-only identity intact rather than inventing a sentinel component.
        EnforcingAuthority::Role(BTreeSet::new())
    } else {
        let authorities = node
            .string("authorities")
            .or_else(|| node.string("authority"))
            .unwrap_or_else(|| "default".to_owned())
            .split(';')
            .filter(|authority| !authority.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        match authorities.iter().next().map(String::as_str) {
            Some("enterprise") if authorities.len() == 1 => EnforcingAuthority::Enterprise,
            Some("device_admin") if authorities.len() == 1 => EnforcingAuthority::DeviceAdmin,
            Some("permission" | "default") if authorities.len() == 1 => {
                EnforcingAuthority::Permission
            }
            _ => EnforcingAuthority::Unknown(authorities),
        }
    };
    Ok(EnforcingAdmin {
        package_name: package,
        component,
        user_id: node.integer("user-id").unwrap_or(0),
        authority,
    })
}

fn parse_engine_policy_value(
    identifier: &str,
    node: &Node,
) -> io::Result<DevicePolicyPropertyValue> {
    // The first native cut emitted an explicit kind marker.  Retain it strictly as a one-way
    // recovery reader; Android 14 serializers infer shape from the policy definition.
    if node.attributes.contains_key("kind") {
        return parse_policy_property_value(node);
    }
    let definition = policy::engine_definition(identifier).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown Android policy definition {identifier}"),
        )
    })?;
    let value = match definition.value_kind {
        policy::PropertyKind::Boolean => {
            DevicePolicyPropertyValue::Boolean(node.boolean("value").unwrap_or(false))
        }
        policy::PropertyKind::Integer => {
            DevicePolicyPropertyValue::Integer(node.integer("value").unwrap_or(0))
        }
        policy::PropertyKind::Long => DevicePolicyPropertyValue::Long(
            node.attributes
                .get("value")
                .and_then(AttributeValue::as_i64)
                .unwrap_or(0),
        ),
        policy::PropertyKind::String => DevicePolicyPropertyValue::String(node.string("value")),
        policy::PropertyKind::Strings => DevicePolicyPropertyValue::Strings(Some(
            node.string("strings")
                .map(|values| {
                    if values.is_empty() {
                        Vec::new()
                    } else {
                        values.split(';').map(str::to_owned).collect()
                    }
                })
                .unwrap_or_default(),
        )),
        policy::PropertyKind::Component => {
            DevicePolicyPropertyValue::Component(ComponentName::new(
                required_attribute(node, "package-name")?,
                required_attribute(node, "class-name")?,
            ))
        }
        policy::PropertyKind::Bundle if identifier == policy::LOCK_TASK => {
            DevicePolicyPropertyValue::Bundle(parse_lock_task_policy_value(node)?)
        }
        policy::PropertyKind::Bundle => {
            DevicePolicyPropertyValue::Bundle(parse_engine_bundle(node)?)
        }
        policy::PropertyKind::Bundles => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Android 14 DevicePolicyEngine has no Bundles policy serializer",
            ));
        }
        policy::PropertyKind::TrustAgents => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Android 14 DevicePolicyEngine has no TrustAgent policy serializer",
            ));
        }
        policy::PropertyKind::PersistableBundle => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Android 14 DevicePolicyEngine has no PersistableBundle policy serializer",
            ));
        }
    };
    policy::validate_engine_value_shape(definition, Some(&value))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    Ok(value)
}

fn parse_lock_task_policy_value(node: &Node) -> io::Result<DevicePolicyBundle> {
    let packages = required_attribute(node, "packages")?
        .split(';')
        .filter(|package| !package.is_empty())
        .map(|package| Some(package.to_owned()))
        .collect::<Vec<_>>();
    let flags = node
        .integer("flags")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "LockTaskPolicy lacks flags"))?;
    Ok(BTreeMap::from([
        (
            "packages".to_owned(),
            DevicePolicyValue::StringArray(Some(packages)),
        ),
        ("flags".to_owned(), DevicePolicyValue::Integer(flags)),
    ]))
}

fn parse_engine_bundle(node: &Node) -> io::Result<DevicePolicyBundle> {
    let mut bundle = BTreeMap::new();
    for entry in node.children_named("entry") {
        let key = required_attribute(entry, "key")?.to_owned();
        if bundle.contains_key(&key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate policy Bundle key {key:?}"),
            ));
        }
        bundle.insert(key, parse_engine_bundle_entry(entry)?);
    }
    Ok(bundle)
}

fn parse_engine_bundle_entry(entry: &Node) -> io::Result<DevicePolicyValue> {
    let kind = required_attribute(entry, "type")?;
    match kind.as_str() {
        "b" => Ok(DevicePolicyValue::Boolean(
            entry.text.trim().parse().unwrap_or(false),
        )),
        "i" => Ok(DevicePolicyValue::Integer(
            entry.text.trim().parse().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid policy Bundle integer")
            })?,
        )),
        "s" => Ok(DevicePolicyValue::String(Some(entry.text.clone()))),
        "sa" => {
            let count = entry.integer("m").ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "policy Bundle string array lacks size",
                )
            })?;
            if count < 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "negative policy Bundle string-array size",
                ));
            }
            let values = entry
                .children_named("value")
                .map(|value| Some(value.text.trim().to_owned()))
                .collect::<Vec<_>>();
            if values.len() != count as usize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "policy Bundle string-array length differs from its XML size",
                ));
            }
            Ok(DevicePolicyValue::StringArray(Some(values)))
        }
        "B" => Ok(DevicePolicyValue::Bundle(parse_engine_bundle(entry)?)),
        "BA" => Ok(DevicePolicyValue::BundleArray(
            entry
                .children_named("entry")
                .map(|child| {
                    if child.string("type").as_deref() != Some("B") {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "policy Bundle array contains a non-Bundle entry",
                        ));
                    }
                    parse_engine_bundle(child)
                })
                .collect::<io::Result<Vec<_>>>()?,
        )),
        value => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown Android policy Bundle value type {value}"),
        )),
    }
}

fn node_to_xml(node: &Node) -> String {
    let mut output = String::new();
    append_node_xml(&mut output, node);
    output
}

fn append_node_xml(output: &mut String, node: &Node) {
    output.push('<');
    output.push_str(&node.name);
    for (name, value) in &node.attributes {
        output.push(' ');
        output.push_str(name);
        output.push_str("=\"");
        append_xml_escaped(output, &value.as_string().unwrap_or_default(), true);
        output.push('\"');
    }
    if node.children.is_empty() && node.text.is_empty() {
        output.push_str("/>");
        return;
    }
    output.push('>');
    append_xml_escaped(output, &node.text, false);
    for child in &node.children {
        append_node_xml(output, child);
    }
    output.push_str("</");
    output.push_str(&node.name);
    output.push('>');
}

fn append_xml_escaped(output: &mut String, value: &str, attribute: bool) {
    for character in value.chars() {
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\"' if attribute => output.push_str("&quot;"),
            '\'' if attribute => output.push_str("&apos;"),
            _ => output.push(character),
        }
    }
}

fn parse_policy_property_value(node: &Node) -> io::Result<DevicePolicyPropertyValue> {
    let kind = required_attribute(node, "kind")?;
    match kind.as_str() {
        // The two legacy values were emitted by the first native cut.  Retaining this reader is
        // a recovery guarantee, while all new writes use the Android serializer families below.
        "user-restriction" => Ok(DevicePolicyPropertyValue::Boolean(
            node.boolean("value").unwrap_or(false),
        )),
        "application-restrictions" | "bundle" => Ok(DevicePolicyPropertyValue::Bundle(
            parse_bundle(node.child("bundle").ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "policy bundle lacks bundle")
            })?)?,
        )),
        "boolean" => Ok(DevicePolicyPropertyValue::Boolean(
            node.boolean("value").unwrap_or(false),
        )),
        "integer" => Ok(DevicePolicyPropertyValue::Integer(
            node.integer("value").unwrap_or(0),
        )),
        "long" => Ok(DevicePolicyPropertyValue::Long(
            node.attributes
                .get("value")
                .and_then(AttributeValue::as_i64)
                .unwrap_or(0),
        )),
        "string" => Ok(DevicePolicyPropertyValue::String(node.string("value"))),
        "strings" => Ok(DevicePolicyPropertyValue::Strings(
            if node.boolean("null").unwrap_or(false) {
                None
            } else {
                Some(
                    node.children_named("item")
                        .filter_map(|item| item.string("value"))
                        .collect(),
                )
            },
        )),
        "component" => Ok(DevicePolicyPropertyValue::Component(ComponentName::new(
            required_attribute(node, "package-name")?,
            required_attribute(node, "class-name")?,
        ))),
        "bundles" => Ok(DevicePolicyPropertyValue::Bundles(
            node.children_named("entry")
                .filter_map(|entry| entry.child("bundle"))
                .map(parse_bundle)
                .collect::<io::Result<Vec<_>>>()?,
        )),
        value => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unknown policy value kind {value}"),
        )),
    }
}

fn parse_bundle(node: &Node) -> io::Result<DevicePolicyBundle> {
    let mut bundle = BTreeMap::new();
    for entry in node.children_named("entry") {
        let key = required_attribute(entry, "key")?.to_owned();
        if bundle.contains_key(&key) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate bundle key {key:?}"),
            ));
        }
        let value = match required_attribute(entry, "type")?.as_str() {
            BUNDLE_BOOLEAN => DevicePolicyValue::Boolean(entry.boolean("value").unwrap_or(false)),
            BUNDLE_INTEGER => DevicePolicyValue::Integer(entry.integer("value").unwrap_or(0)),
            BUNDLE_STRING => DevicePolicyValue::String(entry.string("value")),
            BUNDLE_STRING_ARRAY => {
                let values = if entry.boolean("null").unwrap_or(false) {
                    None
                } else {
                    Some(
                        entry
                            .children_named("value")
                            .map(|value| value.string("string"))
                            .collect(),
                    )
                };
                DevicePolicyValue::StringArray(values)
            }
            BUNDLE_BUNDLE => DevicePolicyValue::Bundle(parse_bundle(
                entry.child("bundle").ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "bundle entry lacks child bundle",
                    )
                })?,
            )?),
            BUNDLE_BUNDLE_ARRAY => DevicePolicyValue::BundleArray(
                entry
                    .children_named("value")
                    .map(|value| {
                        parse_bundle(value.child("bundle").ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "bundle-array entry lacks child bundle",
                            )
                        })?)
                    })
                    .collect::<io::Result<Vec<_>>>()?,
            ),
            value => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unknown bundle value type {value}"),
                ))
            }
        };
        bundle.insert(key, value);
    }
    Ok(bundle)
}

/// `DevicePolicyManagerService.saveTransferOwnershipBundleLocked` writes this independent
/// AtomicFile.  The wrapper is part of the AOSP on-disk contract; `PersistableBundle.saveToXml`
/// contributes only its direct map entries below it.
fn serialize_transfer_bundle(bundle: &DevicePolicyPersistableBundle) -> io::Result<Vec<u8>> {
    let mut writer = writer()?;
    writer.start_tag("transfer-ownership-bundle")?;
    write_persistable_bundle(&mut writer, bundle)?;
    writer.end_tag("transfer-ownership-bundle")?;
    completed(writer)
}

fn parse_transfer_bundle(bytes: &[u8]) -> io::Result<DevicePolicyPersistableBundle> {
    let root = parse_tree(bytes)?;
    if root.name != "transfer-ownership-bundle" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "transfer ownership parameters have an unexpected root",
        ));
    }
    parse_persistable_bundle(&root)
}

fn serialize_transfer(transfer: &TransferMetadata) -> io::Result<Vec<u8>> {
    let mut writer = writer()?;
    writer.start_tag("owner-transfer-metadata")?;
    simple_text_tag(&mut writer, "user-id", &transfer.user_id.to_string())?;
    simple_text_tag(
        &mut writer,
        "source-component",
        &transfer.source.flatten_to_string(),
    )?;
    simple_text_tag(
        &mut writer,
        "target-component",
        &transfer.target.flatten_to_string(),
    )?;
    simple_text_tag(
        &mut writer,
        "admin-type",
        if transfer.device_owner {
            "device-owner"
        } else {
            "profile-owner"
        },
    )?;
    writer.end_tag("owner-transfer-metadata")?;
    completed(writer)
}

fn simple_text_tag<W: Write>(writer: &mut AbxWriter<W>, tag: &str, text: &str) -> io::Result<()> {
    writer.start_tag(tag)?;
    writer.text(text)?;
    writer.end_tag(tag)
}

fn parse_transfer(bytes: &[u8]) -> io::Result<TransferMetadata> {
    let root = parse_tree(bytes)?;
    let field = |name: &str| -> io::Result<&str> {
        root.child(name)
            .map(|node| node.text.trim())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, format!("transfer lacks {name}"))
            })
    };
    let user_id = field("user-id")?.parse().map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid transfer user-id: {error}"),
        )
    })?;
    let source = ComponentName::unflatten(field("source-component")?).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid transfer source component",
        )
    })?;
    let target = ComponentName::unflatten(field("target-component")?).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid transfer target component",
        )
    })?;
    let device_owner = match field("admin-type")? {
        "device-owner" => true,
        "profile-owner" => false,
        value => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid transfer admin type {value}"),
            ))
        }
    };
    Ok(TransferMetadata {
        user_id,
        source,
        target,
        device_owner,
    })
}

fn parse_component_attribute(node: &Node, attribute: &str) -> io::Result<ComponentName> {
    ComponentName::unflatten(&required_attribute(node, attribute)?).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid component attribute {attribute}"),
        )
    })
}

fn required_attribute(node: &Node, attribute: &str) -> io::Result<String> {
    node.string(attribute).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} lacks {attribute}", node.name),
        )
    })
}
