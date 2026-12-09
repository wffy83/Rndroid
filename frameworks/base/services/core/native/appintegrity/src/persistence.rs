// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! App Integrity-owned rule storage and crash recovery.
//!
//! Android 14 uses `/data/system/integrity_rules`, `integrity_staging`, and `temp` as a directory
//! swap.  This keeps those artifact names and wire formats, but validates a complete candidate
//! before promotion and recovers every interrupted rename state without publishing a partial rule
//! set.

use super::codec::{self, Indexing};
use super::model::{AppInstallMetadata, Rule, RuleSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const RULES_DIRECTORY: &str = "integrity_rules";
const STAGING_DIRECTORY: &str = "integrity_staging";
const TEMPORARY_DIRECTORY: &str = "temp";
const METADATA_FILE: &str = "metadata";
const RULES_FILE: &str = "rules";
const INDEXING_FILE: &str = "indexing";
const MAX_PERSISTED_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_METADATA_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleMetadata {
    pub rule_provider: String,
    pub version: String,
}

#[derive(Default)]
struct StoreState {
    metadata: Option<RuleMetadata>,
}

/// One owner-local lock has the same scope as Java's static `RULES_LOCK`: it covers reads,
/// staging writes, all three renames, and recovery.  No package or generic system state is held.
pub struct IntegrityRuleStore {
    data_system: PathBuf,
    rules: PathBuf,
    staging: PathBuf,
    temporary: PathBuf,
    state: Mutex<StoreState>,
}

impl IntegrityRuleStore {
    pub fn open(data_system: impl AsRef<Path>) -> Result<Self, String> {
        let data_system = data_system.as_ref().to_path_buf();
        let store = Self {
            rules: data_system.join(RULES_DIRECTORY),
            staging: data_system.join(STAGING_DIRECTORY),
            temporary: data_system.join(TEMPORARY_DIRECTORY),
            data_system,
            state: Mutex::new(StoreState::default()),
        };
        store.recover()?;
        Ok(store)
    }

    /// Matches `IntegrityFileManager.initialized()`, except that only a fully parseable triplet is
    /// considered initialized.  A corrupted triplet therefore fails open at verification rather
    /// than being partly evaluated.
    pub fn initialized(&self) -> bool {
        self.lock().metadata.is_some()
    }

    pub fn metadata(&self) -> Option<RuleMetadata> {
        self.lock().metadata.clone()
    }

    pub fn read_all_rules(&self) -> Result<Vec<Rule>, String> {
        // `getCurrentRules` calls IntegrityFileManager.readRules(null) directly rather than the
        // evaluation engine's `initialized()` gate. Keep its diagnostic/public-query behavior:
        // a standalone readable rules file can still be returned even if metadata is absent.
        let _state = self.lock();
        codec::parse_all(&read_file(
            &self.rules.join(RULES_FILE),
            MAX_PERSISTED_FILE_BYTES,
        )?)
    }

    /// Uses the original indexing layout when it is valid.  If indexing selection itself cannot
    /// be made, mirror `IntegrityFileManager.readRules` and parse all rules instead.
    pub fn read_rules_for_metadata(
        &self,
        metadata: &AppInstallMetadata,
    ) -> Result<Vec<Rule>, String> {
        let _state = self.lock();
        if _state.metadata.is_none() {
            return Err("integrity rules are not initialized".to_owned());
        }
        let rules = read_file(&self.rules.join(RULES_FILE), MAX_PERSISTED_FILE_BYTES)?;
        let indexing = read_file(&self.rules.join(INDEXING_FILE), MAX_PERSISTED_FILE_BYTES)
            .and_then(|index| codec::parse_indexing(&index))
            .and_then(|index| {
                index.validate_against(&rules)?;
                Ok(index)
            });
        match indexing {
            // This is the normal indexed read. A later parser error is intentionally propagated:
            // RuleEvaluationEngine turns a rule-load failure into its default allow result.
            Ok(index) => codec::parse_for_metadata(&rules, &index, metadata),
            // API 34 falls back to parsing all rules only when index discovery itself fails.
            Err(_) => codec::parse_all(&rules),
        }
    }

    /// Serializes and validates a complete staged generation before the directory exchange.  The
    /// old committed generation is preserved in `temp` until the new primary directory rename and
    /// its parent directory fsync have completed.
    pub fn write_rule_set(&self, rule_provider: String, rule_set: &RuleSet) -> Result<(), String> {
        let mut state = self.lock();
        let metadata = RuleMetadata {
            rule_provider,
            version: rule_set.version.clone(),
        };
        let (rules, indexing) = codec::serialize(&rule_set.rules)?;

        self.remove_owned_directory(&self.staging)?;
        self.create_owned_directory(&self.staging)?;
        write_file_sync(
            &self.staging.join(METADATA_FILE),
            serialize_metadata(&metadata).as_bytes(),
        )?;
        write_file_sync(&self.staging.join(RULES_FILE), &rules)?;
        write_file_sync(&self.staging.join(INDEXING_FILE), &indexing)?;
        sync_directory(&self.staging)?;
        // Never swap a generation that cannot round-trip through its own production parser.
        self.validate_candidate(&self.staging)?;
        sync_directory(&self.data_system)?;

        self.remove_owned_directory(&self.temporary)?;
        let had_primary = self.owned_path_present(&self.rules);
        if had_primary {
            fs::rename(&self.rules, &self.temporary)
                .map_err(|error| format!("moving old integrity rules to temp: {error}"))?;
            sync_directory(&self.data_system)?;
        }
        if let Err(error) = fs::rename(&self.staging, &self.rules) {
            // The first rename is recoverable until a replacement primary exists.  Return the old
            // generation to primary before surfacing the write failure.
            if had_primary
                && !self.owned_path_present(&self.rules)
                && self.owned_path_present(&self.temporary)
            {
                let _ = fs::rename(&self.temporary, &self.rules);
                let _ = sync_directory(&self.data_system);
            }
            return Err(format!("publishing staged integrity rules: {error}"));
        }
        // Publication has occurred. Keep in-memory metadata coherent even if later durability or
        // old-generation cleanup reports an error; recovery will validate the same primary.
        state.metadata = Some(metadata);
        sync_directory(&self.data_system)?;

        // Keep Java's final temp -> staging exchange, then empty staging for the next writer.  A
        // crash at any point is resolved by `recover` according to the valid primary candidate.
        if self.owned_path_present(&self.temporary) {
            fs::rename(&self.temporary, &self.staging)
                .map_err(|error| format!("returning old integrity rules to staging: {error}"))?;
            sync_directory(&self.data_system)?;
            self.remove_owned_directory(&self.staging)?;
        }
        self.create_owned_directory(&self.staging)?;
        sync_directory(&self.data_system)?;
        Ok(())
    }

    /// Re-evaluates primary, staging and temp under the same lock used for directory exchange.
    /// It chooses primary if valid (an unfinished staging write has not committed); otherwise a
    /// valid staging generation wins over temp, matching the point after `rules -> temp`.
    pub fn recover(&self) -> Result<(), String> {
        let mut state = self.lock();
        self.create_owned_directory(&self.staging)?;
        let primary = self.validate_candidate(&self.rules).ok();
        let staged = self.validate_candidate(&self.staging).ok();
        let temporary = self.validate_candidate(&self.temporary).ok();

        if let Some(metadata) = primary {
            // Existing valid primary means a prior staging write had not reached its commit point,
            // or a newer primary already won.  Stale generations are only cleanup material.
            self.remove_owned_directory(&self.staging)?;
            self.create_owned_directory(&self.staging)?;
            self.remove_owned_directory(&self.temporary)?;
            sync_directory(&self.data_system)?;
            state.metadata = Some(metadata);
            return Ok(());
        }

        if let Some(metadata) = staged {
            self.promote_recovered(&self.staging)?;
            self.remove_owned_directory(&self.temporary)?;
            self.create_owned_directory(&self.staging)?;
            sync_directory(&self.data_system)?;
            state.metadata = Some(metadata);
            return Ok(());
        }

        if let Some(metadata) = temporary {
            self.promote_recovered(&self.temporary)?;
            self.remove_owned_directory(&self.staging)?;
            self.create_owned_directory(&self.staging)?;
            sync_directory(&self.data_system)?;
            state.metadata = Some(metadata);
            return Ok(());
        }

        // No fully valid candidate exists.  Leave an unreadable primary in place for diagnosis;
        // it is never treated as initialized and a subsequent atomic update replaces it safely.
        self.create_owned_directory(&self.staging)?;
        state.metadata = None;
        Ok(())
    }

    fn promote_recovered(&self, source: &Path) -> Result<(), String> {
        if self.owned_path_present(&self.rules) {
            self.remove_owned_directory(&self.rules)?;
        }
        fs::rename(source, &self.rules)
            .map_err(|error| format!("promoting recovered integrity rules: {error}"))?;
        sync_directory(&self.data_system)
    }

    fn validate_candidate(&self, directory: &Path) -> Result<RuleMetadata, String> {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_dir() => {}
            Ok(_) => {
                return Err("integrity candidate directory is not an owned directory".to_owned());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err("integrity candidate directory is absent".to_owned());
            }
            Err(error) => {
                return Err(format!(
                    "checking integrity candidate directory {}: {error}",
                    directory.display()
                ));
            }
        }
        let metadata = parse_metadata(&read_file(
            &directory.join(METADATA_FILE),
            MAX_METADATA_BYTES,
        )?)?;
        let rules = read_file(&directory.join(RULES_FILE), MAX_PERSISTED_FILE_BYTES)?;
        let indexing = read_file(&directory.join(INDEXING_FILE), MAX_PERSISTED_FILE_BYTES)?;
        codec::parse_all(&rules)?;
        let indexing: Indexing = codec::parse_indexing(&indexing)?;
        indexing.validate_against(&rules)?;
        Ok(metadata)
    }

    fn create_owned_directory(&self, directory: &Path) -> Result<(), String> {
        if directory == self.data_system.as_path() {
            return Err("integrity store may not create its data-system parent".to_owned());
        }
        if let Ok(metadata) = fs::symlink_metadata(directory) {
            if !metadata.file_type().is_dir() {
                self.remove_owned_directory(directory)?;
            }
        }
        fs::create_dir_all(directory).map_err(|error| {
            format!(
                "creating integrity directory {}: {error}",
                directory.display()
            )
        })?;
        set_directory_mode(directory)?;
        Ok(())
    }

    fn remove_owned_directory(&self, directory: &Path) -> Result<(), String> {
        // All targets are fixed descendants selected in `open`; no caller-provided filesystem path
        // reaches this method.  Keep the guard to prevent a future refactor broadening deletion.
        if directory.parent() != Some(self.data_system.as_path()) {
            return Err("refusing to remove a directory outside the integrity owner".to_owned());
        }
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_dir() => {
                fs::remove_dir_all(directory).map_err(|error| {
                    format!(
                        "removing stale integrity directory {}: {error}",
                        directory.display()
                    )
                })?;
            }
            Ok(_) => {
                fs::remove_file(directory).map_err(|error| {
                    format!(
                        "removing stale integrity path {}: {error}",
                        directory.display()
                    )
                })?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "checking stale integrity path {}: {error}",
                    directory.display()
                ));
            }
        }
        Ok(())
    }

    fn owned_path_present(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok()
    }

    fn lock(&self) -> MutexGuard<'_, StoreState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn write_file_sync(path: &Path, contents: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("creating integrity file {}: {error}", path.display()))?;
    set_file_mode(path)?;
    file.write_all(contents)
        .map_err(|error| format!("writing integrity file {}: {error}", path.display()))?;
    file.sync_all()
        .map_err(|error| format!("syncing integrity file {}: {error}", path.display()))
}

fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        format!(
            "reading integrity file metadata {}: {error}",
            path.display()
        )
    })?;
    if !metadata.file_type().is_file() {
        return Err(format!(
            "integrity file {} is not a regular owner file",
            path.display()
        ));
    }
    let length = metadata.len();
    if length > limit {
        return Err(format!(
            "integrity file {} exceeds safe {} byte limit",
            path.display(),
            limit
        ));
    }
    fs::read(path).map_err(|error| format!("reading integrity file {}: {error}", path.display()))
}

fn sync_directory(path: &Path) -> Result<(), String> {
    File::open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("syncing integrity directory {}: {error}", path.display()))
}

#[cfg(unix)]
fn set_directory_mode(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|error| {
        format!(
            "setting integrity directory mode {}: {error}",
            path.display()
        )
    })
}

#[cfg(not(unix))]
fn set_directory_mode(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn set_file_mode(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("setting integrity file mode {}: {error}", path.display()))
}

#[cfg(not(unix))]
fn set_file_mode(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn serialize_metadata(metadata: &RuleMetadata) -> String {
    // RuleMetadataSerializer emits two sibling tags, not an owner-invented wrapper.  Android's
    // pull parser accepts this stream and rejects unknown tags, so preserve that exact schema.
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<P>{}</P>\n<V>{}</V>\n",
        escape_xml(&metadata.rule_provider),
        escape_xml(&metadata.version)
    )
}

fn parse_metadata(bytes: &[u8]) -> Result<RuleMetadata, String> {
    let xml =
        std::str::from_utf8(bytes).map_err(|_| "integrity metadata is not UTF-8 XML".to_owned())?;
    let mut remainder = xml;
    let mut provider = String::new();
    let mut version = String::new();
    while !remainder.trim_start().is_empty() {
        remainder = remainder.trim_start();
        if let Some(after) = remainder.strip_prefix("<?") {
            let end = after
                .find("?>")
                .ok_or_else(|| "unterminated metadata processing instruction".to_owned())?;
            remainder = &after[end + 2..];
            continue;
        }
        if let Some(after) = remainder.strip_prefix("<!--") {
            let end = after
                .find("-->")
                .ok_or_else(|| "unterminated metadata comment".to_owned())?;
            remainder = &after[end + 3..];
            continue;
        }
        let (tag, after_open) = parse_open_tag(remainder)?;
        let close = format!("</{tag}>");
        let end = after_open
            .find(&close)
            .ok_or_else(|| format!("metadata tag {tag} has no close tag"))?;
        let text = &after_open[..end];
        if text.contains('<') {
            return Err(format!("metadata tag {tag} contains nested markup"));
        }
        let value = unescape_xml(text)?;
        match tag {
            "P" => provider = value,
            "V" => version = value,
            _ => return Err(format!("unknown tag in integrity metadata: {tag}")),
        }
        remainder = &after_open[end + close.len()..];
    }
    Ok(RuleMetadata {
        rule_provider: provider,
        version,
    })
}

fn parse_open_tag(value: &str) -> Result<(&str, &str), String> {
    let after = value
        .strip_prefix('<')
        .ok_or_else(|| "metadata does not begin with a tag".to_owned())?;
    let end = after
        .find('>')
        .ok_or_else(|| "unterminated metadata open tag".to_owned())?;
    let tag = &after[..end];
    if tag.is_empty() || tag.contains(char::is_whitespace) || tag.contains('/') {
        return Err("malformed integrity metadata tag".to_owned());
    }
    Ok((tag, &after[end + 1..]))
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '\"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            character => escaped.push(character),
        }
    }
    escaped
}

fn unescape_xml(value: &str) -> Result<String, String> {
    let mut output = String::with_capacity(value.len());
    let mut remainder = value;
    while let Some(index) = remainder.find('&') {
        output.push_str(&remainder[..index]);
        let entity = &remainder[index + 1..];
        let end = entity
            .find(';')
            .ok_or_else(|| "unterminated XML entity in integrity metadata".to_owned())?;
        let entity = &entity[..end];
        match entity {
            "amp" => output.push('&'),
            "lt" => output.push('<'),
            "gt" => output.push('>'),
            "quot" => output.push('\"'),
            "apos" => output.push('\''),
            entity if entity.starts_with("#x") => {
                push_xml_codepoint(&mut output, u32::from_str_radix(&entity[2..], 16).ok())?
            }
            entity if entity.starts_with('#') => {
                push_xml_codepoint(&mut output, entity[1..].parse::<u32>().ok())?
            }
            _ => {
                return Err(format!(
                    "unknown XML entity &{entity}; in integrity metadata"
                ))
            }
        }
        remainder = &remainder[index + end + 2..];
    }
    output.push_str(remainder);
    Ok(output)
}

fn push_xml_codepoint(output: &mut String, codepoint: Option<u32>) -> Result<(), String> {
    let character = codepoint
        .and_then(char::from_u32)
        .ok_or_else(|| "invalid numeric XML entity in integrity metadata".to_owned())?;
    output.push(character);
    Ok(())
}
