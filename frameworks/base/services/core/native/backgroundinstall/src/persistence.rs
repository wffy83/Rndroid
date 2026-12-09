// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `/data/system/bic/states` AtomicFile and protobuf wire format.

use native_atomic_file::{open_atomic_read, start_atomic_write};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// `UserHandle.USER_NULL`.  A decoded entry with this exact value is ignored by AOSP.
const USER_NULL: i32 = -10_000;
const OUTER_BACKGROUND_INSTALLED_PACKAGE_FIELD: u64 = 1;
const ENTRY_PACKAGE_NAME_FIELD: u64 = 1;
const ENTRY_USER_ID_FIELD: u64 = 2;
const WIRE_VARINT: u64 = 0;
const WIRE_FIXED64: u64 = 1;
const WIRE_LENGTH_DELIMITED: u64 = 2;
const WIRE_START_GROUP: u64 = 3;
const WIRE_END_GROUP: u64 = 4;
const WIRE_FIXED32: u64 = 5;

/// Native form of the Java `SparseSetArray<String>`.
///
/// `SparseSetArray` removes an outer user key once its final package is removed.  The BTree
/// representation retains that observable set behavior and serializes user IDs in SparseArray's
/// ascending-key order.  Package order is not part of the protobuf contract.
#[derive(Clone, Debug, Default)]
pub(crate) struct BackgroundInstalledPackages {
    packages: BTreeMap<i32, BTreeSet<String>>,
}

impl BackgroundInstalledPackages {
    pub(crate) fn contains(&self, user_id: i32, package_name: &str) -> bool {
        self.packages
            .get(&user_id)
            .map_or(false, |packages| packages.contains(package_name))
    }

    pub(crate) fn add(&mut self, user_id: i32, package_name: String) {
        self.packages
            .entry(user_id)
            .or_default()
            .insert(package_name);
    }

    pub(crate) fn remove(&mut self, user_id: i32, package_name: &str) {
        let remove_user = self
            .packages
            .get_mut(&user_id)
            .map(|packages| {
                packages.remove(package_name);
                packages.is_empty()
            })
            .unwrap_or(false);
        if remove_user {
            self.packages.remove(&user_id);
        }
    }

    fn entries(&self) -> impl Iterator<Item = (i32, &str)> {
        self.packages.iter().flat_map(|(user_id, packages)| {
            packages
                .iter()
                .map(move |package_name| (*user_id, package_name.as_str()))
        })
    }
}

/// The one `AtomicFile` owned by API-34 BackgroundInstallControlService.
#[derive(Clone, Debug)]
pub(crate) struct BackgroundInstallStore {
    path: PathBuf,
}

impl BackgroundInstallStore {
    pub(crate) fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self {
            path: data_root.as_ref().join("system/bic/states"),
        }
    }

    /// Mirrors lazy `initBackgroundInstalledPackages()`.  AOSP creates an empty in-memory set
    /// before opening the file, ignores every read/proto failure after logging it, and preserves
    /// entries decoded before a malformed suffix.
    pub(crate) fn load(&self) -> (BackgroundInstalledPackages, Vec<String>) {
        // API-34 BIC checks the base path before it constructs/opens AtomicFile.  Consequently a
        // lone legacy `.bak` is deliberately ignored here; if the base exists, `openRead` still
        // performs AtomicFile's ordinary legacy-backup restoration.
        if !self.path.exists() {
            return (BackgroundInstalledPackages::default(), Vec::new());
        }

        let mut input = match open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (BackgroundInstalledPackages::default(), Vec::new())
            }
            Err(error) => {
                return (
                    BackgroundInstalledPackages::default(),
                    vec![format!(
                        "BackgroundInstallControlService: read states: {error}"
                    )],
                )
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = input.read_to_end(&mut bytes) {
            return (
                BackgroundInstalledPackages::default(),
                vec![format!(
                    "BackgroundInstallControlService: read states: {error}"
                )],
            );
        }
        parse(&bytes)
    }

    /// Mirrors `AtomicFile.startWrite`, `ProtoOutputStream.flush`, and `finishWrite`.  Callers
    /// retain the in-memory state if this fails, exactly like the Java handler path.
    pub(crate) fn write(&self, packages: &BackgroundInstalledPackages) -> Result<(), String> {
        let bytes = encode(packages);
        let (mut output, temporary) = start_atomic_write(&self.path)
            .map_err(|error| format!("start write states protobuf: {error}"))?;
        // AtomicFile.finishWrite logs a failed FileUtils.sync but still closes and renames the
        // `.new` file.  Only ProtoOutputStream write/flush exceptions take failWrite's delete
        // path, so do not turn a best-effort sync diagnostic into a lost state update here.
        let result = output.write_all(&bytes).and_then(|()| output.flush());
        if let Err(error) = result {
            drop(output);
            let _ = fs::remove_file(temporary);
            return Err(format!("finish write states protobuf: {error}"));
        }
        let _ = output.sync_all();
        drop(output);
        fs::rename(temporary, &self.path)
            .map_err(|error| format!("finish write states protobuf: {error}"))
    }
}

fn encode(packages: &BackgroundInstalledPackages) -> Vec<u8> {
    let mut output = Vec::new();
    for (user_id, package_name) in packages.entries() {
        let mut entry = Vec::new();
        write_key(&mut entry, ENTRY_PACKAGE_NAME_FIELD, WIRE_LENGTH_DELIMITED);
        write_varint(&mut entry, package_name.len() as u64);
        entry.extend_from_slice(package_name.as_bytes());
        write_key(&mut entry, ENTRY_USER_ID_FIELD, WIRE_VARINT);
        // ProtoOutputStream.write(int) has protobuf int32's sign-extension behavior.
        write_varint(&mut entry, user_id.wrapping_add(1) as i64 as u64);

        write_key(
            &mut output,
            OUTER_BACKGROUND_INSTALLED_PACKAGE_FIELD,
            WIRE_LENGTH_DELIMITED,
        );
        write_varint(&mut output, entry.len() as u64);
        output.extend_from_slice(&entry);
    }
    output
}

fn parse(bytes: &[u8]) -> (BackgroundInstalledPackages, Vec<String>) {
    let mut packages = BackgroundInstalledPackages::default();
    let mut diagnostics = Vec::new();
    let mut position = 0usize;
    while position < bytes.len() {
        let key = match read_varint(bytes, &mut position) {
            Ok(value) if value != 0 => value,
            Ok(_) => {
                diagnostics
                    .push("BackgroundInstallControlService: invalid protobuf key".to_owned());
                break;
            }
            Err(error) => {
                diagnostics.push(format!(
                    "BackgroundInstallControlService: read states: {error}"
                ));
                break;
            }
        };
        let field = key >> 3;
        let wire_type = key & 0x7;
        if field == OUTER_BACKGROUND_INSTALLED_PACKAGE_FIELD {
            if wire_type != WIRE_LENGTH_DELIMITED {
                diagnostics.push(
                    "BackgroundInstallControlService: background-install entry has wrong wire type"
                        .to_owned(),
                );
                break;
            }
            let entry = match read_length_delimited(bytes, &mut position) {
                Ok(entry) => entry,
                Err(error) => {
                    diagnostics.push(format!(
                        "BackgroundInstallControlService: read states: {error}"
                    ));
                    break;
                }
            };
            match parse_entry(entry) {
                Ok((Some(package_name), user_id)) if user_id != USER_NULL => {
                    packages.add(user_id, package_name);
                }
                Ok(_) => diagnostics.push(
                    "BackgroundInstallControlService: failed to get packageName or UserId from proto file"
                        .to_owned(),
                ),
                Err(error) => {
                    diagnostics
                        .push(format!("BackgroundInstallControlService: read states: {error}"));
                    break;
                }
            }
            continue;
        }
        if let Err(error) = skip_field(bytes, &mut position, wire_type) {
            diagnostics.push(format!(
                "BackgroundInstallControlService: read states: {error}"
            ));
            break;
        }
    }
    (packages, diagnostics)
}

fn parse_entry(bytes: &[u8]) -> Result<(Option<String>, i32), String> {
    let mut package_name = None;
    let mut user_id = USER_NULL;
    let mut position = 0usize;
    while position < bytes.len() {
        let key = read_varint(bytes, &mut position)?;
        if key == 0 {
            return Err("invalid protobuf key".to_owned());
        }
        let field = key >> 3;
        let wire_type = key & 0x7;
        match field {
            ENTRY_PACKAGE_NAME_FIELD => {
                if wire_type != WIRE_LENGTH_DELIMITED {
                    return Err("package-name field has wrong wire type".to_owned());
                }
                let raw = read_length_delimited(bytes, &mut position)?;
                // Java's `new String(bytes, UTF_8)` replaces malformed sequences rather than
                // rejecting an otherwise readable AtomicFile record.
                package_name = Some(String::from_utf8_lossy(raw).into_owned());
            }
            ENTRY_USER_ID_FIELD => {
                if wire_type != WIRE_VARINT {
                    return Err("user-id field has wrong wire type".to_owned());
                }
                // ProtoInputStream.readInt preserves the low 32 bits of the varint.
                user_id = (read_varint(bytes, &mut position)? as u32 as i32).wrapping_sub(1);
            }
            _ => {
                // Java warns for an unknown nested field, but it keeps processing this record.
                skip_field(bytes, &mut position, wire_type)?;
            }
        }
    }
    Ok((package_name, user_id))
}

fn write_key(output: &mut Vec<u8>, field: u64, wire_type: u64) {
    write_varint(output, (field << 3) | wire_type);
}

fn write_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn read_varint(bytes: &[u8], position: &mut usize) -> Result<u64, String> {
    let mut value = 0u64;
    for index in 0..10usize {
        let byte = *bytes
            .get(*position)
            .ok_or_else(|| "truncated protobuf varint".to_owned())?;
        *position += 1;
        if index == 9 && byte > 1 {
            return Err("overlong protobuf varint".to_owned());
        }
        let shift = index * 7;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("overlong protobuf varint".to_owned())
}

fn read_length_delimited<'a>(bytes: &'a [u8], position: &mut usize) -> Result<&'a [u8], String> {
    let length = usize::try_from(read_varint(bytes, position)?)
        .map_err(|_| "protobuf length does not fit usize".to_owned())?;
    let end = (*position)
        .checked_add(length)
        .ok_or_else(|| "protobuf length overflow".to_owned())?;
    let value = bytes
        .get(*position..end)
        .ok_or_else(|| "truncated protobuf length-delimited field".to_owned())?;
    *position = end;
    Ok(value)
}

fn skip_field(bytes: &[u8], position: &mut usize, wire_type: u64) -> Result<(), String> {
    match wire_type {
        WIRE_VARINT => {
            let _ = read_varint(bytes, position)?;
            Ok(())
        }
        WIRE_FIXED64 => skip_bytes(bytes, position, 8),
        WIRE_LENGTH_DELIMITED => {
            let _ = read_length_delimited(bytes, position)?;
            Ok(())
        }
        WIRE_START_GROUP => skip_group(bytes, position),
        WIRE_END_GROUP => Err("unexpected protobuf end-group".to_owned()),
        WIRE_FIXED32 => skip_bytes(bytes, position, 4),
        _ => Err(format!("unknown protobuf wire type {wire_type}")),
    }
}

fn skip_group(bytes: &[u8], position: &mut usize) -> Result<(), String> {
    loop {
        let key = read_varint(bytes, position)?;
        if key == 0 {
            return Err("invalid protobuf key".to_owned());
        }
        let wire_type = key & 0x7;
        if wire_type == WIRE_END_GROUP {
            return Ok(());
        }
        skip_field(bytes, position, wire_type)?;
    }
}

fn skip_bytes(bytes: &[u8], position: &mut usize, count: usize) -> Result<(), String> {
    let end = (*position)
        .checked_add(count)
        .ok_or_else(|| "protobuf skip overflow".to_owned())?;
    if end > bytes.len() {
        return Err("truncated protobuf fixed-width field".to_owned());
    }
    *position = end;
    Ok(())
}
