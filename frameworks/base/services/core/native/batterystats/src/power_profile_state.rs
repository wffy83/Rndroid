// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.setPowerProfileLocked's reached CPU/display construction effects.
//! The profile maps themselves remain owned by the shared Framework PowerProfile crate.

use super::BatteryStatsState;
use native_framework::native_power_profile::PowerProfileCpuProjection;
use std::sync::Arc;

use native_framework::native_kernel_cpu_readers::speed::KernelCpuSpeedReader;

#[allow(dead_code)] // Same BatteryStatsImpl fields, read by the later CPU usage-history consumer.
pub(super) struct InstalledPowerProfile {
    pub(super) profile: Arc<PowerProfileCpuProjection>,
    pub(super) kernel_cpu_speed_readers: Vec<Option<KernelCpuSpeedReader>>,
    pub(super) cpu_power_bracket_map: Vec<i32>,
    pub(super) cpu_bracket_descriptions: Vec<String>,
    pub(super) cpu_usage_ms: Vec<i64>,
}

impl BatteryStatsState {
    /// The original setter first saves the profile, then constructs one speed reader for the
    /// first CPU of each cluster, bracket map/descriptions, estimated capacity and displays.
    /// A failure retains earlier fields on this same Impl, rather than rolling back the setter.
    pub(in crate::native_battery_stats_device_idle) fn set_power_profile_locked(
        &mut self,
        profile: Arc<PowerProfileCpuProjection>,
    ) -> Result<(), String> {
        self.power_profile = Some(InstalledPowerProfile {
            profile: Arc::clone(&profile),
            kernel_cpu_speed_readers: std::iter::repeat_with(|| None)
                .take(profile.cpu_cluster_count())
                .collect(),
            cpu_power_bracket_map: Vec::new(),
            cpu_bracket_descriptions: Vec::new(),
            cpu_usage_ms: Vec::new(),
        });
        let installed = self
            .power_profile
            .as_mut()
            .expect("PowerProfile assigned above");
        let mut first_cpu = 0_i32;
        for cluster in 0..profile.cpu_cluster_count() {
            let speed_steps = profile.speed_steps_in_cluster(cluster);
            installed.kernel_cpu_speed_readers[cluster] =
                Some(KernelCpuSpeedReader::new(first_cpu, speed_steps as i32).map_err(|error| error.to_string())?);
            first_cpu = first_cpu.wrapping_add(profile.cores_in_cluster(cluster));
        }
        for cluster in 0..profile.cpu_cluster_count() {
            for step in 0..profile.speed_steps_in_cluster(cluster) {
                installed
                    .cpu_power_bracket_map
                    .push(profile.power_bracket_for_core(cluster, step));
            }
        }
        let bracket_count = profile.power_bracket_count();
        if bracket_count < 0 {
            // Java's new String[mCpuPowerBracketCount] throws, leaving the previously
            // assigned profile, speed readers and bracket map in their partial state.
            return Err(format!(
                "BatteryStatsImpl negative CPU power bracket count {bracket_count}"
            ));
        }
        let bracket_count = bracket_count as usize;
        installed.cpu_bracket_descriptions = (0..bracket_count)
            .map(|bracket| profile.power_bracket_description(bracket as i32))
            .collect();
        installed.cpu_usage_ms = vec![0; bracket_count];
        if self.estimated_battery_capacity_mah == -1 {
            self.estimated_battery_capacity_mah = profile.battery_capacity_mah() as i32;
        }
        self.screen.set_display_count(profile.display_count());
        Ok(())
    }
}
