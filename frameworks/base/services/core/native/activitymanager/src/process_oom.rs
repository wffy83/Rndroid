// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ProcessList's display-dependent LMKD thresholds. State belongs to the same ProcessList.
use super::process::ProcessListAuthority;
use super::process_kernel::ProcessKernelAuthority;
use native_framework::native_handler_runtime::CallbackFailure;

use super::app_battery_tracker::ids;

const OOM_ADJ: [i32; 6] = [0, 100, 200, 250, 900, 950];
const LOW: [i32; 6] = [12288, 18432, 24576, 36864, 43008, 49152];
const HIGH: [i32; 6] = [73728, 92160, 110592, 129024, 147456, 184320];

#[derive(Default)]
pub(crate) struct OomLevels {
    total_mem_mb: i64,
    min_free: [i32; 6],
    cached_restore_level: i64,
    have_display_size: bool,
    pub(crate) levels_set: bool,
}

impl OomLevels {
    pub(crate) fn target_packet(&self) -> [i32; 13] {
        let mut words = [0; 13]; // LMK_TARGET = 0
        for (i, adjustment) in OOM_ADJ.iter().enumerate() {
            words[1 + 2 * i] = self.min_free[i].wrapping_mul(1024) / 4096;
            words[2 + 2 * i] = *adjustment;
        }
        words
    }
}

impl ProcessListAuthority {
    /// Original getCachedRestoreThresholdKb, from this same ProcessList's OOM levels.
    pub(crate) fn cached_restore_threshold_kb(&self) -> i64 {
        self.inner.oom_levels.lock().unwrap_or_else(|error| error.into_inner()).cached_restore_level
    }
    /// Original constructor read and updateOomLevels(0, 0, false), before ProcessList.init.
    pub fn initialize_oom_levels(&self) -> Result<(), CallbackFailure> {
        let memory = native_framework::MemInfoReader::default();
        memory.read_mem_info()?;
        self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner()).total_mem_mb =
            memory.total_size() / (1024 * 1024);
        self.update_oom_levels(0, 0, None).map_err(|error|
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))
    }

    /// Pairs the LMKD connection with this ProcessList's original reconnect state.
    pub fn attach_oom_kernel(&self, kernel: &ProcessKernelAuthority) {
        kernel.attach_oom_levels(self.inner.oom_levels.clone());
    }

    /// Caller holds the original AMS monitor. The query reads the retained WMS instance.
    pub fn apply_display_size(&self, query: &dyn Fn(i32) -> Result<Option<(i32, i32)>, String>,
        kernel: &ProcessKernelAuthority) -> Result<(), String> {
        if self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner()).have_display_size {
            return Ok(());
        }
        let (width, height) = query(0)?.unwrap_or((0, 0));
        if width != 0 && height != 0 {
            self.update_oom_levels(width, height, Some(kernel))?;
            self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner()).have_display_size = true;
        }
        Ok(())
    }

    fn update_oom_levels(&self, width: i32, height: i32,
        kernel: Option<&ProcessKernelAuthority>) -> Result<(), String> {
        let total = self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner()).total_mem_mb;
        let scale_mem = total.wrapping_sub(350) as f32 / 350.0;
        let scale_disp = (width.wrapping_mul(height) as f32 - 384000.0) / 640000.0;
        let scale = (if scale_mem > scale_disp { scale_mem } else { scale_disp }).clamp(0.0, 1.0);
        let resources = native_framework::native_system_resources::published_assets();
        let read = |id| resources.integer(id).map_err(|e| e.to_string());
        let min_adj = read(ids::CONFIG_LOWMEMORYKILLERMINFREEKBYTESADJUST)?;
        let min_abs = read(ids::CONFIG_LOWMEMORYKILLERMINFREEKBYTESABSOLUTE)?;
        let is_64_bit = !native_framework::native_runtime_abi::boot_runtime_abi_facts()
            .map_err(|e| e.to_string())?.supported_64_bit_abis().is_empty();
        {
            let mut state = self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner());
            for i in 0..6 {
                let mut high = HIGH[i];
                if is_64_bit {
                    if i == 4 { high = high * 3 / 2; }
                    else if i == 5 { high = high * 7 / 4; }
                }
                state.min_free[i] = (LOW[i] as f32 + (high - LOW[i]) as f32 * scale) as i32;
            }
            if min_abs >= 0 {
                for i in 0..6 {
                    state.min_free[i] = (min_abs as f32 * state.min_free[i] as f32
                        / state.min_free[5] as f32) as i32;
                }
            }
            if min_adj != 0 {
                for i in 0..6 {
                    let adjustment = (min_adj as f32 * state.min_free[i] as f32
                        / state.min_free[5] as f32) as i32;
                    state.min_free[i] = state.min_free[i].wrapping_add(adjustment).max(0);
                }
            }
            // Java getMemLevel multiplies as int before widening to long.
            state.cached_restore_level = i64::from(state.min_free[5].wrapping_mul(1024)) / 1024 / 3;
        }
        let mut reserve = width.wrapping_mul(height).wrapping_mul(4).wrapping_mul(3) / 1024;
        let reserve_adj = read(ids::CONFIG_EXTRAFREEKBYTESADJUST)?;
        let reserve_abs = read(ids::CONFIG_EXTRAFREEKBYTESABSOLUTE)?;
        if reserve_abs >= 0 { reserve = reserve_abs; }
        if reserve_adj != 0 { reserve = reserve.wrapping_add(reserve_adj).max(0); }
        if let Some(kernel) = kernel {
            let packet = self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner()).target_packet();
            // The original caller ignores writeLmkd's false and still sets the property/flag.
            kernel.write_oom_targets(&packet);
            native_framework::native_system_properties_values_owner::SystemProperties::set_str("sys.sysctl.extra_free_kbytes", &reserve.to_string())
                .map_err(|e| e.to_string())?;
            self.inner.oom_levels.lock().unwrap_or_else(|e| e.into_inner()).levels_set = true;
        }
        Ok(())
    }
}
