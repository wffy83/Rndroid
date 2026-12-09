// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DomainVerification-owned Android 14 `packages.xml` fragments.
//!
//! `DomainVerificationService` owns the contents of its two settings sections, but not the
//! settings file or its transaction.  Package `Settings` owns the outer `<packages>` document,
//! its `ResilientAtomicFile`, and the coalesced `scheduleWriteSettings()` edge.  Keep that split
//! explicit here: this module only decodes and writes DomainVerification fragments at Package's
//! parser/serializer callback.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::runtime::DomainVerificationRuntime;
use super::state::{
    LegacyState, PackageDomainState, PersistedDomainState, UserSelectionState, STATE_NO_RESPONSE,
};
use android_binary_xml::{AttributeValue, Element, Event, Reader, Writer};
use std::collections::BTreeMap;
use std::io::{self, Cursor, Write};
use std::sync::Arc;
use uuid::Uuid;
use xml::reader::{EventReader, XmlEvent};

// This wrapper is only used for the existing backup payload, where a standalone XML document is
// required. It must never be used as a `/data/system` persistence root.
const TAG_BACKUP_ROOT: &str = "domain-verification-state";
const TAG_DOMAIN_VERIFICATIONS: &str = "domain-verifications";
const TAG_ACTIVE: &str = "active";
const TAG_RESTORED: &str = "restored";
const TAG_PACKAGE_STATE: &str = "package-state";
const TAG_STATE: &str = "state";
const TAG_DOMAIN: &str = "domain";
const TAG_USER_STATES: &str = "user-states";
const TAG_USER_STATE: &str = "user-state";
const TAG_ENABLED_HOSTS: &str = "enabled-hosts";
const TAG_HOST: &str = "host";
const TAG_LEGACY: &str = "domain-verifications-legacy";

/// The two top-level DomainVerification sections extracted by Package from one `packages.xml`.
///
/// Each present value is a self-contained ABX or text-XML document rooted at the corresponding
/// section tag. Package owns finding those tags while reading its outer document; Domain owns
/// validating their contents. An absent section is represented by `None`, not by a second file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DomainVerificationSettingsFragments {
    pub modern: Option<Vec<u8>>,
    pub legacy: Option<Vec<u8>>,
}

/// Package's narrow process-local write attachment for DomainVerification settings.
///
/// Package attaches this after its startup read, which may find no settings file or read
/// several recovery candidates. It is the existing Package `Settings` write
/// request and owns the outer document, atomic transaction, coalescing, and ordering;
/// DomainVerification must not open a file or create a write queue.
pub trait DomainVerificationSettingsAttachment: Send + Sync {
    fn schedule_write_settings(&self) -> Result<(), String>;
}

/// DomainVerification's Package `Settings` participant.
///
/// Package stores this process-local object at its parser/serializer extension point. It is not a
/// Binder boundary and does not own Package state or persistence mechanics.
#[derive(Clone)]
pub struct NativeDomainVerificationSettingsParticipant {
    runtime: Arc<DomainVerificationRuntime>,
}

impl NativeDomainVerificationSettingsParticipant {
    pub(crate) fn new(runtime: Arc<DomainVerificationRuntime>) -> Self {
        Self { runtime }
    }

    #[cfg(target_os = "android")]
    pub fn read_package_settings_section(&self, start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), super::DomainVerificationSettingsReadError> {
        let _service = self.runtime.settings_read_scope();
        self.runtime.check_package_settings_read().map_err(read_boundary)?;
        let state = super::settings_reader::read_modern(start, reader)?;
        self.runtime.restore_package_settings(state).map_err(read_boundary)
    }

    #[cfg(target_os = "android")]
    pub fn read_legacy_settings_section(&self, start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), super::DomainVerificationSettingsReadError> {
        self.runtime.check_package_settings_read().map_err(read_boundary)?;
        super::settings_reader::read_legacy(&self.runtime, start, reader)
    }

    #[cfg(target_os = "android")]
    pub fn read_legacy_package_settings_section(&self, package_name: &str,
        start: &native_framework::native_xml::Element,
        reader: &mut native_framework::native_xml::ResolvedReader)
        -> Result<(), super::DomainVerificationSettingsReadError> {
        self.runtime.check_package_settings_read().map_err(read_boundary)?;
        super::settings_reader::read_legacy_package(&self.runtime, package_name, start, reader)
    }

    /// Called by Package after its `packages.xml` parser has extracted the DomainVerification
    /// tags and before `attach_package_settings_attachment` is invoked. Package must invoke this
    /// under its original boot mInstallLock -> Settings mutation lock; the participant then
    /// takes the Domain authority lock and does not call back into Package. A decoding error is a parse failure of the
    /// selected `packages.xml` candidate and must feed Package's normal resilient-file fallback,
    /// never be ignored as an empty Domain state.
    pub fn read_package_settings_fragments(
        &self,
        fragments: DomainVerificationSettingsFragments,
    ) -> Result<(), String> {
        let state = DomainVerificationSettingsCodec::decode_package_settings(&fragments)?;
        self.runtime.restore_package_settings(state)
    }

    /// One-shot attachment performed by Package after its startup settings read and installed
    /// its real `scheduleWriteSettings()` endpoint. Call outside Package's Settings mutation
    /// lock. Before this attachment, Domain's Binder is published but state-changing calls fail
    /// closed rather than creating a second write path.
    pub fn attach_package_settings_attachment(
        &self,
        attachment: Arc<dyn DomainVerificationSettingsAttachment>,
    ) -> Result<(), String> {
        self.runtime.attach_package_settings_attachment(attachment)
    }

    /// Produces immutable Domain-owned section snapshots for Package to insert into its existing
    /// outer `<packages>` serializer and one resilient AtomicFile transaction. This object-safe
    /// boundary lets a cross-crate Integration adapter translate only bytes; Package retains its
    /// own parser, Writer, settings lock, and file authority. The boot caller retains its original
    /// outer Package locks; this callback captures Domain state without entering Package again.
    /// Other prepared commit paths retain their existing transaction/acknowledgement contract.
    /// It includes the constructor's real default state when no file exists, so Package's
    /// first commit contains the sibling sections; state-changing Domain
    /// calls remain blocked until the write attachment is installed.
    pub fn package_settings_fragments(
        &self,
    ) -> Result<DomainVerificationSettingsFragments, String> {
        DomainVerificationSettingsCodec::encode_package_settings(
            &self.runtime.package_settings_state()?,
        )
    }
}

#[cfg(target_os = "android")]
fn read_boundary(message: String) -> super::DomainVerificationSettingsReadError {
    super::DomainVerificationSettingsReadError::Original(
        native_framework::native_handler_runtime::CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, message)))
}

/// Codec for DomainVerification's two Package-owned XML fragments and its backup envelope.
pub struct DomainVerificationSettingsCodec;

impl DomainVerificationSettingsCodec {
    /// Encodes the two top-level sections Package writes inside its one `packages.xml` document.
    /// Each output is a standalone ABX document solely so a process-local adapter can transport
    /// it across crate boundaries; Package must replay its XML events into the existing outer
    /// serializer rather than committing either byte vector as a file.
    pub fn encode_package_settings(
        state: &PersistedDomainState,
    ) -> Result<DomainVerificationSettingsFragments, String> {
        Ok(DomainVerificationSettingsFragments {
            modern: Some(encode_fragment(|writer| {
                write_modern_section(writer, state)
            })?),
            legacy: Some(encode_fragment(|writer| {
                write_legacy_section(writer, state)
            })?),
        })
    }

    /// Decodes Package-extracted top-level settings fragments. The Package parser selects the
    /// outer XML candidate and crash-recovery copy; this owner validates only its own tags.
    pub fn decode_package_settings(
        fragments: &DomainVerificationSettingsFragments,
    ) -> Result<PersistedDomainState, String> {
        let mut state = PersistedDomainState::default();
        if let Some(fragment) = fragments.modern.as_deref() {
            merge_persisted(
                &mut state,
                parse_package_fragment(fragment, TAG_DOMAIN_VERIFICATIONS).map_err(|error| {
                    format!("parse Package domain-verifications settings fragment: {error}")
                })?,
            );
        }
        if let Some(fragment) = fragments.legacy.as_deref() {
            merge_persisted(
                &mut state,
                parse_package_fragment(fragment, TAG_LEGACY).map_err(|error| {
                    format!("parse Package domain-verifications-legacy settings fragment: {error}")
                })?,
            );
        }
        Ok(state)
    }

    /// Encodes the existing DomainVerification backup payload. This envelope is transport data,
    /// not a `/data/system` authority file.
    pub fn encode_backup(state: &PersistedDomainState, user_id: i32) -> Result<Vec<u8>, String> {
        let mut filtered = state.clone();
        filtered.retain_user(user_id);
        let mut writer = Writer::new(Vec::new()).map_err(|error| error.to_string())?;
        writer.start_document().map_err(|error| error.to_string())?;
        writer
            .start_tag(TAG_BACKUP_ROOT)
            .map_err(|error| error.to_string())?;
        write_modern_section(&mut writer, &filtered).map_err(|error| error.to_string())?;
        write_legacy_section(&mut writer, &filtered).map_err(|error| error.to_string())?;
        writer
            .end_tag(TAG_BACKUP_ROOT)
            .map_err(|error| error.to_string())?;
        writer.end_document().map_err(|error| error.to_string())?;
        writer.into_inner().map_err(|error| error.to_string())
    }

    pub fn decode_backup(bytes: &[u8]) -> Result<PersistedDomainState, String> {
        parse(bytes)
    }
}

#[derive(Clone, Debug)]
struct Node {
    element: Element,
    children: Vec<Node>,
}

fn parse(bytes: &[u8]) -> Result<PersistedDomainState, String> {
    let roots = parse_nodes(bytes)?;
    let mut state = PersistedDomainState::default();
    let mut found = false;
    for root in &roots {
        if root.element.name == TAG_DOMAIN_VERIFICATIONS {
            merge_modern(root, &mut state)?;
            found = true;
        } else {
            for modern in root
                .children
                .iter()
                .filter(|node| node.element.name == TAG_DOMAIN_VERIFICATIONS)
            {
                merge_modern(modern, &mut state)?;
                found = true;
            }
        }
        if root.element.name == TAG_LEGACY {
            merge_legacy(&mut state.legacy, parse_legacy(root)?);
            found = true;
        } else {
            for legacy in root
                .children
                .iter()
                .filter(|node| node.element.name == TAG_LEGACY)
            {
                merge_legacy(&mut state.legacy, parse_legacy(legacy)?);
                found = true;
            }
        }
    }
    if found {
        Ok(state)
    } else {
        Err("missing domain-verifications root".to_owned())
    }
}

fn parse_package_fragment(
    bytes: &[u8],
    expected_root: &str,
) -> Result<PersistedDomainState, String> {
    let roots = parse_nodes(bytes)?;
    if roots.len() != 1 || roots[0].element.name != expected_root {
        return Err(format!("expected one <{expected_root}> root"));
    }
    let root = &roots[0];
    let mut state = PersistedDomainState::default();
    if expected_root == TAG_DOMAIN_VERIFICATIONS {
        merge_modern(root, &mut state)?;
    } else if expected_root == TAG_LEGACY {
        state.legacy = parse_legacy(root)?;
    } else {
        return Err(format!(
            "unsupported DomainVerification root <{expected_root}>"
        ));
    }
    Ok(state)
}

fn merge_persisted(target: &mut PersistedDomainState, source: PersistedDomainState) {
    target.active.extend(source.active);
    target.restored.extend(source.restored);
    merge_legacy(&mut target.legacy, source.legacy);
}

/// Mirrors `DomainVerificationLegacySettings.readSettings()`: repeated legacy package sections
/// contribute their individual user states to one package entry instead of replacing an earlier
/// section wholesale. This keeps recovery faithful to the outer parser's incremental read
/// semantics instead of making a later section erase earlier users.
fn merge_legacy(target: &mut BTreeMap<Option<String>, LegacyState>, source: BTreeMap<Option<String>, LegacyState>) {
    for (package_name, source_state) in source {
        let target_state = target.entry(package_name).or_default();
        if source_state.verification_status.is_some() {
            target_state.verification_status = source_state.verification_status;
        }
        target_state.user_states.extend(source_state.user_states);
        target_state.attached |= source_state.attached;
    }
}

fn parse_nodes(bytes: &[u8]) -> Result<Vec<Node>, String> {
    if bytes.starts_with(b"ABX\0") {
        parse_abx(bytes)
    } else {
        parse_text(bytes)
    }
}

fn merge_modern(node: &Node, state: &mut PersistedDomainState) -> Result<(), String> {
    for active in node
        .children
        .iter()
        .filter(|child| child.element.name == TAG_ACTIVE)
    {
        state.active.extend(parse_packages(active)?);
    }
    for restored in node
        .children
        .iter()
        .filter(|child| child.element.name == TAG_RESTORED)
    {
        state.restored.extend(parse_packages(restored)?);
    }
    Ok(())
}

fn parse_abx(bytes: &[u8]) -> Result<Vec<Node>, String> {
    let mut reader = Reader::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let mut stack = Vec::new();
    let mut roots = Vec::new();
    loop {
        match reader.next_event().map_err(|error| error.to_string())? {
            Event::Start(element) => stack.push(Node {
                element,
                children: Vec::new(),
            }),
            Event::End { name, depth } => close_node(&mut stack, &mut roots, &name, Some(depth))?,
            Event::EndDocument => break,
            Event::Text(_) => {}
        }
    }
    if !stack.is_empty() {
        return Err("unterminated ABX element".to_owned());
    }
    if roots.is_empty() {
        Err("empty domain verification document".to_owned())
    } else {
        Ok(roots)
    }
}

fn parse_text(bytes: &[u8]) -> Result<Vec<Node>, String> {
    let mut stack = Vec::new();
    let mut roots = Vec::new();
    let mut depth = 0usize;
    for event in EventReader::new(Cursor::new(bytes)) {
        match event.map_err(|error| error.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                stack.push(Node {
                    element: Element {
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
                    },
                    children: Vec::new(),
                });
            }
            XmlEvent::EndElement { name } => {
                close_node(&mut stack, &mut roots, &name.local_name, None)?;
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err("unterminated text XML element".to_owned());
    }
    if roots.is_empty() {
        Err("empty domain verification document".to_owned())
    } else {
        Ok(roots)
    }
}

fn close_node(
    stack: &mut Vec<Node>,
    roots: &mut Vec<Node>,
    expected_name: &str,
    expected_depth: Option<usize>,
) -> Result<(), String> {
    let node = stack
        .pop()
        .ok_or_else(|| "unexpected XML end element".to_owned())?;
    if node.element.name != expected_name {
        return Err(format!(
            "mismatched XML end element: expected {}, found {expected_name}",
            node.element.name
        ));
    }
    if let Some(depth) = expected_depth {
        if node.element.depth != depth {
            return Err(format!(
                "mismatched XML depth for {expected_name}: expected {}, found {depth}",
                node.element.depth
            ));
        }
    }
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else {
        // Package's serializer writes the modern and legacy DomainVerification sections as
        // siblings below `<packages>`. The backup transport encloses the same fragments in its
        // own wrapper, so accept either parent here.
        roots.push(node);
    }
    Ok(())
}

fn child<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    node.children
        .iter()
        .find(|child| child.element.name == name)
}

fn parse_packages(section: &Node) -> Result<BTreeMap<String, PackageDomainState>, String> {
    let mut packages = BTreeMap::new();
    for node in section
        .children
        .iter()
        .filter(|node| node.element.name == TAG_PACKAGE_STATE)
    {
        let package_name = required_string(node, "packageName")?;
        let domain_set_id = required_string(node, "id")?;
        Uuid::parse_str(&domain_set_id)
            .map_err(|error| format!("invalid persisted domain-set UUID: {error}"))?;
        let mut state_map = BTreeMap::new();
        let mut unnamed_domain_state = None;
        if let Some(states) = child(node, TAG_STATE) {
            for domain in states
                .children
                .iter()
                .filter(|item| item.element.name == TAG_DOMAIN)
            {
                let state = domain.element.i32("state").unwrap_or(STATE_NO_RESPONSE);
                if let Some(name) = domain.element.string("name") {
                    state_map.insert(name, state);
                } else {
                    unnamed_domain_state = Some(state);
                }
            }
        }
        let mut user_states = BTreeMap::new();
        if let Some(users) = child(node, TAG_USER_STATES) {
            for user in users
                .children
                .iter()
                .filter(|item| item.element.name == TAG_USER_STATE)
            {
                let user_id = user
                    .element
                    .i32("userId")
                    .ok_or_else(|| "user-state missing userId".to_owned())?;
                if user_id == -1 {
                    continue;
                }
                let mut enabled_hosts = std::collections::BTreeSet::new();
                if let Some(hosts) = child(user, TAG_ENABLED_HOSTS) {
                    for host in hosts
                        .children
                        .iter()
                        .filter(|item| item.element.name == TAG_HOST)
                    {
                        if let Some(name) =
                            host.element.string("name").filter(|name| !name.is_empty())
                        {
                            enabled_hosts.insert(name);
                        }
                    }
                }
                user_states.insert(
                    user_id,
                    UserSelectionState {
                        user_id,
                        enabled_hosts,
                        // Android's persisted reader defaults absent legacy values to false.
                        link_handling_allowed: user
                            .element
                            .boolean("allowLinkHandling")
                            .unwrap_or(false),
                    },
                );
            }
        }
        packages.insert(
            package_name.clone(),
            PackageDomainState {
                package_name,
                domain_set_id,
                has_auto_verify_domains: node
                    .element
                    .boolean("hasAutoVerifyDomains")
                    .unwrap_or(false),
                state_map,
                unnamed_domain_state,
                user_states,
                backup_signature_hash: node.element.string("signature"),
            },
        );
    }
    Ok(packages)
}

fn parse_legacy(section: &Node) -> Result<BTreeMap<Option<String>, LegacyState>, String> {
    let mut states: BTreeMap<Option<String>, LegacyState> = BTreeMap::new();
    for users in section
        .children
        .iter()
        .filter(|item| item.element.name == TAG_USER_STATES)
    {
        let package_name = users.element.string("packageName");
        let state = states.entry(package_name).or_default();
        for user in users
            .children
            .iter()
            .filter(|item| item.element.name == TAG_USER_STATE)
        {
            let user_id = user
                .element
                .i32("userId")
                .ok_or_else(|| "legacy user-state missing userId".to_owned())?;
            let value = user
                .element
                .i32("state")
                .ok_or_else(|| "legacy user-state missing state".to_owned())?;
            state.user_states.insert(user_id, value);
        }
    }
    Ok(states)
}

fn required_string(node: &Node, name: &str) -> Result<String, String> {
    node.element
        .string(name)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{} missing {name}", node.element.name))
}

fn encode_fragment(
    write_fragment: impl FnOnce(&mut Writer<Vec<u8>>) -> io::Result<()>,
) -> Result<Vec<u8>, String> {
    let mut writer = Writer::new(Vec::new()).map_err(|error| error.to_string())?;
    writer.start_document().map_err(|error| error.to_string())?;
    write_fragment(&mut writer).map_err(|error| error.to_string())?;
    writer.end_document().map_err(|error| error.to_string())?;
    writer.into_inner().map_err(|error| error.to_string())
}

fn write_modern_section<W: Write>(
    writer: &mut Writer<W>,
    state: &PersistedDomainState,
) -> io::Result<()> {
    writer.start_tag(TAG_DOMAIN_VERIFICATIONS)?;
    writer.start_tag(TAG_ACTIVE)?;
    write_packages(writer, state.active.values())?;
    writer.end_tag(TAG_ACTIVE)?;
    writer.start_tag(TAG_RESTORED)?;
    write_packages(writer, state.restored.values())?;
    writer.end_tag(TAG_RESTORED)?;
    writer.end_tag(TAG_DOMAIN_VERIFICATIONS)
}

fn write_legacy_section<W: Write>(
    writer: &mut Writer<W>,
    state: &PersistedDomainState,
) -> io::Result<()> {
    writer.start_tag(TAG_LEGACY)?;
    for (package_name, legacy) in &state.legacy {
        if legacy.user_states.is_empty() {
            continue;
        }
        writer.start_tag(TAG_USER_STATES)?;
        if let Some(package_name) = package_name {
            writer.attribute_string("packageName", package_name)?;
        }
        for (&user_id, &value) in &legacy.user_states {
            writer.start_tag(TAG_USER_STATE)?;
            writer.attribute_int("userId", user_id)?;
            writer.attribute_int("state", value)?;
            writer.end_tag(TAG_USER_STATE)?;
        }
        writer.end_tag(TAG_USER_STATES)?;
    }
    writer.end_tag(TAG_LEGACY)
}

fn write_packages<'a>(
    writer: &mut Writer<impl Write>,
    packages: impl Iterator<Item = &'a PackageDomainState>,
) -> io::Result<()> {
    for package in packages {
        writer.start_tag(TAG_PACKAGE_STATE)?;
        writer.attribute_string("packageName", &package.package_name)?;
        writer.attribute_string("id", &package.domain_set_id)?;
        writer.attribute_boolean("hasAutoVerifyDomains", package.has_auto_verify_domains)?;
        if let Some(signature) = &package.backup_signature_hash {
            writer.attribute_string("signature", signature)?;
        }
        if !package.state_map.is_empty() || package.unnamed_domain_state.is_some() {
            writer.start_tag(TAG_STATE)?;
            if let Some(state) = package.unnamed_domain_state {
                writer.start_tag(TAG_DOMAIN)?;
                writer.attribute_int("state", state)?;
                writer.end_tag(TAG_DOMAIN)?;
            }
            for (domain, state) in &package.state_map {
                writer.start_tag(TAG_DOMAIN)?;
                writer.attribute_string("name", domain)?;
                writer.attribute_int("state", *state)?;
                writer.end_tag(TAG_DOMAIN)?;
            }
            writer.end_tag(TAG_STATE)?;
        }
        if !package.user_states.is_empty() {
            writer.start_tag(TAG_USER_STATES)?;
            for user in package.user_states.values() {
                writer.start_tag(TAG_USER_STATE)?;
                writer.attribute_int("userId", user.user_id)?;
                writer.attribute_boolean("allowLinkHandling", user.link_handling_allowed)?;
                if !user.enabled_hosts.is_empty() {
                    writer.start_tag(TAG_ENABLED_HOSTS)?;
                    for host in &user.enabled_hosts {
                        writer.start_tag(TAG_HOST)?;
                        writer.attribute_string("name", host)?;
                        writer.end_tag(TAG_HOST)?;
                    }
                    writer.end_tag(TAG_ENABLED_HOSTS)?;
                }
                writer.end_tag(TAG_USER_STATE)?;
            }
            writer.end_tag(TAG_USER_STATES)?;
        }
        writer.end_tag(TAG_PACKAGE_STATE)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::state::STATE_SUCCESS;

    #[test]
    fn package_fragment_decoder_keeps_modern_and_legacy_sections_separate() {
        let fragments = DomainVerificationSettingsFragments {
            modern: Some(
                br#"<domain-verifications><active><package-state packageName="com.android.test.links" id="01234567-89ab-cdef-0123-456789abcdef" hasAutoVerifyDomains="true"><state><domain name="example.com" state="1"/></state><user-states><user-state userId="10" allowLinkHandling="true"><enabled-hosts><host name="example.com"/></enabled-hosts></user-state></user-states></package-state></active><restored/></domain-verifications>"#.to_vec(),
            ),
            legacy: Some(
                br#"<domain-verifications-legacy><user-states packageName="com.android.test.links"><user-state userId="10" state="2"/></user-states></domain-verifications-legacy>"#.to_vec(),
            ),
        };

        let state = DomainVerificationSettingsCodec::decode_package_settings(&fragments).unwrap();
        let package = state.active.get("com.android.test.links").unwrap();
        assert_eq!(package.state_map.get("example.com"), Some(&STATE_SUCCESS));
        assert_eq!(
            package
                .user_states
                .get(&10)
                .map(|user| user.link_handling_allowed),
            Some(true),
        );
        assert_eq!(
            state
                .legacy
                .get(&Some("com.android.test.links".to_owned()))
                .and_then(|legacy| legacy.user_states.get(&10)),
            Some(&2),
        );
    }

    #[test]
    fn package_fragment_decoder_rejects_misrouted_top_level_section() {
        let fragments = DomainVerificationSettingsFragments {
            modern: Some(br#"<domain-verifications-legacy/>"#.to_vec()),
            legacy: None,
        };

        assert!(DomainVerificationSettingsCodec::decode_package_settings(&fragments).is_err());
    }
}
