// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Parser and immutable index for `/data/system/packages.list`.
//!
//! The format is written by AOSP `Settings.writePackageListLPrInternal`. Its first six fields are
//! the historical native contract; Android 14 appends profileability, version and installer
//! fields. Parsing the complete record lets the Native package authority answer identity queries
//! without keeping the Java PackageManager object graph alive.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
#[cfg(any(not(target_os = "android"), test))]
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
#[cfg(not(target_os = "android"))]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
#[cfg(target_os = "android")]
use native_framework::native_journaled_file::{JournaledFile, FilePath};
#[cfg(not(target_os = "android"))]
use native_journaled_file::{JournaledFile, FilePath};
#[cfg(target_os = "android")]
use native_core_oj::native_file_output_stream::{FileOutputStream, ScopedOutput, Error as OutputError};
#[cfg(not(target_os = "android"))]
use native_file_output_stream_client::{FileOutputStream, ScopedOutput, Error as OutputError};
use native_handler_runtime::CallbackFailure;

/// Package's existing persistence diagnostics and the original unchecked
/// JournaledFile producer have distinct exits. Only the latter bypasses an
/// install/removal result or a diagnostic-only catch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum JournalFailure {
    /// Pre-existing Native owner diagnostic.
    Diagnostic(String),
    /// Same producer-owned unchecked failure, through the existing call path.
    Original(CallbackFailure),
}
impl From<String> for JournalFailure {
    fn from(error: String) -> Self { Self::Diagnostic(error) }
}
impl fmt::Display for JournalFailure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self { Self::Diagnostic(error) => error.fmt(output),
            Self::Original(error) => error.fmt(output) }
    }
}
impl std::error::Error for JournalFailure {}
impl JournalFailure {
    /// Retains the actual original at a Handler/Binder/shared trait exit.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(error) => error, error => CallbackFailure::new(error) }
    }
}

/// Android allocates this many UIDs to each user.
pub const PER_USER_RANGE: u32 = 100_000;

/// The installation source serialized in the final `packages.list` field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InstallSource {
    /// Preloaded from the system-side partitions.
    System,
    /// Preloaded from the product partition.
    Product,
    /// Sideloaded or otherwise installed without a recorded installer.
    None,
    /// Installed by the named package.
    Package(String),
}

impl InstallSource {
    /// Matches `PackageManagerNative.getInstallerForPackage`.
    pub fn package_manager_native_name(&self) -> &str {
        match self {
            Self::System | Self::Product => "preload",
            Self::None => "",
            Self::Package(name) => name,
        }
    }

    fn persisted_name(&self) -> &str {
        match self {
            Self::System => "@system",
            Self::Product => "@product",
            Self::None => "@null",
            Self::Package(name) => name,
        }
    }
}

/// One Android 14 `packages.list` row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRecord {
    /// Manifest package name.
    pub name: String,
    /// Full UID written for the system user.
    pub uid: u32,
    /// Manifest `debuggable` value.
    pub debuggable: bool,
    /// User-zero application data directory.
    pub data_dir: String,
    /// SELinux package information, including target SDK.
    pub seinfo: String,
    /// Supplementary groups derived across active users.
    pub gids: Vec<u32>,
    /// Whether shell may profile this package.
    pub profileable_from_shell: bool,
    /// Manifest long version code.
    pub version_code: i64,
    /// Whether the platform may profile this package.
    pub profileable: bool,
    /// Serialized installation source.
    pub install_source: InstallSource,
}

impl PackageRecord {
    /// Returns the appId portion shared by this package across Android users.
    pub fn app_id(&self) -> u32 {
        self.uid % PER_USER_RANGE
    }

    /// Extracts the target SDK appended by `SELinuxMMAC.getSeInfo`.
    pub fn target_sdk_version(&self) -> Option<i32> {
        self.seinfo
            .split(':')
            .find_map(|part| part.strip_prefix("targetSdkVersion=")?.parse::<i32>().ok())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Specific validation failure for one persistent package-list row.
pub enum ParseErrorKind {
    /// The row predates even the six-field native contract or is truncated.
    TooFewFields {
        /// Number of whitespace-delimited fields found.
        found: usize,
    },
    /// The row contains data outside the Android 14 ten-field contract.
    TooManyFields {
        /// Number of whitespace-delimited fields found.
        found: usize,
    },
    /// UID field is not an unsigned Android UID.
    InvalidUid(String),
    /// A boolean field is not encoded as `0` or `1`.
    InvalidBoolean {
        /// Stable field name.
        field: &'static str,
        /// Rejected serialized value.
        value: String,
    },
    /// One supplementary group is not an unsigned GID.
    InvalidGid(String),
    /// Long version code is not a signed 64-bit integer.
    InvalidVersionCode(String),
    /// Package name is empty.
    EmptyPackageName,
    /// A second row redefines a package in the same snapshot.
    DuplicatePackage(String),
}

/// A parse failure tied to the persistent file line that caused it.
#[derive(Debug)]
pub struct ParseError {
    /// One-based source line.
    pub line: usize,
    /// Validation failure at that line.
    pub kind: ParseErrorKind,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "packages.list line {}: {:?}", self.line, self.kind)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug)]
/// Failure to read or validate a package-list snapshot.
pub enum LoadError {
    /// Filesystem or buffered-read failure.
    Io(io::Error),
    /// Persistent row validation failure.
    Parse(ParseError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "packages.list I/O: {error}"),
            Self::Parse(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<ParseError> for LoadError {
    fn from(value: ParseError) -> Self {
        Self::Parse(value)
    }
}

/// UID lookup result. Shared UID names are supplied by the manifest/settings scanner, not guessed
/// from an arbitrary package that happens to use the same appId.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppIdName<'a> {
    /// A non-shared appId resolves to this package.
    Package(&'a str),
    /// Package settings identify this shared-user name.
    Shared(&'a str),
    /// Several packages share the appId, but the authoritative shared-user name is not loaded.
    AmbiguousSharedUid,
    /// No package setting owns the appId.
    Unknown,
}

/// Immutable package facts used by package Binder query paths.
#[derive(Clone, Debug, Default)]
pub struct PackageRegistry {
    by_name: Arc<BTreeMap<String, Arc<PackageRecord>>>,
    packages_by_app_id: Arc<HashMap<u32, Vec<String>>>,
    shared_uid_names: Arc<HashMap<u32, String>>,
}

impl PackageRegistry {
    /// Loads and validates a complete package-list snapshot from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        let file = std::fs::File::open(path)?;
        Self::parse(file)
    }

    /// Parses and indexes a complete package-list stream.
    pub fn parse(reader: impl Read) -> Result<Self, LoadError> {
        let mut registry = Self::default();
        for (line_index, line_result) in BufReader::new(reader).lines().enumerate() {
            let line_number = line_index + 1;
            let line = line_result?;
            let record = parse_record(&line, line_number)?;
            if registry.by_name.contains_key(&record.name) {
                return Err(ParseError {
                    line: line_number,
                    kind: ParseErrorKind::DuplicatePackage(record.name),
                }
                .into());
            }
            Arc::make_mut(&mut registry.packages_by_app_id)
                .entry(record.app_id())
                .or_default()
                .push(record.name.clone());
            Arc::make_mut(&mut registry.by_name).insert(record.name.clone(), Arc::new(record));
        }
        for names in Arc::make_mut(&mut registry.packages_by_app_id).values_mut() {
            names.sort_unstable();
        }
        Ok(registry)
    }

    /// Iterates complete records in PackageManager's stable package-name order.
    pub fn packages(&self) -> impl Iterator<Item = (&str, &PackageRecord)> {
        self.by_name
            .iter()
            .map(|(name, package)| (name.as_str(), package.as_ref()))
    }

    /// Inserts or replaces one fully derived Package record and rebuilds the appId index.
    pub fn upsert(&mut self, record: PackageRecord) -> Result<(), PackageListMutationError> {
        validate_record(&record)?;
        let app_id = record.app_id();
        let name = record.name.clone();
        if let Some(previous) = Arc::make_mut(&mut self.by_name).insert(name.clone(), Arc::new(record)) {
            self.remove_app_id_name(previous.app_id(), &previous.name);
        }
        let names = Arc::make_mut(&mut self.packages_by_app_id).entry(app_id).or_default();
        if !names.contains(&name) {
            names.push(name);
            names.sort_unstable();
        }
        Ok(())
    }

    /// Removes one active row and its appId index entry.
    pub fn remove(&mut self, package_name: &str) -> Option<PackageRecord> {
        if !self.by_name.contains_key(package_name) { return None; }
        let removed = Arc::make_mut(&mut self.by_name).remove(package_name)?;
        self.remove_app_id_name(removed.app_id(), package_name);
        Some(Arc::try_unwrap(removed).unwrap_or_else(|record| record.as_ref().clone()))
    }

    /// Serializes the Android 14 ten-field native contract.
    pub fn write(&self, mut output: impl Write) -> io::Result<()> {
        self.write_records(&mut output, self.by_name.values().map(Arc::as_ref))
    }

    fn write_records<'a>(
        &self, mut output: impl Write, records: impl Iterator<Item = &'a PackageRecord>,
    ) -> io::Result<()> {
        for record in records {
            validate_record(record)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let gids = if record.gids.is_empty() {
                "none".to_owned()
            } else {
                record
                    .gids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            };
            writeln!(
                output,
                "{} {} {} {} {} {} {} {} {} {}",
                record.name,
                record.uid,
                u8::from(record.debuggable),
                record.data_dir,
                record.seinfo,
                gids,
                u8::from(record.profileable_from_shell),
                record.version_code,
                u8::from(record.profileable),
                record.install_source.persisted_name(),
            )?;
        }
        Ok(())
    }

    /// Commits `/data/system/packages.list` with Android's real/temp `JournaledFile` layout,
    /// creation context, mode, ownership, file sync, and original commit/rollback behavior.
    pub fn write_journaled(&self, system_dir: impl AsRef<Path>) -> io::Result<()> {
        self.write_journaled_records(system_dir.as_ref(), self.by_name.values().map(Arc::as_ref))
    }

    /// Writes live Settings rows in the caller's original ArrayMap order.
    pub fn write_journaled_in_settings_order(
        &self, context: &PackagesListCreateContext, names: &[String],
    ) -> io::Result<()> {
        self.write_journaled_records_in_context(context,
            names.iter().filter_map(|name| self.package(name)))
    }

    fn write_journaled_records<'a>(
        &self, system_dir: &Path, records: impl Iterator<Item = &'a PackageRecord>,
    ) -> io::Result<()> {
        let context = PackagesListCreateContext::begin(system_dir)?;
        self.write_journaled_records_in_context(&context, records)
    }

    fn write_journaled_records_in_context<'a>(&self, context: &PackagesListCreateContext,
        records: impl Iterator<Item = &'a PackageRecord>) -> io::Result<()> {
        let mut temporary = context.absolute.as_utf16().to_vec();
        temporary.extend(".tmp".encode_utf16());
        let mut journal = JournaledFile::new(Some(context.real.clone()),
            Some(Arc::new(FilePath::new(Some(&temporary))?)));
        // chooseForWrite is outside Settings' Exception catch. The same File
        // alias stays alive through stream close and the commit/rollback edge.
        let target = journal.choose_for_write().map_err(journal_error)?;
        let mut output = None;
        let result = (|| {
            output = Some(ScopedOutput(FileOutputStream::open(target.as_utf16(), false)
                .map_err(|error| error.into_io())?));
            let output = output.as_mut().expect("same packages.list open attempt");
            // FileUtils.setPermissions' integer result is ignored in Settings.
            let _ = set_packages_list_permissions(output)?;
            self.write_records(&mut *output, records)?;
            output.flush()?;
            let _ = output.sync(); // Original FileUtils.sync is best effort.
            output.close().map_err(|error| error.into_io())?;
            journal.commit().map_err(journal_error)
        })();
        if let Err(error) = result {
            if !package_list_catches(&error) { return Err(error); }
            let error = journal_callback_failure(error);
            package_list_write_failed(&error)?;
            if let Some(output) = output.as_ref() {
                if let Err(close) = output.close() {
                    if !close.is_io() { return Err(close.into_io()); }
                }
            }
            journal.rollback().map_err(journal_error)?;
        }
        Ok(())
    }

    /// Number of indexed package names.
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// Returns whether this snapshot contains no packages.
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// Returns the record for an exact package name.
    pub fn package(&self, name: &str) -> Option<&PackageRecord> {
        self.by_name.get(name).map(Arc::as_ref)
    }

    /// Adds the authoritative shared-user name read from package settings or package manifests.
    pub fn set_shared_uid_name(&mut self, app_id: u32, name: impl Into<String>) {
        Arc::make_mut(&mut self.shared_uid_names)
            .insert(app_id % PER_USER_RANGE, name.into());
    }

    /// Looks up by appId, matching PackageManager's cross-user UID behavior.
    pub fn name_for_uid(&self, uid: u32) -> AppIdName<'_> {
        let app_id = uid % PER_USER_RANGE;
        if let Some(name) = self.shared_uid_names.get(&app_id) {
            return AppIdName::Shared(name);
        }
        match self.packages_by_app_id.get(&app_id).map(Vec::as_slice) {
            Some([name]) => AppIdName::Package(name),
            Some([]) | None => AppIdName::Unknown,
            Some(_) => AppIdName::AmbiguousSharedUid,
        }
    }

    /// Active package names sharing an appId, in stable lexical order.
    pub fn packages_for_app_id(&self, app_id: u32) -> &[String] {
        self.packages_by_app_id
            .get(&(app_id % PER_USER_RANGE))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Applies the non-null string convention of `IPackageManagerNative.getNamesForUids`.
    pub fn package_manager_native_names(&self, uids: &[i32]) -> Vec<String> {
        uids.iter()
            .map(|uid| {
                let Ok(uid) = u32::try_from(*uid) else {
                    return String::new();
                };
                match self.name_for_uid(uid) {
                    AppIdName::Package(name) => name.to_owned(),
                    AppIdName::Shared(name) => format!("shared:{name}"),
                    AppIdName::AmbiguousSharedUid | AppIdName::Unknown => String::new(),
                }
            })
            .collect()
    }

    /// Returns installer package, `preload`, or the empty-string fallback required by AOSP.
    pub fn installer_for_package(&self, package_name: &str) -> &str {
        self.package(package_name)
            .map(|record| record.install_source.package_manager_native_name())
            .unwrap_or("")
    }

    /// Returns long version code, or zero for an unknown package as required by AOSP.
    pub fn version_code_for_package(&self, package_name: &str) -> i64 {
        self.package(package_name)
            .map(|record| record.version_code)
            .unwrap_or(0)
    }

    fn remove_app_id_name(&mut self, app_id: u32, package_name: &str) {
        if !self.packages_by_app_id.contains_key(&app_id) { return; }
        let remove_entry = if let Some(names) = Arc::make_mut(&mut self.packages_by_app_id).get_mut(&app_id) {
            names.retain(|name| name != package_name);
            names.is_empty()
        } else {
            false
        };
        if remove_entry {
            Arc::make_mut(&mut self.packages_by_app_id).remove(&app_id);
        }
    }
}

/// Invalid in-memory record that cannot be represented by the native package-list contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageListMutationError(String);

impl fmt::Display for PackageListMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid packages.list record: {}", self.0)
    }
}

impl std::error::Error for PackageListMutationError {}

fn validate_record(record: &PackageRecord) -> Result<(), PackageListMutationError> {
    fn token(value: &str) -> bool {
        !value.is_empty() && !value.chars().any(char::is_whitespace)
    }
    if !token(&record.name) || !token(&record.data_dir) || !token(&record.seinfo) {
        return Err(PackageListMutationError(
            "package, data directory, and seinfo must be non-empty tokens".to_owned(),
        ));
    }
    if record.uid == 0 || record.uid >= PER_USER_RANGE {
        return Err(PackageListMutationError(format!(
            "system-user UID {} is outside the appId range",
            record.uid
        )));
    }
    if let InstallSource::Package(name) = &record.install_source {
        if !token(name) || name.starts_with('@') {
            return Err(PackageListMutationError(
                "installer package is not a valid persisted token".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Original writePackageListLPr's calling-thread fscreate scope. It starts
/// before User/Permission queries and ends after the internal journal operation.
/// - real / member / same original target File passed to JournaledFile / scope end.
/// - absolute / member / original absolute lookup/temp path value / scope end.
/// The marker prevents moving the thread-local reset duty to another thread.
pub struct PackagesListCreateContext {
    real: Arc<FilePath>, absolute: FilePath,
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl PackagesListCreateContext {
    /// Enters the original scope; construction failures before the try do not reset it.
    pub fn begin(system_dir: &Path) -> io::Result<Self> {
        let real = Arc::new(FilePath::from_native_path(&system_dir.join("packages.list"))?);
        let absolute = real.absolute_file()?;
        #[cfg(target_os = "android")]
        {
            use native_framework::{native_selinux as selinux, native_log_wtf as log};
            let label = selinux::file_label_lookup(absolute.as_utf16()).map_err(journal_error)?;
            if label.is_none() {
                log::wtf_message(log::SYSTEM, "PackageManager", &format!(
                    "Failed to get SELinux context for {}", String::from_utf16_lossy(absolute.as_utf16())))
                    .map_err(|error| journal_error(error.into_callback_failure()))?;
            }
            if !selinux::set_fs_create_context(label.as_ref()) {
                log::wtf_message(log::SYSTEM, "PackageManager", "Failed to set packages.list SELinux context")
                    .map_err(|error| journal_error(error.into_callback_failure()))?;
            }
        }
        Ok(Self { real, absolute, thread: std::marker::PhantomData })
    }
}
#[cfg(target_os = "android")]
impl Drop for PackagesListCreateContext {
    fn drop(&mut self) {
        let _ = native_framework::native_selinux::set_fs_create_context(None);
    }
}

fn journal_error(error: CallbackFailure) -> io::Error {
    io::Error::new(io::ErrorKind::Other, error)
}

/// Transfers an uncaught JournaledFile/File producer at the immediate Package
/// owner boundary. Caught Exception writes already completed their own rollback.
pub fn journal_callback_failure(error: io::Error) -> CallbackFailure {
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<CallbackFailure>()) {
        return original.clone();
    }
    if error.get_ref().is_some_and(|error| error.is::<OutputError>()) {
        let source = *error.into_inner().expect("same output failure source")
            .downcast::<OutputError>().expect("same output failure type");
        return match source.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => CallbackFailure::new(error),
        };
    }
    #[cfg(target_os = "android")]
    use native_framework::native_atomic_file as errors;
    #[cfg(not(target_os = "android"))]
    use native_atomic_file as errors;
    match errors::into_policy_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

#[cfg(target_os = "android")]
fn package_list_catches(error: &io::Error) -> bool {
    use native_framework::native_atomic_file as errors;
    if error.get_ref().is_some_and(|error| error.is::<PackageListMutationError>()) { return false; }
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<CallbackFailure>()) {
        return native_throwable_sdk::has_catch_membership(original,
            native_throwable_sdk::CatchMembership::Exception);
    }
    errors::is_io_error(error) || errors::is_runtime_exception(error)
}
#[cfg(not(target_os = "android"))]
fn package_list_catches(error: &io::Error) -> bool {
    if error.get_ref().is_some_and(|error| error.is::<PackageListMutationError>()) { return false; }
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<CallbackFailure>()) {
        return native_throwable_sdk::has_catch_membership(original,
            native_throwable_sdk::CatchMembership::Exception);
    }
    native_atomic_file::is_io_error(error) || native_atomic_file::is_runtime_exception(error)
}

#[cfg(target_os = "android")]
fn package_list_write_failed(error: &CallbackFailure) -> io::Result<()> {
    use native_framework::native_log_wtf as log;
    // The stream/policy producer already supplies the canonical retained cause.
    // Do not create another cross-owner error transport or a replacement stack.
    let cause = native_throwable_sdk::retained_cause(error)
        .ok_or_else(|| journal_error(error.clone()))?;
    unsafe { log::wtf_exception(log::SYSTEM, "PackageManager",
        "Failed to write packages.list", cause) }.map(|_| ())
        .map_err(|error| journal_error(error.into_callback_failure()))
}

#[cfg(not(target_os = "android"))]
fn package_list_write_failed(error: &CallbackFailure) -> io::Result<()> {
    eprintln!("Failed to write packages.list: {error}");
    Ok(())
}

#[cfg(target_os = "android")]
fn set_packages_list_permissions(file: &ScopedOutput) -> io::Result<()> {
    let _ = unsafe { native_framework::native_file_utils::set_permissions_descriptor_with_owner(
        file.0.file_descriptor(), 0o640, 1000, 1032) }.map_err(journal_error)?;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn set_packages_list_permissions(file: &impl std::os::fd::AsRawFd) -> io::Result<()> {
    fs::set_permissions(format!("/proc/self/fd/{}", file.as_raw_fd()),
        fs::Permissions::from_mode(0o640))
}

fn parse_bool(value: &str, field: &'static str, line: usize) -> Result<bool, ParseError> {
    match value {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(ParseError {
            line,
            kind: ParseErrorKind::InvalidBoolean {
                field,
                value: value.to_owned(),
            },
        }),
    }
}

fn parse_gids(value: &str, line: usize) -> Result<Vec<u32>, ParseError> {
    if value == "none" {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|gid| {
            gid.parse::<u32>().map_err(|_| ParseError {
                line,
                kind: ParseErrorKind::InvalidGid(gid.to_owned()),
            })
        })
        .collect()
}

fn parse_install_source(value: Option<&str>) -> InstallSource {
    match value {
        Some("@system") => InstallSource::System,
        Some("@product") => InstallSource::Product,
        Some("@null") | None => InstallSource::None,
        Some(package) => InstallSource::Package(package.to_owned()),
    }
}

fn parse_record(line: &str, line_number: usize) -> Result<PackageRecord, ParseError> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 6 {
        return Err(ParseError {
            line: line_number,
            kind: ParseErrorKind::TooFewFields {
                found: fields.len(),
            },
        });
    }
    if fields.len() > 10 {
        return Err(ParseError {
            line: line_number,
            kind: ParseErrorKind::TooManyFields {
                found: fields.len(),
            },
        });
    }
    if fields[0].is_empty() {
        return Err(ParseError {
            line: line_number,
            kind: ParseErrorKind::EmptyPackageName,
        });
    }

    let uid = fields[1].parse::<u32>().map_err(|_| ParseError {
        line: line_number,
        kind: ParseErrorKind::InvalidUid(fields[1].to_owned()),
    })?;
    let debuggable = parse_bool(fields[2], "debuggable", line_number)?;
    let gids = parse_gids(fields[5], line_number)?;
    let profileable_from_shell = fields
        .get(6)
        .map(|value| parse_bool(value, "profileable_from_shell", line_number))
        .transpose()?
        .unwrap_or(false);
    let version_code = fields
        .get(7)
        .map(|value| {
            value.parse::<i64>().map_err(|_| ParseError {
                line: line_number,
                kind: ParseErrorKind::InvalidVersionCode((*value).to_owned()),
            })
        })
        .transpose()?
        .unwrap_or(0);
    let profileable = fields
        .get(8)
        .map(|value| parse_bool(value, "profileable", line_number))
        .transpose()?
        .unwrap_or(false);

    Ok(PackageRecord {
        name: fields[0].to_owned(),
        uid,
        debuggable,
        data_dir: fields[3].to_owned(),
        seinfo: fields[4].to_owned(),
        gids,
        profileable_from_shell,
        version_code,
        profileable,
        install_source: parse_install_source(fields.get(9).copied()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_os = "android"))]
    use std::sync::atomic::{AtomicU64, Ordering};

    #[cfg(not(target_os = "android"))]
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    const FULL: &str = concat!(
        "com.android.example 10123 1 /data/user/0/com.android.example ",
        "platform:privapp:targetSdkVersion=34 3002,3003 0 4000000001 1 @system\n",
        "com.example.store.app 10124 0 /data/user/0/com.example.store.app ",
        "default:targetSdkVersion=28 none 1 42 0 com.example.store\n",
    );

    #[test]
    fn parses_android_14_records_and_query_defaults() {
        let registry = PackageRegistry::parse(FULL.as_bytes()).unwrap();
        assert_eq!(registry.len(), 2);

        let package = registry.package("com.android.example").unwrap();
        assert_eq!(package.uid, 10123);
        assert!(package.debuggable);
        assert_eq!(package.gids, [3002, 3003]);
        assert_eq!(package.target_sdk_version(), Some(34));
        assert_eq!(package.version_code, 4_000_000_001);
        assert!(package.profileable);
        assert_eq!(
            registry.installer_for_package("com.android.example"),
            "preload"
        );
        assert_eq!(
            registry.installer_for_package("com.example.store.app"),
            "com.example.store"
        );
        assert_eq!(registry.installer_for_package("missing"), "");
        assert_eq!(registry.version_code_for_package("missing"), 0);
    }

    #[test]
    fn mutation_and_ten_field_writer_rebuild_app_id_indices() {
        let mut registry = PackageRegistry::parse(FULL.as_bytes()).unwrap();
        let removed = registry.remove("com.android.example").unwrap();
        assert_eq!(removed.uid, 10123);
        assert!(registry.packages_for_app_id(10123).is_empty());

        registry
            .upsert(PackageRecord {
                name: "com.example.new".to_owned(),
                uid: 10123,
                debuggable: true,
                data_dir: "/data/user/0/com.example.new".to_owned(),
                seinfo: "default:targetSdkVersion=34".to_owned(),
                gids: vec![3002, 3003],
                profileable_from_shell: true,
                version_code: 9,
                profileable: false,
                install_source: InstallSource::Package("com.example.store".to_owned()),
            })
            .unwrap();
        assert_eq!(registry.packages_for_app_id(10123), ["com.example.new"]);
        assert_eq!(registry.packages().count(), 2);

        let mut encoded = Vec::new();
        registry.write(&mut encoded).unwrap();
        let round_trip = PackageRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(
            round_trip.package("com.example.new"),
            registry.package("com.example.new")
        );

        let mut bad = registry.package("com.example.new").unwrap().clone();
        bad.data_dir = "/data/user/0/has space".to_owned();
        assert!(registry.upsert(bad).is_err());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn journaled_writer_commits_mode_and_removes_temporary_file() {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "native-packages-list-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        let registry = PackageRegistry::parse(FULL.as_bytes()).unwrap();
        registry.write_journaled(&root).unwrap();
        assert!(!root.join("packages.list.tmp").exists());
        assert_eq!(
            fs::metadata(root.join("packages.list"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
        let disk = PackageRegistry::load(root.join("packages.list")).unwrap();
        assert_eq!(disk.len(), registry.len());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accepts_historical_six_field_format() {
        let registry = PackageRegistry::parse(
            b"com.example.old 10042 0 /data/user/0/com.example.old default none\n".as_slice(),
        )
        .unwrap();
        let record = registry.package("com.example.old").unwrap();
        assert!(!record.profileable_from_shell);
        assert_eq!(record.version_code, 0);
        assert!(!record.profileable);
        assert_eq!(record.install_source, InstallSource::None);
        assert_eq!(record.target_sdk_version(), None);
    }

    #[test]
    fn uid_lookup_is_cross_user_and_does_not_guess_shared_uid_name() {
        let mut registry = PackageRegistry::parse(
            concat!(
                "com.example.one 10042 0 /data/a default none 0 1 0 @system\n",
                "com.example.shared.a 10043 0 /data/b default none 0 1 0 @system\n",
                "com.example.shared.b 10043 0 /data/c default none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();

        assert_eq!(
            registry.name_for_uid(1_010_042),
            AppIdName::Package("com.example.one")
        );
        assert_eq!(registry.name_for_uid(10043), AppIdName::AmbiguousSharedUid);
        registry.set_shared_uid_name(10043, "android.uid.shared");
        assert_eq!(
            registry.name_for_uid(1_010_043),
            AppIdName::Shared("android.uid.shared")
        );
        assert_eq!(
            registry.package_manager_native_names(&[1_010_042, 1_010_043, -1, 19999]),
            ["com.example.one", "shared:android.uid.shared", "", ""]
        );
    }

    #[test]
    fn rejects_corrupt_rows_with_stable_line_number() {
        let error = PackageRegistry::parse(
            b"com.example.ok 10042 0 /data/a default none\ncom.example.bad x 0 /data/b default none\n"
                .as_slice(),
        )
        .unwrap_err();
        match error {
            LoadError::Parse(ParseError {
                line: 2,
                kind: ParseErrorKind::InvalidUid(value),
            }) => {
                assert_eq!(value, "x")
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn rejects_duplicate_package_names() {
        let error = PackageRegistry::parse(
            concat!(
                "com.example 10042 0 /data/a default none\n",
                "com.example 10043 0 /data/b default none\n",
            )
            .as_bytes(),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            LoadError::Parse(ParseError {
                line: 2,
                kind: ParseErrorKind::DuplicatePackage(_)
            })
        ));
    }

    #[cfg(target_os = "android")]
    #[test]
    fn loads_reference_device_package_state() {
        let registry = PackageRegistry::load("/data/system/packages.list").unwrap();
        assert!(registry.len() >= 100);
        let launcher = registry.package("com.android.launcher3").unwrap();
        assert_eq!(launcher.target_sdk_version(), Some(34));
        assert_eq!(
            registry.installer_for_package("com.android.launcher3"),
            "preload"
        );
        assert_eq!(
            registry.package_manager_native_names(&[launcher.uid as i32]),
            ["com.android.launcher3"]
        );
    }
}
