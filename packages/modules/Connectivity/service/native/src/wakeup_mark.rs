// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android U ConnectivityService constructor's ingress CPU wakeup mark/mask validation.

use std::fmt;

const U_MARK_MASK: i32 = i32::MIN;

/// The original IllegalArgumentException data for a non-default U overlay pair.
#[derive(Debug)]
pub struct InvalidWakeupMark {
    mark: i32,
    mask: i32,
}
impl fmt::Display for InvalidWakeupMark {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            output,
            "Bad config_networkWakeupPacketMark/Mask {}/{}",
            self.mark, self.mask
        )
    }
}
impl std::error::Error for InvalidWakeupMark {}

/// API 34: either unset field resets both values to the top bit; otherwise both must match it.
pub fn validate_u_wakeup_mark(mark: i32, mask: i32) -> Result<(i32, i32), InvalidWakeupMark> {
    if mark == 0 || mask == 0 {
        return Ok((U_MARK_MASK, U_MARK_MASK));
    }
    if mark != U_MARK_MASK || mask != U_MARK_MASK {
        return Err(InvalidWakeupMark { mark, mask });
    }
    Ok((mark, mask))
}
