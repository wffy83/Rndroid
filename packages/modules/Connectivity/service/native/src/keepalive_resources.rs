// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-time KeepaliveResourceUtil and KeepaliveTracker resource reads.
//! Both original call sites create their own ConnectivityResources object; neither caches a
//! copied overlay table in this service.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::connectivity_resources::{
    ConnectivityResourceValues, ConnectivityResources, ConnectivityResourcesError,
};
use native_context_sdk::{Context as NativeApplicationContext};
use std::fmt;

const MAX_TRANSPORT: i32 = 9; // NetworkCapabilities.TRANSPORT_THREAD in Android 14.
const TRANSPORT_NAMES: [&str; 10] = [
    "CELLULAR",
    "WIFI",
    "BLUETOOTH",
    "ETHERNET",
    "VPN",
    "WIFI_AWARE",
    "LOWPAN",
    "TEST",
    "USB",
    "THREAD",
];

/// The original Resources failure is separate from KeepaliveDeviceConfigurationException.
#[derive(Debug)]
pub enum KeepaliveResourceError {
    /// The selected ServiceConnectivityResources APK could not be resolved or read.
    Resource(ConnectivityResourcesError),
    /// KeepaliveResourceUtil rejected its overlay configuration.
    InvalidConfiguration(&'static str, Option<String>),
}
impl fmt::Display for KeepaliveResourceError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resource(error) => write!(output, "{error}"),
            Self::InvalidConfiguration(message, Some(detail)) => {
                write!(output, "{message} {detail}")
            }
            Self::InvalidConfiguration(message, None) => output.write_str(message),
        }
    }
}
impl std::error::Error for KeepaliveResourceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resource(error) => Some(error),
            Self::InvalidConfiguration(_, _) => None,
        }
    }
}

/// The three resource fields read by the original KeepaliveTracker constructor, in order.
pub struct KeepaliveResourceConfiguration {
    /// Slot counts indexed by NetworkCapabilities transport ordinal, including zero slots.
    pub supported_keepalives: [i32; 10],
    /// Reserved privileged slots per transport.
    pub reserved_privileged_slots: i32,
    /// Allowed unprivileged slots per UID.
    pub allowed_unprivileged_slots_per_uid: i32,
}
impl KeepaliveResourceConfiguration {
    /// Executes KeepaliveResourceUtil first, followed by KeepaliveTracker's two integer reads.
    pub fn read(
        context: &NativeApplicationContext,
    ) -> Result<Self, KeepaliveResourceError> {
        let supported = supported_keepalives(context)?;
        let selected = ConnectivityResources::new(context.clone());
        let resources = selected
            .get()
            .map_err(KeepaliveResourceError::Resource)?;
        let values = ConnectivityResourceValues::new(&resources);
        let privileged = values
            .integer(crate::resource_ids::CONFIG_RESERVEDPRIVILEGEDKEEPALIVESLOTS)
            .map_err(KeepaliveResourceError::Resource)?;
        let unprivileged = values
            .integer(crate::resource_ids::CONFIG_ALLOWEDUNPRIVILEGEDKEEPALIVEPERUID)
            .map_err(KeepaliveResourceError::Resource)?;
        Ok(Self {
            supported_keepalives: supported,
            reserved_privileged_slots: privileged,
            allowed_unprivileged_slots_per_uid: unprivileged,
        })
    }
}

fn supported_keepalives(
    context: &NativeApplicationContext,
) -> Result<[i32; 10], KeepaliveResourceError> {
    let selected = ConnectivityResources::new(context.clone());
    let resources = selected.get().map_err(keepalive_resource_failure)?;
    let rows = ConnectivityResourceValues::new(&resources)
        .string_array(crate::resource_ids::CONFIG_NETWORKSUPPORTEDKEEPALIVECOUNT)
        .map_err(keepalive_resource_failure)?;
    let mut counts = [0; 10];
    for row in rows {
        let row = row.filter(|value| !value.is_empty()).ok_or(
            KeepaliveResourceError::InvalidConfiguration("Empty string", None),
        )?;
        // Java String.split(",") discards trailing empty fields (including an all-comma row).
        let mut parts: Vec<&str> = row.split(',').collect();
        while parts.last() == Some(&"") {
            parts.pop();
        }
        if parts.len() != 2 {
            return Err(KeepaliveResourceError::InvalidConfiguration(
                "Invalid parameter length",
                None,
            ));
        }
        let transport =
            native_decimal_parse::i32_from_utf16(&parts[0].to_utf16_vec())
                .ok_or(KeepaliveResourceError::InvalidConfiguration(
                    "Invalid number format",
                    None,
                ))?;
        let supported =
            native_decimal_parse::i32_from_utf16(&parts[1].to_utf16_vec())
                .ok_or(KeepaliveResourceError::InvalidConfiguration(
                    "Invalid number format",
                    None,
                ))?;
        if !(0..=MAX_TRANSPORT).contains(&transport) {
            return Err(KeepaliveResourceError::InvalidConfiguration(
                "Invalid transport",
                Some(transport.to_string()),
            ));
        }
        if supported < 0 {
            return Err(KeepaliveResourceError::InvalidConfiguration(
                "Invalid supported count",
                Some(format!(
                    "{supported} for {}",
                    TRANSPORT_NAMES[transport as usize]
                )),
            ));
        }
        counts[transport as usize] = supported;
    }
    Ok(counts)
}

fn keepalive_resource_failure(error: ConnectivityResourcesError) -> KeepaliveResourceError {
    match &error {
        ConnectivityResourcesError::ResourceBinding(source)
        | ConnectivityResourcesError::ResourceRead(source)
        | ConnectivityResourcesError::StringArrayRead(source)
            if source.not_found =>
        {
            KeepaliveResourceError::InvalidConfiguration("invalid resource", None)
        }
        _ => KeepaliveResourceError::Resource(error),
    }
}
