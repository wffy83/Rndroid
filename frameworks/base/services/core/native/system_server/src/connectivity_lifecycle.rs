// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServiceManager registration for the original Connectivity-module owners.

use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use native_connectivity_service::initializer::ConnectivityServiceInitializer;
use native_network_stats_service::initializer::NetworkStatsServiceInitializer;

impl SystemService for NetworkStatsServiceInitializer {
    fn name(&self) -> &'static str { "com.android.server.NetworkStatsServiceInitializer" }

    fn on_start(&self) -> Result<(), String> {
        NetworkStatsServiceInitializer::on_start_typed(self).map_err(|error| error.to_string())
    }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        NetworkStatsServiceInitializer::on_start_typed(self).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        NetworkStatsServiceInitializer::on_boot_phase_typed(self, phase).map_err(|error| error.to_string())
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        NetworkStatsServiceInitializer::on_boot_phase_typed(self, phase).map_err(SystemServicePhaseFailure::Original)
    }
}

impl SystemService for ConnectivityServiceInitializer {
    fn name(&self) -> &'static str { "com.android.server.ConnectivityServiceInitializer" }

    fn on_start(&self) -> Result<(), String> {
        ConnectivityServiceInitializer::on_start_typed(self).map_err(|error| error.to_string())
    }

    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        ConnectivityServiceInitializer::on_start_typed(self).map_err(SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        ConnectivityServiceInitializer::on_boot_phase_typed(self, phase).map_err(|error| error.to_string())
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        ConnectivityServiceInitializer::on_boot_phase_typed(self, phase).map_err(SystemServicePhaseFailure::Original)
    }
}
