// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PersistentDataBlockService's read-only FRP slot reservation for early LockSettings.
use native_framework::{
    native_handler_runtime::CallbackFailure,
    native_system_properties as properties,
};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

const RESERVED_BYTES: u64 = 1000;
const OEM_UNLOCK_BYTES: u64 = 1;
const MAX_CREDENTIAL_BYTES: u32 = RESERVED_BYTES as u32 - 4;
const GSI_SANDBOX: &str = "/data/gsi_persistent_data";
const GSI_SIZE: u64 = 100 * 1024;
const PERSISTENT_DATA_VERSION: u8 = 1;
const TYPE_SP_GATEKEEPER: u8 = 1;
const TYPE_SP_WEAVER: u8 = 2;

pub(super) fn reserved_weaver_slot() -> Result<Option<i32>, CallbackFailure> {
    let gsi = properties::get_boolean("ro.gsid.image_running", false).map_err(CallbackFailure::new)?;
    let path = if gsi { GSI_SANDBOX.to_owned() }
        else { properties::get("ro.frp.pst").map_err(CallbackFailure::new)? };
    if path.is_empty() { return Ok(None); }
    let mut device = match File::open(path) {
        Ok(device) => device,
        Err(error) if gsi && error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(CallbackFailure::new(error)),
    };
    let size = if gsi { GSI_SIZE } else {
        device.seek(SeekFrom::End(0)).map_err(CallbackFailure::new)?
    };
    read_reservation(&mut device, size).map_err(CallbackFailure::new)
}

fn read_reservation(device: &mut (impl Read + Seek), size: u64) -> io::Result<Option<i32>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid FRP credential reservation");
    let offset = size.checked_sub(RESERVED_BYTES + OEM_UNLOCK_BYTES).ok_or_else(invalid)?;
    device.seek(SeekFrom::Start(offset))?;
    let mut length = [0; 4];
    device.read_exact(&mut length)?;
    match u32::from_be_bytes(length) {
        0 => return Ok(None),
        10..=MAX_CREDENTIAL_BYTES => (),
        _ => return Err(invalid()),
    }

    // LockSettingsStorage.PersistentData v1 header. We only need the type and
    // slot and never read the opaque credential payload. If a valid-looking
    // header has an invalid checksum, conservatively still reserve its slot.
    // This startup path must not reformat or clear the persistent block.
    let mut header = [0; 10];
    device.read_exact(&mut header)?;
    match header {
        [PERSISTENT_DATA_VERSION, TYPE_SP_GATEKEEPER, ..] => Ok(None),
        [PERSISTENT_DATA_VERSION, TYPE_SP_WEAVER, a, b, c, d, ..] => {
            let slot = i32::from_be_bytes([a, b, c, d]);
            if slot < 0 { Err(invalid()) } else { Ok(Some(slot)) }
        }
        _ => Err(invalid()),
    }
}
