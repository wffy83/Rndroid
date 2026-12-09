// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/// Immutable device-version property projection, not a Package-owned platform constant.
pub struct Version {
    /// Build.VERSION.SDK_INT.
    pub sdk_int: i32,
    /// Build.VERSION.ACTIVE_CODENAMES (empty on release builds).
    pub active_codenames: Vec<String>,
}
