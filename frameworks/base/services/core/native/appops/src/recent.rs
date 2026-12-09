// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 AppOps recent-access persistence shapes and AtomicFile authority.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::{parse_abx_tree, parse_text_tree, Node};
use android_binary_xml::{AttributeValue, Writer};
use native_framework::native_atomic_file::{appended_path, open_atomic_read, start_atomic_write};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Android 14 `AppOpsService.CURRENT_VERSION` for `appops_accesses.xml`.
pub const RECENT_ACCESS_CURRENT_VERSION: i32 = 1;

/// One proxy identity persisted with a successful recent access.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessProxy {
    /// Full Android proxy UID.
    pub uid: u32,
    /// Nullable proxy package name.
    pub package_name: Option<String>,
    /// Nullable proxy attribution tag.
    pub attribution_tag: Option<String>,
}

/// Merged access/rejection data for one API-34 UID-state/flags key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessEvent {
    /// AppOps UID state encoded in the persistent key.
    pub uid_state: i32,
    /// Exact self/proxy/proxied flags encoded in the persistent key.
    pub flags: u32,
    /// Last access wall-clock time, or zero when absent.
    pub access_time_millis: i64,
    /// Last rejection wall-clock time, or zero when absent.
    pub reject_time_millis: i64,
    /// Last access duration, or `-1` when absent/not applicable.
    pub duration_millis: i64,
    /// Optional successful-access proxy; rejection proxy information is never persisted.
    pub proxy: Option<AppOpsRecentAccessProxy>,
}

/// One attribution entry under an operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessAttribution {
    /// Nullable attribution tag represented by an absent `id` attribute.
    pub attribution_tag: Option<String>,
    /// Persistent keys in Android's sorted long-key order.
    pub events: Vec<AppOpsRecentAccessEvent>,
}

/// One operation container, including empty containers created by edit-mode lookups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessOperation {
    /// Exact requested API-34 operation code.
    pub code: u32,
    /// Non-default package mode written for legacy compatibility, or `None` for the default.
    pub non_default_mode: Option<i32>,
    /// Attribution containers in owner order.
    pub attributions: Vec<AppOpsRecentAccessAttribution>,
}

/// One package/UID record returned by API-34 `getPackagesForOps(null)`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessPackage {
    /// Resolved package name.
    pub package_name: String,
    /// Full Android UID.
    pub uid: u32,
    /// Operation containers in numeric order.
    pub operations: Vec<AppOpsRecentAccessOperation>,
}

/// Parsed or snapshotted recent-access authority.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppOpsRecentAccessState {
    /// Package/UID records in AppOps query order.
    pub packages: Vec<AppOpsRecentAccessPackage>,
}

/// Source selected by Android 14's one-time recent-access migration rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsRecentAccessLoadSource {
    /// The selected authority could not be opened (original FileNotFoundException).
    Absent,
    /// `/data/system/appops_accesses.xml` was selected.
    Recent,
    /// Recent authority was absent, so `/data/system/appops.xml` was read once for migration.
    LegacyMigration,
}

/// Non-fatal boot load result. Android clears runtime AppOps state on read/parse failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessLoad {
    /// Parsed state, or empty state after a non-fatal failure.
    pub state: AppOpsRecentAccessState,
    /// Selected authority source.
    pub source: AppOpsRecentAccessLoadSource,
    /// Read/parse diagnostic retained for dumps instead of preventing service readiness.
    pub diagnostic: Option<String>,
}

/// AtomicFile paths for Android 14 recent accesses and legacy migration input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRecentAccessFiles {
    recent: PathBuf,
    legacy_modes: PathBuf,
}

impl AppOpsRecentAccessFiles {
    /// Creates an authority from explicit recent and legacy paths.
    pub fn new(recent: impl Into<PathBuf>, legacy_modes: impl Into<PathBuf>) -> Self {
        Self {
            recent: recent.into(),
            legacy_modes: legacy_modes.into(),
        }
    }

    /// Resolves `/data/system/appops_accesses.xml` and `/data/system/appops.xml` below a data root.
    pub fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        let system = data_root.as_ref().join("system");
        Self::new(
            system.join("appops_accesses.xml"),
            system.join("appops.xml"),
        )
    }

    /// Authoritative recent-access base path.
    pub fn recent_path(&self) -> &Path {
        &self.recent
    }

    /// Legacy migration input path.
    pub fn legacy_modes_path(&self) -> &Path {
        &self.legacy_modes
    }

    /// Recent-access in-progress AtomicFile path.
    pub fn new_path(&self) -> PathBuf {
        appended_path(&self.recent, ".new")
    }

    /// Recent-access legacy backup path.
    pub fn legacy_backup_path(&self) -> PathBuf {
        appended_path(&self.recent, ".bak")
    }

    /// Applies AtomicFile recovery and Android's recent-first, legacy-only-if-absent migration.
    pub fn load(&self) -> io::Result<AppOpsRecentAccessLoad> {
        let recent_exists = native_framework::native_atomic_file::atomic_file_exists(&self.recent)?;
        let (path, source) = if recent_exists {
            (&self.recent, AppOpsRecentAccessLoadSource::Recent)
        } else {
            (
                &self.legacy_modes,
                AppOpsRecentAccessLoadSource::LegacyMigration,
            )
        };
        // Selection only tests recent.exists(); always let AtomicFile.openRead perform
        // legacy recovery. Only FileNotFoundException is caught before clearing state.
        let mut input = match open_atomic_read(path) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => {
                native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, "AppOps",
                    &format!("No existing app ops {}; starting empty", path.display()));
                return Ok(AppOpsRecentAccessLoad {
                    state: AppOpsRecentAccessState::default(),
                    source: AppOpsRecentAccessLoadSource::Absent,
                    diagnostic: None,
                });
            }
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        let parsed = match input.read_to_end(&mut bytes) {
            Ok(_) => parse_bytes(&bytes),
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) =>
                Err(RecentAccessParseError(error.to_string())),
            Err(error) => return Err(error),
        };
        // ScopedInput closes on every branch. A caught parse/read failure clears the
        // constructor's recent state; it must not select another file or become readiness.
        Ok(match parsed {
            Ok(state) => AppOpsRecentAccessLoad {
                state,
                source,
                diagnostic: None,
            },
            Err(error) => AppOpsRecentAccessLoad {
                state: AppOpsRecentAccessState::default(),
                source,
                diagnostic: Some(error.to_string()),
            },
        })
    }

    /// Serializes ABX v1, fsyncs it, and atomically replaces `appops_accesses.xml`.
    pub fn write(&self, state: &AppOpsRecentAccessState) -> io::Result<()> {
        let (mut output, new) = start_atomic_write(&self.recent)?;
        if let Err(error) = write_state(&mut output, state).and_then(|()| output.sync_all()) {
            let _ = output.sync_all();
            drop(output);
            let _ = fs::remove_file(new);
            return Err(error);
        }
        drop(output);
        fs::rename(new, &self.recent)
    }
}

#[derive(Debug)]
struct RecentAccessParseError(String);

impl fmt::Display for RecentAccessParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<io::Error> for RecentAccessParseError {
    fn from(error: io::Error) -> Self {
        Self(error.to_string())
    }
}

fn parse_bytes(bytes: &[u8]) -> Result<AppOpsRecentAccessState, RecentAccessParseError> {
    let root = if bytes.starts_with(b"ABX\0") {
        parse_abx_tree(bytes).map_err(|error| RecentAccessParseError(error.to_string()))?
    } else {
        parse_text_tree(bytes).map_err(|error| RecentAccessParseError(error.to_string()))?
    };
    parse_state(root)
}

fn parse_state(root: Node) -> Result<AppOpsRecentAccessState, RecentAccessParseError> {
    // readRecentAccesses advances to the first start tag, then visits its children.
    // It neither checks that tag's name nor reads v. Checking-service version migration
    // is a separate owner operation, not a prerequisite for restoring recent accesses.
    let mut packages = Vec::new();
    for package in root.children.iter().filter(|node| match node.name.as_str() {
        "pkg" => true,
        "uid" => false, // Original legacy migration branch skips without warning.
        _ => { warn_unknown_element("app-ops", node); false }
    }) {
        let package_name = required_string(package, "n")?;
        for uid in recent_children(package, "uid", "pkg") {
            let uid_value = required_i32(uid, "n")?;
            let uid_value = u32::try_from(uid_value).map_err(|_| {
                RecentAccessParseError(format!("negative UID {uid_value} in recent accesses"))
            })?;
            let mut operations = Vec::new();
            for operation in recent_children(uid, "op", "pkg") {
                operations.push(parse_operation(operation)?);
            }
            packages.push(AppOpsRecentAccessPackage {
                package_name: package_name.clone(),
                uid: uid_value,
                operations,
            });
        }
    }
    Ok(AppOpsRecentAccessState {
        packages,
    })
}

fn parse_operation(node: &Node) -> Result<AppOpsRecentAccessOperation, RecentAccessParseError> {
    let code = required_i32(node, "n")?;
    let code = u32::try_from(code).map_err(|_| {
        RecentAccessParseError(format!("negative op code {code} in recent accesses"))
    })?;
    // readOp does not consume m. Mode restoration belongs to checking.readState;
    // this field is only supplied by getPackagesForOps for writing recent accesses.
    let non_default_mode = None;
    let mut attributions: Vec<AppOpsRecentAccessAttribution> = Vec::new();
    for state in recent_children(node, "st", "op") {
        let attribution_tag = optional_string(state, "id");
        let key = required_i64(state, "n")?;
        let proxy_uid = optional_i32(state, "pu")?.unwrap_or(-1);
        let proxy = (proxy_uid >= 0).then(|| AppOpsRecentAccessProxy {
            uid: proxy_uid as u32,
            package_name: optional_string(state, "pp"),
            attribution_tag: optional_string(state, "pc"),
        });
        let event = AppOpsRecentAccessEvent {
            uid_state: (key >> 31) as i32,
            flags: (key & i64::from(u32::MAX)) as u32,
            access_time_millis: optional_i64(state, "t")?.unwrap_or(0),
            reject_time_millis: optional_i64(state, "r")?.unwrap_or(0),
            duration_millis: optional_i64(state, "d")?.unwrap_or(-1),
            proxy,
        };
        if let Some(attribution) = attributions
            .iter_mut()
            .find(|candidate| candidate.attribution_tag == attribution_tag)
        {
            if let Some(existing) = attribution.events.iter_mut().find(|candidate| {
                candidate.uid_state == event.uid_state && candidate.flags == event.flags
            }) {
                if event.access_time_millis > 0 {
                    existing.access_time_millis = event.access_time_millis;
                    existing.duration_millis = event.duration_millis;
                    existing.proxy = event.proxy;
                }
                if event.reject_time_millis > 0 {
                    existing.reject_time_millis = event.reject_time_millis;
                }
            } else {
                attribution.events.push(event);
                attribution
                    .events
                    .sort_by_key(|event| persistent_key(event.uid_state, event.flags));
            }
        } else {
            attributions.push(AppOpsRecentAccessAttribution {
                attribution_tag,
                events: vec![event],
            });
        }
    }
    Ok(AppOpsRecentAccessOperation {
        code,
        non_default_mode,
        attributions,
    })
}

fn warn_unknown_element(parent: &str, node: &Node) {
    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "AppOps",
        &format!("Unknown element under <{parent}>: {}", node.name));
}

fn recent_children<'a>(node: &'a Node, expected: &'static str, parent: &'static str)
    -> impl Iterator<Item = &'a Node> {
    node.children.iter().filter(move |child| {
        if child.name == expected { true } else {
            warn_unknown_element(parent, child);
            false // Skip the entire subtree, not just its start tag.
        }
    })
}

fn write_state(output: &mut impl io::Write, state: &AppOpsRecentAccessState) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag("app-ops")?;
    writer.attribute_int("v", RECENT_ACCESS_CURRENT_VERSION)?;
    let mut open_package: Option<String> = None;
    for package in &state.packages {
        if open_package.as_deref() != Some(package.package_name.as_str()) {
            if open_package.take().is_some() {
                writer.end_tag("pkg")?;
            }
            writer.start_tag("pkg")?;
            writer.attribute_string("n", &package.package_name)?;
            open_package = Some(package.package_name.clone());
        }
        writer.start_tag("uid")?;
        writer.attribute_int("n", checked_i32(package.uid, "UID")?)?;
        for operation in &package.operations {
            writer.start_tag("op")?;
            writer.attribute_int("n", checked_i32(operation.code, "op code")?)?;
            if let Some(mode) = operation.non_default_mode {
                writer.attribute_int("m", mode)?;
            }
            for attribution in &operation.attributions {
                for event in &attribution.events {
                    if event.access_time_millis <= 0
                        && event.reject_time_millis <= 0
                        && event.duration_millis <= 0
                        && event.proxy.is_none()
                    {
                        continue;
                    }
                    writer.start_tag("st")?;
                    if let Some(attribution_tag) = &attribution.attribution_tag {
                        writer.attribute_string("id", attribution_tag)?;
                    }
                    writer.attribute_long("n", persistent_key(event.uid_state, event.flags))?;
                    if event.access_time_millis > 0 {
                        writer.attribute_long("t", event.access_time_millis)?;
                    }
                    if event.reject_time_millis > 0 {
                        writer.attribute_long("r", event.reject_time_millis)?;
                    }
                    if event.duration_millis > 0 {
                        writer.attribute_long("d", event.duration_millis)?;
                    }
                    if let Some(proxy) = &event.proxy {
                        if let Some(package_name) = &proxy.package_name {
                            writer.attribute_string("pp", package_name)?;
                        }
                        if let Some(attribution_tag) = &proxy.attribution_tag {
                            writer.attribute_string("pc", attribution_tag)?;
                        }
                        writer.attribute_int("pu", checked_i32(proxy.uid, "proxy UID")?)?;
                    }
                    writer.end_tag("st")?;
                }
            }
            writer.end_tag("op")?;
        }
        writer.end_tag("uid")?;
    }
    if open_package.is_some() {
        writer.end_tag("pkg")?;
    }
    writer.end_tag("app-ops")?;
    writer.end_document()
}

fn optional_string(node: &Node, name: &str) -> Option<String> {
    node.attributes
        .get(name)
        .and_then(AttributeValue::as_string)
}

fn required_string(node: &Node, name: &str) -> Result<String, RecentAccessParseError> {
    optional_string(node, name).ok_or_else(|| {
        RecentAccessParseError(format!(
            "<{}> is missing string attribute {name:?}",
            node.name
        ))
    })
}

fn optional_i32(node: &Node, name: &str) -> Result<Option<i32>, RecentAccessParseError> {
    let Some(value) = node.attributes.get(name) else {
        return Ok(None);
    };
    value.as_i32().map(Some).ok_or_else(|| {
        RecentAccessParseError(format!(
            "<{}> attribute {name:?} is not an integer",
            node.name
        ))
    })
}

fn required_i32(node: &Node, name: &str) -> Result<i32, RecentAccessParseError> {
    optional_i32(node, name)?.ok_or_else(|| {
        RecentAccessParseError(format!(
            "<{}> is missing integer attribute {name:?}",
            node.name
        ))
    })
}

fn optional_i64(node: &Node, name: &str) -> Result<Option<i64>, RecentAccessParseError> {
    let Some(value) = node.attributes.get(name) else {
        return Ok(None);
    };
    value.as_i64().map(Some).ok_or_else(|| {
        RecentAccessParseError(format!("<{}> attribute {name:?} is not a long", node.name))
    })
}

fn required_i64(node: &Node, name: &str) -> Result<i64, RecentAccessParseError> {
    optional_i64(node, name)?.ok_or_else(|| {
        RecentAccessParseError(format!(
            "<{}> is missing long attribute {name:?}",
            node.name
        ))
    })
}

fn persistent_key(uid_state: i32, flags: u32) -> i64 {
    (i64::from(uid_state) << 31) | i64::from(flags)
}

fn checked_i32(value: u32, label: &str) -> io::Result<i32> {
    i32::try_from(value).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} {value} exceeds signed Android XML range"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "native-appops-recent-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn absent_recent_migrates_legacy_and_ignores_top_level_uid_modes() {
        let root = temporary_directory("migration");
        let files = AppOpsRecentAccessFiles::for_data_root(&root);
        fs::create_dir_all(files.legacy_modes_path().parent().unwrap()).unwrap();
        fs::write(
            files.legacy_modes_path(),
            br#"<ignored-root v="not-an-int">
              <uid n="10001"><op n="26" m="1"/></uid>
              <unknown-root><pkg n="must-not-load"><uid n="invalid"/></pkg></unknown-root>
              <pkg n="pkg"><unknown-pkg><uid n="invalid"/></unknown-pkg>
                <uid n="10001"><unknown-uid><op n="invalid"/></unknown-uid>
                  <op n="26" m="also-ignored"><unknown-op><st n="invalid"/></unknown-op>
                    <st n="8589934593" t="10"/>
                  </op>
                </uid>
              </pkg>
            </ignored-root>"#,
        )
        .unwrap();

        let load = files.load().unwrap();
        assert_eq!(load.source, AppOpsRecentAccessLoadSource::LegacyMigration);
        assert!(load.diagnostic.is_none());
        assert_eq!(load.state.packages.len(), 1);
        assert_eq!(load.state.packages[0].operations[0].non_default_mode, None);
        assert_eq!(
            load.state.packages[0].operations[0].attributions[0].events[0].uid_state,
            4
        );
        assert_eq!(
            load.state.packages[0].operations[0].attributions[0].events[0].flags,
            1
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn abx_v1_round_trip_merges_access_reject_and_nullable_proxy_package() {
        let root = temporary_directory("round-trip");
        let files = AppOpsRecentAccessFiles::for_data_root(&root);
        let mut state = AppOpsRecentAccessState {
            packages: vec![AppOpsRecentAccessPackage {
                package_name: "pkg".to_owned(),
                uid: 10_001,
                operations: vec![AppOpsRecentAccessOperation {
                    code: 26,
                    non_default_mode: Some(1),
                    attributions: vec![AppOpsRecentAccessAttribution {
                        attribution_tag: Some("tag".to_owned()),
                        events: vec![AppOpsRecentAccessEvent {
                            uid_state: 200,
                            flags: 9,
                            access_time_millis: 100,
                            reject_time_millis: 110,
                            duration_millis: 20,
                            proxy: Some(AppOpsRecentAccessProxy {
                                uid: 10_002,
                                package_name: None,
                                attribution_tag: Some("proxy-tag".to_owned()),
                            }),
                        }],
                    }],
                }],
            }],
        };
        files.write(&state).unwrap();
        assert!(fs::read(files.recent_path()).unwrap().starts_with(b"ABX\0"));
        let load = files.load().unwrap();
        assert_eq!(load.source, AppOpsRecentAccessLoadSource::Recent);
        // Mode is written from the current checking authority, never restored by readOp.
        state.packages[0].operations[0].non_default_mode = None;
        assert_eq!(load.state.packages, state.packages);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_recent_does_not_fall_back_to_valid_legacy() {
        let root = temporary_directory("malformed");
        let files = AppOpsRecentAccessFiles::for_data_root(&root);
        fs::create_dir_all(files.recent_path().parent().unwrap()).unwrap();
        fs::write(files.recent_path(), b"not xml").unwrap();
        fs::write(
            files.legacy_modes_path(),
            br#"<app-ops><pkg n="legacy"><uid n="10001"/></pkg></app-ops>"#,
        )
        .unwrap();
        let load = files.load().unwrap();
        assert_eq!(load.source, AppOpsRecentAccessLoadSource::Recent);
        assert!(load.diagnostic.is_some());
        assert!(load.state.packages.is_empty());
        // Once recent is selected, an open-time FileNotFoundException (including a
        // directory) does not fall back to the valid legacy contents or report parse failure.
        fs::remove_file(files.recent_path()).unwrap();
        fs::create_dir(files.recent_path()).unwrap();
        let load = files.load().unwrap();
        assert_eq!(load.source, AppOpsRecentAccessLoadSource::Absent);
        assert!(load.diagnostic.is_none());
        assert!(load.state.packages.is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
