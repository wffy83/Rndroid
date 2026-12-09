// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Account-access grant backup/restore payload owned by AccountManagerBackupHelper.

use crate::native_account_state::model::AccountError;
use openssl::sha::sha256;
use std::io::Cursor;
use xml::reader::{EventReader, XmlEvent as ReaderEvent};
use xml::writer::{EmitterConfig, XmlEvent as WriterEvent};

pub const PENDING_RESTORE_TIMEOUT_MILLIS: u64 = 60 * 60 * 1_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupGrant {
    pub account_name: String,
    pub package_name: String,
    pub cert_digest: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingAppPermission {
    pub account_digest: String,
    pub package_name: String,
    pub cert_digest: String,
    pub user_id: u32,
}

pub fn write_backup(grants: &[BackupGrant]) -> Result<Option<Vec<u8>>, AccountError> {
    if grants.is_empty() {
        return Ok(None);
    }
    let mut output = Vec::new();
    {
        let mut writer = EmitterConfig::new()
            .perform_indent(false)
            .write_document_declaration(true)
            .create_writer(&mut output);
        writer
            .write(WriterEvent::start_element("permissions"))
            .map_err(xml_error)?;
        for grant in grants {
            let account_digest = sha256_hex(grant.account_name.as_bytes());
            writer
                .write(
                    WriterEvent::start_element("permission")
                        .attr("account-sha-256", &account_digest)
                        .attr("package", &grant.package_name)
                        .attr("digest", &grant.cert_digest),
                )
                .map_err(xml_error)?;
            writer
                .write(WriterEvent::end_element())
                .map_err(xml_error)?;
        }
        writer
            .write(WriterEvent::end_element())
            .map_err(xml_error)?;
    }
    Ok(Some(output))
}

pub fn parse_restore(
    payload: &[u8],
    user_id: u32,
) -> Result<Vec<PendingAppPermission>, AccountError> {
    let parser = EventReader::new(Cursor::new(payload));
    let mut depth = 0_usize;
    let mut saw_permissions = false;
    let mut pending = Vec::new();
    for event in parser {
        match event.map_err(xml_error)? {
            ReaderEvent::StartElement {
                name, attributes, ..
            } => {
                depth = depth.saturating_add(1);
                if depth == 1 && name.local_name == "permissions" {
                    saw_permissions = true;
                    continue;
                }
                if saw_permissions && depth == 2 && name.local_name == "permission" {
                    let attribute = |key: &str| {
                        attributes
                            .iter()
                            .find(|attribute| attribute.name.local_name == key)
                            .map(|attribute| attribute.value.clone())
                            .filter(|value| !value.is_empty())
                    };
                    let (Some(account_digest), Some(package_name), Some(cert_digest)) = (
                        attribute("account-sha-256"),
                        attribute("package"),
                        attribute("digest"),
                    ) else {
                        continue;
                    };
                    pending.push(PendingAppPermission {
                        account_digest,
                        package_name,
                        cert_digest,
                        user_id,
                    });
                }
            }
            ReaderEvent::EndElement { .. } => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    Ok(pending)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    uppercase_hex(&sha256(bytes))
}

/// PackageUtils multi-signature digest: sorted uppercase individual hashes, then SHA-256.
pub fn combined_signature_digest(signatures: &[Vec<u8>]) -> Option<String> {
    if signatures.is_empty() {
        return None;
    }
    let mut individual = signatures
        .iter()
        .map(|signature| sha256_hex(signature))
        .collect::<Vec<_>>();
    if individual.len() == 1 {
        return individual.pop();
    }
    individual.sort();
    let joined = individual.concat();
    Some(sha256_hex(joined.as_bytes()))
}

pub fn individual_signature_digests(signatures: &[Vec<u8>]) -> Vec<String> {
    signatures
        .iter()
        .map(|signature| sha256_hex(signature))
        .collect()
}

fn uppercase_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(HEX[(byte >> 4) as usize]));
        output.push(char::from(HEX[(byte & 0x0f) as usize]));
    }
    output
}

fn xml_error(error: impl std::fmt::Display) -> AccountError {
    AccountError::Database(format!("account grant XML failure: {error}"))
}
