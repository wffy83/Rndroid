// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutService-owned API-34 ABX/text XML persistence and crash recovery.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use crate::native_shortcut_state::model::*;
use android_binary_xml::{AttributeValue, Event as AbxEvent, Reader as AbxReader};
use native_atomic_file::open_atomic_read;
#[cfg(not(target_os = "android"))]
use native_atomic_file::start_atomic_write;
use native_file_path_client::FilePath;
use crate::native_pm_resilient_file::{ReadSource, ResilientFileSet};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Cursor, Write};
#[cfg(not(target_os = "android"))]
use std::io::Read;
use std::path::{Path, PathBuf};
use xml::reader::{EventReader, XmlEvent};
#[path = "persistence_writer.rs"]
pub(in crate::native_shortcut_state) mod writer;
use writer::Writer;
#[cfg(target_os = "android")]
#[path = "persistence_android.rs"]
mod android;

const MODE_0771: u32 = 0o771;
const ABX_MAGIC: &[u8; 4] = b"ABX\0";

// Keep serializer I/O separate from the original Intent Throwable until the owner's catch.
// In particular an opaque/Runtime failure must not select AtomicFile.failWrite or be stringified
// into an IOException. This is local error transport, not an owner/IPC protocol.
enum ShortcutWriteError { Io(io::Error), Original(ShortcutError) }
impl From<io::Error> for ShortcutWriteError { fn from(error: io::Error) -> Self { Self::Io(error) } }
impl From<ShortcutError> for ShortcutWriteError { fn from(error: ShortcutError) -> Self { Self::Original(error) } }
impl ShortcutWriteError {
    fn into_shortcut(self) -> ShortcutError {
        match self { Self::Io(error) => error.into(), Self::Original(error) => error }
    }
    #[cfg(not(target_os = "android"))]
    fn selects_io_catch(&self) -> bool {
        #[cfg(target_os = "android")]
        if let Self::Io(error) = self {
            if let Some(original) = error.get_ref().and_then(|source|
                source.downcast_ref::<writer::OriginalWriteFailure>()) {
                return native_throwable_sdk::has_catch_membership(&original.0,
                    native_throwable_sdk::CatchMembership::IOException);
            }
        }
        matches!(self, Self::Io(error) if native_atomic_file::is_io_error(error))
    }
}
type WriteResult<T> = Result<T, ShortcutWriteError>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ShortcutStoreDiagnostic {
    /// DE global-state recovery exhausted its readable candidates.  API-34 keeps the service
    /// alive with the default reset time after `loadBaseStateLocked()` fails; the next scheduled
    /// base-state write can repair the owner file.
    GlobalLoadFailed {
        path: PathBuf,
        error: String,
    },
    Restored {
        path: PathBuf,
        source: ReadSource,
    },
    Discarded {
        path: PathBuf,
        source: ReadSource,
        error: String,
    },
    NonFatalWrite {
        path: PathBuf,
        error: String,
    },
    BitmapWaitTimedOut,
}

#[derive(Clone, Debug)]
pub struct ShortcutPaths {
    data_root: PathBuf,
}

impl ShortcutPaths {
    pub fn under_data_directory(data_root: impl Into<PathBuf>) -> Self {
        Self {
            data_root: data_root.into(),
        }
    }

    pub fn system_directory(&self) -> PathBuf {
        self.data_root.join("system")
    }

    pub fn global_file(&self) -> PathBuf {
        self.system_directory().join("shortcut_service.xml")
    }

    pub fn user_directory(&self, user_id: u32) -> PathBuf {
        self.data_root
            .join("system_ce")
            .join(user_id.to_string())
            .join("shortcut_service")
    }

    pub fn user_file(&self, user_id: u32) -> PathBuf {
        self.user_directory(user_id).join("shortcuts.xml")
    }

    pub fn package_file(&self, user_id: u32, package_name: &str) -> PathBuf {
        self.user_directory(user_id)
            .join("packages")
            .join(format!("{package_name}.xml"))
    }

    pub fn launcher_file(
        &self,
        owner_user_id: u32,
        launcher_package: &str,
        launcher_user_id: u32,
    ) -> PathBuf {
        self.user_directory(owner_user_id)
            .join("launchers")
            .join(format!("{launcher_package}{launcher_user_id}.xml"))
    }

    pub fn bitmap_directory(&self, user_id: u32, package_name: &str) -> PathBuf {
        self.user_directory(user_id)
            .join("bitmaps")
            .join(package_name)
    }

    fn resilient(path: PathBuf) -> ResilientFileSet {
        ResilientFileSet::new(
            path.clone(),
            appended(&path, ".backup"),
            appended(&path, ".reservecopy"),
        )
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn load_global(&self) -> Result<(i64, Vec<ShortcutStoreDiagnostic>), ShortcutError> {
        let path = self.global_file();
        let outcome = Self::resilient(path.clone())
            .read_with(|mut file| {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                parse_global(&bytes)
            })
            .map_err(|error| match error {
                crate::native_pm_resilient_file::ResilientReadError::Open { cause, .. }
                    | crate::native_pm_resilient_file::ResilientReadError::RemoveCorrupt { cause, .. } =>
                    ShortcutError::from(cause),
            })?;
        let mut diagnostics = outcome
            .discarded
            .into_iter()
            .map(|item| ShortcutStoreDiagnostic::Discarded {
                path: path.clone(),
                source: item.source,
                error: item.error,
            })
            .collect::<Vec<_>>();
        if let Some(source) = outcome.source.filter(|source| *source != ReadSource::Main) {
            diagnostics.push(ShortcutStoreDiagnostic::Restored { path, source });
        }
        Ok((outcome.value.unwrap_or(0), diagnostics))
    }

    pub(in crate::native_shortcut_state) fn save_global(
        &self,
        raw_last_reset_time: i64,
    ) -> Result<Vec<ShortcutStoreDiagnostic>, ShortcutError> {
        let path = self.global_file();
        let outcome = Self::resilient(path.clone())
            .write_with(MODE_0771, |file| write_global(file, raw_last_reset_time))?;
        Ok(write_diagnostics(
            path,
            outcome.reserve_copy_error,
            outcome.integrity_error,
        ))
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_shortcut_state) fn stream_file(&self, user: Option<u32>)
        -> Result<crate::native_pm_resilient_file::ResilientAtomicFile, ShortcutError> {
        let path = user.map_or_else(|| self.global_file(), |user| self.user_file(user));
        crate::native_pm_resilient_file::ResilientAtomicFile::new(&path, &appended(&path, ".backup"),
            &appended(&path, ".reservecopy"), MODE_0771 as i32,
            if user.is_some() { "user shortcut" } else { "base shortcut" }).map_err(ShortcutError::Original)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_shortcut_state) fn write_user_stream(&self, output: impl Write,
        source: impl FnOnce() -> Result<ShortcutUser, ShortcutError>,
        items: &mut dyn FnMut(&ShortcutUser) -> Result<(), ShortcutError>) -> Result<(), ShortcutError> {
        write_user_source(output, source, false, items).map_err(ShortcutWriteError::into_shortcut)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_shortcut_state) fn write_global_stream(&self, mut output: impl Write, raw: impl FnOnce() -> i64)
        -> Result<(), ShortcutError> {
        let mut writer = Writer::new(&mut output)?;
        writer.start_document()?;
        writer.start_tag("root")?;
        writer.start_tag("last_reset_time")?;
        writer.attribute_long("value", raw())?;
        writer.end_tag("last_reset_time")?;
        writer.end_tag("root")?;
        writer.end_document()?;
        Ok(())
    }

    pub(in crate::native_shortcut_state) fn load_user(
        &self,
        user_id: u32,
        new_user: &mut dyn FnMut() -> Result<ShortcutUser, ShortcutError>,
        new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>,
        embedded_items: &mut dyn FnMut() -> Result<(), ShortcutError>,
        clock: &dyn Fn() -> i64,
    ) -> Result<(Option<ShortcutUser>, Vec<ShortcutStoreDiagnostic>), ShortcutError> {
        #[cfg(target_os = "android")]
        { self.load_user_native(user_id, new_user, new_package, embedded_items, clock) }
        #[cfg(not(target_os = "android"))]
        {
        let path = self.user_file(user_id);
        let outcome = Self::resilient(path.clone())
            .read_with(|mut file| {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).map_err(ShortcutError::from)?;
                // ShortcutUser.loadFromXml constructs the user at the matching root before
                // reading any of its attributes. Constructor Exception follows failRead/retry;
                // Error/opaque protocol failure leaves the file alone and escapes the catch.
                let parsed = parse_user_header_constructed(&bytes, new_user, new_package,
                    embedded_items, clock, false);
                match parsed {
                    Ok(user) => Ok(Ok(user)),
                    Err(ShortcutError::Original(cause)) if !native_throwable_sdk::is_exception(&cause) =>
                        Ok(Err(ShortcutError::Original(cause))),
                    Err(error @ ShortcutError::Dependency(_)) => Ok(Err(error)),
                    Err(error) => Err(error),
                }
            })
            .map_err(|error| match error {
                crate::native_pm_resilient_file::ResilientReadError::Open { cause, .. }
                    | crate::native_pm_resilient_file::ResilientReadError::RemoveCorrupt { cause, .. } => ShortcutError::from(cause),
            })?;
        let mut diagnostics = outcome
            .discarded
            .into_iter()
            .map(|item| ShortcutStoreDiagnostic::Discarded {
                path: path.clone(),
                source: item.source,
                error: item.error,
            })
            .collect::<Vec<_>>();
        if let Some(source) = outcome.source.filter(|source| *source != ReadSource::Main) {
            diagnostics.push(ShortcutStoreDiagnostic::Restored { path, source });
        }
        let Some(mut user) = outcome.value.transpose()? else {
            return Ok((None, diagnostics));
        };

        if user.packages.is_empty() && user.launchers.is_empty() {
            for file in xml_files(&self.user_directory(user_id).join("packages"))? {
                match read_atomic_node(&file).map_err(ShortcutError::from)
                    .and_then(|node| parse_package(&node, user_id, false, new_package))
                {
                    Ok(package) => {
                        user.packages.insert(package.package_name.clone(), ShortcutPackageObject::new(package));
                    }
                    Err(error @ ShortcutError::Dependency(_)) => return Err(error),
                    Err(ShortcutError::Original(cause)) if !native_throwable_sdk::is_exception(&cause) =>
                        return Err(ShortcutError::Original(cause)),
                    Err(error) => diagnostics.push(ShortcutStoreDiagnostic::Discarded {
                        path: file,
                        source: ReadSource::Main,
                        error: error.to_string(),
                    }),
                }
            }
            for file in xml_files(&self.user_directory(user_id).join("launchers"))? {
                match read_atomic_node(&file).and_then(|node| parse_launcher(&node, user_id, false))
                {
                    Ok(launcher) => {
                        user.launchers.insert(
                            (launcher.package_user_id, launcher.package_name.clone()),
                            launcher,
                        );
                    }
                    Err(error) => diagnostics.push(ShortcutStoreDiagnostic::Discarded {
                        path: file,
                        source: ReadSource::Main,
                        error: error.to_string(),
                    }),
                }
            }
        }
        Ok((Some(user), diagnostics))
        }
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn save_user_header<G>(
        &self,
        user_id: u32,
        enter: impl FnOnce() -> G,
        source: impl FnOnce() -> Result<ShortcutUser, ShortcutError>,
        items: &mut dyn FnMut(&ShortcutUser) -> Result<(), ShortcutError>,
    ) -> Result<Vec<ShortcutStoreDiagnostic>, ShortcutError> {
        let path = self.user_file(user_id);
        let file_set = Self::resilient(path.clone());
        let owner = enter();
        let mut pending = file_set.start_write_with_error_reporter(MODE_0771, |_| {})?;
        if let Err(error) = write_user_source(pending.output(), source, false, items) {
            if error.selects_io_catch() { pending.fail(); }
            return Err(error.into_shortcut());
        }
        // Original saveUser releases Service.mLock before finishWrite/sync.
        drop(owner);
        let outcome = pending.finish_with_error_reporter(|_| {})?;
        Ok(write_diagnostics(
            path,
            outcome.reserve_copy_error,
            outcome.integrity_error,
        ))
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn save_package(&self, package: &ShortcutPackage) -> Result<(), ShortcutError> {
        let path = self.package_file(package.package_user_id, &package.package_name);
        write_atomic(&path, |file| write_package(file, package, false))?;
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn save_launcher(&self, launcher: &ShortcutLauncher) -> Result<(), ShortcutError> {
        let path = self.launcher_file(
            launcher.owner_user_id,
            &launcher.package_name,
            launcher.package_user_id,
        );
        write_atomic(&path, |file| write_launcher(file, launcher, false).map_err(ShortcutWriteError::from))?;
        Ok(())
    }

    pub(in crate::native_shortcut_state) fn delete_package(&self, user_id: u32, package_name: &str) -> io::Result<()> {
        let _ = FilePath::from_native_path(&self.package_file(user_id, package_name))?.delete()?;
        Ok(())
    }

    pub(in crate::native_shortcut_state) fn delete_launcher(
        &self,
        owner_user_id: u32,
        package_name: &str,
        launcher_user_id: u32,
    ) -> io::Result<()> {
        let _ = FilePath::from_native_path(&self.launcher_file(owner_user_id, package_name, launcher_user_id))?.delete()?;
        Ok(())
    }

    pub(in crate::native_shortcut_state) fn delete_user(&self, user_id: u32) -> Result<(), ShortcutError> {
        let path = self.user_directory(user_id);
        if path.exists() {
            fs::remove_dir_all(path)?;
        }
        Ok(())
    }

    /// API-34 ShortcutUser.saveToXml deletes the split package/launcher directories before
    /// rewriting every current item. This removes stale files left by a prior package mutation or
    /// interrupted migration from the legacy embedded format.
    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn clear_package_item_directories(&self, user_id: u32) -> Result<(), ShortcutError> {
        for directory in [
            self.user_directory(user_id).join("packages"),
            self.user_directory(user_id).join("launchers"),
        ] {
            match fs::remove_dir_all(directory) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    pub(in crate::native_shortcut_state) fn backup_user(&self, user: &ShortcutUser) -> Result<Vec<u8>, ShortcutError> {
        let mut output = Vec::new();
        write_user_header(&mut output, user, true).map_err(ShortcutWriteError::into_shortcut)?;
        Ok(output)
    }

    pub(in crate::native_shortcut_state) fn parse_backup(
        &self,
        payload: &[u8],
        user_id: u32,
        now: i64,
    ) -> Result<ShortcutUser, ShortcutError> {
        parse_user_header(payload, user_id, now)
    }
}

fn appended(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

fn write_diagnostics(
    path: PathBuf,
    reserve: Option<String>,
    integrity: Option<String>,
) -> Vec<ShortcutStoreDiagnostic> {
    reserve
        .into_iter()
        .chain(integrity)
        .map(|error| ShortcutStoreDiagnostic::NonFatalWrite {
            path: path.clone(),
            error,
        })
        .collect()
}

fn xml_files(directory: &Path) -> Result<Vec<PathBuf>, ShortcutError> {
    let directory = FilePath::from_native_path(directory)?;
    if !directory.exists().map_err(|cause|
        ShortcutError::from(native_file_path_client::OperationError::from(cause).into_io()))? {
        return Ok(Vec::new());
    }
    let files = directory.list_files().map_err(|cause|
        ShortcutError::from(native_file_path_client::OperationError::from(cause).into_io()))?;
    // After exists(), enhanced-for dereferences the original listFiles array:
    // null is NPE, not an empty directory. Preserve its order and every entry.
    let files = files.ok_or_else(|| ShortcutError::Original(native_throwable_sdk::null_pointer_failure()))?;
    files.into_iter().map(|file| {
        String::from_utf16(file.as_utf16()).map(PathBuf::from).map_err(|_| ShortcutError::Dependency(
            "NativeBoundary: Shortcut persistent filename has unpaired UTF-16".into()))
    }).collect()
}

#[cfg(not(target_os = "android"))]
fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut native_atomic_file::ScopedOutput) -> WriteResult<()>,
) -> Result<(), ShortcutError> {
    let (mut file, _) = start_atomic_write(path)?;
    if let Err(error) = write(&mut file).and_then(|()| file.flush().map_err(ShortcutWriteError::from))
        .and_then(|()| native_atomic_file::finish_atomic_write(path, &file).map_err(ShortcutWriteError::from)) {
        if error.selects_io_catch() { native_atomic_file::fail_atomic_write(path, &file)?; }
        return Err(error.into_shortcut());
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn read_atomic_node(path: &Path) -> io::Result<Node> {
    let mut file = open_atomic_read(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    parse_document(&bytes)
}

#[derive(Clone, Debug, PartialEq)]
struct Node {
    name: String,
    attributes: BTreeMap<String, AttributeValue>,
    children: Vec<NodeContent>,
}

#[derive(Clone, Debug, PartialEq)]
enum NodeContent {
    Element(Node),
    Text(String),
}

fn parse_document(bytes: &[u8]) -> io::Result<Node> {
    if bytes.starts_with(ABX_MAGIC) {
        parse_abx(bytes)
    } else {
        parse_text(bytes)
    }
}

fn parse_abx(bytes: &[u8]) -> io::Result<Node> {
    let mut reader = AbxReader::new(Cursor::new(bytes))?;
    let mut stack = Vec::new();
    let mut root = None;
    loop {
        match reader.next_event()? {
            AbxEvent::Start(element) => stack.push(Node {
                name: element.name,
                attributes: element.attributes,
                children: Vec::new(),
            }),
            AbxEvent::Text(value) => stack
                .last_mut()
                .ok_or_else(|| invalid_data("ABX text outside root"))?
                .children
                .push(NodeContent::Text(value)),
            AbxEvent::End { name, .. } => {
                let node = stack
                    .pop()
                    .ok_or_else(|| invalid_data("ABX end outside root"))?;
                if node.name != name {
                    return Err(invalid_data("ABX end tag mismatch"));
                }
                attach(&mut stack, &mut root, node)?;
            }
            AbxEvent::EndDocument => break,
        }
    }
    if !stack.is_empty() {
        return Err(invalid_data("ABX document ended inside tag"));
    }
    root.ok_or_else(|| invalid_data("ABX document has no root"))
}

fn parse_text(bytes: &[u8]) -> io::Result<Node> {
    let mut stack = Vec::new();
    let mut root = None;
    for event in EventReader::new(Cursor::new(bytes)) {
        match event.map_err(|error| invalid_data(error.to_string()))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                let attributes = attributes
                    .into_iter()
                    .map(|attribute| {
                        (
                            attribute.name.local_name,
                            AttributeValue::String(attribute.value),
                        )
                    })
                    .collect();
                stack.push(Node {
                    name: name.local_name,
                    attributes,
                    children: Vec::new(),
                });
            }
            XmlEvent::Characters(value) | XmlEvent::CData(value) => {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(NodeContent::Text(value));
                }
            }
            XmlEvent::EndElement { name } => {
                let node = stack
                    .pop()
                    .ok_or_else(|| invalid_data("XML end outside root"))?;
                if node.name != name.local_name {
                    return Err(invalid_data("XML end tag mismatch"));
                }
                attach(&mut stack, &mut root, node)?;
            }
            _ => {}
        }
    }
    root.ok_or_else(|| invalid_data("XML document has no root"))
}

fn attach(stack: &mut [Node], root: &mut Option<Node>, node: Node) -> io::Result<()> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(NodeContent::Element(node));
    } else if root.replace(node).is_some() {
        return Err(invalid_data("multiple XML roots"));
    }
    Ok(())
}

fn children(node: &Node) -> impl Iterator<Item = &Node> {
    node.children.iter().filter_map(|content| match content {
        NodeContent::Element(child) => Some(child),
        NodeContent::Text(_) => None,
    })
}

fn string(node: &Node, name: &str) -> Option<String> {
    node.attributes.get(name)?.as_string()
}

fn i32_attr(node: &Node, name: &str) -> Option<i32> {
    node.attributes.get(name)?.as_i64().map(|value| value as i32)
}

fn i64_attr(node: &Node, name: &str) -> Option<i64> {
    node.attributes.get(name)?.as_i64()
}

fn bool_attr(node: &Node, name: &str) -> Option<bool> {
    node.attributes.get(name)?.as_i64().map(|value| value == 1)
}

fn bytes_attr(node: &Node, name: &str) -> Option<Vec<u8>> {
    node.attributes.get(name)?.as_bytes_hex()
}

fn write_global(mut output: impl Write, raw_last_reset_time: i64) -> io::Result<()> {
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    writer.start_tag("root")?;
    writer.start_tag("last_reset_time")?;
    writer.attribute_long("value", raw_last_reset_time)?;
    writer.end_tag("last_reset_time")?;
    writer.end_tag("root")?;
    writer.end_document()
}

#[cfg(not(target_os = "android"))]
fn parse_global(bytes: &[u8]) -> io::Result<i64> {
    let root = parse_document(bytes)?;
    if root.name != "root" {
        return Err(invalid_data("shortcut base state root is not <root>"));
    }
    let last_reset_time = children(&root)
        .find(|child| child.name == "last_reset_time")
        .and_then(|child| i64_attr(child, "value"))
        .unwrap_or(0);
    Ok(last_reset_time)
}

fn write_user_header(output: impl Write, user: &ShortcutUser, for_backup: bool) -> WriteResult<()> {
    write_user_source(output, || Ok(user.clone()), for_backup, &mut |_| Ok(()))
}

fn write_user_source(mut output: impl Write, source: impl FnOnce() -> Result<ShortcutUser, ShortcutError>,
    for_backup: bool, items: &mut dyn FnMut(&ShortcutUser) -> Result<(), ShortcutError>) -> WriteResult<()> {
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    let user = source()?;
    writer.start_tag("user")?;
    if for_backup {
        if let Some(fingerprint) = &user.restore_from_os_fingerprint {
            writer.attribute_string("restore-from-fp", fingerprint)?;
        }
        for launcher in user.launchers.values() {
            if launcher.package_user_id == user.user_id && launcher.package_info.backup_allowed {
                write_launcher_node(&mut writer, launcher, true)?;
            }
        }
        for package in user.packages.values() {
            let package = package.fields().clone();
            if package.package_user_id == user.user_id {
                write_package_node(&mut writer, &package, true)?;
            }
        }
    } else {
        if let Some(value) = user.known_locales.as_deref().filter(|value| !value.is_empty()) {
            writer.attribute_string("locales", value)?;
        }
        writer.attribute_long("last-app-scan-time2", user.last_app_scan_time)?;
        if let Some(value) = user.last_app_scan_os_fingerprint.as_deref().filter(|value| !value.is_empty()) {
            writer.attribute_string("last-app-scan-fp", value)?;
        }
        if let Some(fingerprint) = &user.restore_from_os_fingerprint {
            writer.attribute_string("restore-from-fp", fingerprint)?;
        }
        // Same output is still open; the non-backup path first deletes split
        // contents, then waits/saves launchers and packages before endTag/finish.
        items(&user)?;
    }
    writer.end_tag("user")?;
    writer.end_document().map_err(ShortcutWriteError::from)
}

fn parse_user_header(bytes: &[u8], user_id: u32, now: i64) -> Result<ShortcutUser, ShortcutError> {
    parse_user_header_constructed(bytes,
        &mut || Ok(ShortcutUser::new(user_id, String::new())),
        &mut |name, user| Ok(ShortcutPackage::new(name.into(), user, 0)), &mut || Ok(()), &|| now, true)
}

fn parse_user_header_constructed(bytes: &[u8], new_user: &mut dyn FnMut() -> Result<ShortcutUser, ShortcutError>,
    new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>,
    embedded_items: &mut dyn FnMut() -> Result<(), ShortcutError>, clock: &dyn Fn() -> i64,
    from_backup: bool) -> Result<ShortcutUser, ShortcutError> {
    let root = parse_document(bytes)?;
    if root.name != "user" {
        return Err(invalid_data("shortcut user state root is not <user>").into());
    }
    let mut user = new_user()?;
    let user_id = user.user_id;
    user.known_locales = string(&root, "locales");
    let scan_time = i64_attr(&root, "last-app-scan-time2").unwrap_or(0);
    let now = clock();
    user.last_app_scan_time = if scan_time < now { scan_time } else { 0 };
    user.last_app_scan_os_fingerprint = string(&root, "last-app-scan-fp");
    user.restore_from_os_fingerprint = string(&root, "restore-from-fp");
    let mut read_shortcut_items = false;
    for child in children(&root) {
        match child.name.as_str() {
            "package" => {
                let package = parse_package(child, user_id, from_backup, new_package)?;
                user.packages.insert(package.package_name.clone(), ShortcutPackageObject::new(package));
                read_shortcut_items = true;
            }
            "launcher-pins" => {
                let launcher = parse_launcher(child, user_id, from_backup)?;
                user.launchers.insert(
                    (launcher.package_user_id, launcher.package_name.clone()),
                    launcher,
                );
                read_shortcut_items = true;
            }
            _ => {}
        }
    }
    if read_shortcut_items { embedded_items()?; }
    Ok(user)
}

fn write_package(mut output: impl Write, package: &ShortcutPackage, backup: bool) -> WriteResult<()> {
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    write_package_node(&mut writer, package, backup)?;
    writer.end_document().map_err(ShortcutWriteError::from)
}

fn write_package_node(writer: &mut Writer<'_>,
    package: &ShortcutPackage,
    backup: bool,
) -> WriteResult<()> {
    if package.shortcuts.is_empty() && package.transient_shortcuts.is_empty()
        && package.share_targets.is_empty() && package.api_call_count == 0 {
        return Ok(());
    }
    writer.start_tag("package")?;
    writer.attribute_string("name", &package.package_name)?;
    writer.attribute_int("call-count", package.api_call_count as i32)?;
    writer.attribute_long("last-reset", package.last_reset_time)?;
    if !backup {
        writer.attribute_int("schema-version", if package.app_search_schema_up_to_date { 3 } else { 0 })?;
    }
    write_package_info(writer, &package.package_info, backup)?;
    for shortcut in package.shortcuts.values() {
        if !backup || (shortcut.has_flags(FLAG_PINNED) && shortcut.is_enabled()) {
            write_shortcut(
                writer,
                shortcut,
                backup,
                package.package_info.backup_allowed,
            )?;
        }
    }
    if !backup {
        for target in &package.share_targets {
            write_share_target(writer, target)?;
        }
    }
    writer.end_tag("package").map_err(ShortcutWriteError::from)
}

fn parse_package(node: &Node, user_id: u32, from_backup: bool,
    new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>) -> Result<ShortcutPackage, ShortcutError> {
    if node.name != "package" {
        return Err(invalid_data("shortcut package root is not <package>").into());
    }
    let package_name = string(node, "name").ok_or_else(|| invalid_data("package missing name"))?;
    let mut package = new_package(&package_name, user_id)?;
    package.api_call_count = i32_attr(node, "call-count").unwrap_or(0) as u32;
    package.last_reset_time = i64_attr(node, "last-reset").unwrap_or(0);
    package.app_search_schema_up_to_date = i32_attr(node, "schema-version").unwrap_or(0) == 3;
    for child in children(node) {
        match child.name.as_str() {
            "package-info" => package.package_info = parse_package_info(child, from_backup),
            "shortcut" => {
                let shortcut = parse_shortcut(child, &package_name, user_id, from_backup)?;
                package.shortcuts.insert(shortcut.id(), shortcut);
            }
            "share-target" => package.share_targets.push(parse_share_target(child)?),
            _ => {}
        }
    }
    Ok(package)
}

fn write_package_info(writer: &mut Writer<'_>,
    info: &ShortcutPackageInfo,
    _backup: bool,
) -> io::Result<()> {
    writer.start_tag("package-info")?;
    writer.attribute_long("version", info.version_code)?;
    writer.attribute_long("last_udpate_time", info.last_update_time)?;
    writer.attribute_boolean("allow-backup", info.backup_allowed)?;
    writer.attribute_boolean("allow-backup-initialized", info.backup_allowed_initialized)?;
    writer.attribute_long("bk_src_version", info.backup_source_version_code)?;
    writer.attribute_boolean("bk_src_backup-allowed", info.backup_source_backup_allowed)?;
    writer.attribute_boolean("shadow", info.shadow)?;
    for hash in &info.signatures {
        writer.start_tag("signature")?;
        writer.attribute_bytes_base64("hash", hash)?;
        writer.end_tag("signature")?;
    }
    writer.end_tag("package-info")
}

fn parse_package_info(node: &Node, from_backup: bool) -> ShortcutPackageInfo {
    let signatures = children(node)
        .filter(|child| child.name == "signature")
        .filter_map(|child| bytes_attr(child, "hash"))
        .collect();
    ShortcutPackageInfo {
        version_code: if from_backup { -1 } else { i64_attr(node, "version").unwrap_or(-1) },
        last_update_time: i64_attr(node, "last_udpate_time").unwrap_or(0),
        backup_allowed: false,
        backup_allowed_initialized: false,
        backup_source_version_code: i64_attr(node,
            if from_backup { "version" } else { "bk_src_version" }).unwrap_or(-1),
        backup_source_backup_allowed: bool_attr(node,
            if from_backup { "allow-backup" } else { "bk_src_backup-allowed" }).unwrap_or(true),
        signatures,
        shadow: from_backup || bool_attr(node, "shadow").unwrap_or(false),
    }
}

fn write_shortcut(writer: &mut Writer<'_>,
    shortcut: &ShortcutInfo,
    backup: bool,
    app_supports_backup: bool,
) -> WriteResult<()> {
    let details = !backup || app_supports_backup;
    writer.start_tag("shortcut")?;
    writer.attribute_string("id", &shortcut.id())?;
    if let Some(activity) = &shortcut.activity() {
        writer.attribute_string("activity", &flatten_component(activity))?;
    }
    attribute_string(writer, "title", shortcut.short_label().as_deref())?;
    writer.attribute_int("titleid", shortcut.short_label_resource_id() as i32)?;
    attribute_string(
        writer,
        "titlename",
        shortcut.short_label_resource_name().as_deref(),
    )?;
    attribute_string(
        writer,
        "splash-screen-theme-name",
        shortcut.starting_theme_resource_name().as_deref(),
    )?;
    attribute_string(writer, "text", shortcut.long_label().as_deref())?;
    writer.attribute_int("textid", shortcut.long_label_resource_id() as i32)?;
    attribute_string(
        writer,
        "textname",
        shortcut.long_label_resource_name().as_deref(),
    )?;
    if details {
        attribute_string(writer, "dmessage", shortcut.disabled_message().as_deref())?;
        writer.attribute_int("dmessageid", shortcut.disabled_message_resource_id() as i32)?;
        attribute_string(
            writer,
            "dmessagename",
            shortcut.disabled_message_resource_name().as_deref(),
        )?;
    }
    writer.attribute_int("disabled-reason", shortcut.disabled_reason())?;
    writer.attribute_long("timestamp", shortcut.last_changed_timestamp())?;
    attribute_string(writer, "locus-id", shortcut.locus_id().as_deref())?;
    if backup {
        let flags=shortcut.flags() & !(FLAG_HAS_ICON_FILE | FLAG_HAS_ICON_RES
            | FLAG_ICON_FILE_PENDING_SAVE | FLAG_DYNAMIC | FLAG_HAS_ICON_URI | FLAG_ADAPTIVE_BITMAP);
        writer.attribute_long("flags", flags as i32 as i64)?;
    } else {
        writer.attribute_int("rank", shortcut.rank() as i32)?;
        writer.attribute_long("flags", shortcut.flags() as i32 as i64)?;
        writer.attribute_int(
            "icon-res",
            shortcut.icon_resource_id() as i32,
        )?;
        attribute_string(
            writer,
            "icon-resname",
            shortcut.icon_resource_name().as_deref(),
        )?;
        attribute_string(writer, "bitmap-path", shortcut.bitmap_path().as_deref())?;
        attribute_string(writer, "icon-uri", shortcut.icon_uri().as_deref())?;
    }
    if details {
        let categories=shortcut.categories();
        if !categories.is_empty() {
            writer.start_tag("categories")?;
            writer.start_tag("string-array")?;
            writer.attribute_string("name", "categories")?;
            writer.attribute_typed_int("num", categories.len() as i32)?;
            for category in categories.iter() {
                writer.start_tag("item")?;
                #[cfg(target_os="android")]
                writer.attribute_string_utf16("value", category)?;
                #[cfg(not(target_os="android"))]
                writer.attribute_string("value", category)?;
                writer.end_tag("item")?;
            }
            writer.end_tag("string-array")?;
            writer.end_tag("categories")?;
        }
        if !backup {
            for person in &shortcut.persons() {
                writer.start_tag("person")?;
                attribute_string(writer, "name", person.name.as_deref())?;
                attribute_string(writer, "uri", person.uri.as_deref())?;
                attribute_string(writer, "key", person.key.as_deref())?;
                writer.attribute_boolean("is-bot", person.is_bot)?;
                writer.attribute_boolean("is-important", person.is_important)?;
                writer.end_tag("person")?;
            }
        }
        for intent in &shortcut.intents() {
            write_intent(writer, intent)?;
        }
        write_bundle(writer, "extras", &shortcut.extras())?;
        #[cfg(target_os = "android")]
        if !shortcut.capability_bindings().is_empty() {
            return Err(writer::unpaired("NativeBoundary: selected Shortcut XmlUtils capability map writer is not paired").into());
        }
        #[cfg(not(target_os = "android"))]
        for binding in &shortcut.capability_bindings() {
            writer.start_tag("capability")?;
            writer.attribute_string("name", &binding.capability)?;
            writer.attribute_string("parameter", &binding.parameter)?;
            for value in &binding.values {
                writer.start_tag("value")?;
                writer.attribute_string("value", value)?;
                writer.end_tag("value")?;
            }
            writer.end_tag("capability")?;
        }
    }
    writer.end_tag("shortcut").map_err(ShortcutWriteError::from)
}

fn parse_shortcut(
    node: &Node,
    package_name: &str,
    user_id: u32,
    from_backup: bool,
) -> Result<ShortcutInfo, ShortcutError> {
    let id = string(node, "id").ok_or_else(|| invalid_data("shortcut missing id"))?;
    let mut flags = i64_attr(node, "flags").unwrap_or(0) as u32;
    if from_backup {
        flags |= FLAG_SHADOW;
    }
    let mut disabled_reason = i32_attr(node, "disabled-reason").unwrap_or(0);
    if flags & FLAG_DISABLED != 0 && disabled_reason == DISABLED_REASON_NOT_DISABLED {
        disabled_reason = DISABLED_REASON_BY_APP;
    }
    let mut categories = crate::native_shortcut_state::ShortcutCategories::new();
    let mut intents = Vec::new();
    let mut persons = Vec::new();
    let mut extras = Bundle::new();
    let mut bindings = Vec::new();
    for child in children(node) {
        match child.name.as_str() {
            "category" => {
                #[cfg(target_os="android")]
                if let Some(value)=child.attributes.get("value").and_then(AttributeValue::as_utf16) {
                    categories.add(value);
                }
                #[cfg(not(target_os="android"))]
                if let Some(value) = string(child, "value") { categories.insert(value); }
            }
            "intent" => intents.push(parse_intent(child)?),
            "extras" => extras = parse_bundle(child),
            "person" => persons.push(Person {
                name: string(child, "name"),
                uri: string(child, "uri"),
                key: string(child, "key"),
                icon_png: bytes_attr(child, "icon"),
                is_bot: bool_attr(child, "is-bot").unwrap_or(false),
                is_important: bool_attr(child, "is-important").unwrap_or(false),
            }),
            "capability" => {
                let capability = string(child, "name").unwrap_or_default();
                let parameter = string(child, "parameter").unwrap_or_default();
                let values = children(child)
                    .filter(|value| value.name == "value")
                    .filter_map(|value| string(value, "value"))
                    .collect();
                bindings.push(CapabilityBinding {
                    capability,
                    parameter,
                    values,
                });
            }
            _ => {}
        }
    }
    // Original legacy attribute overrides the parsed list, not just an empty list.
    if let Some(legacy) = node.attributes.get("intent").and_then(AttributeValue::as_utf16) {
        intents.clear();
        intents.push(parse_stored_legacy_intent(&legacy)?);
    }
    // This is the actual persisted ShortcutInfo constructor. Its Intent
    // copying happens here; Save/list/map clones only retain this Object.
    #[cfg(target_os="android")]
    let intents=intents.iter().map(crate::native_shortcut_state::ShortcutIntent::copy_original)
        .collect::<Result<Vec<_>,_>>()?;
    Ok(ShortcutInfo::new(ShortcutFields {
        user_id,
        id,
        package_name: package_name.to_owned(),
        activity: string(node, "activity").and_then(|value| unflatten_component(&value)),
        short_label: string(node, "title"),
        long_label: string(node, "text"),
        disabled_message: string(node, "dmessage"),
        short_label_resource_id: i32_attr(node, "titleid").unwrap_or(0) as u32,
        long_label_resource_id: i32_attr(node, "textid").unwrap_or(0) as u32,
        disabled_message_resource_id: i32_attr(node, "dmessageid").unwrap_or(0) as u32,
        short_label_resource_name: string(node, "titlename"),
        long_label_resource_name: string(node, "textname"),
        disabled_message_resource_name: string(node, "dmessagename"),
        categories,
        intents,
        rank: i64_attr(node, "rank").unwrap_or(0) as i32 as u32,
        extras,
        last_changed_timestamp: i64_attr(node, "timestamp").unwrap_or(0),
        flags,
        icon: None,
        icon_resource_id: if from_backup { 0 } else { i32_attr(node, "icon-res").unwrap_or(0) as u32 },
        bitmap_path: if from_backup {
            None
        } else {
            string(node, "bitmap-path")
        },
        icon_resource_name: if from_backup {
            None
        } else {
            string(node, "icon-resname")
        },
        icon_uri: if from_backup {
            None
        } else {
            string(node, "icon-uri")
        },
        locus_id: string(node, "locus-id"),
        starting_theme_resource_name: string(node, "splash-screen-theme-name"),
        persons,
        capability_bindings: bindings,
        disabled_reason,
        excluded_surfaces: 0,
        implicit_rank: 0,
        rank_changed: false,
    }))
}

#[cfg(target_os = "android")]
fn write_intent(writer: &mut Writer<'_>, intent: &crate::native_shortcut_state::ShortcutIntent) -> WriteResult<()> {
    writer.start_tag("intent")?;
    // Original writeAttr(Intent) invokes the same Intent.toUri(0) AFTER startTag. The ABX
    // writer retains every UTF16 unit, including unpaired units in a received value.
    writer.attribute_string_utf16("intent-base", &intent.to_uri().map_err(ShortcutError::Original)?)?;
    // Selected manifest Intents have had no extras. Do not invent an empty PersistableBundle.
    writer.end_tag("intent").map_err(ShortcutWriteError::from)
}

#[cfg(target_os = "android")]
fn parse_intent(node: &Node) -> Result<crate::native_shortcut_state::ShortcutIntent, ShortcutError> {
    let base = node.attributes.get("intent-base").and_then(AttributeValue::as_utf16);
    let base=base.ok_or_else(||ShortcutError::Original(native_throwable_sdk::null_pointer_failure()))?;
    let original=crate::native_shortcut_state::ShortcutIntent::from_uri(&base).map_err(ShortcutError::Original)?;
    for child in children(node) {
        if child.name == "extras" {
            return Err(ShortcutError::Dependency(
                "NativeBoundary: Shortcut persisted Intent PersistableBundle restore is not paired".into()));
        }
    }
    Ok(original)
}

#[cfg(target_os = "android")]
fn parse_stored_legacy_intent(uri: &[u16]) -> Result<crate::native_shortcut_state::ShortcutIntent, ShortcutError> {
    crate::native_shortcut_state::ShortcutIntent::from_uri(uri).map_err(ShortcutError::Original)
}
#[cfg(not(target_os = "android"))]
fn parse_stored_legacy_intent(uri: &[u16]) -> Result<crate::native_shortcut_state::ShortcutIntent, ShortcutError> {
    let uri = String::from_utf16(uri).map_err(|_| invalid_data("host Shortcut Intent String input"))?;
    Ok(parse_legacy_intent(&uri))
}

#[cfg(not(target_os = "android"))]
fn write_intent(writer: &mut Writer<'_>, intent: &IntentSpec) -> io::Result<()> {
    writer.start_tag("intent")?;
    attribute_string(writer, "action", intent.action.as_deref())?;
    attribute_string(writer, "data", intent.data_uri.as_deref())?;
    attribute_string(writer, "type", intent.mime_type.as_deref())?;
    attribute_string(writer, "package", intent.package_name.as_deref())?;
    if let Some(component) = &intent.component {
        writer.attribute_string("component", &flatten_component(component))?;
    }
    writer.attribute_long("flags", intent.flags as i64)?;
    for category in &intent.categories {
        writer.start_tag("intent-category")?;
        writer.attribute_string("value", category)?;
        writer.end_tag("intent-category")?;
    }
    write_bundle(writer, "intent-extras", &intent.extras)?;
    writer.end_tag("intent")
}

#[cfg(not(target_os = "android"))]
fn parse_intent(node: &Node) -> io::Result<IntentSpec> {
    let base = string(node, "intent-base");
    let mut intent = base
        .as_deref()
        .map(parse_legacy_intent)
        .unwrap_or_else(IntentSpec::view);
    if string(node, "action").is_some() {
        intent.action = string(node, "action");
    }
    intent.data_uri = string(node, "data").or(intent.data_uri);
    intent.mime_type = string(node, "type").or(intent.mime_type);
    intent.package_name = string(node, "package").or(intent.package_name);
    intent.component = string(node, "component")
        .and_then(|value| unflatten_component(&value))
        .or(intent.component);
    intent.flags = i64_attr(node, "flags").unwrap_or(intent.flags as i64) as u32;
    for child in children(node) {
        match child.name.as_str() {
            "intent-category" => {
                if let Some(category) = string(child, "value") {
                    intent.categories.insert(category);
                }
            }
            "intent-extras" => intent.extras = parse_bundle(child),
            _ => {}
        }
    }
    Ok(intent)
}

#[cfg(not(target_os = "android"))]
fn parse_legacy_intent(uri: &str) -> IntentSpec {
    let mut intent = IntentSpec::view();
    intent.data_uri = Some(uri.to_owned());
    intent
}

fn write_bundle(writer: &mut Writer<'_>, tag: &str, bundle: &Bundle) -> io::Result<()> {
    if bundle.is_empty() {
        return Ok(());
    }
    #[cfg(target_os = "android")]
    { let _ = (writer, tag); Err(writer::unpaired(
        "NativeBoundary: selected Shortcut PersistableBundle XML writer is not paired")) }
    #[cfg(not(target_os = "android"))]
    {
    writer.start_tag(tag)?;
    for (key, value) in bundle {
        writer.start_tag("entry")?;
        writer.attribute_string("key", key)?;
        match value {
            Value::Null => writer.attribute_int("type", 0)?,
            Value::String(value) => {
                writer.attribute_int("type", 1)?;
                writer.attribute_string("string", value)?;
            }
            Value::Long(value) => {
                writer.attribute_int("type", 2)?;
                writer.attribute_long("long", *value)?;
            }
            Value::Boolean(value) => {
                writer.attribute_int("type", 3)?;
                writer.attribute_boolean("bool", *value)?;
            }
            Value::Bytes(value) => {
                writer.attribute_int("type", 4)?;
                writer.attribute_bytes_base64("bytes", value)?;
            }
            Value::StringArray(values) => {
                writer.attribute_int("type", 5)?;
                for value in values {
                    writer.start_tag("value")?;
                    writer.attribute_string("value", value)?;
                    writer.end_tag("value")?;
                }
            }
        }
        writer.end_tag("entry")?;
    }
    writer.end_tag(tag)
    }
}

fn parse_bundle(node: &Node) -> Bundle {
    children(node)
        .filter(|entry| entry.name == "entry")
        .filter_map(|entry| {
            let key = string(entry, "key")?;
            let value = match i32_attr(entry, "type").unwrap_or(1) {
                0 => Value::Null,
                1 => Value::String(string(entry, "string").unwrap_or_default()),
                2 => Value::Long(i64_attr(entry, "long").unwrap_or(0)),
                3 => Value::Boolean(bool_attr(entry, "bool").unwrap_or(false)),
                4 => Value::Bytes(bytes_attr(entry, "bytes").unwrap_or_default()),
                5 => Value::StringArray(
                    children(entry)
                        .filter(|value| value.name == "value")
                        .filter_map(|value| string(value, "value"))
                        .collect(),
                ),
                _ => return None,
            };
            Some((key, value))
        })
        .collect()
}

fn write_share_target(writer: &mut Writer<'_>, target: &ShareTarget) -> io::Result<()> {
    #[cfg(target_os = "android")]
    { let _ = (writer, target); Err(writer::unpaired(
        "NativeBoundary: selected Shortcut ShareTargetInfo XML writer is not paired")) }
    #[cfg(not(target_os = "android"))]
    {
    writer.start_tag("share-target")?;
    writer.attribute_string("targetClass", &flatten_component(&target.target_class))?;
    for category in &target.categories {
        writer.start_tag("category")?;
        writer.attribute_string("name", category)?;
        writer.end_tag("category")?;
    }
    for mime_type in &target.mime_types {
        writer.start_tag("data")?;
        writer.attribute_string("mimeType", mime_type)?;
        writer.end_tag("data")?;
    }
    writer.end_tag("share-target")
    }
}

fn parse_share_target(node: &Node) -> io::Result<ShareTarget> {
    let target_class = string(node, "targetClass")
        .and_then(|value| unflatten_component(&value))
        .ok_or_else(|| invalid_data("share-target missing targetClass"))?;
    let mut target = ShareTarget {
        target_class,
        categories: BTreeSet::new(),
        schemes: BTreeSet::new(),
        hosts: BTreeSet::new(),
        ports: BTreeSet::new(),
        paths: BTreeSet::new(),
        path_patterns: BTreeSet::new(),
        path_prefixes: BTreeSet::new(),
        mime_types: BTreeSet::new(),
    };
    for child in children(node) {
        if child.name == "category" {
            if let Some(value) = string(child, "name") {
                target.categories.insert(value);
            }
        } else if child.name == "data" {
            insert_optional(&mut target.schemes, string(child, "scheme"));
            insert_optional(&mut target.hosts, string(child, "host"));
            insert_optional(&mut target.ports, string(child, "port"));
            insert_optional(&mut target.paths, string(child, "path"));
            insert_optional(&mut target.path_patterns, string(child, "pathPattern"));
            insert_optional(&mut target.path_prefixes, string(child, "pathPrefix"));
            insert_optional(&mut target.mime_types, string(child, "mimeType"));
        }
    }
    Ok(target)
}

fn write_launcher(mut output: impl Write, launcher: &ShortcutLauncher, backup: bool) -> io::Result<()> {
    let mut writer = Writer::new(&mut output)?;
    writer.start_document()?;
    write_launcher_node(&mut writer, launcher, backup)?;
    writer.end_document()
}

fn write_launcher_node(writer: &mut Writer<'_>,
    launcher: &ShortcutLauncher,
    backup: bool,
) -> io::Result<()> {
    if launcher.pinned_shortcuts.is_empty() || (backup && !launcher.package_info.backup_allowed) {
        return Ok(());
    }
    writer.start_tag("launcher-pins")?;
    writer.attribute_string("package-name", &launcher.package_name)?;
    writer.attribute_int("launcher-user", launcher.package_user_id as i32)?;
    write_package_info(writer, &launcher.package_info, backup)?;
    for ((package_user_id, package_name), ids) in &launcher.pinned_shortcuts {
        if backup && *package_user_id != launcher.owner_user_id {
            continue;
        }
        writer.start_tag("package")?;
        writer.attribute_string("package-name", package_name)?;
        writer.attribute_int("package-user", *package_user_id as i32)?;
        for id in ids {
            writer.start_tag("pin")?;
            writer.attribute_string("value", id)?;
            writer.end_tag("pin")?;
        }
        writer.end_tag("package")?;
    }
    writer.end_tag("launcher-pins")
}

fn parse_launcher(
    node: &Node,
    owner_user_id: u32,
    from_backup: bool,
) -> io::Result<ShortcutLauncher> {
    if node.name != "launcher-pins" {
        return Err(invalid_data("launcher root is not <launcher-pins>"));
    }
    let package_name = string(node, "package-name")
        .ok_or_else(|| invalid_data("launcher missing package name"))?;
    let package_user_id = if from_backup {
        owner_user_id
    } else {
        i32_attr(node, "launcher-user")
            .unwrap_or(owner_user_id as i32)
            as u32
    };
    let mut launcher = ShortcutLauncher::new(package_name, package_user_id, owner_user_id);
    for child in children(node) {
        match child.name.as_str() {
            "package-info" => launcher.package_info = parse_package_info(child, from_backup),
            "package" => {
                let Some(target_package) = string(child, "package-name") else { continue };
                let target_user = if from_backup {
                    owner_user_id
                } else {
                    i32_attr(child, "package-user")
                        .unwrap_or(owner_user_id as i32)
                        as u32
                };
                let ids = children(child)
                    .filter(|pin| pin.name == "pin")
                    .filter_map(|pin| string(pin, "value"))
                    .collect();
                launcher
                    .pinned_shortcuts
                    .insert((target_user, target_package), ids);
            }
            _ => {}
        }
    }
    Ok(launcher)
}

fn attribute_string(writer: &mut Writer<'_>,
    name: &str,
    value: Option<&str>,
) -> io::Result<()> {
    if let Some(value) = value {
        writer.attribute_string(name, value)?;
    }
    Ok(())
}

fn flatten_component(component: &ComponentName) -> String {
    format!("{}/{}", component.package_name, component.class_name)
}

fn unflatten_component(value: &str) -> Option<ComponentName> {
    let (package_name, class_name) = value.split_once('/')?;
    Some(ComponentName {
        package_name: package_name.to_owned(),
        class_name: class_name.to_owned(),
    })
}

fn insert_optional(target: &mut BTreeSet<String>, value: Option<String>) {
    if let Some(value) = value {
        target.insert(value);
    }
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(native_services_image)]
use native_framework::native_atomic_file;
