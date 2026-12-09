// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FallbackHome and embedding resources from the same Settings/framework Soong R inputs.
mod framework {
    include!(concat!(env!("OUT_DIR"), "/native_fallback_home_framework_ids.rs"));
}
mod settings {
    include!(concat!(env!("OUT_DIR"), "/native_fallback_home_settings_ids.rs"));
}

/// Original delayed progress timeout from framework-res.
pub const PROGRESS_TIMEOUT: u32 = framework::CONFIG_PROGRESSTIMEOUTFALLBACKHOME;
/// Original Settings FallbackHome.SetupWizard style.
pub const SETUP_WIZARD_THEME: u32 = settings::FALLBACKHOME_SETUPWIZARD;
/// Original Settings progress hierarchy.
pub const FINISHING_BOOT_LAYOUT: u32 = settings::FALLBACK_HOME_FINISHING_BOOT;
/// Original framework PathInterpolator resource.
pub const FAST_OUT_SLOW_IN: u32 = framework::FAST_OUT_SLOW_IN;
/// Original Settings embedding split ratio, read as Resources.getFloat.
pub const ACTIVITY_EMBED_SPLIT_RATIO: u32 = settings::CONFIG_ACTIVITY_EMBED_SPLIT_RATIO;
/// Original Settings Intelligence package string used before Referrer URI construction.
pub const SETTINGS_INTELLIGENCE_PACKAGE: u32 = settings::CONFIG_SETTINGSINTELLIGENCE_PACKAGE_NAME;
/// Original APP FeatureFactory class selected by this product's resources.
pub const FEATURE_FACTORY: u32 = settings::CONFIG_FEATUREFACTORY;
