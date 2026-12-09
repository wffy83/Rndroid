// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `AtomicFile` + ABX/text `install_sessions.xml` persistence.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::state::{
    FileChecksums, SessionRecord, StageLocation, INSTALL_UNKNOWN, INVALID_SESSION_ID, INVALID_UID,
};
use android_binary_xml::{AttributeValue, Element, Event, Reader, Writer};
use native_framework::native_atomic_file::{open_atomic_read, start_atomic_write};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeChecksum::NativeChecksum;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallSessionParams::NativeInstallSessionParams;
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::NativeInstallationFile::NativeInstallationFile;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Cursor, Read, Write};
#[cfg(target_family = "unix")]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use xml::reader::{EventReader, XmlEvent};

const TAG_SESSIONS: &str = "sessions";
const TAG_SESSION: &str = "session";
const TAG_CHILD: &str = "childSession";
const TAG_FILE: &str = "sessionFile";
const TAG_CHECKSUM: &str = "sessionChecksum";
const TAG_CHECKSUM_SIGNATURE: &str = "sessionChecksumSignature";
// Pre permission-state-map schema used by older Android releases. API 34 still gives this tag
// precedence over the newer grant/deny tags when upgrading an existing sessions file.
const TAG_GRANTED_RUNTIME_PERMISSION: &str = "granted-runtime-permission";
const TAG_GRANT: &str = "grant-permission";
const TAG_DENY: &str = "deny-permission";
const TAG_WHITELIST: &str = "whitelisted-restricted-permission";
const TAG_AUTO_REVOKE: &str = "auto-revoke-permissions-mode";

/// PackageInstaller-owned Android `AtomicFile` state.
#[derive(Clone, Debug)]
pub struct SessionStore {
    path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct SessionSnapshot(Vec<SessionRecord>);

impl SessionSnapshot {
    pub(crate) fn new(sessions: Vec<SessionRecord>) -> Self {
        Self(sessions)
    }
}

impl SessionStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self::new(data_root.as_ref().join("system/install_sessions.xml"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn load(&self) -> Result<Vec<SessionRecord>, String> {
        let mut input = match open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("open install sessions: {error}")),
        };
        let mut bytes = Vec::new();
        input
            .read_to_end(&mut bytes)
            .map_err(|error| format!("read install sessions: {error}"))?;
        // AOSP treats a damaged session as local corruption and continues
        // publishing PackageInstaller with the remaining recoverable state.
        // A structurally unreadable document therefore behaves like an empty
        // first-boot store instead of suppressing the whole Binder authority.
        let mut sessions = match parse(&bytes) {
            Ok(sessions) => sessions,
            Err((sessions, error)) => {
                log::error!("PackageInstaller: failed reading install_sessions.xml: {error}");
                sessions
            }
        };
        for session in &mut sessions {
            if let Ok(icon) = fs::read(self.icon_path(session.session_id)) {
                session.params.appIconPng = Some(icon);
            }
        }
        Ok(sessions)
    }

    pub(crate) fn write(&self, sessions: &[SessionRecord]) -> Result<(), String> {
        // AOSP writes icon side files before committing the AtomicFile XML.
        // Icon I/O is best-effort; a failed PNG write must not corrupt or block
        // authoritative session state persistence.
        self.sync_icons(sessions);
        let (mut output, temporary) = start_atomic_write(&self.path)
            .map_err(|error| format!("start session write: {error}"))?;
        let result = write_abx(&mut output, sessions).and_then(|()| output.sync_all());
        if let Err(error) = result {
            let _ = output.sync_all();
            drop(output);
            let _ = fs::remove_file(temporary);
            return Err(format!("write install sessions: {error}"));
        }
        drop(output);
        fs::rename(temporary, &self.path)
            .map_err(|error| format!("commit install sessions: {error}"))
    }

    pub fn write_snapshot(&self, snapshot: &SessionSnapshot) -> Result<(), String> {
        self.write(&snapshot.0)
    }

    fn icon_dir(&self) -> PathBuf {
        self.path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("install_sessions")
    }

    fn icon_path(&self, session_id: i32) -> PathBuf {
        self.icon_dir().join(format!("app_icon.{session_id}.png"))
    }

    fn sync_icons(&self, sessions: &[SessionRecord]) {
        let directory = self.icon_dir();
        if fs::create_dir_all(&directory).is_err() {
            return;
        }
        #[cfg(target_family = "unix")]
        if fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).is_err() {
            return;
        }
        let mut claimed = BTreeSet::new();
        for session in sessions {
            let path = self.icon_path(session.session_id);
            let terminal = session.session_applied || session.session_failed;
            if terminal {
                let _ = fs::remove_file(path);
                continue;
            }
            let Some(icon) = session.params.appIconPng.as_deref() else {
                let _ = fs::remove_file(path);
                continue;
            };
            claimed.insert(path.clone());
            let unchanged = fs::read(&path).map_or(false, |current| current == icon);
            if !unchanged {
                let _ = fs::write(path, icon);
            }
        }
        let Ok(entries) = fs::read_dir(directory) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
            if name.starts_with("app_icon.") && name.ends_with(".png") && !claimed.contains(&path) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

type ParseFailure = (Vec<SessionRecord>, String);

fn parse(bytes: &[u8]) -> Result<Vec<SessionRecord>, ParseFailure> {
    if bytes.starts_with(b"ABX\0") {
        parse_abx(bytes)
    } else {
        parse_text(bytes)
    }
}

fn parse_abx(bytes: &[u8]) -> Result<Vec<SessionRecord>, ParseFailure> {
    let mut reader =
        Reader::new(Cursor::new(bytes)).map_err(|error| (Vec::new(), error.to_string()))?;
    let mut parser = Parser::default();
    loop {
        let event = match reader.next_event() {
            Ok(event) => event,
            Err(error) => return Err((parser.into_sessions(), error.to_string())),
        };
        let done = event == Event::EndDocument;
        if let Err(error) = parser.consume(event) {
            return Err((parser.into_sessions(), error));
        }
        if done {
            break;
        }
    }
    finish_parser(parser)
}

fn parse_text(bytes: &[u8]) -> Result<Vec<SessionRecord>, ParseFailure> {
    let mut parser = Parser::default();
    let mut depth = 0usize;
    for event in EventReader::new(Cursor::new(bytes)) {
        let event = match event {
            Ok(event) => event,
            Err(error) => return Err((parser.into_sessions(), error.to_string())),
        };
        let consumed = match event {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                parser.consume(Event::Start(Element {
                    name: name.local_name,
                    attribute_types: BTreeMap::new(), // Text XML has no ABX wire type facts.
                    attributes: attributes
                        .into_iter()
                        .map(|attribute| {
                            (
                                attribute.name.local_name,
                                AttributeValue::String(attribute.value),
                            )
                        })
                        .collect(),
                    depth,
                }))
            }
            XmlEvent::EndElement { name } => {
                let result = parser.consume(Event::End {
                    name: name.local_name,
                    depth,
                });
                if result.is_ok() {
                    let Some(next_depth) = depth.checked_sub(1) else {
                        return Err((
                            parser.into_sessions(),
                            "text XML depth underflow".to_owned(),
                        ));
                    };
                    depth = next_depth;
                }
                result
            }
            XmlEvent::Characters(value) | XmlEvent::CData(value) | XmlEvent::Whitespace(value) => {
                parser.consume(Event::Text(value))
            }
            XmlEvent::EndDocument => parser.consume(Event::EndDocument),
            _ => Ok(()),
        };
        if let Err(error) = consumed {
            return Err((parser.into_sessions(), error));
        }
    }
    finish_parser(parser)
}

fn finish_parser(parser: Parser) -> Result<Vec<SessionRecord>, ParseFailure> {
    match parser.finish() {
        Ok(()) => Ok(parser.into_sessions()),
        Err(error) => Err((parser.into_sessions(), error)),
    }
}

#[derive(Default)]
struct Parser {
    sessions: BTreeMap<i32, SessionRecord>,
    current: Option<SessionRecord>,
    current_legacy_grants: Vec<String>,
    skip_current: bool,
    root_seen: bool,
    document_ended: bool,
}

impl Parser {
    fn consume(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::Start(element) => self.start(element),
            Event::End { name, depth } => self.end(&name, depth),
            Event::Text(_) => Ok(()),
            Event::EndDocument => {
                self.document_ended = true;
                Ok(())
            }
        }
    }

    fn start(&mut self, element: Element) -> Result<(), String> {
        if element.depth == 1 {
            if self.root_seen || element.name != TAG_SESSIONS {
                return Err(format!("expected one <sessions>, found <{}>", element.name));
            }
            self.root_seen = true;
            return Ok(());
        }
        if element.depth == 2 && element.name == TAG_SESSION {
            if self.current.is_some() || self.skip_current {
                return Err("nested PackageInstaller session".to_owned());
            }
            self.current_legacy_grants.clear();
            match parse_session(&element) {
                Ok(session) => self.current = Some(session),
                Err(error) => {
                    log::error!("PackageInstaller: skipping corrupt persisted session: {error}");
                    self.skip_current = true;
                }
            }
            return Ok(());
        }
        if element.depth != 3 {
            return Ok(());
        }
        if self.skip_current {
            return Ok(());
        }
        let (current, current_legacy_grants) = (&mut self.current, &mut self.current_legacy_grants);
        let session = current.as_mut().ok_or("session child outside session")?;
        let result = (|| -> Result<(), String> {
            match element.name.as_str() {
                TAG_GRANTED_RUNTIME_PERMISSION => {
                    current_legacy_grants.push(required_string(&element, "name")?)
                }
                TAG_CHILD => session
                    .child_session_ids
                    .push(required_i32(&element, "sessionId")?),
                TAG_FILE => session.files.push(NativeInstallationFile {
                    location: element.i32("location").unwrap_or(0),
                    name: required_string(&element, "name")?,
                    lengthBytes: element.i64("lengthBytes").unwrap_or(-1),
                    metadata: element.bytes_hex("metadata").unwrap_or_default(),
                    signature: element.bytes_hex("signature").unwrap_or_default(),
                }),
                TAG_CHECKSUM => {
                    let name = required_string(&element, "name")?;
                    session
                        .checksums
                        .entry(name)
                        .or_insert_with(|| FileChecksums {
                            checksums: Vec::new(),
                            signature: Vec::new(),
                        })
                        .checksums
                        .push(NativeChecksum {
                            r#type: element.i32("checksumKind").unwrap_or(0),
                            value: element.bytes_hex("checksumValue").unwrap_or_default(),
                        });
                }
                TAG_CHECKSUM_SIGNATURE => {
                    let name = required_string(&element, "name")?;
                    session
                        .checksums
                        .entry(name)
                        .or_insert_with(|| FileChecksums {
                            checksums: Vec::new(),
                            signature: Vec::new(),
                        })
                        .signature = element.bytes_hex("signature").unwrap_or_default();
                }
                TAG_GRANT => session
                    .params
                    .grantedPermissions
                    .push(required_string(&element, "name")?),
                TAG_DENY => session
                    .params
                    .deniedPermissions
                    .push(required_string(&element, "name")?),
                TAG_WHITELIST => session
                    .params
                    .whitelistedRestrictedPermissions
                    .push(required_string(&element, "name")?),
                TAG_AUTO_REVOKE => {
                    session.params.autoRevokePermissionsMode = element.i32("mode").unwrap_or(0)
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(error) = result {
            log::error!("PackageInstaller: skipping corrupt persisted session: {error}");
            self.current = None;
            self.skip_current = true;
        }
        Ok(())
    }

    fn end(&mut self, name: &str, depth: usize) -> Result<(), String> {
        if name == TAG_SESSION && depth == 2 {
            if self.skip_current {
                self.skip_current = false;
                self.current = None;
                self.current_legacy_grants.clear();
                return Ok(());
            }
            let mut session = self.current.take().ok_or("session end without start")?;
            // PackageInstallerSession.readFromXml() intentionally ignores both modern arrays
            // when at least one legacy grant exists. This is an on-disk upgrade contract, not a
            // merge: preserving deny entries here would change the permission result after boot.
            if !self.current_legacy_grants.is_empty() {
                session.params.grantedPermissions = std::mem::take(&mut self.current_legacy_grants);
                session.params.deniedPermissions.clear();
            }
            // A signature without a checksum entry is ignored by API 34's final reconstruction.
            session
                .checksums
                .retain(|_, per_file| !per_file.checksums.is_empty());
            session.child_session_ids.sort_unstable();
            session.child_session_ids.dedup();
            let id = session.session_id;
            if id > 0 && !self.sessions.contains_key(&id) {
                self.sessions.insert(id, session);
            }
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), String> {
        if !self.root_seen || !self.document_ended || self.current.is_some() || self.skip_current {
            return Err("incomplete install sessions document".to_owned());
        }
        Ok(())
    }

    fn into_sessions(self) -> Vec<SessionRecord> {
        self.sessions.into_values().collect()
    }
}

fn parse_session(element: &Element) -> Result<SessionRecord, String> {
    let created_millis = required_i64(element, "createdMillis")?;
    let _persisted_updated_millis = required_i64(element, "updatedMillis")?;
    let mut params = NativeInstallSessionParams {
        mode: required_i32(element, "mode")?,
        installFlags: required_i32(element, "installFlags")?,
        installLocation: required_i32(element, "installLocation")?,
        sizeBytes: required_i64(element, "sizeBytes")?,
        appPackageName: element.string("appPackageName"),
        appLabel: element.string("appLabel"),
        originatingUri: element.string("originatingUri"),
        originatingUid: element.i32("originatingUid").unwrap_or(INVALID_UID),
        referrerUri: element.string("referrerUri"),
        abiOverride: element.string("abiOverride"),
        volumeUuid: element.string("volumeUuid"),
        multiPackage: element.boolean("multiPackage").unwrap_or(false),
        packageSource: element.i32("packageSource").unwrap_or(0),
        staged: element.boolean("stagedSession").unwrap_or(false),
        installReason: element.i32("installRason").unwrap_or(0),
        applicationEnabledSettingPersistent: element
            .boolean("applicationEnabledSettingPersistent")
            .unwrap_or(false),
        ..Default::default()
    };
    if element.boolean("isDataLoader").unwrap_or(false) {
        params.dataLoaderType = element.i32("dataLoaderType").unwrap_or(0);
        params.dataLoaderPackageName = element.string("dataLoaderPackageName");
        params.dataLoaderClassName = element.string("dataLoaderClassName");
        params.dataLoaderArguments = element.string("dataLoaderArguments");
    }
    params.requestUpdateOwnership = params.installFlags & (1 << 25) != 0;

    let ready = element.boolean("isReady").unwrap_or(false);
    let failed = element.boolean("isFailed").unwrap_or(false);
    let applied = element.boolean("isApplied").unwrap_or(false);
    if ready as u8 + failed as u8 + applied as u8 > 1 {
        return Err("staged session has multiple active states".to_owned());
    }
    let session_id = required_i32(element, "sessionId")?;
    let installer_uid = element.i32("installerUid").unwrap_or(INVALID_UID);
    let installer_package_uid = element.i32("installerPackageUid").unwrap_or(INVALID_UID);
    let initiating = element.string("installInitiatingPackageName");
    let installer_package = element.string("installerPackageName");
    Ok(SessionRecord {
        session_id,
        // Runtime incarnation and Storage lease are rebuilt atomically during owner restore.
        session_generation: 0,
        user_id: required_i32(element, "userId")?,
        original_installer_uid: installer_uid,
        original_installer_package: installer_package.clone().unwrap_or_default(),
        installer_uid,
        installer_package,
        installer_package_uid,
        installer_attribution_tag: element.string("installerAttributionTag"),
        initiating_package: initiating,
        originating_package: element.string("installOriginatingPackageName"),
        update_owner_package: element.string("updateOwnererPackageName"),
        params,
        created_millis,
        // Android 14 reads `updatedMillis` for format compatibility but its constructor resets
        // the runtime value to `createdMillis`. Preserve that observable boot-expiry behavior.
        updated_millis: created_millis,
        committed_millis: element.i64("committedMillis").unwrap_or(0),
        // `PackageInstallerSession` persists either a directory stage or the legacy
        // external-container identifier. API-34 can still parse the latter, but has no per-CID
        // mount authority; boot reconciliation retires it without treating it as a pathname.
        stage: element
            .string("sessionStageDir")
            .map(StageLocation::Directory)
            .or_else(|| {
                element
                    .string("sessionStageCid")
                    .map(StageLocation::ExternalContainer)
            }),
        stage_lease: None,
        prepared: element.boolean("prepared").unwrap_or(true),
        sealed: element.boolean("sealed").unwrap_or(false),
        committed: element.boolean("committed").unwrap_or(false),
        destroyed: element.boolean("destroyed").unwrap_or(false),
        active_count: 0,
        client_progress: 0.0,
        internal_progress: 0.0,
        progress: 0.0,
        reported_progress: -1.0,
        open_writers: 0,
        work_in_flight: false,
        pending_abandon: false,
        child_session_ids: Vec::new(),
        parent_session_id: element.i32("parentSessionId").unwrap_or(INVALID_SESSION_ID),
        session_ready: ready,
        session_applied: applied,
        session_failed: failed,
        session_error_code: element.i32("errorCode").unwrap_or(INSTALL_UNKNOWN),
        session_error_message: element.string("errorMessage").unwrap_or_default(),
        permissions_accepted: false,
        // API-34 does not persist mUserActionRequired; restored sessions recompute it before a
        // new verification attempt.
        user_action_required: false,
        preapproval_requested: false,
        preapproval_details: None,
        package_name: element.string("appPackageName"),
        version_code: -1,
        pending_user_action_reason: 0,
        files: Vec::new(),
        checksums: BTreeMap::new(),
        has_app_metadata: false,
        data_loader_finished: false,
        data_loader_in_flight: false,
        data_loader_generation: 0,
        data_loader_cleanup_requested: false,
        final_status: INSTALL_UNKNOWN,
        final_message: String::new(),
    })
}

fn write_abx(output: impl Write, sessions: &[SessionRecord]) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag(TAG_SESSIONS)?;
    for session in sessions
        .iter()
        .filter(|session| !session.destroyed || session.params.staged)
    {
        writer.start_tag(TAG_SESSION)?;
        writer.attribute_int("sessionId", session.session_id)?;
        writer.attribute_int("userId", session.user_id)?;
        optional_string(
            &mut writer,
            "installerPackageName",
            &session.installer_package,
        )?;
        writer.attribute_int("installerPackageUid", session.installer_package_uid)?;
        optional_string(
            &mut writer,
            "updateOwnererPackageName",
            &session.update_owner_package,
        )?;
        optional_string(
            &mut writer,
            "installerAttributionTag",
            &session.installer_attribution_tag,
        )?;
        writer.attribute_int("installerUid", session.installer_uid)?;
        optional_string(
            &mut writer,
            "installInitiatingPackageName",
            &session.initiating_package,
        )?;
        optional_string(
            &mut writer,
            "installOriginatingPackageName",
            &session.originating_package,
        )?;
        writer.attribute_long("createdMillis", session.created_millis)?;
        writer.attribute_long("updatedMillis", session.updated_millis)?;
        writer.attribute_long("committedMillis", session.committed_millis)?;
        match &session.stage {
            Some(StageLocation::Directory(path)) => {
                writer.attribute_string("sessionStageDir", path)?;
            }
            Some(StageLocation::ExternalContainer(cid)) => {
                writer.attribute_string("sessionStageCid", cid)?;
            }
            None => {}
        }
        writer.attribute_boolean("prepared", session.prepared)?;
        writer.attribute_boolean("committed", session.committed)?;
        writer.attribute_boolean("destroyed", session.destroyed)?;
        writer.attribute_boolean("sealed", session.sealed)?;
        writer.attribute_boolean("multiPackage", session.params.multiPackage)?;
        writer.attribute_boolean("stagedSession", session.params.staged)?;
        writer.attribute_boolean("isReady", session.session_ready)?;
        writer.attribute_boolean("isFailed", session.session_failed)?;
        writer.attribute_boolean("isApplied", session.session_applied)?;
        writer.attribute_int("packageSource", session.params.packageSource)?;
        writer.attribute_int("errorCode", session.session_error_code)?;
        writer.attribute_string("errorMessage", &session.session_error_message)?;
        writer.attribute_int("parentSessionId", session.parent_session_id)?;
        writer.attribute_int("mode", session.params.mode)?;
        writer.attribute_int("installFlags", session.params.installFlags)?;
        writer.attribute_int("installLocation", session.params.installLocation)?;
        writer.attribute_long("sizeBytes", session.params.sizeBytes)?;
        optional_string(
            &mut writer,
            "appPackageName",
            &session.params.appPackageName,
        )?;
        optional_string(&mut writer, "appLabel", &session.params.appLabel)?;
        optional_string(
            &mut writer,
            "originatingUri",
            &session.params.originatingUri,
        )?;
        writer.attribute_int("originatingUid", session.params.originatingUid)?;
        optional_string(&mut writer, "referrerUri", &session.params.referrerUri)?;
        optional_string(&mut writer, "abiOverride", &session.params.abiOverride)?;
        optional_string(&mut writer, "volumeUuid", &session.params.volumeUuid)?;
        writer.attribute_int("installRason", session.params.installReason)?;
        writer.attribute_boolean(
            "applicationEnabledSettingPersistent",
            session.params.applicationEnabledSettingPersistent,
        )?;
        let data_loader = session.params.dataLoaderType != 0;
        writer.attribute_boolean("isDataLoader", data_loader)?;
        if data_loader {
            writer.attribute_int("dataLoaderType", session.params.dataLoaderType)?;
            optional_string(
                &mut writer,
                "dataLoaderPackageName",
                &session.params.dataLoaderPackageName,
            )?;
            optional_string(
                &mut writer,
                "dataLoaderClassName",
                &session.params.dataLoaderClassName,
            )?;
            optional_string(
                &mut writer,
                "dataLoaderArguments",
                &session.params.dataLoaderArguments,
            )?;
        }
        for permission in &session.params.grantedPermissions {
            named_child(&mut writer, TAG_GRANT, permission)?;
        }
        for permission in &session.params.deniedPermissions {
            named_child(&mut writer, TAG_DENY, permission)?;
        }
        for permission in &session.params.whitelistedRestrictedPermissions {
            named_child(&mut writer, TAG_WHITELIST, permission)?;
        }
        writer.start_tag(TAG_AUTO_REVOKE)?;
        writer.attribute_int("mode", session.params.autoRevokePermissionsMode)?;
        writer.end_tag(TAG_AUTO_REVOKE)?;
        for child in &session.child_session_ids {
            writer.start_tag(TAG_CHILD)?;
            writer.attribute_int("sessionId", *child)?;
            writer.end_tag(TAG_CHILD)?;
        }
        for file in &session.files {
            writer.start_tag(TAG_FILE)?;
            writer.attribute_int("location", file.location)?;
            writer.attribute_string("name", &file.name)?;
            writer.attribute_long("lengthBytes", file.lengthBytes)?;
            writer.attribute_bytes_hex("metadata", &file.metadata)?;
            writer.attribute_bytes_hex("signature", &file.signature)?;
            writer.end_tag(TAG_FILE)?;
        }
        for (name, per_file) in &session.checksums {
            for checksum in &per_file.checksums {
                writer.start_tag(TAG_CHECKSUM)?;
                writer.attribute_string("name", name)?;
                writer.attribute_int("checksumKind", checksum.r#type)?;
                writer.attribute_bytes_hex("checksumValue", &checksum.value)?;
                writer.end_tag(TAG_CHECKSUM)?;
            }
            if !per_file.signature.is_empty() {
                writer.start_tag(TAG_CHECKSUM_SIGNATURE)?;
                writer.attribute_string("name", name)?;
                writer.attribute_bytes_hex("signature", &per_file.signature)?;
                writer.end_tag(TAG_CHECKSUM_SIGNATURE)?;
            }
        }
        writer.end_tag(TAG_SESSION)?;
    }
    writer.end_tag(TAG_SESSIONS)?;
    writer.end_document()
}

fn optional_string<W: Write>(
    writer: &mut Writer<W>,
    name: &str,
    value: &Option<String>,
) -> io::Result<()> {
    if let Some(value) = value {
        writer.attribute_string(name, value)?;
    }
    Ok(())
}

fn named_child<W: Write>(writer: &mut Writer<W>, tag: &str, value: &str) -> io::Result<()> {
    writer.start_tag(tag)?;
    writer.attribute_string("name", value)?;
    writer.end_tag(tag)
}

fn required_i32(element: &Element, name: &str) -> Result<i32, String> {
    element
        .i32(name)
        .ok_or_else(|| format!("missing/invalid {name}"))
}

fn required_i64(element: &Element, name: &str) -> Result<i64, String> {
    element
        .i64(name)
        .ok_or_else(|| format!("missing/invalid {name}"))
}

fn required_string(element: &Element, name: &str) -> Result<String, String> {
    element
        .string(name)
        .ok_or_else(|| format!("missing {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_start(id: i32) -> String {
        format!(
            r#"<session sessionId="{id}" userId="0" createdMillis="100" updatedMillis="200" mode="1" installFlags="16" installLocation="0" sizeBytes="1" sessionStageDir="/data/app/vmdl{id}.tmp">"#
        )
    }

    #[test]
    fn legacy_runtime_grants_override_modern_permission_state_on_upgrade() {
        let xml = format!(
            r#"<?xml version="1.0"?><sessions>{}<grant-permission name="modern.grant"/><deny-permission name="modern.deny"/><granted-runtime-permission name="legacy.grant"/></session></sessions>"#,
            session_start(41)
        );
        let sessions = parse(xml.as_bytes()).expect("legacy sessions document");
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].params.grantedPermissions,
            vec!["legacy.grant".to_owned()]
        );
        assert!(sessions[0].params.deniedPermissions.is_empty());
    }

    #[test]
    fn malformed_session_child_does_not_discard_prior_recovered_session() {
        let xml = format!(
            r#"<?xml version="1.0"?><sessions>{}</session>{}<sessionFile location="0"/></session></sessions>"#,
            session_start(51),
            session_start(52)
        );
        let sessions = parse(xml.as_bytes()).expect("locally corrupt sessions document");
        assert_eq!(
            sessions
                .iter()
                .map(|session| session.session_id)
                .collect::<Vec<_>>(),
            vec![51]
        );
    }

    #[test]
    fn checksum_signature_without_checksum_is_not_restored() {
        let xml = format!(
            r#"<?xml version="1.0"?><sessions>{}<sessionChecksumSignature name="base.apk" signature="00"/></session></sessions>"#,
            session_start(61)
        );
        let sessions = parse(xml.as_bytes()).expect("sessions document");
        assert!(sessions[0].checksums.is_empty());
    }

    #[test]
    fn legacy_external_container_shape_is_parsed_without_becoming_a_path() {
        let xml = r#"<?xml version="1.0"?><sessions><session sessionId="71" userId="0" createdMillis="100" updatedMillis="200" mode="1" installFlags="16" installLocation="0" sizeBytes="1" sessionStageCid="smdl71.tmp"/></sessions>"#;
        let sessions = parse(xml.as_bytes()).expect("legacy external-container session document");
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].stage,
            Some(StageLocation::ExternalContainer("smdl71.tmp".to_owned()))
        );
    }
}
