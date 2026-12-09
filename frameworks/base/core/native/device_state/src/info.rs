// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! `android.hardware.devicestate.DeviceStateInfo` value and API-34 Parcel order.
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceStateInfo {
    pub supported_states: Vec<i32>,
    pub base_state: i32,
    pub current_state: i32,
}

impl DeviceStateInfo {
    pub const CHANGED_SUPPORTED_STATES: i32 = 1;
    pub const CHANGED_BASE_STATE: i32 = 2;
    pub const CHANGED_CURRENT_STATE: i32 = 4;

    pub fn diff(&self, other: &Self) -> i32 {
        let mut changed = 0;
        if self.supported_states != other.supported_states {
            changed |= Self::CHANGED_SUPPORTED_STATES;
        }
        if self.base_state != other.base_state {
            changed |= Self::CHANGED_BASE_STATE;
        }
        if self.current_state != other.current_state {
            changed |= Self::CHANGED_CURRENT_STATE;
        }
        changed
    }

    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let count = i32::try_from(self.supported_states.len()).map_err(|_| StatusCode::BAD_VALUE)?;
        parcel.write(&count)?;
        for state in &self.supported_states {
            parcel.write(state)?;
        }
        parcel.write(&self.base_state)?;
        parcel.write(&self.current_state)
    }

    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let count: i32 = parcel.read()?;
        if count < 0 { return Err(StatusCode::BAD_VALUE); }
        // Every element and both scalar fields require at least four Parcel bytes. Reject an
        // impossible count before allocation; no cap is imposed on a valid incoming value.
        let remaining = parcel.get_data_size().saturating_sub(parcel.get_data_position());
        if count > remaining / 4 {
            return Err(StatusCode::BAD_VALUE);
        }
        let mut supported_states = Vec::with_capacity(count as usize);
        for _ in 0..count {
            supported_states.push(parcel.read()?);
        }
        Ok(Self { supported_states, base_state: parcel.read()?, current_state: parcel.read()? })
    }
}
