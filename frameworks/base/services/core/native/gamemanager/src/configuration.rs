// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GamePackageConfiguration and its original per-mode intervention values.
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_key_value_list_parser::Utf8Parser;
use native_framework::native_log_output::{self as log, SYSTEM};
use native_framework::native_throwable_sdk::{self as throwable, CatchMembership};
use std::collections::BTreeMap;

/// Original GAME_MODE_UNSUPPORTED, including persisted Android 13 values.
pub const UNSUPPORTED: i32 = 0;
/// Original mode for an installed game with no user selection.
pub const STANDARD: i32 = 1;
/// Original user-selected performance mode.
pub const PERFORMANCE: i32 = 2;
/// Original user-selected battery mode.
pub const BATTERY: i32 = 3;
/// Original user-configured intervention mode.
pub const CUSTOM: i32 = 4;
/// Original sentinel for the absence of a resolution intervention.
pub const DEFAULT_SCALING: f32 = -1.0;

/// The intervention values for one game mode.
#[derive(Clone)]
pub struct GameModeConfiguration {
    /// Resolution multiplier or the original -1 sentinel.
    pub scaling: f32,
    /// Raw FPS setting, retained for the matching XML attribute.
    pub fps: String,
    /// Whether this mode asks GraphicsEnvironment to use ANGLE.
    pub use_angle: bool,
    /// Loading boost duration or the original -1 sentinel.
    pub loading_boost_duration: i32,
}

impl Default for GameModeConfiguration {
    fn default() -> Self {
        Self {
            scaling: DEFAULT_SCALING,
            fps: String::new(),
            use_angle: false,
            loading_boost_duration: -1,
        }
    }
}

impl GameModeConfiguration {
    pub(crate) fn fps_value(&self) -> i32 {
        match self.fps.as_str() {
            "" | "disable" => 0,
            value @ ("30" | "36" | "40" | "45" | "48" | "60" | "72" | "90" | "120" | "144") =>
                value.parse().expect("original FPS spelling"),
            _ => -1,
        }
    }
}

/// Facts from the original Android application metadata and GameModeConfig
/// resources. XML vs legacy metadata selection remains with the Package query.
#[derive(Clone, Copy)]
pub struct AppInterventions {
    /// The game handles its own performance-mode interventions.
    pub performance_overridden: bool,
    /// The game handles its own battery-mode interventions.
    pub battery_overridden: bool,
    /// The game allows system resolution scaling.
    pub allow_downscale: bool,
    /// The game allows the system to select ANGLE.
    pub allow_angle: bool,
    /// The game allows system FPS overrides.
    pub allow_fps_override: bool,
}

impl Default for AppInterventions {
    fn default() -> Self {
        Self {
            performance_overridden: false,
            battery_overridden: false,
            allow_downscale: true,
            allow_angle: true,
            allow_fps_override: true,
        }
    }
}

impl AppInterventions {
    fn does_own_optimizations(self, mode: i32) -> bool {
        (mode == PERFORMANCE && self.performance_overridden)
            || (mode == BATTERY && self.battery_overridden)
    }
}

/// Effective app capabilities and the current per-mode intervention map.
#[derive(Clone, Default)]
pub struct GamePackageConfiguration {
    app: AppInterventions,
    pub(crate) modes: BTreeMap<i32, GameModeConfiguration>,
}

impl GamePackageConfiguration {
    /// Parses the original GAME_OVERLAY value against the app capability flags.
    pub fn from_device_config(
        package: &str, app: AppInterventions, value: Option<&str>,
    ) -> Result<Self, CallbackFailure> {
        let mut result = Self { app, modes: BTreeMap::new() };
        let Some(value) = value else { return Ok(result); };
        // Java String.split discards trailing empty fields for a non-empty input.
        let entries = if value.is_empty() { value } else { value.trim_end_matches(':') };
        if !value.is_empty() && entries.is_empty() { return Ok(result); }
        for entry in entries.split(':') {
            let parser = Utf8Parser::new(b',');
            if let Err(error) = parser.set_string(Some(entry)) {
                if !throwable::has_catch_membership(&error, CatchMembership::IllegalArgument) {
                    return Err(error);
                }
                log::error(SYSTEM, "GameManagerService", "Invalid config string");
                continue;
            }
            let mode = parser.get_int("mode", UNSUPPORTED)?;
            let own = app.does_own_optimizations(mode);
            let config = GameModeConfiguration {
                scaling: if app.allow_downscale && !own {
                    parser.get_float("downscaleFactor", DEFAULT_SCALING)?
                } else { DEFAULT_SCALING },
                fps: if app.allow_fps_override && !own {
                    parser.get_string("fps", "")?.into_owned()
                } else { String::new() },
                use_angle: app.allow_angle && !own && parser.get_boolean("useAngle", false)?,
                loading_boost_duration: if own { -1 } else { parser.get_int("loadingBoost", -1)? },
            };
            if (STANDARD..=CUSTOM).contains(&mode) && !own {
                result.modes.insert(mode, config);
            } else {
                log::warning(SYSTEM, "GameManagerService",
                    &format!("Attempt to add inactive game mode config for {package}: mode {mode}"));
            }
        }
        Ok(result)
    }

    /// Original predicate for retaining a package configuration in mConfigs.
    pub fn is_active(&self) -> bool {
        !self.modes.is_empty() || self.app.performance_overridden || self.app.battery_overridden
    }

    /// Available modes in the original ascending bitmask order.
    pub fn available_modes(&self) -> impl Iterator<Item = i32> {
        // Original Java int left shift uses the low five bits even for an old,
        // invalid stored mode. Iteration still looks up configuration by actual ID.
        let mask = self.available_modes_mask();
        (0..32).filter(move |mode| mask & (1u32 << mode) != 0)
    }

    fn available_modes_mask(&self) -> u32 {
        let mut mask = (1u32 << STANDARD) | (1u32 << CUSTOM);
        if self.app.performance_overridden { mask |= 1 << PERFORMANCE; }
        if self.app.battery_overridden { mask |= 1 << BATTERY; }
        for mode in self.modes.keys() { mask |= 1u32.wrapping_shl(*mode as u32); }
        mask
    }

    pub(crate) fn selectable_mode_or_standard(&self, mode: i32) -> i32 {
        let selectable = self.available_modes_mask() & !(1u32 << UNSUPPORTED);
        if selectable & 1u32.wrapping_shl(mode as u32) != 0 { mode } else { STANDARD }
    }

    pub(crate) fn will_optimize(&self, mode: i32) -> bool {
        self.app.does_own_optimizations(mode)
    }

    pub(crate) fn overridden_modes(&self) -> Vec<i32> {
        // AOSP app-owned mode list is ordered Battery then Performance.
        [BATTERY, PERFORMANCE].into_iter().filter(|&mode| self.will_optimize(mode)).collect()
    }

    pub(crate) fn allows_downscale(&self) -> bool { self.app.allow_downscale }

    pub(crate) fn allows_fps_override(&self) -> bool { self.app.allow_fps_override }

    pub(crate) fn with_override(&self, override_configuration: &Self) -> Self {
        let mut result = self.clone();
        result.app.performance_overridden &= !override_configuration.modes.contains_key(&PERFORMANCE);
        result.app.battery_overridden &= !override_configuration.modes.contains_key(&BATTERY);
        result.app.allow_downscale = true;
        result.app.allow_angle = true;
        result.app.allow_fps_override = true;
        result.modes.extend(override_configuration.modes.iter().map(|(&mode, config)|
            (mode, config.clone())));
        result
    }

    /// Returns the configuration for this exact mode, if configured.
    pub fn mode_configuration(&self, mode: i32) -> Option<&GameModeConfiguration> {
        self.modes.get(&mode)
    }
}
