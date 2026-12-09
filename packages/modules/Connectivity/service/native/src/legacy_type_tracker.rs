// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LegacyTypeTracker's constructor-time tri-state type slots and protected-network filtering.
//! Each supported slot owns an initially empty list of the original NAI references; absent
//! slots are unsupported. A network-agent producer must populate these same lists later.

use native_context_sdk::{PackageManager as NativeContextPackageManager, TelephonyManager as NativeContextTelephonyManager};
use std::fmt;

const MAX_NETWORK_TYPE: usize = 18;
const TYPE_WIFI: usize = 1;
const MOBILE_TYPES: [usize; 10] = [0, 2, 3, 4, 5, 10, 11, 12, 14, 15];
const TYPE_BLUETOOTH: usize = 7;
const TYPE_ETHERNET: usize = 9;
const TYPE_WIFI_P2P: usize = 13;
const TYPE_PROXY: usize = 16;
const TYPE_VPN: usize = 17;

/// Preserves an original PM Binder failure separately from a Telephony resource failure.
#[derive(Debug)]
pub enum LegacyFeatureError {
    /// ApplicationPackageManager.hasSystemFeature failed.
    PackageManager(native_context_sdk::Error),
    /// TelephonyManager.isDataCapable failed on its selected Context Resources.
    Telephony(native_context_sdk::Error),
    /// A type slot was already initialized at its original insertion point.
    Duplicate(String),
}
impl fmt::Display for LegacyFeatureError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageManager(error) => {
                write!(output, "PackageManager.hasSystemFeature: {error}")
            }
            Self::Telephony(error) => write!(output, "TelephonyManager.isDataCapable: {error}"),
            Self::Duplicate(error) => output.write_str(error),
        }
    }
}
impl std::error::Error for LegacyFeatureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PackageManager(error) => Some(error),
            Self::Telephony(error) => Some(error),
            Self::Duplicate(_) => None,
        }
    }
}

/// Java's `ArrayList<NetworkAgentInfo>[] mTypeLists`, with null versus empty preserved.
pub struct LegacyTypeTracker<Agent> {
    type_lists: Vec<Option<Vec<Agent>>>,
}

impl<Agent> Default for LegacyTypeTracker<Agent> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Agent> LegacyTypeTracker<Agent> {
    /// Allocates MAX_NETWORK_TYPE+1 unsupported slots before the feature queries.
    pub fn new() -> Self {
        Self {
            type_lists: (0..=MAX_NETWORK_TYPE).map(|_| None).collect(),
        }
    }

    /// Original `loadSupportedTypes` interleaves each same-Context query with its insertion.
    /// A later PM/Telephony failure therefore retains already-created type lists.
    pub fn load_supported_types(
        &mut self,
        package_manager: &NativeContextPackageManager,
        telephony: &NativeContextTelephonyManager,
    ) -> Result<(), LegacyFeatureError> {
        if package_manager
            .has_system_feature(Some("android.hardware.wifi"), 0)
            .map_err(LegacyFeatureError::PackageManager)?
        {
            self.add_supported_type(TYPE_WIFI)
                .map_err(LegacyFeatureError::Duplicate)?;
        }
        if package_manager
            .has_system_feature(Some("android.hardware.wifi.direct"), 0)
            .map_err(LegacyFeatureError::PackageManager)?
        {
            self.add_supported_type(TYPE_WIFI_P2P)
                .map_err(LegacyFeatureError::Duplicate)?;
        }
        if telephony
            .is_data_capable()
            .map_err(LegacyFeatureError::Telephony)?
        {
            for kind in MOBILE_TYPES {
                self.add_supported_type(kind)
                    .map_err(LegacyFeatureError::Duplicate)?;
            }
        }
        if package_manager
            .has_system_feature(Some("android.hardware.bluetooth"), 0)
            .map_err(LegacyFeatureError::PackageManager)?
        {
            self.add_supported_type(TYPE_BLUETOOTH)
                .map_err(LegacyFeatureError::Duplicate)?;
        }
        if package_manager
            .has_system_feature(Some("android.hardware.type.watch"), 0)
            .map_err(LegacyFeatureError::PackageManager)?
        {
            self.add_supported_type(TYPE_PROXY)
                .map_err(LegacyFeatureError::Duplicate)?;
        }
        let ethernet = package_manager
            .has_system_feature(Some("android.hardware.ethernet"), 0)
            .map_err(LegacyFeatureError::PackageManager)?;
        if ethernet
            || package_manager
                .has_system_feature(Some("android.hardware.usb.host"), 0)
                .map_err(LegacyFeatureError::PackageManager)?
        {
            self.add_supported_type(TYPE_ETHERNET)
                .map_err(LegacyFeatureError::Duplicate)?;
        }
        self.add_supported_type(TYPE_VPN)
            .map_err(LegacyFeatureError::Duplicate)
    }

    fn add_supported_type(&mut self, kind: usize) -> Result<(), String> {
        let slot = &mut self.type_lists[kind];
        if slot.is_some() {
            return Err(format!("legacy list for type {kind}already initialized"));
        }
        *slot = Some(Vec::new());
        Ok(())
    }

    /// A null slot is unsupported; an empty but allocated slot is supported.
    pub fn is_type_supported(&self, kind: i32) -> bool {
        usize::try_from(kind)
            .ok()
            .and_then(|index| self.type_lists.get(index))
            .and_then(Option::as_ref)
            .is_some()
    }

    /// Original constructor loop, retaining resource-array order and first occurrence. The
    /// caller logs each ignored entry at the original `loge` position, including duplicates.
    pub fn protected_networks(&self, configured: &[i32]) -> (Vec<i32>, Vec<i32>) {
        let mut protected = Vec::new();
        let mut ignored = Vec::new();
        for &kind in configured {
            if self.is_type_supported(kind) && !protected.contains(&kind) {
                protected.push(kind);
            } else {
                ignored.push(kind);
            }
        }
        (protected, ignored)
    }

    /// The exact supported slot's live NAI list; absence means unsupported rather than empty.
    pub fn type_list(&self, kind: i32) -> Option<&[Agent]> {
        usize::try_from(kind)
            .ok()
            .and_then(|index| self.type_lists.get(index))
            .and_then(Option::as_deref)
    }
}
