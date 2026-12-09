// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Domain settings readers over Package's SAME TypedXmlPullParser cursor.

use super::runtime::DomainVerificationRuntime;
use super::state::{PackageDomainState, PersistedDomainState, UserSelectionState, STATE_NO_RESPONSE};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_xml::{self as xml, Element, Event, ResolvedReader};
use std::collections::{BTreeMap, BTreeSet};
use std::io;

/// A parser/stream failure or an unchanged unchecked original callback failure.
#[derive(Debug)]
pub enum DomainVerificationSettingsReadError {
    Parser(io::Error),
    Original(CallbackFailure),
}
impl From<io::Error> for DomainVerificationSettingsReadError {
    fn from(error: io::Error) -> Self { Self::Parser(error) }
}

fn boundary(message: String) -> DomainVerificationSettingsReadError {
    DomainVerificationSettingsReadError::Original(CallbackFailure::new(
        io::Error::new(io::ErrorKind::Other, message)))
}

/// SettingsXml.ReadSectionImpl's one shared depth stack. In particular, a caught next()
/// Exception returns false WITHOUT popping this stack; enclosing readers reuse that same state.
struct Sections<'a> {
    reader: &'a mut ResolvedReader,
    depths: Vec<usize>,
}
impl<'a> Sections<'a> {
    fn new(reader: &'a mut ResolvedReader, depth: usize) -> Self {
        Self { reader, depths: vec![depth] }
    }

    fn children(&mut self, depth: usize) { self.depths.push(depth); }

    fn next(&mut self, expected: Option<&str>)
        -> Result<Option<Element>, DomainVerificationSettingsReadError> {
        let depth = *self.depths.last().expect("original children depth");
        loop {
            let event = match self.reader.next_event() {
                Ok(event) => event,
                Err(error) => {
                    // SettingsXml catches Exception, not Error or an unclassified Native
                    // failure. Preserve the producing stream/parser's primary Throwable.
                    if xml::file_exception(&error).is_some() { return Ok(None); }
                    return match xml::into_uncaught(error) {
                        Ok(original) => {
                            let failure = unsafe { CallbackFailure::from_uncaught(original) };
                            if native_framework::native_throwable_sdk::is_exception(&failure) {
                                Ok(None)
                            } else {
                                Err(DomainVerificationSettingsReadError::Original(failure))
                            }
                        }
                        Err(error) => Err(error.into()),
                    };
                }
            };
            match event {
                Event::Start(element) => {
                    if expected.map_or(true, |name| element.name == name) {
                        return Ok(Some(element));
                    }
                }
                Event::End { depth: current, .. } if current <= depth => {
                    self.depths.pop();
                    return Ok(None);
                }
                Event::EndDocument => {
                    self.depths.pop();
                    return Ok(None);
                }
                _ => {}
            }
        }
    }
}

pub(crate) fn read_modern(start: &Element, reader: &mut ResolvedReader)
    -> Result<PersistedDomainState, DomainVerificationSettingsReadError> {
    let mut sections = Sections::new(reader, start.depth);
    let mut result = PersistedDomainState::default();
    while let Some(section) = sections.next(None)? {
        match section.name.as_str() {
            "active" => read_packages(&section, &mut sections, &mut result.active)?,
            "restored" => read_packages(&section, &mut sections, &mut result.restored)?,
            _ => {}
        }
    }
    // DomainVerificationPersistence returns its LOCAL maps before DomainSettings puts any
    // package into the shared pending/restored maps. An attribute/UUID failure never commits it.
    Ok(result)
}

fn read_packages(start: &Element, sections: &mut Sections<'_>,
    packages: &mut BTreeMap<String, PackageDomainState>)
    -> Result<(), DomainVerificationSettingsReadError> {
    sections.children(start.depth);
    while let Some(package) = sections.next(Some("package-state"))? {
        if let Some(state) = read_package(&package, sections)? {
            packages.insert(state.package_name.clone(), state);
        }
    }
    Ok(())
}

fn read_package(start: &Element, sections: &mut Sections<'_>)
    -> Result<Option<PackageDomainState>, DomainVerificationSettingsReadError> {
    let package_name = start.string("packageName");
    let id = start.utf16("id");
    let has_auto_verify_domains = start.boolean("hasAutoVerifyDomains", false);
    let signature = start.string("signature");
    let Some(package_name) = package_name.filter(|name| !name.is_empty()) else { return Ok(None); };
    let Some(id) = id.filter(|id| !id.is_empty()) else { return Ok(None); };
    // UUID remains the libcore owner, including its actual fromString grammar/Throwable.
    let domain_set_id = native_framework::native_uuid_client::from_string(&id)
        .map_err(DomainVerificationSettingsReadError::Original)?;
    let mut state_map = BTreeMap::new();
    let mut unnamed_domain_state = None;
    let mut user_states = BTreeMap::new();
    sections.children(start.depth);
    while let Some(section) = sections.next(None)? {
        match section.name.as_str() {
            "state" => {
                sections.children(section.depth);
                while let Some(domain) = sections.next(Some("domain"))? {
                    let name = domain.string("name");
                    let value = domain.integer("state", STATE_NO_RESPONSE);
                    if let Some(name) = name {
                        state_map.insert(name, value);
                    } else {
                        unnamed_domain_state = Some(value);
                    }
                }
            }
            "user-states" => read_users(&section, sections, &mut user_states)?,
            _ => {}
        }
    }
    Ok(Some(PackageDomainState { package_name, domain_set_id, has_auto_verify_domains,
        state_map, unnamed_domain_state, user_states, backup_signature_hash: signature }))
}

fn read_users(start: &Element, sections: &mut Sections<'_>,
    users: &mut BTreeMap<i32, UserSelectionState>)
    -> Result<(), DomainVerificationSettingsReadError> {
    sections.children(start.depth);
    while let Some(user) = sections.next(Some("user-state"))? {
        let user_id = user.integer("userId", -1);
        // The original returns null immediately, leaving its children to the SAME iterator.
        if user_id == -1 { continue; }
        let link_handling_allowed = user.boolean("allowLinkHandling", false);
        let mut enabled_hosts = BTreeSet::new();
        sections.children(user.depth);
        while let Some(section) = sections.next(Some("enabled-hosts"))? {
            sections.children(section.depth);
            while let Some(host) = sections.next(Some("host"))? {
                if let Some(name) = host.string("name").filter(|name| !name.is_empty()) {
                    enabled_hosts.insert(name);
                }
            }
        }
        users.insert(user_id, UserSelectionState { user_id, enabled_hosts, link_handling_allowed });
    }
    Ok(())
}

pub(crate) fn read_legacy(runtime: &DomainVerificationRuntime, start: &Element,
    reader: &mut ResolvedReader) -> Result<(), DomainVerificationSettingsReadError> {
    let mut sections = Sections::new(reader, start.depth);
    while let Some(users) = sections.next(None)? {
        if users.name != "user-states" { continue; }
        let package_name = users.string("packageName");
        // This is the ORIGINAL LegacySettings lock, also used by its live get/add entrypoints.
        // Keep it through every next()/put, but never hold the independent Rust field Mutex.
        let _legacy = runtime.legacy_read_scope();
        runtime.read_legacy_user_states(package_name.clone(), None).map_err(boundary)?;
        sections.children(users.depth);
        while let Some(user) = sections.next(None)? {
            if user.name == "user-state" {
                let user_id = user.integer("userId", -1);
                let value = user.integer("state", -1);
                runtime.read_legacy_user_states(package_name.clone(), Some((user_id, value)))
                    .map_err(boundary)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn read_legacy_package(runtime: &DomainVerificationRuntime, package_name: &str,
    start: &Element, reader: &mut ResolvedReader)
    -> Result<(), DomainVerificationSettingsReadError> {
    // IntentFilterVerificationInfo is local until its constructor has consumed the complete
    // tag. Unlike SettingsXml, this original loop/skipCurrentTag does NOT catch a read failure.
    let status = start.integer("status", -1);
    loop {
        match reader.next_event()? {
            Event::EndDocument => break,
            Event::End { depth, .. } if depth <= start.depth => break,
            Event::Start(child) => {
                loop {
                    match reader.next_event()? {
                        Event::EndDocument => break,
                        Event::End { depth, .. } if depth <= child.depth => break,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    runtime.record_legacy_verification_status(package_name.to_owned(), status).map_err(boundary)
}
