// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native translation of the reached API-34 `CarrierAppUtils` boot path.
//!
//! The reference product has no configured carrier-app candidates, so the original utility
//! returns before reading Settings, Package state, Telephony privileges, or Permission. Those
//! branches remain deliberately outside this current-path closure and fail closed if a future
//! product configuration reaches them.

use std::collections::BTreeSet;

/// Executes the no-TelephonyManager boot overload for system user zero.
pub fn disable_carrier_apps_until_privileged(
    candidates: &BTreeSet<String>,
    user_id: u32,
) -> Result<(), String> {
    if user_id != 0 {
        return Err(format!(
            "CarrierAppUtils boot path expected system user zero, got {user_id}"
        ));
    }
    if candidates.is_empty() {
        return Ok(());
    }
    Err(format!(
        "CarrierAppUtils current path reached {} configured carrier-app candidate(s); Package, Settings, Telephony, and Permission effects are not yet in the D01-D03 closure",
        candidates.len()
    ))
}
