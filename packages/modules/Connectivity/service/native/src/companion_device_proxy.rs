// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 CompanionDeviceManagerProxyService constructor reached at the end of CS construction.
//! Its getAllAssociations permission/identity/CompanionDeviceManager call occurs only on a later
//! consumer invocation, not during this constructor.

use native_context_sdk::{Context as NativeApplicationContext};

/// Retains the original Context; no CompanionDeviceManager lookup is eager.
pub struct CompanionDeviceManagerProxyService {
    #[allow(dead_code)] // getAllAssociations is invoked only by a later consumer.
    context: NativeApplicationContext,
}
impl CompanionDeviceManagerProxyService {
    /// `new CompanionDeviceManagerProxyService(context)` on API 34.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self { context }
    }
}
