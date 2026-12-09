// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! `DisplayAreaPolicy.Provider.fromResources` through the AOSP default-resource branch.
//! DisplayContent will later invoke the retained provider's hierarchy builder.

use native_framework::native_context_impl::NativeApplicationContext;
use std::error::Error;
use std::io;

/// Distinct provider object retained by one WMS; no DisplayArea hierarchy is built here.
#[allow(dead_code)]
pub(in crate::window_manager) enum DisplayAreaPolicyProvider {
    Default,
}

impl DisplayAreaPolicyProvider {
    /// Reads the live WMS Resources string at the original constructor slot. A device-specific
    /// translated provider needs its own Native owner before a nonempty class can be accepted.
    pub(in crate::window_manager) fn from_resources(
        context: &NativeApplicationContext,
        resource_id: u32,
    ) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let name = context.context_string_classified(resource_id)?;
        if name.is_empty() {
            Ok(Self::Default)
        } else {
            Err(io::Error::new(io::ErrorKind::Other, format!(
                "Couldn't instantiate class {name} for config_deviceSpecificDisplayAreaPolicyProvider: \
                 translated device-specific DisplayAreaPolicy.Provider is unfinished",
            )).into())
        }
    }
}
