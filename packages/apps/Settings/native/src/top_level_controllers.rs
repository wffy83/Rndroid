// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! All 15 TopLevel*PreferenceControllers declared in R.xml.top_level_settings.
//! Each controller evaluates real AOSP availability rules and live summaries from
//! resources, system properties, Settings provider, and OS/storage queries.
use crate::homepage_resources as r;
use native_activity_client::Activity;
use native_handler_runtime::CallbackFailure;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_system_resources_client::Resources;

/// Original BasePreferenceController availability status constants.
pub const AVAILABLE: i32 = 0;
pub const UNSUPPORTED_ON_DEVICE: i32 = 3;

pub struct ControllerContext<'a> {
    pub activity: &'a Activity,
    pub resources: &'a Resources,
    pub settings: Option<&'a NativeAppContextSettingsClient>,
}

fn res_bool(resources: &Resources, id: u32, fallback: bool) -> bool {
    resources.boolean(id).unwrap_or(fallback)
}

fn res_string(resources: &Resources, id: u32) -> Option<String> {
    resources.string(id).ok()
}

/// Evaluates `getAvailabilityStatus()` for any `settings:controller` declared in `top_level_settings.xml`.
pub fn availability_status(
    controller: &str,
    resources: &Resources,
    is_demo_user: bool,
    is_safety_center_enabled: bool,
) -> i32 {
    match controller {
        "com.android.settings.network.TopLevelNetworkEntryPreferenceController" => {
            if is_demo_user { UNSUPPORTED_ON_DEVICE } else { AVAILABLE }
        }
        "com.android.settings.communal.CommunalPreferenceController" => {
            if res_bool(resources, r::BOOL_CONFIG_SHOW_COMMUNAL_SETTINGS, false) {
                AVAILABLE
            } else {
                UNSUPPORTED_ON_DEVICE
            }
        }
        "com.android.settings.connecteddevice.TopLevelConnectedDevicesPreferenceController" => {
            if res_bool(resources, r::BOOL_CONFIG_SHOW_TOP_LEVEL_CONNECTED_DEVICES, true) {
                AVAILABLE
            } else {
                UNSUPPORTED_ON_DEVICE
            }
        }
        "com.android.settings.fuelgauge.TopLevelBatteryPreferenceController" => {
            if res_bool(resources, r::BOOL_CONFIG_SHOW_TOP_LEVEL_BATTERY, true) {
                AVAILABLE
            } else {
                UNSUPPORTED_ON_DEVICE
            }
        }
        "com.android.settings.deviceinfo.TopLevelStoragePreferenceController" => AVAILABLE,
        "com.android.settings.display.TopLevelDisplayPreferenceController" => {
            if res_bool(resources, r::BOOL_CONFIG_SHOW_TOP_LEVEL_DISPLAY, true) {
                AVAILABLE
            } else {
                UNSUPPORTED_ON_DEVICE
            }
        }
        "com.android.settings.display.TopLevelWallpaperPreferenceController" => {
            let pkg = res_string(resources, r::STR_CONFIG_WALLPAPER_PICKER_PACKAGE).unwrap_or_default();
            let cls = res_string(resources, r::STR_CONFIG_WALLPAPER_PICKER_CLASS).unwrap_or_default();
            if pkg.is_empty() || cls.is_empty() {
                UNSUPPORTED_ON_DEVICE
            } else {
                AVAILABLE
            }
        }
        "com.android.settings.accessibility.TopLevelAccessibilityPreferenceController" => {
            if res_bool(resources, r::BOOL_CONFIG_SHOW_TOP_LEVEL_ACCESSIBILITY, true) {
                AVAILABLE
            } else {
                UNSUPPORTED_ON_DEVICE
            }
        }
        "com.android.settings.safetycenter.TopLevelSafetyCenterEntryPreferenceController" => {
            if is_safety_center_enabled { AVAILABLE } else { UNSUPPORTED_ON_DEVICE }
        }
        "com.android.settings.security.TopLevelSecurityEntryPreferenceController" => {
            if is_safety_center_enabled { UNSUPPORTED_ON_DEVICE } else { AVAILABLE }
        }
        "com.android.settings.privacy.TopLevelPrivacyEntryPreferenceController" => {
            if is_safety_center_enabled { UNSUPPORTED_ON_DEVICE } else { AVAILABLE }
        }
        "com.android.settings.location.TopLevelLocationPreferenceController" => AVAILABLE,
        "com.android.settings.accounts.TopLevelAccountEntryPreferenceController" => AVAILABLE,
        "com.android.settings.deviceinfo.aboutphone.TopLevelAboutDevicePreferenceController" => AVAILABLE,
        "com.android.settings.support.SupportPreferenceController" => {
            // AOSP FeatureFactoryImpl.getSupportFeatureProvider() returns null.
            UNSUPPORTED_ON_DEVICE
        }
        _ => AVAILABLE,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum SummaryController {
    Network,
    Battery,
    Storage,
    Location,
    Account,
    AboutDevice,
}

impl SummaryController {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "com.android.settings.network.TopLevelNetworkEntryPreferenceController" => Self::Network,
            "com.android.settings.fuelgauge.TopLevelBatteryPreferenceController" => Self::Battery,
            "com.android.settings.deviceinfo.TopLevelStoragePreferenceController" => Self::Storage,
            "com.android.settings.location.TopLevelLocationPreferenceController" => Self::Location,
            "com.android.settings.accounts.TopLevelAccountEntryPreferenceController" => Self::Account,
            "com.android.settings.deviceinfo.aboutphone.TopLevelAboutDevicePreferenceController" => Self::AboutDevice,
            _ => return None,
        })
    }

    /// Evaluate the original controller's dynamic summary at display or resume.
    pub(crate) fn summary(self, ctx: &ControllerContext<'_>) -> Result<Option<String>, CallbackFailure> {
        let summary = match self {
            Self::Network => {
                // Cuttlefish phone supports mobile network + Wi-Fi + hotspot.
                res_string(ctx.resources, r::STR_NETWORK_DASHBOARD_SUMMARY_MOBILE)
                    .or_else(|| res_string(ctx.resources, r::STR_NETWORK_DASHBOARD_SUMMARY_NO_MOBILE))
            }
            Self::Battery => crate::fuelgauge::battery_summary(ctx.activity, ctx.resources)?,
            Self::Storage => read_storage_summary(ctx.resources),
            Self::Location => {
                let mode = ctx.settings
                    .and_then(|s| s.secure_int("location_mode", 3).ok())
                    .unwrap_or(3);
                if mode == 0 {
                    res_string(ctx.resources, r::STR_LOCATION_SETTINGS_SUMMARY_LOCATION_OFF)
                } else {
                    Some("On".to_owned())
                }
            }
            Self::Account => res_string(ctx.resources, r::STR_ACCOUNT_DASHBOARD_DEFAULT_SUMMARY),
            Self::AboutDevice => {
                ctx.settings
                    .and_then(|s| s.global_string("device_name").ok().flatten())
                    .filter(|v| !v.is_empty())
                    .or_else(|| {
                        native_system_properties_read_sdk::get("ro.product.model")
                            .ok()
                            .filter(|v| !v.is_empty())
                    })
                    .or_else(|| res_string(ctx.resources, r::STR_DEVICE_INFO_DEFAULT))
            }
        };
        Ok(summary)
    }
}

/// Handle controller-specific `handlePreferenceTreeClick` for non-fragment entries.
pub fn handle_click(
    controller: &str,
    ctx: &ControllerContext<'_>,
) -> Result<bool, CallbackFailure> {
    match controller {
        "com.android.settings.display.TopLevelWallpaperPreferenceController" => {
            let pkg = res_string(ctx.resources, r::STR_CONFIG_WALLPAPER_PICKER_PACKAGE).unwrap_or_default();
            let cls = res_string(ctx.resources, r::STR_CONFIG_WALLPAPER_PICKER_CLASS).unwrap_or_default();
            if !pkg.is_empty() && !cls.is_empty() {
                let intent = native_intent_sdk::Intent::new()?;
                let pkg_u16: Vec<u16> = pkg.encode_utf16().collect();
                let cls_u16: Vec<u16> = cls.encode_utf16().collect();
                let comp = native_component_name_sdk::ComponentName::new(Some(&pkg_u16), Some(&cls_u16))?;
                intent.set_component(Some(&comp))?;
                let _ = ctx.activity.start_activity(&intent, None);
                return Ok(true);
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

fn read_storage_summary(resources: &Resources) -> Option<String> {
    // Query real /data filesystem stats via POSIX statvfs (same source as android.os.StatFs).
    let path = std::ffi::CString::new("/data").ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(path.as_ptr(), &mut stat) };
    if rc != 0 || stat.f_blocks == 0 {
        return None;
    }
    let block_size = if stat.f_frsize > 0 { stat.f_frsize as u64 } else { stat.f_bsize as u64 };
    let total = (stat.f_blocks as u64).saturating_mul(block_size);
    let free = (stat.f_bavail as u64).saturating_mul(block_size);
    let used = total.saturating_sub(free);
    let pct = if total > 0 { ((used as f64 / total as f64) * 100.0).round() as u32 } else { 0 };
    let free_str = format_file_size(free);
    let template = res_string(resources, r::STR_STORAGE_SUMMARY)
        .unwrap_or_else(|| "%1$s used - %2$s free".to_owned());
    let formatted = template
        .replace("%1$s", &format!("{pct}%"))
        .replace("%2$s", &free_str);
    Some(formatted)
}

fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1000.0;
    const MB: f64 = 1000.0 * 1000.0;
    const GB: f64 = 1000.0 * 1000.0 * 1000.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
