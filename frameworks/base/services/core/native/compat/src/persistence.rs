// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{CompatChange, PackageOverride};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

pub(crate) fn backup_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.bak", path.display()))
}

pub(crate) fn read_config(path: &Path) -> Result<Vec<CompatChange>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut changes = Vec::new();
    for event in EventReader::new(BufReader::new(file)) {
        match event.map_err(|error| error.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } if name.local_name == "compat-change" => {
                let id = parse_i64(attribute(&attributes, "id").unwrap_or("0"), "id")?;
                let enable_after = parse_optional_i32(&attributes, "enableAfterTargetSdk")?;
                let enable_since = parse_optional_i32(&attributes, "enableSinceTargetSdk")?;
                let enable_since_target_sdk = if enable_after > 0 {
                    // Java int arithmetic in CompatibilityChangeInfo wraps here in release
                    // builds; preserve even malformed/vendor edge values mechanically.
                    enable_after.wrapping_add(1)
                } else if enable_since > 0 {
                    enable_since
                } else {
                    -1
                };
                changes.push(CompatChange {
                    id,
                    name: attribute(&attributes, "name").map(str::to_owned),
                    enable_since_target_sdk,
                    disabled: java_boolean(attribute(&attributes, "disabled")),
                    logging_only: java_boolean(attribute(&attributes, "loggingOnly")),
                    description: attribute(&attributes, "description").map(str::to_owned),
                    overridable: java_boolean(attribute(&attributes, "overridable")),
                    raw_overrides: BTreeMap::new(),
                    evaluated_overrides: BTreeMap::new(),
                });
            }
            _ => {}
        }
    }
    Ok(changes)
}

fn parse_optional_i32(attributes: &[OwnedAttribute], name: &str) -> Result<i32, String> {
    attribute(attributes, name)
        .map(|value| {
            value
                .parse::<i32>()
                .map_err(|error| format!("invalid {name} {value:?}: {error}"))
        })
        .transpose()
        .map(|value| value.unwrap_or(-1))
}

fn parse_i64(value: &str, name: &str) -> Result<i64, String> {
    value
        .parse::<i64>()
        .map_err(|error| format!("invalid {name} {value:?}: {error}"))
}

fn java_boolean(value: Option<&str>) -> bool {
    value.map_or(false, |value| value.eq_ignore_ascii_case("true"))
}

fn attribute<'a>(attributes: &'a [OwnedAttribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name.local_name == name)
        .map(|attribute| attribute.value.as_str())
}

#[derive(Default)]
pub(crate) struct LoadedChangeOverrides {
    change_id: i64,
    deferred: Vec<(String, bool)>,
    validated: Vec<(String, bool)>,
    raw: Vec<(String, PackageOverride)>,
}

#[derive(Clone, Copy)]
enum OverrideSection {
    None,
    Deferred,
    Validated,
    Raw,
}

pub(crate) fn read_overrides(path: &Path) -> Result<Vec<LoadedChangeOverrides>, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut result = Vec::new();
    let mut current: Option<LoadedChangeOverrides> = None;
    let mut section = OverrideSection::None;

    for event in EventReader::new(BufReader::new(file)) {
        match event.map_err(|error| error.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => match name.local_name.as_str() {
                "change-overrides" => {
                    if current.is_some() {
                        return Err("nested change-overrides element".to_owned());
                    }
                    current = Some(LoadedChangeOverrides {
                        change_id: parse_i64(
                            attribute(&attributes, "changeId").unwrap_or("0"),
                            "changeId",
                        )?,
                        ..LoadedChangeOverrides::default()
                    });
                    section = OverrideSection::None;
                }
                "deferred" if current.is_some() => section = OverrideSection::Deferred,
                "validated" if current.is_some() => section = OverrideSection::Validated,
                "raw" if current.is_some() => section = OverrideSection::Raw,
                "override-value" => {
                    let Some(current) = current.as_mut() else {
                        continue;
                    };
                    let package_name = attribute(&attributes, "packageName")
                        .ok_or_else(|| "override-value has no packageName".to_owned())?
                        .to_owned();
                    let enabled = java_boolean(attribute(&attributes, "enabled"));
                    match section {
                        OverrideSection::Deferred => {
                            current.deferred.push((package_name, enabled));
                        }
                        OverrideSection::Validated => {
                            current.validated.push((package_name, enabled));
                        }
                        OverrideSection::None | OverrideSection::Raw => {}
                    }
                }
                "raw-override-value" => {
                    let Some(current) = current.as_mut() else {
                        continue;
                    };
                    if !matches!(section, OverrideSection::Raw) {
                        continue;
                    }
                    let package_name = attribute(&attributes, "packageName")
                        .ok_or_else(|| "raw-override-value has no packageName".to_owned())?
                        .to_owned();
                    let min_version_code = parse_i64(
                        attribute(&attributes, "minVersionCode").unwrap_or("0"),
                        "minVersionCode",
                    )?;
                    let max_version_code = parse_i64(
                        attribute(&attributes, "maxVersionCode").unwrap_or("0"),
                        "maxVersionCode",
                    )?;
                    let package_override = PackageOverride::new(
                        min_version_code,
                        max_version_code,
                        java_boolean(attribute(&attributes, "enabled")),
                    )
                    .map_err(|error| error.to_string())?;
                    current.raw.push((package_name, package_override));
                }
                _ => {}
            },
            XmlEvent::EndElement { name } => match name.local_name.as_str() {
                "change-overrides" => {
                    let change = current
                        .take()
                        .ok_or_else(|| "change-overrides end without start".to_owned())?;
                    result.push(change);
                    section = OverrideSection::None;
                }
                "deferred" | "validated" | "raw" => section = OverrideSection::None,
                _ => {}
            },
            _ => {}
        }
    }
    if current.is_some() {
        return Err("change-overrides element is not closed".to_owned());
    }
    Ok(result)
}

pub(crate) fn apply_loaded_overrides(
    changes: &mut BTreeMap<i64, CompatChange>,
    loaded: Vec<LoadedChangeOverrides>,
) {
    for loaded_change in loaded {
        let Some(change) = changes.get_mut(&loaded_change.change_id) else {
            log::warn!(
                "Change ID {} not found; skipping its PlatformCompat overrides",
                loaded_change.change_id
            );
            continue;
        };
        for (package_name, enabled) in loaded_change.deferred {
            change
                .raw_overrides
                .insert(package_name, PackageOverride::unbounded(enabled));
        }
        for (package_name, enabled) in loaded_change.validated {
            change
                .evaluated_overrides
                .insert(package_name.clone(), enabled);
            change
                .raw_overrides
                .insert(package_name, PackageOverride::unbounded(enabled));
        }
        for (package_name, package_override) in loaded_change.raw {
            change.raw_overrides.insert(package_name, package_override);
        }
    }
}

pub(crate) fn write_overrides(
    path: &Path,
    changes: &BTreeMap<i64, CompatChange>,
) -> Result<(), String> {
    let backup = backup_path(path);
    if path.exists() {
        if backup.exists() {
            fs::remove_file(path)
                .map_err(|error| format!("could not remove {}: {error}", path.display()))?;
        } else {
            fs::rename(path, &backup).map_err(|error| {
                format!(
                    "could not rename {} to {}: {error}",
                    path.display(),
                    backup.display()
                )
            })?;
        }
    }

    let result = write_override_document(path, changes);
    if result.is_ok() {
        if let Err(error) = fs::remove_file(&backup) {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!(
                    "could not remove PlatformCompat backup {}: {}",
                    backup.display(),
                    error
                );
            }
        }
    }
    result
}

fn write_override_document(
    path: &Path,
    changes: &BTreeMap<i64, CompatChange>,
) -> Result<(), String> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(|error| format!("could not create {}: {error}", path.display()))?;
    let mut output = BufWriter::new(file);
    output
        .write_all(b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<overrides>\n")
        .map_err(|error| error.to_string())?;
    for change in changes.values() {
        if change.raw_overrides.is_empty() {
            continue;
        }
        writeln!(output, "    <change-overrides changeId=\"{}\">", change.id)
            .map_err(|error| error.to_string())?;
        output
            .write_all(b"        <validated>\n")
            .map_err(|error| error.to_string())?;
        for (package_name, enabled) in &change.evaluated_overrides {
            writeln!(
                output,
                "            <override-value packageName=\"{}\" enabled=\"{}\">",
                xml_attribute(package_name),
                enabled
            )
            .and_then(|_| output.write_all(b"            </override-value>\n"))
            .map_err(|error| error.to_string())?;
        }
        output
            .write_all(b"        </validated>\n        <raw>\n")
            .map_err(|error| error.to_string())?;
        for (package_name, package_override) in &change.raw_overrides {
            writeln!(
                output,
                concat!(
                    "            <raw-override-value packageName=\"{}\" ",
                    "minVersionCode=\"{}\" maxVersionCode=\"{}\" enabled=\"{}\">"
                ),
                xml_attribute(package_name),
                package_override.min_version_code(),
                package_override.max_version_code(),
                package_override.is_enabled()
            )
            .and_then(|_| output.write_all(b"            </raw-override-value>\n"))
            .map_err(|error| error.to_string())?;
        }
        output
            .write_all(b"        </raw>\n    </change-overrides>\n")
            .map_err(|error| error.to_string())?;
    }
    output
        .write_all(b"</overrides>\n")
        .and_then(|_| output.flush())
        .map_err(|error| error.to_string())
}

fn xml_attribute(value: &str) -> String {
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
