// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 Permission APEX Role persistence.

#[cfg(target_os = "android")]
use native_framework::native_atomic_file;

use native_atomic_file::{open_atomic_read, start_atomic_write};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
#[cfg(target_os = "android")]
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent as ReaderEvent};
use xml::writer::{EmitterConfig, XmlEvent as WriterEvent};

/// One available role and its duplicate-free `ArraySet<String>` holders.
///
/// Android's `ArraySet` stores ordinary `String` elements in signed Java-hash order. Its
/// iteration order is observable through RoleManager, the first/default holder, and `roles.xml`,
/// so this owner keeps that order rather than the order in which a caller supplied names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleRecord {
    name: String,
    holders: Vec<String>,
}

impl RoleRecord {
    pub fn new(name: impl Into<String>, holders: impl IntoIterator<Item = String>) -> Self {
        let mut unique_holders = Vec::new();
        for holder in holders {
            insert_array_set_string(&mut unique_holders, holder);
        }
        Self {
            name: name.into(),
            holders: unique_holders,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn holders(&self) -> &[String] {
        &self.holders
    }

    pub(crate) fn holders_mut(&mut self) -> &mut Vec<String> {
        &mut self.holders
    }
}

/// Complete per-user `roles.xml` document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolesState {
    version: i32,
    packages_hash: Option<String>,
    roles: Vec<RoleRecord>,
}

impl RolesState {
    pub fn new(
        version: i32,
        packages_hash: Option<String>,
        roles: impl IntoIterator<Item = RoleRecord>,
    ) -> Self {
        let mut unique_roles = Vec::new();
        for role in roles {
            put_array_map_role_record(&mut unique_roles, role);
        }
        Self {
            version,
            packages_hash,
            roles: unique_roles,
        }
    }

    pub fn parse(reader: impl Read) -> Result<Self, RolesParseError> {
        parse_document(reader)
    }

    pub fn write(&self, writer: impl Write) -> io::Result<()> {
        write_document(self, writer)
    }

    pub fn version(&self) -> i32 {
        self.version
    }

    pub fn packages_hash(&self) -> Option<&str> {
        self.packages_hash.as_deref()
    }

    pub fn roles(&self) -> &[RoleRecord] {
        &self.roles
    }
}

/// Android `String.hashCode()` over UTF-16 code units.
///
/// `ArrayMap` and `ArraySet` use this signed value to determine their `keyAt()`/`valueAt()`
/// iteration order. Keep this Role-local: it models the AOSP collection used by this owner, not a
/// new shared runtime collection.
pub(crate) fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// Adds one non-null Java `String` to the Role holder `ArraySet`.
///
/// `ArraySet.indexOf()` inserts a new equal-hash value after the full collision chain, while an
/// existing equal value is left where it is. `Vec` is only the storage representation here; its
/// sequence deliberately matches that AOSP observable ordering.
pub(crate) fn insert_array_set_string(values: &mut Vec<String>, value: String) -> bool {
    if values.iter().any(|existing| existing == &value) {
        return false;
    }
    let hash = java_string_hash(&value);
    let index = values
        .iter()
        .rposition(|existing| java_string_hash(existing) <= hash)
        .map_or(0, |index| index + 1);
    values.insert(index, value);
    true
}

/// Puts one non-null Java `String` key into Role's `ArrayMap` representation.
///
/// As `ArrayMap.put()`, replacement preserves the key slot and a new equal-hash key is appended
/// to the collision chain. The returned index is valid for the stored record after insertion or
/// replacement.
pub(crate) fn put_array_map_role_record(
    records: &mut Vec<RoleRecord>,
    record: RoleRecord,
) -> usize {
    if let Some(index) = records
        .iter()
        .position(|existing| existing.name == record.name)
    {
        records[index] = record;
        return index;
    }
    let hash = java_string_hash(&record.name);
    let index = records
        .iter()
        .rposition(|existing| java_string_hash(&existing.name) <= hash)
        .map_or(0, |index| index + 1);
    records.insert(index, record);
    index
}

/// Main and reserve-copy files owned by one Android user's Role authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolesFiles {
    main: PathBuf,
    reserve_copy: PathBuf,
}

impl RolesFiles {
    pub fn new(main: impl Into<PathBuf>, reserve_copy: impl Into<PathBuf>) -> Self {
        Self {
            main: main.into(),
            reserve_copy: reserve_copy.into(),
        }
    }

    /// Resolves `ApexEnvironment.getDeviceProtectedDataDirForUser()` below `/data/misc_de`.
    pub fn for_user(data_misc_de: impl AsRef<Path>, user_id: u32) -> Self {
        let directory = data_misc_de
            .as_ref()
            .join(user_id.to_string())
            .join("apexdata/com.android.permission");
        Self::new(
            directory.join("roles.xml"),
            directory.join("roles.xml.reservecopy"),
        )
    }

    pub fn main_path(&self) -> &Path {
        &self.main
    }

    pub fn reserve_copy_path(&self) -> &Path {
        &self.reserve_copy
    }

    /// Applies `RolesPersistenceImpl.readForUser()`'s asymmetric recovery rule.
    ///
    /// A missing main file is an absent authority even if a reserve copy happens to remain. Any
    /// other main open or parse failure attempts the reserve copy through its own `AtomicFile`.
    pub fn read(&self) -> Result<Option<RolesRead>, RolesReadError> {
        let mut main = match open_atomic_read(&self.main) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return self
                    .read_reserve(format!("failed to open main roles.xml: {error}"))
                    .map(Some)
            }
        };
        let mut bytes = Vec::new();
        let main_result = main
            .read_to_end(&mut bytes)
            .map_err(|error| RolesParseError(error.to_string()))
            .and_then(|_| RolesState::parse(bytes.as_slice()));
        match main_result {
            Ok(state) => Ok(Some(RolesRead {
                state,
                source: RolesReadSource::Main,
                main_error: None,
            })),
            Err(error) => self.read_reserve(error.to_string()).map(Some),
        }
    }

    fn read_reserve(&self, main_error: String) -> Result<RolesRead, RolesReadError> {
        let reserve =
            open_atomic_read(&self.reserve_copy).map_err(|reserve_error| RolesReadError {
                main_error: main_error.clone(),
                reserve_error: format!("failed to open reserve roles.xml: {reserve_error}"),
            })?;
        let state = RolesState::parse(reserve).map_err(|reserve_error| RolesReadError {
            main_error: main_error.clone(),
            reserve_error: reserve_error.to_string(),
        })?;
        Ok(RolesRead {
            state,
            source: RolesReadSource::ReserveCopy,
            main_error: Some(main_error),
        })
    }

    /// Commits the main AtomicFile, copies and fsyncs the reserve, then enables fs-verity.
    ///
    /// Main commit failure is authoritative. Reserve and fs-verity failures are diagnostics after
    /// a successful main commit, matching `RolesPersistenceImpl`.
    pub fn write(&self, state: &RolesState) -> io::Result<RolesWriteReport> {
        let _ = fs::remove_file(&self.reserve_copy);
        write_atomic(&self.main, state)?;

        let reserve_copy_error = copy_and_sync(&self.main, &self.reserve_copy)
            .err()
            .map(|error| error.to_string());

        #[cfg(target_os = "android")]
        let (fsverity_attempted, fsverity_error) = {
            let result =
                enable_fsverity(&self.main).and_then(|()| enable_fsverity(&self.reserve_copy));
            (true, result.err().map(|error| error.to_string()))
        };
        #[cfg(not(target_os = "android"))]
        let (fsverity_attempted, fsverity_error) = (false, None);

        Ok(RolesWriteReport {
            reserve_copy_error,
            fsverity_attempted,
            fsverity_error,
        })
    }

    /// Deletes only the two `File` objects deleted by `RolesPersistenceImpl.deleteForUser()`.
    pub fn delete(&self) {
        let _ = fs::remove_file(&self.main);
        let _ = fs::remove_file(&self.reserve_copy);
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RolesWriteReport {
    reserve_copy_error: Option<String>,
    fsverity_attempted: bool,
    fsverity_error: Option<String>,
}

impl RolesWriteReport {
    pub fn reserve_copy_error(&self) -> Option<&str> {
        self.reserve_copy_error.as_deref()
    }

    pub fn fsverity_attempted(&self) -> bool {
        self.fsverity_attempted
    }

    pub fn fsverity_error(&self) -> Option<&str> {
        self.fsverity_error.as_deref()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RolesReadSource {
    Main,
    ReserveCopy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolesRead {
    pub state: RolesState,
    pub source: RolesReadSource,
    pub main_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolesReadError {
    pub main_error: String,
    pub reserve_error: String,
}

impl fmt::Display for RolesReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "main roles.xml failed ({}); reserve copy failed ({})",
            self.main_error, self.reserve_error
        )
    }
}

impl std::error::Error for RolesReadError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolesParseError(String);

impl fmt::Display for RolesParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RolesParseError {}

fn parse_document(reader: impl Read) -> Result<RolesState, RolesParseError> {
    let parser = EventReader::new(reader);
    let mut stack: Vec<String> = Vec::new();
    let mut document: Option<RolesState> = None;
    // `(ArrayMap index, XML depth)`: AOSP's direct-child parser ignores nested `<role>` tags
    // without terminating the outer role's holder scan.
    let mut current_role: Option<(usize, usize)> = None;

    for event in parser {
        match event.map_err(|error| parse_error(error.to_string()))? {
            ReaderEvent::StartElement {
                name, attributes, ..
            } => {
                let local_name = name.local_name;
                let parent = stack.last().map(String::as_str);
                if stack.is_empty() {
                    if local_name != "roles" {
                        return Err(parse_error(format!(
                            "unexpected root element <{local_name}>"
                        )));
                    }
                    let version_text = required_attribute(&attributes, "version", "roles")?;
                    let version = version_text.parse::<i32>().map_err(|error| {
                        parse_error(format!("invalid roles version {version_text:?}: {error}"))
                    })?;
                    let packages_hash = attribute(&attributes, "packagesHash").map(str::to_owned);
                    document = Some(RolesState::new(version, packages_hash, []));
                } else if parent == Some("roles") && local_name == "role" {
                    let role_name = required_attribute(&attributes, "name", "role")?;
                    let roles = &mut document.as_mut().expect("roles root parsed").roles;
                    let index = put_array_map_role_record(roles, RoleRecord::new(role_name, []));
                    current_role = Some((index, stack.len() + 1));
                } else if parent == Some("role") && local_name == "holder" {
                    let holder_name = required_attribute(&attributes, "name", "holder")?;
                    if let Some((index, role_depth)) = current_role {
                        if stack.len() == role_depth {
                            let holders = document.as_mut().expect("roles root parsed").roles
                                [index]
                                .holders_mut();
                            insert_array_set_string(holders, holder_name);
                        }
                    }
                }
                stack.push(local_name);
            }
            ReaderEvent::EndElement { name } => {
                let expected = stack
                    .pop()
                    .ok_or_else(|| parse_error("end element without start element"))?;
                if expected != name.local_name {
                    return Err(parse_error(format!(
                        "mismatched end element </{}> for <{}>",
                        name.local_name, expected
                    )));
                }
                if expected == "role" {
                    if let Some((_, role_depth)) = current_role {
                        if role_depth == stack.len() + 1 {
                            current_role = None;
                        }
                    }
                }
                // `RolesPersistenceImpl.parseRoles()` returns as soon as its direct-child
                // traversal consumes `</roles>`. Keep that recovery boundary: the pull parser
                // deliberately does not inspect trailing bytes once the persisted document has
                // yielded a complete Role state.
                if expected == "roles" && stack.is_empty() {
                    return document.ok_or_else(|| parse_error("missing <roles> root"));
                }
            }
            ReaderEvent::Characters(text) | ReaderEvent::Whitespace(text) => {
                if stack.is_empty() && !text.trim().is_empty() {
                    return Err(parse_error("text outside roles root"));
                }
            }
            _ => {}
        }
    }

    if !stack.is_empty() {
        return Err(parse_error("unterminated roles document"));
    }
    document.ok_or_else(|| parse_error("missing <roles> root"))
}

fn write_document(state: &RolesState, writer: impl Write) -> io::Result<()> {
    let mut output = EmitterConfig::new()
        .perform_indent(true)
        .write_document_declaration(true)
        .create_writer(writer);
    let version = state.version.to_string();
    let mut root = WriterEvent::start_element("roles").attr("version", &version);
    if let Some(packages_hash) = &state.packages_hash {
        root = root.attr("packagesHash", packages_hash);
    }
    output.write(root).map_err(writer_error)?;
    for role in &state.roles {
        output
            .write(WriterEvent::start_element("role").attr("name", &role.name))
            .map_err(writer_error)?;
        for holder in &role.holders {
            output
                .write(WriterEvent::start_element("holder").attr("name", holder))
                .map_err(writer_error)?;
            output
                .write(WriterEvent::end_element())
                .map_err(writer_error)?;
        }
        output
            .write(WriterEvent::end_element())
            .map_err(writer_error)?;
    }
    output
        .write(WriterEvent::end_element())
        .map_err(writer_error)
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name && attribute.name.namespace.is_none())
        .map(|attribute| attribute.value.as_str())
}

fn required_attribute(
    attributes: &[OwnedAttribute],
    name: &str,
    element: &str,
) -> Result<String, RolesParseError> {
    attribute(attributes, name)
        .map(str::to_owned)
        .ok_or_else(|| parse_error(format!("missing {name:?} on <{element}>")))
}

fn parse_error(message: impl Into<String>) -> RolesParseError {
    RolesParseError(message.into())
}

fn writer_error(error: xml::writer::Error) -> io::Error {
    io::Error::new(io::ErrorKind::Other, error)
}

fn write_atomic(base: &Path, state: &RolesState) -> io::Result<()> {
    let (mut output, new) = start_atomic_write(base)?;
    if let Err(error) = state.write(&mut output).and_then(|()| output.sync_all()) {
        let _ = output.sync_all();
        drop(output);
        let _ = fs::remove_file(new);
        return Err(error);
    }
    drop(output);
    fs::rename(new, base)
}

fn copy_and_sync(source: &Path, destination: &Path) -> io::Result<()> {
    let mut input = File::open(source)?;
    let mut output = File::create(destination)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()
}

#[cfg(target_os = "android")]
fn enable_fsverity(path: &Path) -> io::Result<()> {
    let file = File::open(path)?;
    let error = unsafe { native_role_enable_fsverity(file.as_raw_fd()) };
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error))
    }
}

#[cfg(target_os = "android")]
extern "C" {
    fn native_role_enable_fsverity(fd: i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_atomic_file::appended_path;
    #[cfg(target_family = "unix")]
    use std::os::unix::fs::PermissionsExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("native-role-{name}-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn state() -> RolesState {
        RolesState::new(
            3,
            Some("PACKAGES".to_owned()),
            [
                RoleRecord::new(
                    "android.app.role.BROWSER",
                    ["browser.one".to_owned(), "browser.two".to_owned()],
                ),
                RoleRecord::new("android.app.role.SMS", ["sms".to_owned()]),
            ],
        )
    }

    #[test]
    fn path_matches_permission_apex_device_protected_storage() {
        let files = RolesFiles::for_user("/data/misc_de", 12);
        assert_eq!(
            files.main_path(),
            Path::new("/data/misc_de/12/apexdata/com.android.permission/roles.xml")
        );
        assert_eq!(
            files.reserve_copy_path(),
            Path::new("/data/misc_de/12/apexdata/com.android.permission/roles.xml.reservecopy")
        );
    }

    #[test]
    fn write_read_preserves_array_map_and_array_set_order() {
        let root = temporary_directory("round-trip");
        let files = RolesFiles::for_user(&root, 10);
        let report = files.write(&state()).unwrap();
        assert!(report.reserve_copy_error().is_none());
        #[cfg(not(target_os = "android"))]
        assert!(!report.fsverity_attempted());
        assert_eq!(
            fs::read(files.main_path()).unwrap(),
            fs::read(files.reserve_copy_path()).unwrap()
        );
        assert!(!appended_path(files.main_path(), ".new").exists());
        let read = files.read().unwrap().unwrap();
        assert_eq!(read.source, RolesReadSource::Main);
        assert_eq!(read.state, state());
        #[cfg(target_family = "unix")]
        assert_eq!(
            fs::metadata(files.main_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_main_falls_back_to_last_reserve_copy() {
        let root = temporary_directory("reserve");
        let files = RolesFiles::for_user(&root, 0);
        files.write(&state()).unwrap();
        fs::write(files.main_path(), b"<roles version=\"3\"><role").unwrap();
        let read = files.read().unwrap().unwrap();
        assert_eq!(read.source, RolesReadSource::ReserveCopy);
        assert!(read.main_error.is_some());
        assert_eq!(read.state, state());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_main_does_not_promote_a_stray_reserve_copy() {
        let root = temporary_directory("missing-main");
        let files = RolesFiles::for_user(&root, 0);
        files.write(&state()).unwrap();
        fs::remove_file(files.main_path()).unwrap();
        assert!(files.reserve_copy_path().exists());
        assert!(files.read().unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn both_corrupt_copies_fail_construction() {
        let root = temporary_directory("both-corrupt");
        let files = RolesFiles::for_user(&root, 0);
        files.write(&state()).unwrap();
        fs::write(files.main_path(), b"bad-main").unwrap();
        fs::write(files.reserve_copy_path(), b"bad-reserve").unwrap();
        let error = files.read().unwrap_err();
        assert!(!error.main_error.is_empty());
        assert!(!error.reserve_error.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn duplicate_role_replaces_value_without_moving_key_and_holders_are_unique() {
        let xml = br#"<?xml version="1.0"?>
            <roles version="4">
              <role name="one"><holder name="a"/><holder name="a"/></role>
              <role name="two"><holder name="b"/></role>
              <role name="one"><holder name="c"/></role>
            </roles>"#;
        let parsed = RolesState::parse(xml.as_slice()).unwrap();
        assert_eq!(parsed.roles()[0], RoleRecord::new("one", ["c".to_owned()]));
        assert_eq!(parsed.roles()[1], RoleRecord::new("two", ["b".to_owned()]));
    }

    #[test]
    fn state_matches_android_array_map_and_array_set_hash_and_collision_order() {
        let state = RolesState::new(
            4,
            None,
            [
                RoleRecord::new(
                    "z",
                    [
                        "z".to_owned(),
                        "BB".to_owned(),
                        "Aa".to_owned(),
                        "a".to_owned(),
                    ],
                ),
                RoleRecord::new("BB", Vec::<String>::new()),
                RoleRecord::new("Aa", Vec::<String>::new()),
                RoleRecord::new("a", Vec::<String>::new()),
                RoleRecord::new("Aa", ["replacement".to_owned()]),
            ],
        );
        assert_eq!(
            state
                .roles()
                .iter()
                .map(RoleRecord::name)
                .collect::<Vec<_>>(),
            ["a", "z", "BB", "Aa"]
        );
        assert_eq!(state.roles()[1].holders(), ["a", "z", "BB", "Aa"]);
        assert_eq!(state.roles()[3].holders(), ["replacement"]);
    }

    #[test]
    fn nested_role_does_not_end_outer_aosp_holder_scan() {
        let parsed = RolesState::parse(
            br#"<roles version="4"><role name="outer"><holder name="a"/>
                <role name="ignored"><holder name="not-a-holder"/></role><holder name="b"/>
                </role></roles>"#
                .as_slice(),
        )
        .unwrap();
        assert_eq!(
            parsed.roles(),
            &[RoleRecord::new("outer", ["a".to_owned(), "b".to_owned()])]
        );
    }

    #[test]
    fn delete_matches_plain_file_delete_and_leaves_atomic_auxiliary_files() {
        let root = temporary_directory("delete");
        let files = RolesFiles::for_user(&root, 0);
        files.write(&state()).unwrap();
        let new = appended_path(files.main_path(), ".new");
        fs::write(&new, b"pending").unwrap();
        files.delete();
        assert!(!files.main_path().exists());
        assert!(!files.reserve_copy_path().exists());
        assert!(new.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
