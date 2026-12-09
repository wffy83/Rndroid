// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-static ExtconInfo list and original sysfs metadata.

use once_cell::sync::Lazy;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DIR: &str = "/sys/class/extcon";
const AUDIO_CABLES: [&str; 4] = ["HEADPHONE", "MICROPHONE", "HDMI", "LINE-OUT"];

pub(crate) struct ExtconInfo {
    name: String,
    cable_types: HashSet<String>,
}

static INFOS: Lazy<Vec<Arc<ExtconInfo>>> = Lazy::new(|| {
    let entries = match std::fs::read_dir(DIR) {
        Ok(entries) => entries,
        Err(error) => {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ExtconUEventObserver",
                &format!("{DIR} could not be listed: {error}. This probably means the selinux policies need to be changed."));
            return Vec::new();
        }
    };
    entries.filter_map(Result::ok).map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let mut cable_types = HashSet::new();
        let path = Path::new(DIR).join(&name);
        if let Ok(cables) = std::fs::read_dir(&path) {
            for cable in cables.filter_map(Result::ok) {
                if !cable.file_name().to_string_lossy().starts_with("cable.") { continue; }
                if let Ok(value) = std::fs::read_to_string(cable.path().join("name")) {
                    cable_types.insert(value.replace(['\n', '\r'], ""));
                }
            }
        }
        Arc::new(ExtconInfo { name, cable_types })
    }).collect()
});

impl ExtconInfo {
    pub(crate) fn name(&self) -> String {
        self.name.clone()
    }

    pub(crate) fn has_cable_type(&self, kind: &str) -> bool {
        self.cable_types.contains(kind)
    }

    pub(crate) fn state_path(&self) -> String {
        format!("{DIR}/{}/state", self.name)
    }

    pub(crate) fn device_path(&self) -> Option<String> {
        let path = PathBuf::from(DIR).join(&self.name);
        let canonical = path.exists().then(|| std::fs::canonicalize(path).ok()).flatten()?;
        let canonical = canonical.to_string_lossy();
        let start = canonical.find("/devices").expect("extcon canonical path lacked /devices");
        Some(canonical[start..].to_owned())
    }
}

/// Reads the current sysfs directory independently of the static list.
pub(crate) fn extcon_exists() -> bool {
    Path::new(DIR).is_dir()
}

pub(crate) fn audio_infos() -> Vec<Arc<ExtconInfo>> {
    infos_for_cables(&AUDIO_CABLES)
}

pub(crate) fn hdmi_infos() -> Vec<Arc<ExtconInfo>> {
    infos_for_cables(&["HDMI"])
}

fn infos_for_cables(cables: &[&str]) -> Vec<Arc<ExtconInfo>> {
    INFOS.iter()
        .filter(|info| cables.iter().any(|kind| info.has_cable_type(kind)))
        .cloned()
        .collect()
}
