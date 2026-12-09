// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RuntimePermissionsState and its original Permission-module XML value codec.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Read, Write};
use xml::reader::{EventReader, XmlEvent as ReaderEvent};
use xml::writer::{EmitterConfig, XmlEvent as WriterEvent};

/// AOSP sentinel used when a pre-Android-Q document has no version attribute.
pub const NO_VERSION: i32 = -1;

/// A one-time grant is deliberately persisted as revoked, while retaining its flags.
pub const FLAG_PERMISSION_ONE_TIME: u32 = 1 << 16;

/// One persisted grant and flag record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionRecord {
    name: Option<String>,
    granted: bool,
    flags: u32,
}

impl RuntimePermissionRecord {
    /// Creates one persisted permission record.
    pub fn new(name: impl Into<String>, granted: bool, flags: u32) -> Self {
        Self {
            name: Some(name.into()),
            granted,
            flags,
        }
    }

    /// Fully-qualified permission name.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Original file PermissionState permits a null name; only the later registry import
    /// decides whether that name denotes a known canonical permission.
    pub fn from_nullable_name(name: Option<String>, granted: bool, flags: u32) -> Self {
        Self { name, granted, flags }
    }

    /// Whether the persisted state grants the permission.
    pub fn is_granted(&self) -> bool {
        self.granted
    }

    /// Android `PackageManager.FLAG_PERMISSION_*` bit set.
    pub fn flags(&self) -> u32 {
        self.flags
    }
}

/// Complete per-user Permission APEX document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionsDocument {
    version: i32,
    fingerprint: Option<String>,
    package_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
    shared_user_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
    null_package_permissions: Option<Vec<RuntimePermissionRecord>>,
    null_shared_user_permissions: Option<Vec<RuntimePermissionRecord>>,
}

impl RuntimePermissionsDocument {
    /// Creates an empty document with owner metadata.
    pub fn new(version: i32, fingerprint: Option<String>) -> Self {
        Self {
            version,
            fingerprint,
            package_permissions: BTreeMap::new(),
            shared_user_permissions: BTreeMap::new(),
            null_package_permissions: None,
            null_shared_user_permissions: None,
        }
    }

    /// Parses a complete text-XML document.
    pub fn parse(reader: impl Read) -> Result<Self, RuntimePermissionsParseError> {
        parse_document(reader)
    }

    /// RuntimePermissionsPersistenceImpl's original text Xml.newPullParser/setInput(null)
    /// entry on the same opened stream. Android failures retain their actual producer and
    /// cause; this does not sniff ABX or reinterpret a tokenizer diagnostic as a Throwable.
    #[cfg(target_os = "android")]
    pub fn parse_android(input: &impl native_framework::native_xml::FileInput)
        -> Result<Self, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_xml::{Event, ResolvedReader};
        let mut reader = ResolvedReader::from_xml_stream(input).map_err(android_parse_failure)?;
        loop {
            match reader.next_event().map_err(android_parse_failure)? {
                Event::Start(root) if root.depth == 1 && root.name == "runtime-permissions" => {
                    let version = root.utf16("version").map(|value|
                        native_framework::native_integer::parse_int(Some(&value)))
                        .transpose()?.unwrap_or(NO_VERSION);
                    let mut document = Self::new(version, root.string("fingerprint"));
                    loop {
                        match reader.next_event().map_err(android_parse_failure)? {
                            Event::Start(owner) if owner.depth == root.depth + 1
                                && (owner.name == "package" || owner.name == "shared-user") => {
                                let mut permissions = Vec::new();
                                loop {
                                    match reader.next_event().map_err(android_parse_failure)? {
                                        Event::Start(permission) if permission.depth == owner.depth + 1
                                            && permission.name == "permission" => {
                                            let name = permission.string("name");
                                            let granted = permission.utf16("granted").map_or(false,
                                                |value| value.len() == 4 && value.iter().zip(b"true").all(
                                                    |(&unit, byte)| unit == u16::from(*byte)
                                                        || unit == u16::from(byte.to_ascii_uppercase())));
                                            let flags = native_framework::native_integer::parse_int_radix(
                                                permission.utf16("flags").as_deref(), 16)? as u32;
                                            permissions.push(RuntimePermissionRecord::from_nullable_name(name, granted, flags));
                                        }
                                        Event::End { depth, .. } if depth == owner.depth => break,
                                        Event::EndDocument => break,
                                        _ => {}
                                    }
                                }
                                document.set_nullable_owner_permissions(owner.name == "package", owner.string("name"), permissions);
                            }
                            Event::End { depth, .. } if depth == root.depth => return Ok(document),
                            Event::EndDocument => return Ok(document),
                            _ => {}
                        }
                    }
                }
                Event::EndDocument => return Err(native_framework::native_throwable_sdk::illegal_state_message(
                    Some(&"Missing <runtime-permissions> in runtime-permissions.xml".to_utf16_vec()))),
                _ => {}
            }
        }
    }

    /// Serializes a complete document in the format accepted by Android 14.
    pub fn write(&self, writer: impl Write) -> io::Result<()> {
        write_document(self, writer)
    }

    /// Permission schema version.
    pub fn version(&self) -> i32 {
        self.version
    }

    /// Build and PermissionController fingerprint, if present.
    pub fn fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }

    /// Permission state keyed by non-shared package name.
    pub fn package_permissions(&self) -> &BTreeMap<String, Vec<RuntimePermissionRecord>> {
        &self.package_permissions
    }

    /// Permission state keyed by shared-user name.
    pub fn shared_user_permissions(&self) -> &BTreeMap<String, Vec<RuntimePermissionRecord>> {
        &self.shared_user_permissions
    }

    /// Replaces the state for one non-shared package.
    pub fn set_package_permissions(
        &mut self,
        package_name: impl Into<String>,
        permissions: Vec<RuntimePermissionRecord>,
    ) {
        self.package_permissions
            .insert(package_name.into(), permissions);
    }

    /// Replaces the state for one shared-user identity.
    pub fn set_shared_user_permissions(
        &mut self,
        shared_user_name: impl Into<String>,
        permissions: Vec<RuntimePermissionRecord>,
    ) {
        self.shared_user_permissions
            .insert(shared_user_name.into(), permissions);
    }

    /// Same ArrayMap null-key entry, distinct from an empty owner name. Known Package and
    /// shared-user lookups remain nonnull; the raw document retains the unclaimed entry.
    pub fn set_nullable_owner_permissions(&mut self, package: bool, name: Option<String>,
        permissions: Vec<RuntimePermissionRecord>) {
        match (package, name) {
            (true, Some(name)) => self.set_package_permissions(name, permissions),
            (false, Some(name)) => self.set_shared_user_permissions(name, permissions),
            (true, None) => self.null_package_permissions = Some(permissions),
            (false, None) => self.null_shared_user_permissions = Some(permissions),
        }
    }
}

/// Structural or typed-attribute error in one runtime-permission document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimePermissionsParseError(String);

impl fmt::Display for RuntimePermissionsParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for RuntimePermissionsParseError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RecordOwner {
    Package,
    SharedUser,
}

fn parse_document(
    reader: impl Read,
) -> Result<RuntimePermissionsDocument, RuntimePermissionsParseError> {
    let parser = EventReader::new(reader);
    let mut stack: Vec<String> = Vec::new();
    let mut document: Option<RuntimePermissionsDocument> = None;
    let mut current_owner: Option<(RecordOwner, String)> = None;

    for event in parser {
        match event.map_err(|error| parse_error(error.to_string()))? {
            ReaderEvent::StartElement {
                name, attributes, ..
            } => {
                let local_name = name.local_name;
                let parent = stack.last().map(String::as_str);
                if stack.is_empty() {
                    if local_name != "runtime-permissions" {
                        return Err(parse_error(format!(
                            "unexpected root element <{local_name}>"
                        )));
                    }
                    if document.is_some() {
                        return Err(parse_error("multiple runtime-permissions roots"));
                    }
                    let version = attribute(&attributes, "version")
                        .map(|value| {
                            value.parse::<i32>().map_err(|error| {
                                parse_error(format!("invalid version {value:?}: {error}"))
                            })
                        })
                        .transpose()?
                        .unwrap_or(NO_VERSION);
                    let fingerprint = attribute(&attributes, "fingerprint").map(str::to_owned);
                    document = Some(RuntimePermissionsDocument::new(version, fingerprint));
                } else if parent == Some("runtime-permissions")
                    && (local_name == "package" || local_name == "shared-user")
                {
                    let owner_name = required_attribute(&attributes, "name", &local_name)?;
                    let owner = if local_name == "package" {
                        RecordOwner::Package
                    } else {
                        RecordOwner::SharedUser
                    };
                    let entries = match owner {
                        RecordOwner::Package => document
                            .as_mut()
                            .expect("root parsed")
                            .package_permissions
                            .entry(owner_name.clone()),
                        RecordOwner::SharedUser => document
                            .as_mut()
                            .expect("root parsed")
                            .shared_user_permissions
                            .entry(owner_name.clone()),
                    };
                    entries.and_modify(Vec::clear).or_default();
                    current_owner = Some((owner, owner_name));
                } else if (parent == Some("package") || parent == Some("shared-user"))
                    && local_name == "permission"
                {
                    let permission_name = required_attribute(&attributes, "name", "permission")?;
                    let granted = attribute(&attributes, "granted")
                        .map(|value| value.eq_ignore_ascii_case("true"))
                        .unwrap_or(false);
                    let flags_text = required_attribute(&attributes, "flags", "permission")?;
                    let flags = u32::from_str_radix(&flags_text, 16).map_err(|error| {
                        parse_error(format!("invalid permission flags {flags_text:?}: {error}"))
                    })?;
                    let record = RuntimePermissionRecord::new(permission_name, granted, flags);
                    let (owner, owner_name) = current_owner.as_ref().ok_or_else(|| {
                        parse_error("permission element has no package/shared-user owner")
                    })?;
                    match owner {
                        RecordOwner::Package => document
                            .as_mut()
                            .expect("root parsed")
                            .package_permissions
                            .get_mut(owner_name)
                            .expect("owner inserted")
                            .push(record),
                        RecordOwner::SharedUser => document
                            .as_mut()
                            .expect("root parsed")
                            .shared_user_permissions
                            .get_mut(owner_name)
                            .expect("owner inserted")
                            .push(record),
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
                if expected == "package" || expected == "shared-user" {
                    current_owner = None;
                }
            }
            ReaderEvent::Characters(text) | ReaderEvent::Whitespace(text) => {
                if stack.is_empty() && !text.trim().is_empty() {
                    return Err(parse_error("text outside runtime-permissions root"));
                }
            }
            _ => {}
        }
    }

    if !stack.is_empty() {
        return Err(parse_error("unterminated runtime-permissions document"));
    }
    document.ok_or_else(|| parse_error("missing <runtime-permissions> root"))
}

fn write_document(document: &RuntimePermissionsDocument, writer: impl Write) -> io::Result<()> {
    let mut output = EmitterConfig::new()
        .perform_indent(false)
        .write_document_declaration(true)
        .create_writer(writer);
    let version = document.version.to_string();
    let mut root = WriterEvent::start_element("runtime-permissions").attr("version", &version);
    if let Some(fingerprint) = &document.fingerprint {
        root = root.attr("fingerprint", fingerprint);
    }
    output.write(root).map_err(writer_error)?;
    write_owners(&mut output, "package", &document.package_permissions)?;
    if document.null_package_permissions.is_some() { return Err(null_attribute_error()); }
    write_owners(
        &mut output,
        "shared-user",
        &document.shared_user_permissions,
    )?;
    if document.null_shared_user_permissions.is_some() { return Err(null_attribute_error()); }
    output
        .write(WriterEvent::end_element())
        .map_err(writer_error)
}

fn write_owners<W: Write>(
    output: &mut xml::writer::EventWriter<W>,
    tag: &str,
    owners: &BTreeMap<String, Vec<RuntimePermissionRecord>>,
) -> io::Result<()> {
    for (owner_name, permissions) in owners {
        output
            .write(WriterEvent::start_element(tag).attr("name", owner_name))
            .map_err(writer_error)?;
        for permission in permissions {
            let granted = permission.granted && permission.flags & FLAG_PERMISSION_ONE_TIME == 0;
            let granted = if granted { "true" } else { "false" };
            let flags = format!("{:x}", permission.flags);
            let name = permission.name.as_deref().ok_or_else(null_attribute_error)?;
            output
                .write(
                    WriterEvent::start_element("permission")
                        .attr("name", name)
                        .attr("granted", granted)
                        .attr("flags", &flags),
                )
                .map_err(writer_error)?;
            output
                .write(WriterEvent::end_element())
                .map_err(writer_error)?;
        }
        output
            .write(WriterEvent::end_element())
            .map_err(writer_error)?;
    }
    Ok(())
}

fn null_attribute_error() -> io::Error {
    #[cfg(target_os = "android")]
    { io::Error::new(io::ErrorKind::Other, native_framework::native_throwable_sdk::null_pointer_failure()) }
    #[cfg(not(target_os = "android"))]
    { io::Error::new(io::ErrorKind::Other, "original serializer null String attribute") }
}

fn attribute<'a>(attributes: &'a [xml::attribute::OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

fn required_attribute(
    attributes: &[xml::attribute::OwnedAttribute],
    name: &str,
    element: &str,
) -> Result<String, RuntimePermissionsParseError> {
    attribute(attributes, name)
        .map(str::to_owned)
        .ok_or_else(|| parse_error(format!("<{element}> is missing {name:?}")))
}

fn writer_error(error: xml::writer::Error) -> io::Error {
    match error {
        // EventWriter's I/O arm owns the same FOS/BlockGuard error. Do not hide that
        // actual producer under another formatter or reduce its cause to text.
        xml::writer::Error::Io(original) => original,
        other => io::Error::new(io::ErrorKind::InvalidData, other),
    }
}

#[cfg(target_os = "android")]
fn android_parse_failure(error: io::Error) -> native_framework::native_handler_runtime::CallbackFailure {
    match native_framework::native_xml::into_uncaught(error) {
        Ok(original) => unsafe { native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(original) => native_framework::native_handler_runtime::CallbackFailure::new(original),
    }
}

fn parse_error(message: impl Into<String>) -> RuntimePermissionsParseError {
    RuntimePermissionsParseError(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> &'static [u8] {
        br#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<runtime-permissions version="10" fingerprint="build?pc_version=34">
  <package name="com.example.app">
    <permission name="android.permission.CAMERA" granted="true" flags="30" />
    <permission name="android.permission.POST_NOTIFICATIONS" granted="false" flags="100" />
  </package>
  <shared-user name="android.uid.system">
    <permission name="android.permission.DUMP" granted="true" flags="0" />
  </shared-user>
</runtime-permissions>"#
    }

    #[test]
    fn parses_package_shared_user_metadata_and_hex_flags() {
        let document = RuntimePermissionsDocument::parse(fixture()).unwrap();
        assert_eq!(document.version(), 10);
        assert_eq!(document.fingerprint(), Some("build?pc_version=34"));
        assert_eq!(document.package_permissions().len(), 1);
        assert_eq!(document.shared_user_permissions().len(), 1);
        let camera = &document.package_permissions()["com.example.app"][0];
        assert_eq!(camera.name(), Some("android.permission.CAMERA"));
        assert!(camera.is_granted());
        assert_eq!(camera.flags(), 0x30);
    }

    #[test]
    fn one_time_grant_serializes_revoked_and_round_trips_flags() {
        let mut document = RuntimePermissionsDocument::new(10, None);
        document.set_package_permissions(
            "com.example.once",
            vec![RuntimePermissionRecord::new(
                "android.permission.CAMERA",
                true,
                FLAG_PERMISSION_ONE_TIME | 0x20,
            )],
        );
        let mut bytes = Vec::new();
        document.write(&mut bytes).unwrap();
        let reparsed = RuntimePermissionsDocument::parse(bytes.as_slice()).unwrap();
        let state = &reparsed.package_permissions()["com.example.once"][0];
        assert!(!state.is_granted());
        assert_eq!(state.flags(), FLAG_PERMISSION_ONE_TIME | 0x20);
    }

    #[test]
    fn duplicate_owner_replaces_earlier_state_like_array_map_put() {
        let xml = br#"<runtime-permissions><package name="p"><permission name="old" flags="0" /></package><package name="p"><permission name="new" flags="1" /></package></runtime-permissions>"#;
        let document = RuntimePermissionsDocument::parse(xml.as_slice()).unwrap();
        assert_eq!(document.package_permissions()["p"].len(), 1);
        assert_eq!(document.package_permissions()["p"][0].name(), Some("new"));
    }

    #[test]
    fn rejects_wrong_root_and_malformed_typed_attributes() {
        assert!(RuntimePermissionsDocument::parse(b"<permissions/>".as_slice()).is_err());
        assert!(RuntimePermissionsDocument::parse(
            b"<runtime-permissions version=\"x\"/>".as_slice()
        )
        .is_err());
        assert!(RuntimePermissionsDocument::parse(
            b"<runtime-permissions><package name=\"p\"><permission name=\"x\" flags=\"no\"/></package></runtime-permissions>".as_slice()
        )
        .is_err());
    }

}
