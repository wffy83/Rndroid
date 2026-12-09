// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ConnectivityFlags state. The constructor does not read DeviceConfig; systemReady
//! loads the module-version-gated flag after PackageManager is ready.

use std::sync::atomic::{AtomicBool, Ordering};

/// The one flags object stored by ConnectivityService, rather than a registration-local default.
pub struct ConnectivityFlags {
    no_rematch_all_requests_on_register: AtomicBool,
}

impl Default for ConnectivityFlags {
    fn default() -> Self {
        Self::new()
    }
}

impl ConnectivityFlags {
    /// `new ConnectivityFlags()` leaves this optimization disabled until `systemReady`.
    pub fn new() -> Self {
        Self {
            no_rematch_all_requests_on_register: AtomicBool::new(false),
        }
    }

    /// The Handler-side LISTEN registration reads this real service field at dispatch time.
    pub fn no_rematch_all_requests_on_register(&self) -> bool {
        self.no_rematch_all_requests_on_register
            .load(Ordering::Relaxed)
    }

    /// Receives the original `Dependencies.isFeatureEnabled` result in `systemReady`, not the
    /// constructor. The caller performs the actual module-version and DeviceConfig read.
    pub fn set_from_system_ready(&self, enabled: bool) {
        self.no_rematch_all_requests_on_register
            .store(enabled, Ordering::Relaxed);
    }
}
