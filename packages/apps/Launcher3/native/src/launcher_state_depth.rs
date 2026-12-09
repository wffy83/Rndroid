// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original final getDepth dispatch. The actual incoming Launcher supplies its
//! DeviceProfile before the multi-window branch; NORMAL uses the base default.
use crate::{launcher::Launcher,launcher_state::LauncherState};
use native_handler_runtime::CallbackFailure;
impl LauncherState{
    pub fn depth(self,launcher:&Launcher)->Result<f32,CallbackFailure>{
        let profile = launcher.device_profile()?;
        if self == Self::AllApps && !profile.is_multi_window_mode {
            return Ok(if profile.is_tablet { profile.layout().bottom_sheet_depth } else { 2.0 });
        }
        self.depth_for_multi_window(profile.is_multi_window_mode)
    }
    pub fn depth_for_multi_window(self,multi_window:bool)->Result<f32,CallbackFailure>{
        if multi_window{return Ok(0.0);}
        match self{
            Self::Normal=>Ok(0.0),
            Self::Hint=>Ok(0.15),
            Self::QuickSwitchFromHome=>Ok(1.0),
            Self::Overview => {
                let enabled = native_system_properties_read_sdk::get_boolean("ro.launcher.depth.overview", true)?;
                Ok(if enabled { 1.0 } else { 0.0 })
            }
            _=>Err(crate::boundary("selected LauncherState depth override outside cold NORMAL is unpaired")),
        }
    }
}
