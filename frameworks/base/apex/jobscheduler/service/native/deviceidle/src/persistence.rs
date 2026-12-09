// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleController-owned `/data/system/deviceidle.xml` persistence.

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
#[cfg(target_family = "unix")]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use native_handler_runtime::CallbackFailure;
use native_xml::{Event, ResolvedReader};

pub(in crate::native_device_idle) enum ConfigEntry {
    User(String),
    RemoveSystem(Option<String>),
}

/// The parser's original selective catch, separated from failures escaping its body. An
/// already-produced Throwable is transferred with its same object/readout, not rebuilt.
pub(in crate::native_device_idle) struct EntryFailure { failure: CallbackFailure, caught: bool }
impl EntryFailure {
    pub(in crate::native_device_idle) fn null_pointer(failure: CallbackFailure) -> Self { Self { failure, caught: true } }
    pub(in crate::native_device_idle) fn from_status(status: binder::Status) -> Self {
        let caught = matches!(status.exception_code(), binder::ExceptionCode::NULL_POINTER
            | binder::ExceptionCode::ILLEGAL_STATE) || status.local_exception().and_then(|original| unsafe {
                original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
                    .and_then(|readout| readout.root_view.or(readout.leaf_view))
                    .and_then(|read| read(original.object()).description.as_ref())
            }).and_then(|description| description.class_name()).map_or(false, caught_class);
        Self { failure: native_binder_death::failure::status_to_callback_failure(status), caught }
    }
}

// Same actual XML/stream producer through the owner's error boundary. A
// CallbackFailure already supplied by KXml is never boxed as an opaque error;
// older FIS carriers keep their original readout and ownership too.
fn parser_failure(error:io::Error)->CallbackFailure{
    if let Some(original)=error.get_ref().and_then(|source|source.downcast_ref::<CallbackFailure>()){return original.clone();}
    match native_xml::into_uncaught(error){Ok(original)=>unsafe{CallbackFailure::from_uncaught(original)},Err(error)=>CallbackFailure::new(error)}
}

fn caught_class(class: &str) -> bool {
    matches!(class, "java.lang.IllegalStateException" | "java.lang.NullPointerException"
        | "java.lang.NumberFormatException" | "java.lang.IndexOutOfBoundsException"
        | "java.lang.ArrayIndexOutOfBoundsException" | "java.lang.StringIndexOutOfBoundsException")
}

enum ReadFailure { Input(io::Error), Entry(EntryFailure), NoStart }
impl ReadFailure {
    fn caught(&self) -> bool {
        match self {
            Self::Input(error) if matches!(native_xml::file_exception(error),Some(native_xml::FileException::XmlPullParser|native_xml::FileException::Io))=>true,
            Self::Input(error)=>{
                use native_throwable_text_abi::CatchMembership as Catch;
                let declared=native_xml::exception_readout(error).and_then(|readout|unsafe{readout.root()})
                    .and_then(|root|unsafe{root.description.as_ref()}).and_then(|description|description.catch_membership());
                matches!(declared,Some(Catch::IllegalState|Catch::Cancellation|Catch::NullPointer|Catch::NumberFormat|Catch::IndexOutOfBounds|Catch::ArrayIndexOutOfBounds))
                    || error.get_ref().and_then(|source|source.downcast_ref::<file_stream::Error>())
                        .map_or(false,|error|error.is_io()||error.description().class_name().map_or(false,caught_class))
            },
            Self::Entry(error) => error.caught,
            Self::NoStart => true,
        }
    }
    fn into_callback(self) -> CallbackFailure {
        match self {
            Self::Input(error) => parser_failure(error),
            Self::Entry(error) => error.failure,
            Self::NoStart => unreachable!("original IllegalStateException is caught here"),
        }
    }
}
impl std::fmt::Display for ReadFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(error) => std::fmt::Display::fmt(error, out),
            Self::Entry(error) => std::fmt::Display::fmt(&error.failure, out),
            Self::NoStart => out.write_str("java.lang.IllegalStateException: no start tag found"),
        }
    }
}

fn warning(message: &str) {
    native_log_output::warning_record(native_log_output::SYSTEM, "DeviceIdleController", message);
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::native_device_idle) struct PersistedDeviceIdleConfig {
    pub(in crate::native_device_idle) user_allowlisted_packages: Vec<String>,
    pub(in crate::native_device_idle) removed_system_allowlisted_packages: Vec<String>,
}

pub(in crate::native_device_idle) struct DeviceIdleConfigStore {
    path: PathBuf,
}

impl DeviceIdleConfigStore {
    pub(in crate::native_device_idle) fn new(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
        }
    }

    /// Legacy, unregistered full-runtime diagnostic adapter. The registered owner below uses
    /// read_with and applies each entry immediately; neither entry point has a private parser.
    pub(in crate::native_device_idle) fn read(&self) -> Result<PersistedDeviceIdleConfig, String> {
        let mut config = PersistedDeviceIdleConfig::default();
        self.read_with(|| Ok(()), |_, entry| {
            collect_entry(&mut config, entry);
            Ok(())
        }).map_err(|error| error.to_string())?;
        Ok(config)
    }

    /// Original readConfigFileLocked: caller holds DeviceIdle.this and has already cleared
    /// the user map. openRead catches only FileNotFound; PackageManager lookup occurs after
    /// setInput and outside the inner selective catch. No ABX sniff/reopen/copy is performed.
    pub(in crate::native_device_idle) fn read_with<P>(&self,
        package_manager: impl FnOnce() -> Result<P, CallbackFailure>,
        mut apply: impl FnMut(&P, ConfigEntry) -> Result<(), EntryFailure>,
    ) -> Result<(), CallbackFailure> {
        let input = match native_atomic_file::open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if native_atomic_file::is_file_not_found(&error) => return Ok(()),
            Err(error) => return Err(parser_failure(error)),
        };
        let pending = (|| {
            // FIS clone retains the same stream/FD/cursor. The parser releases that retain
            // before the original finally-close below; no independently opened input exists.
            let mut parser = match ResolvedReader::from_utf8_input(&input.0) {
                Ok(parser) => parser,
                // Original setInput XmlPullParserException catch is silent.
                Err(error) if native_xml::is_text_parse_error(&error) => return Ok(()),
                Err(error) => return Err(parser_failure(error)),
            };
            let package = package_manager()?;
            match read_entries(&mut parser, |entry| apply(&package, entry)) {
                Ok(()) => Ok(()),
                Err(error) if error.caught() => {
                    warning(&format!("Failed parsing config {error}"));
                    Ok(())
                }
                Err(error) => Err(error.into_callback()),
            }
        })();
        // Manual Java finally, not try-with-resources: IOException is ignored, but an
        // unchecked close would replace (not suppress onto) the pending body failure.
        if let Err(error) = input.close() {
            if !error.is_io() { return Err(parser_failure(error.into_io())); }
        }
        pending
    }

    /// Writes one complete generation through `<base>.new`, syncs it, atomically renames it to
    /// the AOSP filename, and syncs the parent directory. A failed generation is never published.
    pub(in crate::native_device_idle) fn write(&self, config: &PersistedDeviceIdleConfig) -> Result<(), String> {
        self.restore_legacy_backup()?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "DeviceIdle config has no parent directory".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| {
            format!(
                "create DeviceIdle config directory {}: {error}",
                parent.display()
            )
        })?;
        let pending = appended_path(&self.path, ".new");
        let result = (|| {
            let mut options = OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(target_family = "unix")]
            options.mode(0o600);
            let mut output = options.open(&pending).map_err(|error| {
                format!(
                    "start DeviceIdle config write {}: {error}",
                    pending.display()
                )
            })?;
            output
                .write_all(serialize_config(config).as_bytes())
                .map_err(|error| {
                    format!("write DeviceIdle config {}: {error}", pending.display())
                })?;
            output.sync_all().map_err(|error| {
                format!("sync DeviceIdle config {}: {error}", pending.display())
            })?;
            drop(output);
            fs::rename(&pending, &self.path).map_err(|error| {
                format!("publish DeviceIdle config {}: {error}", self.path.display())
            })?;
            File::open(parent)
                .and_then(|directory| directory.sync_all())
                .map_err(|error| {
                    format!(
                        "sync DeviceIdle config directory {}: {error}",
                        parent.display()
                    )
                })
        })();
        if result.is_err() {
            let _ = fs::remove_file(&pending);
        }
        result
    }

    fn restore_legacy_backup(&self) -> Result<(), String> {
        let backup = appended_path(&self.path, ".bak");
        if !backup.exists() {
            return Ok(());
        }
        if self.path.exists() {
            fs::remove_file(&self.path).map_err(|error| {
                format!(
                    "remove stale DeviceIdle config {}: {error}",
                    self.path.display()
                )
            })?;
        }
        fs::rename(&backup, &self.path).map_err(|error| {
            format!(
                "restore DeviceIdle config backup {}: {error}",
                backup.display()
            )
        })
    }
}

fn appended_path(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

fn serialize_config(config: &PersistedDeviceIdleConfig) -> String {
    let mut xml =
        String::from("<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<config>\n");
    for package_name in &config.user_allowlisted_packages {
        xml.push_str("  <wl n=\"");
        xml.push_str(&escape_attribute(package_name));
        xml.push_str("\" />\n");
    }
    for package_name in &config.removed_system_allowlisted_packages {
        xml.push_str("  <un-wl n=\"");
        xml.push_str(&escape_attribute(package_name));
        xml.push_str("\" />\n");
    }
    xml.push_str("</config>\n");
    xml
}

fn read_entries(parser: &mut ResolvedReader,
    mut apply: impl FnMut(ConfigEntry) -> Result<(), EntryFailure>,
) -> Result<(), ReadFailure> {
    // Original accepts any first start tag; <config> is a writer choice, not a read gate.
    let outer_depth = loop {
        match parser.next_event().map_err(ReadFailure::Input)? {
            Event::Start(element) => break element.depth,
            Event::EndDocument => return Err(ReadFailure::NoStart),
            _ => {}
        }
    };
    loop {
        match parser.next_event().map_err(ReadFailure::Input)? {
            Event::EndDocument => return Ok(()),
            Event::End { depth, .. } if depth <= outer_depth => return Ok(()),
            Event::Start(element) => match element.name.as_str() {
                "wl" => if let Some(name) = element.string("n") {
                    apply(ConfigEntry::User(name)).map_err(ReadFailure::Entry)?;
                },
                "un-wl" => {
                    apply(ConfigEntry::RemoveSystem(element.string("n"))).map_err(ReadFailure::Entry)?;
                }
                _ => {
                    warning(&format!("Unknown element under <config>: {}", element.name));
                    // XmlUtils.skipCurrentTag, including EOF and errors, on this same cursor.
                    loop {
                        match parser.next_event().map_err(ReadFailure::Input)? {
                            Event::EndDocument => break,
                            Event::End { depth, .. } if depth <= element.depth => break,
                            _ => {}
                        }
                    }
                }
            },
            _ => {}
        }
    }
}

fn collect_entry(config: &mut PersistedDeviceIdleConfig, entry: ConfigEntry) {
    match entry {
        ConfigEntry::User(name) => config.user_allowlisted_packages.push(name),
        ConfigEntry::RemoveSystem(Some(name)) => config.removed_system_allowlisted_packages.push(name),
        ConfigEntry::RemoveSystem(None) => {}
    }
}

#[cfg(test)]
fn parse_config(xml: &str) -> Result<PersistedDeviceIdleConfig, String> {
    let mut parser = ResolvedReader::from_utf8_stream(Box::new(io::Cursor::new(xml.as_bytes().to_vec())))
        .map_err(|error| error.to_string())?;
    let mut config = PersistedDeviceIdleConfig::default();
    read_entries(&mut parser, |entry| { collect_entry(&mut config, entry); Ok(()) })
        .map_err(|error| error.to_string())?;
    Ok(config)
}

fn escape_attribute(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_preserves_aosp_tags_and_entities() {
        let input = PersistedDeviceIdleConfig {
            user_allowlisted_packages: vec!["com.example.a&b".to_owned()],
            removed_system_allowlisted_packages: vec!["com.example.system".to_owned()],
        };
        assert_eq!(parse_config(&serialize_config(&input)).unwrap(), input);
    }

    #[test]
    fn unknown_elements_do_not_become_allowlist_entries() {
        let parsed =
            parse_config("<config><wl-extra n=\"bad\"/><unknown><wl n=\"hidden\"/></unknown><wl n=\"good\"/></config>")
                .unwrap();
        assert_eq!(parsed.user_allowlisted_packages, ["good"]);
    }
}

#[cfg(native_services_image)]
use native_framework::{native_atomic_file, native_binder_death, native_xml};
