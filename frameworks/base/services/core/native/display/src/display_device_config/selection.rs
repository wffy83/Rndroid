// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original DisplayDeviceConfig source selection. Existing files are returned for this same
//! owner's parser; they are never converted to absence or replaced by a global configuration.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{integer, NativeApplicationContext, Result, CONFIG_DEFAULTUIMODETYPE};
use native_framework::native_environment_root::{partition_path, Partition};
use native_file_path_client::{FilePath, OperationError};

pub enum PrimarySelection {
    /// Existing regular file; the original XML loader remains a separate, unfinished branch.
    File(FilePath),
    /// No per-device file on the first display: initFromGlobalXml.
    GlobalResources,
    /// No per-device file on a subsequent display: initFromDefaultValues.
    PlatformDefaults,
}
fn root(partition: Partition) -> Result<FilePath> {
    Ok(FilePath::new(Some(partition_path(partition)?)).map_err(OperationError::from)?)
}
fn config_path(root: &FilePath, filename: &str) -> Result<FilePath> {
    let mut path = root.clone();
    // Original Environment.buildPath's successive File(parent, child) normalization.
    for child in ["etc", "displayconfig", filename] {
        path = path.child(Some(&child.to_utf16_vec())).map_err(OperationError::from)?;
    }
    Ok(path)
}
pub fn select_primary(id: i64, first: bool) -> Result<PrimarySelection> {
    for partition in [Partition::Product, Partition::Vendor] {
        let base = root(partition)?;
        for suffix in 0..3 {
            let name = match suffix { 0 => format!("display_id_{id}.xml"),
                1 => format!("display_{}.xml", id & !(1_i64 << 62)),
                _ => format!("display_port_{}.xml", id & 0xff) };
            let file = config_path(&base, &name)?;
            if !file.exists().map_err(OperationError::from)? { continue; }
            if !file.is_file().map_err(OperationError::from)? {
                let mut message: Vec<u16> = "Display configuration is not a file: ".to_utf16_vec();
                message.extend_from_slice(file.as_utf16()); message.extend(", skipping".encode_utf16());
                native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM, 6,
                    &"DisplayDeviceConfig".to_utf16_vec(), &message);
                continue;
            }
            return Ok(PrimarySelection::File(file));
        }
    }
    Ok(if first { PrimarySelection::GlobalResources } else { PrimarySelection::PlatformDefaults })
}
pub fn select_secondary(context: &NativeApplicationContext) -> Result<Option<FilePath>> {
    let mut candidates = vec![config_path(&root(Partition::Product)?, "default.xml")?,
        config_path(&root(Partition::Vendor)?, "default.xml")?];
    // UiModeManager is not started yet. Read original resource before testing any candidate.
    let mode = integer(context, CONFIG_DEFAULTUIMODETYPE)?;
    // Configuration.getUiModeTypeString: NORMAL/UNDEFINED/unknown deliberately return null.
    let suffix = match mode { 2 => Some("desk"), 3 => Some("car"), 4 => Some("television"),
        5 => Some("appliance"), 6 => Some("watch"), 7 => Some("vrheadset"), _ => None };
    let base = root(Partition::Root)?;
    if let Some(suffix) = suffix { candidates.push(config_path(&base, &format!("default_{suffix}.xml"))?); }
    candidates.push(config_path(&base, "default.xml")?);
    for file in candidates {
        if file.exists().map_err(OperationError::from)? && file.is_file().map_err(OperationError::from)? { return Ok(Some(file)); }
    }
    Ok(None)
}
