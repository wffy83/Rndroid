// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VolumeInfo.buildStorageVolume and StorageManager.getBestVolumeDescription for tx29.
//! Framework value operations retain the actual VolumeInfo and call the same Context-cached
//! manager's getters; there is no prefetched settings/volume registry or Resources cache.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_string_case_sdk_owner::lowercase_default;
#[cfg(not(native_framework_libcore))]
use native_string_case_client::lowercase_default;
use super::FrameworkStorageVolumeValue;
use native_system_resources_client::{storage_volume_strings as strings,
    system_string_classified, system_string_with_argument_classified};
use native_handler_runtime::CallbackFailure;
use native_file_path_client::FilePath;
use std::sync::Arc;
use super::{StorageVolumeInfo, NativeStorageManagerListenerClient};

/// Initial VolumeInfo field reads while StorageManagerService holds its mLock.
/// Description/record/disk queries use the retained object below, not these values.
pub struct FrameworkVolumeDescriptionFacts {
    pub id: String,
    pub fs_uuid: Option<String>,
    pub fs_type: Option<String>,
}

/// Original VolumeInfo.buildStorageVolume fields and same retained VolumeInfo.
pub struct FrameworkVolumeBuildFacts {
    pub description: FrameworkVolumeDescriptionFacts,
    pub volume_type: i32,
    pub volume_state: i32,
    pub mount_flags: i32,
    pub path: Option<String>,
    pub user_id: i32,
    pub report_unmounted: bool,
    pub volume: Arc<dyn StorageVolumeInfo>,
}

fn get_string(id: u32) -> Result<String, CallbackFailure> {
    system_string_classified(id).map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
}

fn boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}

pub fn disk_description(flags: i32, label: Option<&str>) -> Result<Option<String>, CallbackFailure> {
    let selected = if flags & (1 << 2) != 0 {
        (strings::STORAGE_SD_CARD, strings::STORAGE_SD_CARD_LABEL)
    } else if flags & (1 << 3) != 0 {
        (strings::STORAGE_USB_DRIVE, strings::STORAGE_USB_DRIVE_LABEL)
    } else { return Ok(None); };
    // Original default-Locale String.toLowerCase is evaluated separately at
    // each short-circuited predicate. The existing CoreLibArt owner performs
    // each actual Locale.getDefault read and ICU-backed mapping.
    let interesting = if let Some(value) = label.filter(|value| !value.is_empty()) {
        // The literal ATA contains no non-ASCII case-equivalent code points;
        // this finite comparison is the original equalsIgnoreCase("ata").
        if value.eq_ignore_ascii_case("ata") { false }
        else {
            let units = value.to_utf16_vec();
            let lower = lowercase_default(&units)?;
            let lower = lower.as_deref().unwrap_or(&units);
            if lower.windows(7).any(|part| part == [103, 101, 110, 101, 114, 105, 99]) { false }
            else {
                let lower = lowercase_default(&units)?;
                let lower = lower.as_deref().unwrap_or(&units);
                if lower.starts_with(&[117, 115, 98]) { false }
                else {
                    let lower = lowercase_default(&units)?;
                    !lower.as_deref().unwrap_or(&units).starts_with(&[109, 117, 108, 116, 105, 112, 108, 101])
                }
            }
        }
    } else { false };
    Ok(Some(if interesting {
        system_string_with_argument_classified(selected.1, label.expect("interesting label"))
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
    } else { get_string(selected.0)? }))
}

pub fn volume_description(id: &str, label: Option<&str>) -> Result<Option<String>, CallbackFailure> {
    if id == "private" || id.starts_with("emulated;") {
        return get_string(strings::STORAGE_INTERNAL).map(Some);
    }
    Ok(label.filter(|label| !label.is_empty()).map(str::to_owned))
}

fn converted_fs_uuid(uuid: Option<&str>) -> Result<Option<String>, CallbackFailure> {
    let Some(uuid) = uuid else { return Ok(None); }; // UUID_DEFAULT -> null String8
    if matches!(uuid, "primary_physical" | "system") { return Ok(Some(uuid.to_owned())); }
    if uuid.len() == 9 && uuid.as_bytes()[4] == b'-' {
        let digits = uuid.replace('-', "");
        if digits.as_bytes().iter().all(u8::is_ascii_hexdigit) {
            return Ok(Some(format!("{}-{}", &digits[..4], &digits[4..]).to_ascii_uppercase()));
        }
    }
    let value = uuid::Uuid::parse_str(uuid)
        .map_err(|error| boundary(format!("StorageManager.convert invalid fsUuid {uuid}: {error}")))?;
    Ok(Some(value.to_string()))
}

pub fn environment_state(state: i32) -> &'static str {
    match state {
        0 | 4 => "unmounted",
        1 => "checking",
        2 => "mounted",
        3 => "mounted_ro",
        5 => "ejecting",
        6 => "unmountable",
        7 => "removed",
        8 => "bad_removal",
        _ => "unknown",
    }
}

fn file(path: &str) -> Result<FilePath, CallbackFailure> {
    FilePath::new(Some(&path.to_utf16_vec()))
        .map_err(super::file_path_failure)
}
fn user_path(path: Option<&str>, volume_type: i32, user_id: i32)
    -> Result<FilePath, CallbackFailure> {
    match path {
        None => file("/dev/null"),
        Some(path) if volume_type == 2 => file(path)?
            .child(Some(&user_id.to_string().to_utf16_vec()))
            .map_err(super::file_path_failure),
        Some(path) => file(path),
    }
}

/// Original VolumeInfo.buildStorageVolume, after its caller fetched the same Context-cached
/// StorageManager at the original method-entry point.
pub fn build_framework_storage_volume(facts: FrameworkVolumeBuildFacts,
    manager: &NativeStorageManagerListenerClient)
    -> Result<FrameworkStorageVolumeValue, CallbackFailure> {
    let FrameworkVolumeBuildFacts { description, volume_type, volume_state, mount_flags,
        path, user_id, report_unmounted, volume } = facts;
    let user_path_value = user_path(path.as_deref(), volume_type, user_id)?;
    let internal_path = match path.as_deref() {
        None => file("/dev/null")?,
        Some(path) if volume_type == 0 || volume_type == 5 =>
            file(&path.replace("/storage/", "/mnt/media_rw/"))?,
        Some(path) => user_path(Some(path), volume_type, user_id)?,
    };
    let (emulated, removable, best, converted_uuid, fs_uuid, max_file_size) = match volume_type {
        2 => {
            let private_for_emulated = manager.find_private_for_emulated(volume.as_ref())?;
            let (best, converted_uuid, fs_uuid) = match private_for_emulated {
                Some(private) => {
                    let best = manager.best_volume_description(private.as_ref())?;
                    let converted = converted_fs_uuid(private.fs_uuid().as_deref())?;
                    (best, Some(converted), private.fs_uuid())
                }
                None => (None, Some(None), description.fs_uuid.clone()),
            };
            (true, description.id != format!("emulated;{user_id}"), best, converted_uuid,
                fs_uuid, 0)
        }
        0 | 5 => {
            let best = manager.best_volume_description(volume.as_ref())?;
            let max = if description.fs_type.as_deref() == Some("vfat") {
                4_294_967_295
            } else { 0 };
            (false, true, best, None, description.fs_uuid.clone(), max)
        }
        _ => return Err(native_throwable_sdk::illegal_state_message(
            Some(&format!("Unexpected volume type {volume_type}").to_utf16_vec()))),
    };
    let description_text = match best {
        Some(description) => description,
        None => get_string(strings::UNKNOWNNAME)?,
    };
    Ok(FrameworkStorageVolumeValue {
        id: Some(description.id),
        path: user_path_value,
        internal_path,
        description: Some(description_text),
        primary: mount_flags & 1 != 0,
        removable,
        emulated,
        externally_managed: volume_type == 5,
        allow_mass_storage: false,
        max_file_size,
        owner_user_id: user_id,
        converted_uuid,
        fs_uuid,
        state: Some(if report_unmounted { "unmounted" } else { environment_state(volume_state) }.to_owned()),
    })
}
