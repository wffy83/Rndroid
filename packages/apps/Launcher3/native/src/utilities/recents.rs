// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Utilities.mapToRange/getProgress/mapRange, not a Recents formula
//! copy. The selected consumer supplies Interpolators.LINEAR's stateless body.
impl super::Utilities {
    pub fn map_to_range(value: f32, from_min: f32, from_max: f32, to_min: f32, to_max: f32,
        interpolation: impl FnOnce(f32) -> f32) -> f32 {
        if from_min == from_max || to_min == to_max {
            native_log_output::error(native_log_output::MAIN, "Launcher.Utilities", "mapToRange: range has 0 length");
            return to_min;
        }
        let progress = (value - from_min).abs() / (from_max - from_min).abs();
        to_min + interpolation(progress) * (to_max - to_min)
    }
}
