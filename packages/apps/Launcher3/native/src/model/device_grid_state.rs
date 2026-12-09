// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceGridState constructor/write used after the real user unlock.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{invariant_device_profile::InvariantDeviceProfile, launcher_prefs::{Change,
    WORKSPACE_SIZE, HOTSEAT_COUNT, DEVICE_TYPE, DB_FILE}};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;

pub struct DeviceGridState {
    grid_size: Option<String>,
    hotseat: i32,
    device_type: i32,
    db_file: Option<Vec<u16>>,
}
impl DeviceGridState {
    pub fn from_idp(idp: &InvariantDeviceProfile) -> Self {
        let fields = idp.fields();
        // Original String.format(Locale.ENGLISH, "%d,%d", columns, rows).
        Self { grid_size: Some(format!("{},{}", fields.num_columns, fields.num_rows)),
            hotseat: fields.num_database_hotseat_icons, device_type: fields.device_type,
            db_file: fields.db_file.clone() }
    }
    pub fn from_context(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let prefs = crate::image::class_fields()?.launcher_prefs(context)?;
        let grid_size = prefs.get(&WORKSPACE_SIZE)?;
        let hotseat = prefs.get(&HOTSEAT_COUNT)?;
        let device_type = prefs.get(&DEVICE_TYPE)?;
        let db_file = prefs.get(&DB_FILE)?.map(|value| value.to_utf16_vec());
        Ok(Self { grid_size, hotseat, device_type, db_file })
    }
    pub fn db_file(&self) -> Option<&[u16]> { self.db_file.as_deref() }
    pub fn is_compatible(&self, other: &Self) -> bool { self.db_file == other.db_file }
    pub fn diagnostic_text(&self) -> Vec<u16> {
        let mut result = format!("DeviceGridState{{mGridSizeString='{}', mNumHotseat={}, mDeviceType={}, mDbFile=",
            self.grid_size.as_deref().unwrap_or("null"), self.hotseat, self.device_type)
            .to_utf16_vec();
        match self.db_file.as_deref() {
            Some(name) => result.extend_from_slice(name),
            None => result.extend("null".encode_utf16()),
        }
        result.push(125);
        result
    }
    pub fn write_to_prefs(&self, context: &InwardApplicationContext) -> Result<(), CallbackFailure> {
        let prefs = crate::image::class_fields()?.launcher_prefs(context)?;
        // This dbFile originates in the actual AAPT XML String attribute. The
        // existing preferences SDK accepts UTF-8; invalid internal resource
        // receipts remain explicit errors, not lossy replacement or fake null.
        let db_file = self.db_file.as_deref().map(String::from_utf16).transpose()
            .map_err(CallbackFailure::new)?;
        prefs.put_all(&[
            Change::String(&WORKSPACE_SIZE, self.grid_size.as_deref()),
            Change::Integer(&HOTSEAT_COUNT, self.hotseat),
            Change::Integer(&DEVICE_TYPE, self.device_type),
            Change::String(&DB_FILE, db_file.as_deref()),
        ])
    }
}
