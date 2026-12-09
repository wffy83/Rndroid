// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkRanker's original volatile Configuration holder. Ranking is invoked only when a
//! NetworkAgentInfo enters the service's live network set; the constructor stores this value.

use std::sync::{Arc, RwLock};

/// Immutable input retained and atomically replaced by NetworkRanker.setConfiguration.
pub struct Configuration {
    actively_prefer_bad_wifi: bool,
}
impl Configuration {
    /// Captures MPT.getActivelyPreferBadWifi at the original constructor slot.
    pub fn new(actively_prefer_bad_wifi: bool) -> Self {
        Self {
            actively_prefer_bad_wifi,
        }
    }

    /// Original configuration getter, not a fresh Settings or DeviceConfig query.
    pub fn actively_prefer_bad_wifi(&self) -> bool {
        self.actively_prefer_bad_wifi
    }
}

/// One per-ConnectivityService ranker whose configuration reference is volatile in AOSP.
pub struct NetworkRanker {
    configuration: RwLock<Arc<Configuration>>,
}
impl NetworkRanker {
    /// Corresponds to `new NetworkRanker(new Configuration(value))`.
    pub fn new(configuration: Configuration) -> Self {
        Self {
            configuration: RwLock::new(Arc::new(configuration)),
        }
    }

    /// Replaces the same configuration reference when MPT changes its result.
    pub fn set_configuration(&self, configuration: Configuration) {
        *self
            .configuration
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Arc::new(configuration);
    }

    /// Reads one coherent retained configuration, including across concurrent replacement.
    pub fn configuration(&self) -> Arc<Configuration> {
        self.configuration
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}
