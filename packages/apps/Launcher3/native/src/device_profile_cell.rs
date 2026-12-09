// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceProfile.calculateCellWidth static arithmetic, shared by its
//! actual APP consumers instead of copied into a search widget/layout owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::device_profile::DeviceProfile;
use native_handler_runtime::CallbackFailure;
impl DeviceProfile {
    pub fn calculate_cell_width(width: i32, border_spacing: i32, count: i32) -> Result<i32, CallbackFailure> {
        if count == 0 { return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec()))); }
        Ok(width.wrapping_sub(count.wrapping_sub(1).wrapping_mul(border_spacing)).wrapping_div(count))
    }
}
