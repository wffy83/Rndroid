// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `UserManagerService` persistence and crash recovery.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::types::*;
use android_binary_xml::{AttributeValue, Event as AbxEvent, Reader as AbxReader, Writer};
use crate::native_pm_resilient_file::{DiscardedCandidate, ReadSource, ResilientFileSet};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use xml::reader::{EventReader, XmlEvent};

// `UserManagerService` gives the directory world-read/traverse access, while each
// `ResilientAtomicFile` is only world-traversable.  These modes are deliberately distinct.
const USERS_DIRECTORY_MODE: u32 = 0o775;
const USER_FILE_MODE: u32 = 0o771;
const ABX_MAGIC: &[u8; 4] = b"ABX\0";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadDiagnostic {
    Restored {
        file: String,
        source: ReadSource,
    },
    Discarded {
        file: String,
        source: ReadSource,
        error: String,
    },
    MissingUserFile(i32),
    FallbackToSingleUser,
    NonFatalWrite(String),
}

#[derive(Clone, Debug)]
pub(crate) struct PersistedUsers {
    pub(crate) users: BTreeMap<i32, UserRecord>,
    pub(crate) next_serial_number: i32,
    pub(crate) user_version: i32,
    pub(crate) user_type_version: i32,
    pub(crate) guest_restrictions: RestrictionSet,
}

/// The fields written by writeUserListLP; excludes every per-user record and XML body.
pub struct UserListSnapshot {
    user_ids: Vec<i32>,
    next_serial_number: i32,
    user_version: i32,
    user_type_version: i32,
    guest_restrictions: RestrictionSet,
}
impl UserListSnapshot {
    pub(crate) fn new(state: &PersistedUsers) -> Self {
        Self { user_ids: state.users.keys().copied().collect(),
            next_serial_number: state.next_serial_number, user_version: state.user_version,
            user_type_version: state.user_type_version,
            guest_restrictions: state.guest_restrictions.clone() }
    }
}

#[derive(Debug)]
pub enum UserStoreError {
    Storage(String),
    ProductConfig(super::product_config::UserProductConfigLoadError),
}

impl fmt::Display for UserStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(message) => formatter.write_str(message),
            Self::ProductConfig(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for UserStoreError {}

impl From<io::Error> for UserStoreError {
    fn from(error: io::Error) -> Self {
        Self::Storage(error.to_string())
    }
}

/// Exact `/data/system/users` owner path and `ResilientAtomicFile` triples.
#[derive(Clone, Debug)]
pub struct UserStore {
    users_dir: PathBuf,
}

impl UserStore {
    pub fn under_data_directory(data_directory: impl AsRef<Path>) -> Self {
        Self {
            users_dir: data_directory.as_ref().join("system").join("users"),
        }
    }

    pub fn users_directory(&self) -> &Path {
        &self.users_dir
    }

    pub(crate) fn load_or_initialize(
        &self,
        config: &UserProductConfig,
    ) -> Result<(PersistedUsers, Vec<LoadDiagnostic>), UserStoreError> {
        self.prepare_directories()?;
        let mut diagnostics = Vec::new();
        let list_files = self.user_list_files();
        let list_outcome = list_files
            .read_with(|mut file| {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                parse_user_list(&bytes)
            })
            .map_err(|error| UserStoreError::Storage(error.to_string()))?;
        append_read_diagnostics("userlist.xml", &list_outcome.discarded, &mut diagnostics);

        let Some(list) = list_outcome.value else {
            let fallback = fallback_state(config)?;
            diagnostics.push(LoadDiagnostic::FallbackToSingleUser);
            self.write_user(&fallback.users[&USER_SYSTEM])
                .map_err(UserStoreError::from)?;
            self.write_user_list(&fallback)
                .map_err(UserStoreError::from)?;
            return Ok((fallback, diagnostics));
        };
        if let Some(source) = list_outcome.source {
            if source != ReadSource::Main {
                diagnostics.push(LoadDiagnostic::Restored {
                    file: "userlist.xml".into(),
                    source,
                });
            }
        }

        let mut users = BTreeMap::new();
        let mut next_serial_number = list.next_serial_number;
        for id in list.user_ids {
            let files = self.user_files(id);
            let outcome = files
                .read_with(|mut file| {
                    let mut bytes = Vec::new();
                    file.read_to_end(&mut bytes)?;
                    parse_user(id, &bytes, config)
                })
                .map_err(|error| UserStoreError::Storage(error.to_string()))?;
            append_read_diagnostics(&format!("{id}.xml"), &outcome.discarded, &mut diagnostics);
            match outcome.value {
                Some(record) => {
                    if let Some(source) = outcome.source {
                        if source != ReadSource::Main {
                            diagnostics.push(LoadDiagnostic::Restored {
                                file: format!("{id}.xml"),
                                source,
                            });
                        }
                    }
                    if next_serial_number < 0 || next_serial_number <= record.id {
                        next_serial_number = record.id + 1;
                    }
                    users.insert(id, record);
                }
                None => diagnostics.push(LoadDiagnostic::MissingUserFile(id)),
            }
        }

        if users.is_empty() {
            let fallback = fallback_state(config)?;
            diagnostics.push(LoadDiagnostic::FallbackToSingleUser);
            self.write_user(&fallback.users[&USER_SYSTEM])
                .map_err(UserStoreError::from)?;
            self.write_user_list(&fallback)
                .map_err(UserStoreError::from)?;
            return Ok((fallback, diagnostics));
        }

        Ok((
            PersistedUsers {
                users,
                next_serial_number,
                user_version: list.user_version,
                user_type_version: list.user_type_version,
                guest_restrictions: list.guest_restrictions,
            },
            diagnostics,
        ))
    }

    pub(crate) fn write_user(&self, user: &UserRecord) -> io::Result<Vec<LoadDiagnostic>> {
        let outcome = self
            .user_files(user.id)
            .write_with(USER_FILE_MODE, |file| {
                let bytes = serialize_user(user)?;
                file.write_all(&bytes)
            })?;
        Ok(write_diagnostics(format!("{}.xml", user.id), outcome))
    }

    pub(crate) fn write_user_list(
        &self,
        state: &PersistedUsers,
    ) -> io::Result<Vec<LoadDiagnostic>> {
        let outcome = self.user_list_files().write_with(USER_FILE_MODE, |file| {
            let bytes = serialize_user_list(state)?;
            file.write_all(&bytes)
        })?;
        Ok(write_diagnostics("userlist.xml".into(), outcome))
    }

    /// The Package monitor stays with the caller; the User registry is sampled only after
    /// ResilientAtomicFile.startWrite, and is released before serialization/file completion.
    pub fn write_user_list_snapshot(&self, snapshot: impl FnOnce() -> UserListSnapshot)
        -> Vec<LoadDiagnostic> {
        let result = self.user_list_files().write_with(USER_FILE_MODE, |file| {
            let bytes = serialize_user_list_snapshot(&snapshot())?;
            file.write_all(&bytes)
        });
        match result {
            Ok(outcome) => write_diagnostics("userlist.xml".into(), outcome),
            Err(error) => vec![LoadDiagnostic::NonFatalWrite(error.to_string())],
        }
    }

    pub fn delete_user_files(&self, user_id: i32) -> Vec<LoadDiagnostic> {
        self.user_files(user_id)
            .delete_all()
            .into_iter()
            .map(|error| LoadDiagnostic::NonFatalWrite(error.to_string()))
            .collect()
    }

    /// Mirrors the ignored-result `Environment.getUserSystemDirectory(userId).mkdirs()` in the
    /// fresh-user path.  The directory is User-owned (application restrictions and the user icon
    /// live below it), and is created before the partial record is published.  Java continues
    /// when `mkdirs()` fails, so the failure is retained as a non-fatal owner diagnostic.
    pub(crate) fn prepare_user_system_directory(&self, user_id: i32) -> Vec<LoadDiagnostic> {
        fs::create_dir_all(self.users_dir.join(user_id.to_string()))
            .err()
            .map(|error| {
                LoadDiagnostic::NonFatalWrite(format!(
                    "cannot create system/users/{user_id}: {error}"
                ))
            })
            .into_iter()
            .collect()
    }

    fn prepare_directories(&self) -> io::Result<()> {
        fs::create_dir_all(self.users_dir.join(USER_SYSTEM.to_string()))?;
        fs::set_permissions(
            &self.users_dir,
            fs::Permissions::from_mode(USERS_DIRECTORY_MODE),
        )
    }

    fn user_list_files(&self) -> ResilientFileSet {
        let main = self.users_dir.join("userlist.xml");
        ResilientFileSet::new(
            main,
            self.users_dir.join("userlist.xml.backup"),
            self.users_dir.join("userlist.xml.reservecopy"),
        )
    }

    fn user_files(&self, user_id: i32) -> ResilientFileSet {
        let file_name = format!("{user_id}.xml");
        ResilientFileSet::new(
            self.users_dir.join(&file_name),
            self.users_dir.join(format!("{file_name}.backup")),
            self.users_dir.join(format!("{file_name}.reservecopy")),
        )
    }
}

fn append_read_diagnostics(
    file: &str,
    discarded: &[DiscardedCandidate],
    output: &mut Vec<LoadDiagnostic>,
) {
    output.extend(discarded.iter().map(|candidate| LoadDiagnostic::Discarded {
        file: file.into(),
        source: candidate.source,
        error: candidate.error.clone(),
    }));
}

fn write_diagnostics<T>(
    file: String,
    outcome: crate::native_pm_resilient_file::WriteOutcome<T>,
) -> Vec<LoadDiagnostic> {
    outcome
        .reserve_copy_error
        .into_iter()
        .chain(outcome.integrity_error)
        .map(|error| LoadDiagnostic::NonFatalWrite(format!("{file}: {error}")))
        .collect()
}

fn fallback_state(config: &UserProductConfig) -> Result<PersistedUsers, UserStoreError> {
    let system_type = if config.headless_system_user_mode {
        USER_TYPE_SYSTEM_HEADLESS
    } else {
        USER_TYPE_FULL_SYSTEM
    };
    let details = &config.user_types[system_type];
    let system = UserRecord {
        id: USER_SYSTEM,
        serial_number: USER_SYSTEM,
        name: None,
        icon_path: None,
        flags: details.default_flags() | FLAG_INITIALIZED,
        user_type: system_type.into(),
        creation_time_millis: 0,
        last_logged_in_time_millis: 0,
        last_logged_in_fingerprint: None,
        last_entered_foreground_time_millis: 0,
        start_realtime_millis: 0,
        unlock_realtime_millis: 0,
        profile_group_id: USER_NULL,
        profile_badge: 0,
        restricted_profile_parent_id: USER_NULL,
        partial: false,
        pre_created: false,
        converted_from_pre_created: false,
        guest_to_remove: false,
        account: None,
        seed_account_name: None,
        seed_account_type: None,
        seed_account_options: None,
        persist_seed_data: false,
        user_properties: BTreeMap::new(),
        last_quiet_mode_request_millis: 0,
        ignore_prepare_storage_errors: false,
        base_restrictions: config.default_first_user_restrictions.clone(),
        device_policy_local_restrictions: RestrictionSet::new(),
        device_policy_global_restrictions: RestrictionSet::new(),
        device_policy_local_restrictions_present: false,
        device_policy_global_restrictions_present: false,
    };
    Ok(PersistedUsers {
        users: BTreeMap::from([(USER_SYSTEM, system)]),
        next_serial_number: MIN_SECONDARY_USER_ID,
        user_version: USER_VERSION,
        user_type_version: config.current_user_type_version()
            .map_err(UserStoreError::ProductConfig)?,
        guest_restrictions: restrictions(&[
            "no_sms",
            "no_install_unknown_sources",
            "no_config_wifi",
            "no_config_credentials",
            "no_outgoing_calls",
        ]),
    })
}

#[derive(Debug)]
struct UserListDocument {
    next_serial_number: i32,
    user_version: i32,
    user_type_version: i32,
    guest_restrictions: RestrictionSet,
    user_ids: Vec<i32>,
}

fn parse_user_list(bytes: &[u8]) -> io::Result<UserListDocument> {
    let root = parse_document(bytes)?;
    if root.name != "users" {
        return Err(invalid_data(format!(
            "expected users root, found {:?}",
            root.name
        )));
    }
    let mut guest_restrictions = RestrictionSet::new();
    let mut user_ids = Vec::new();
    for child in element_children(&root) {
        match child.name.as_str() {
            "guestRestrictions" => {
                if let Some(restrictions) =
                    element_children(child).find(|node| node.name == "restrictions")
                {
                    guest_restrictions = parse_restrictions(restrictions);
                }
            }
            "user" => {
                let id = required_i32(child, "id")?;
                if user_ids.contains(&id) {
                    return Err(invalid_data(format!("duplicate user id {id}")));
                }
                user_ids.push(id);
            }
            _ => {}
        }
    }
    Ok(UserListDocument {
        next_serial_number: attribute_i32(&root, "nextSerialNumber").unwrap_or(-1),
        user_version: attribute_i32(&root, "version").unwrap_or(0),
        user_type_version: attribute_i32(&root, "userTypeConfigVersion").unwrap_or(0),
        guest_restrictions,
        user_ids,
    })
}

fn parse_user(
    expected_id: i32,
    bytes: &[u8],
    config: &UserProductConfig,
) -> io::Result<UserRecord> {
    let root = parse_document(bytes)?;
    if root.name != "user" {
        return Err(invalid_data(format!(
            "expected user root, found {:?}",
            root.name
        )));
    }
    let id = required_i32(&root, "id")?;
    if id != expected_id {
        return Err(invalid_data(format!(
            "stored user id {id} does not match file id {expected_id}"
        )));
    }
    let flags = attribute_i32(&root, "flags").unwrap_or(0) as u32;
    let user_type = attribute_string(&root, "type")
        .or_else(|| legacy_user_type(flags).map(str::to_owned))
        .ok_or_else(|| invalid_data(format!("cannot infer user type from flags {flags:#x}")))?;

    let mut record = UserRecord {
        id,
        serial_number: attribute_i32(&root, "serialNumber").unwrap_or(id),
        name: None,
        icon_path: attribute_string(&root, "icon"),
        flags,
        user_type,
        creation_time_millis: attribute_i64(&root, "created").unwrap_or(0),
        last_logged_in_time_millis: attribute_i64(&root, "lastLoggedIn").unwrap_or(0),
        last_logged_in_fingerprint: attribute_string(&root, "lastLoggedInFingerprint"),
        last_entered_foreground_time_millis: attribute_i64(&root, "lastEnteredForeground")
            .unwrap_or(0),
        start_realtime_millis: 0,
        unlock_realtime_millis: 0,
        profile_group_id: attribute_i32(&root, "profileGroupId").unwrap_or(USER_NULL),
        profile_badge: attribute_i32(&root, "profileBadge").unwrap_or(0),
        restricted_profile_parent_id: attribute_i32(&root, "restrictedProfileParentId")
            .unwrap_or(USER_NULL),
        partial: attribute_bool(&root, "partial").unwrap_or(false),
        pre_created: attribute_bool(&root, "preCreated").unwrap_or(false),
        converted_from_pre_created: attribute_bool(&root, "convertedFromPreCreated")
            .unwrap_or(false),
        guest_to_remove: attribute_bool(&root, "guestToRemove").unwrap_or(false),
        account: None,
        seed_account_name: attribute_string(&root, "seedAccountName"),
        seed_account_type: attribute_string(&root, "seedAccountType"),
        seed_account_options: None,
        persist_seed_data: false,
        user_properties: BTreeMap::new(),
        last_quiet_mode_request_millis: 0,
        // AOSP defaults this true for legacy users and then only honors it on devices launched
        // before T; Registry applies that device-initial-SDK gate.
        ignore_prepare_storage_errors: true,
        base_restrictions: RestrictionSet::new(),
        device_policy_local_restrictions: RestrictionSet::new(),
        device_policy_global_restrictions: RestrictionSet::new(),
        device_policy_local_restrictions_present: false,
        device_policy_global_restrictions_present: false,
    };
    record.persist_seed_data =
        record.seed_account_name.is_some() || record.seed_account_type.is_some();

    let mut legacy_policy_restrictions = None;
    for child in element_children(&root) {
        match child.name.as_str() {
            "name" => record.name = node_text(child),
            "restrictions" => record.base_restrictions = parse_restrictions(child),
            "device_policy_restrictions" => {
                // API-34's legacy reader overwrites this variable if the tag is repeated.
                legacy_policy_restrictions = Some(parse_restrictions(child));
            }
            "device_policy_local_restrictions" => {
                record.device_policy_local_restrictions = parse_restrictions(child);
                record.device_policy_local_restrictions_present = true;
            }
            "device_policy_global_restrictions" => {
                record.device_policy_global_restrictions = parse_restrictions(child);
                record.device_policy_global_restrictions_present = true;
            }
            "account" => record.account = node_text(child),
            "seedAccountOptions" => {
                record.seed_account_options = Some(child.clone());
                record.persist_seed_data = true;
            }
            "userProperties" => {
                // API 34 rejects this user file when its persisted type is absent from the
                // product's UserTypeFactory map; it cannot construct the properties' defaults.
                if !config.user_types.contains_key(&record.user_type) {
                    return Err(invalid_data(format!(
                        "user has properties but unknown type {}",
                        record.user_type
                    )));
                }
                record.user_properties = child.attributes.clone();
            }
            "lastRequestQuietModeEnabledCall" => {
                record.last_quiet_mode_request_millis = node_text(child)
                    .as_deref()
                    .unwrap_or("0")
                    .parse()
                    .map_err(|_| invalid_data("invalid last quiet-mode request timestamp"))?;
            }
            "ignorePrepareStorageErrors" => {
                // `Boolean.parseBoolean` accepts any case for "true" and maps every other text
                // to false.  An empty tag leaves the legacy default untouched because Java sees
                // END_TAG instead of TEXT on the single `parser.next()` call.
                if let Some(value) = node_text(child) {
                    record.ignore_prepare_storage_errors = value.eq_ignore_ascii_case("true");
                }
            }
            // XmlUtils.nextElementWithin() skips tags unknown to API 34.  They are not retained
            // or emitted by the Java owner on its next write.
            _ => {}
        }
    }
    if !record.device_policy_local_restrictions_present {
        if let Some(legacy) = legacy_policy_restrictions {
            record.device_policy_local_restrictions = legacy;
        }
    }
    Ok(record)
}

fn serialize_user_list(state: &PersistedUsers) -> io::Result<Vec<u8>> {
    serialize_user_list_snapshot(&UserListSnapshot::new(state))
}

fn serialize_user_list_snapshot(state: &UserListSnapshot) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    writer.start_tag("users")?;
    writer.attribute_int("nextSerialNumber", state.next_serial_number)?;
    writer.attribute_int("version", state.user_version)?;
    writer.attribute_int("userTypeConfigVersion", state.user_type_version)?;
    writer.start_tag("guestRestrictions")?;
    write_restrictions(&mut writer, "restrictions", &state.guest_restrictions)?;
    writer.end_tag("guestRestrictions")?;
    for user_id in &state.user_ids {
        writer.start_tag("user")?;
        writer.attribute_int("id", *user_id)?;
        writer.end_tag("user")?;
    }
    writer.end_tag("users")?;
    writer.end_document()?;
    drop(writer);
    Ok(output)
}

fn serialize_user(user: &UserRecord) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    writer.start_tag("user")?;
    writer.attribute_int("id", user.id)?;
    writer.attribute_int("serialNumber", user.serial_number)?;
    writer.attribute_int("flags", user.flags as i32)?;
    writer.attribute_string("type", &user.user_type)?;
    writer.attribute_long("created", user.creation_time_millis)?;
    writer.attribute_long("lastLoggedIn", user.last_logged_in_time_millis)?;
    if let Some(value) = &user.last_logged_in_fingerprint {
        writer.attribute_string("lastLoggedInFingerprint", value)?;
    }
    writer.attribute_long(
        "lastEnteredForeground",
        user.last_entered_foreground_time_millis,
    )?;
    if let Some(value) = &user.icon_path {
        writer.attribute_string("icon", value)?;
    }
    if user.partial {
        writer.attribute_boolean("partial", true)?;
    }
    if user.pre_created {
        writer.attribute_boolean("preCreated", true)?;
    }
    if user.converted_from_pre_created {
        writer.attribute_boolean("convertedFromPreCreated", true)?;
    }
    if user.guest_to_remove {
        writer.attribute_boolean("guestToRemove", true)?;
    }
    if user.profile_group_id != USER_NULL {
        writer.attribute_int("profileGroupId", user.profile_group_id)?;
    }
    writer.attribute_int("profileBadge", user.profile_badge)?;
    if user.restricted_profile_parent_id != USER_NULL {
        writer.attribute_int(
            "restrictedProfileParentId",
            user.restricted_profile_parent_id,
        )?;
    }
    if user.persist_seed_data {
        if let Some(value) = &user.seed_account_name {
            writer.attribute_string("seedAccountName", value)?;
        }
        if let Some(value) = &user.seed_account_type {
            writer.attribute_string("seedAccountType", value)?;
        }
    }
    if let Some(value) = &user.name {
        write_text_tag(&mut writer, "name", value)?;
    }
    write_restrictions(&mut writer, "restrictions", &user.base_restrictions)?;

    // Mechanical API-34 behavior: both global and local sets use the legacy tag name here.
    if !user.device_policy_global_restrictions.is_empty() {
        write_restrictions(
            &mut writer,
            "device_policy_restrictions",
            &user.device_policy_global_restrictions,
        )?;
    }
    if !user.device_policy_local_restrictions.is_empty() {
        write_restrictions(
            &mut writer,
            "device_policy_restrictions",
            &user.device_policy_local_restrictions,
        )?;
    }
    if let Some(value) = &user.account {
        write_text_tag(&mut writer, "account", value)?;
    }
    if user.persist_seed_data {
        if let Some(options) = &user.seed_account_options {
            write_node(&mut writer, options)?;
        }
    }
    writer.start_tag("userProperties")?;
    for (name, value) in &user.user_properties {
        writer.attribute_value(name, value)?;
    }
    writer.end_tag("userProperties")?;
    if user.last_quiet_mode_request_millis != 0 {
        write_text_tag(
            &mut writer,
            "lastRequestQuietModeEnabledCall",
            &user.last_quiet_mode_request_millis.to_string(),
        )?;
    }
    write_text_tag(
        &mut writer,
        "ignorePrepareStorageErrors",
        if user.ignore_prepare_storage_errors {
            "true"
        } else {
            "false"
        },
    )?;
    writer.end_tag("user")?;
    writer.end_document()?;
    drop(writer);
    Ok(output)
}

fn write_restrictions<W: Write>(
    writer: &mut Writer<W>,
    tag: &str,
    restrictions: &RestrictionSet,
) -> io::Result<()> {
    writer.start_tag(tag)?;
    for restriction in restrictions {
        if restriction != "no_record_audio" && is_valid_restriction(restriction) {
            writer.attribute_boolean(restriction, true)?;
        }
    }
    writer.end_tag(tag)
}

fn write_text_tag<W: Write>(writer: &mut Writer<W>, tag: &str, value: &str) -> io::Result<()> {
    writer.start_tag(tag)?;
    writer.text(value)?;
    writer.end_tag(tag)
}

pub(crate) fn write_node<W: Write>(writer: &mut Writer<W>, node: &PersistedNode) -> io::Result<()> {
    writer.start_tag(&node.name)?;
    for (name, value) in &node.attributes {
        writer.attribute_value(name, value)?;
    }
    for child in &node.children {
        match child {
            PersistedContent::Element(child) => write_node(writer, child)?,
            PersistedContent::Text(value) => writer.text(value)?,
        }
    }
    writer.end_tag(&node.name)
}

pub(crate) fn parse_document(bytes: &[u8]) -> io::Result<PersistedNode> {
    if bytes.starts_with(ABX_MAGIC) {
        parse_abx_document(bytes)
    } else {
        parse_text_document(bytes)
    }
}

fn parse_abx_document(bytes: &[u8]) -> io::Result<PersistedNode> {
    let mut reader = AbxReader::new(Cursor::new(bytes))?;
    let mut stack = Vec::<PersistedNode>::new();
    let mut root = None;
    loop {
        match reader.next_event()? {
            AbxEvent::Start(element) => stack.push(PersistedNode {
                name: element.name,
                attributes: element.attributes,
                children: Vec::new(),
            }),
            AbxEvent::Text(value) => {
                let parent = stack
                    .last_mut()
                    .ok_or_else(|| invalid_data("ABX text outside root"))?;
                parent.children.push(PersistedContent::Text(value));
            }
            AbxEvent::End { name, .. } => {
                let node = stack
                    .pop()
                    .ok_or_else(|| invalid_data("ABX end outside root"))?;
                if node.name != name {
                    return Err(invalid_data("ABX end tag mismatch"));
                }
                attach_node(&mut stack, &mut root, node)?;
            }
            AbxEvent::EndDocument => break,
        }
    }
    if !stack.is_empty() {
        return Err(invalid_data("ABX document ended inside tag"));
    }
    root.ok_or_else(|| invalid_data("ABX document has no root"))
}

fn parse_text_document(bytes: &[u8]) -> io::Result<PersistedNode> {
    let mut stack = Vec::<PersistedNode>::new();
    let mut root = None;
    for event in EventReader::new(Cursor::new(bytes)) {
        match event.map_err(|error| invalid_data(error.to_string()))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let mut parsed_attributes = BTreeMap::new();
                for attribute in attributes {
                    if parsed_attributes
                        .insert(
                            attribute.name.local_name.clone(),
                            AttributeValue::String(attribute.value),
                        )
                        .is_some()
                    {
                        return Err(invalid_data(format!(
                            "duplicate XML attribute {:?}",
                            attribute.name.local_name
                        )));
                    }
                }
                stack.push(PersistedNode {
                    name: name.local_name,
                    attributes: parsed_attributes,
                    children: Vec::new(),
                });
            }
            XmlEvent::Characters(value) | XmlEvent::CData(value) => {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(PersistedContent::Text(value));
                }
            }
            XmlEvent::EndElement { name } => {
                let node = stack
                    .pop()
                    .ok_or_else(|| invalid_data("XML end outside root"))?;
                if node.name != name.local_name {
                    return Err(invalid_data("XML end tag mismatch"));
                }
                attach_node(&mut stack, &mut root, node)?;
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(invalid_data("XML document ended inside tag"));
    }
    root.ok_or_else(|| invalid_data("XML document has no root"))
}

fn attach_node(
    stack: &mut [PersistedNode],
    root: &mut Option<PersistedNode>,
    node: PersistedNode,
) -> io::Result<()> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(PersistedContent::Element(node));
    } else if root.replace(node).is_some() {
        return Err(invalid_data("multiple document roots"));
    }
    Ok(())
}

fn element_children(node: &PersistedNode) -> impl Iterator<Item = &PersistedNode> {
    node.children.iter().filter_map(|child| match child {
        PersistedContent::Element(node) => Some(node),
        PersistedContent::Text(_) => None,
    })
}

fn node_text(node: &PersistedNode) -> Option<String> {
    let value = node
        .children
        .iter()
        .filter_map(|child| match child {
            PersistedContent::Text(value) => Some(value.as_str()),
            PersistedContent::Element(_) => None,
        })
        .collect::<String>();
    (!value.is_empty()).then_some(value)
}

fn attribute_string(node: &PersistedNode, name: &str) -> Option<String> {
    node.attributes.get(name)?.as_string()
}

fn attribute_i32(node: &PersistedNode, name: &str) -> Option<i32> {
    node.attributes.get(name)?.as_i32()
}

fn attribute_i64(node: &PersistedNode, name: &str) -> Option<i64> {
    node.attributes.get(name)?.as_i64()
}

fn attribute_bool(node: &PersistedNode, name: &str) -> Option<bool> {
    node.attributes.get(name)?.as_bool()
}

fn required_i32(node: &PersistedNode, name: &str) -> io::Result<i32> {
    attribute_i32(node, name)
        .ok_or_else(|| invalid_data(format!("missing or invalid {name} on {}", node.name)))
}

fn parse_restrictions(node: &PersistedNode) -> RestrictionSet {
    USER_RESTRICTIONS
        .iter()
        .filter(|restriction| {
            node.attributes
                .get(**restriction)
                .and_then(AttributeValue::as_bool)
                .unwrap_or(false)
        })
        .map(|restriction| (*restriction).to_owned())
        .collect()
}

fn legacy_user_type(flags: u32) -> Option<&'static str> {
    if flags & FLAG_SYSTEM != 0 {
        return Some(if flags & FLAG_FULL != 0 {
            USER_TYPE_FULL_SYSTEM
        } else {
            USER_TYPE_SYSTEM_HEADLESS
        });
    }
    match flags & (FLAG_GUEST | FLAG_RESTRICTED | FLAG_MANAGED_PROFILE | FLAG_DEMO) {
        0 => Some(USER_TYPE_FULL_SECONDARY),
        FLAG_GUEST => Some(USER_TYPE_FULL_GUEST),
        FLAG_RESTRICTED => Some(USER_TYPE_FULL_RESTRICTED),
        FLAG_MANAGED_PROFILE => Some(USER_TYPE_PROFILE_MANAGED),
        FLAG_DEMO => Some(USER_TYPE_FULL_DEMO),
        _ => None,
    }
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_data_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("native-user-{name}-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn first_boot_writes_api34_abx_user_zero_and_reserve_copies() {
        let data = temp_data_directory("first-boot");
        let store = UserStore::under_data_directory(&data);
        let (state, diagnostics) = store
            .load_or_initialize(&UserProductConfig::aosp_cf_phone_userdebug())
            .unwrap();

        assert_eq!(state.users.len(), 1);
        assert_eq!(state.users[&0].flags, 0x4c13);
        assert_eq!(state.next_serial_number, 10);
        assert!(diagnostics.contains(&LoadDiagnostic::FallbackToSingleUser));
        let users = store.users_directory();
        assert!(fs::read(users.join("userlist.xml"))
            .unwrap()
            .starts_with(ABX_MAGIC));
        assert!(users.join("userlist.xml.reservecopy").exists());
        assert!(users.join("0.xml.reservecopy").exists());

        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn baseline_shaped_abx_round_trips_typed_user_fields() {
        let config = UserProductConfig::aosp_cf_phone_userdebug();
        let state = fallback_state(&config).unwrap();
        let mut user = state.users[&0].clone();
        user.last_logged_in_time_millis = 1_725_000_123_456;
        user.last_logged_in_fingerprint = Some("fingerprint".into());
        user.last_entered_foreground_time_millis = 1_725_000_120_000;
        let bytes = serialize_user(&user).unwrap();
        let decoded = parse_user(0, &bytes, &config).unwrap();
        assert_eq!(decoded, user);
    }

    #[test]
    fn legacy_text_xml_is_read_and_next_serial_is_repaired_from_user_id() {
        let list = br#"<?xml version='1.0'?><users nextSerialNumber='-1' version='8'>
            <guestRestrictions><restrictions no_sms='true'/></guestRestrictions>
            <user id='12'/></users>"#;
        let user = br#"<?xml version='1.0'?><user id='12' serialNumber='15' flags='1024'
            created='123'><name>Legacy</name><restrictions no_sms='true'/>
            <ignorePrepareStorageErrors>true</ignorePrepareStorageErrors></user>"#;
        let list = parse_user_list(list).unwrap();
        let user = parse_user(12, user, &UserProductConfig::aosp_cf_phone_userdebug()).unwrap();
        assert_eq!(list.user_ids, vec![12]);
        assert_eq!(user.user_type, USER_TYPE_FULL_SECONDARY);
        assert_eq!(user.name.as_deref(), Some("Legacy"));
        assert!(user.base_restrictions.contains("no_sms"));
    }

    #[test]
    fn malformed_main_recovers_reserve_in_resilient_order() {
        let data = temp_data_directory("reserve");
        let store = UserStore::under_data_directory(&data);
        let config = UserProductConfig::aosp_cf_phone_userdebug();
        let _ = store.load_or_initialize(&config).unwrap();
        fs::write(store.users_directory().join("userlist.xml"), b"broken").unwrap();

        let (state, diagnostics) = store.load_or_initialize(&config).unwrap();
        assert_eq!(state.users.len(), 1);
        assert!(diagnostics.iter().any(|diagnostic| matches!(
            diagnostic,
            LoadDiagnostic::Discarded {
                file,
                source: ReadSource::Main,
                ..
            } if file == "userlist.xml"
        )));
        assert!(diagnostics.iter().any(|diagnostic| matches!(
            diagnostic,
            LoadDiagnostic::Restored {
                file,
                source: ReadSource::ReserveCopy,
            } if file == "userlist.xml"
        )));

        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn non_persistent_record_audio_restriction_is_dropped_on_write() {
        let mut state = fallback_state(&UserProductConfig::aosp_cf_phone_userdebug()).unwrap();
        let user = state.users.get_mut(&0).unwrap();
        user.base_restrictions.insert("no_record_audio".into());
        user.base_restrictions.insert("no_camera".into());
        let decoded = parse_user(
            0,
            &serialize_user(user).unwrap(),
            &UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap();
        assert!(!decoded.base_restrictions.contains("no_record_audio"));
        assert!(decoded.base_restrictions.contains("no_camera"));
    }
}
