// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native AppOps mode authority primitives for Android 14.
//!
//! This crate mechanically models `AppOpsManager`'s API-34 catalog and
//! `AppOpsCheckingServiceImpl`'s UID/package mode state. It owns no thread. Delayed persistence,
//! watcher dispatch, and Binder publication are layered on this state by the AppOps owner.

#[cfg(not(native_services_image))]
extern crate self as native_appops_state;

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use android_binary_xml::{AttributeValue, Event as AbxEvent, Reader as AbxReader, Writer};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Cursor, Read, Write};
use std::sync::Arc;
use xml::reader::{EventReader, XmlEvent};

mod historical;
mod persistence;
mod recent;

pub use historical::{
    AppOpsAggregateHistoryFiles,
    AppOpsDiscreteHistory,
    AppOpsDiscreteHistoryConfig,
    AppOpsDiscreteHistoryFiles,
    AppOpsHistoricalDiscreteAccess,
    AppOpsHistoricalFilter,
    AppOpsHistoricalOps,
    OP_FLAGS_ALL,
};
#[cfg(not(native_services_image))]
pub use historical::{
    AppOpsDiscreteHistoryEvent,
    AppOpsHistoricalDiscreteProxy,
    AppOpsHistoricalDiscreteState,
    AppOpsHistoricalDiscreteStateKey,
    AppOpsHistoricalMetrics,
    AppOpsHistoricalOpsKey,
    ATTRIBUTION_CHAIN_ID_NONE,
    ATTRIBUTION_FLAG_ACCESSOR,
    ATTRIBUTION_FLAG_RECEIVER,
    ATTRIBUTION_FLAG_TRUSTED,
    MAX_DISCRETE_HISTORY_CUTOFF_MILLIS,
};
pub use persistence::{AppOpsFiles, AppOpsReadError};
pub use recent::{
    AppOpsRecentAccessAttribution,
    AppOpsRecentAccessEvent,
    AppOpsRecentAccessFiles,
    AppOpsRecentAccessLoad,
    AppOpsRecentAccessLoadSource,
    AppOpsRecentAccessOperation,
    AppOpsRecentAccessPackage,
    AppOpsRecentAccessProxy,
    AppOpsRecentAccessState,
};
#[cfg(not(native_services_image))]
pub use recent::{RECENT_ACCESS_CURRENT_VERSION};

/// Android user UID range.
pub const PER_USER_RANGE: u32 = 100_000;
/// `AppOpsManager.MODE_ALLOWED`.
pub const MODE_ALLOWED: i32 = 0;
/// `AppOpsManager.MODE_IGNORED`.
pub const MODE_IGNORED: i32 = 1;
/// `AppOpsManager.MODE_ERRORED`.
pub const MODE_ERRORED: i32 = 2;
/// `AppOpsManager.MODE_DEFAULT`.
pub const MODE_DEFAULT: i32 = 3;
/// `AppOpsManager.MODE_FOREGROUND`.
pub const MODE_FOREGROUND: i32 = 4;
/// Android 14 `AppOpsCheckingServiceImpl.CURRENT_VERSION`.
pub const CURRENT_VERSION: i32 = 4;
/// Sentinel used when no `appops.xml` authority existed at boot.
pub const NO_FILE_VERSION: i32 = -2;
/// Sentinel for a legacy document without a version attribute.
pub const NO_VERSION: i32 = -1;
/// Number of API-34 app-op slots.
pub const NUM_OPS: u32 = 136;

const ABX_MAGIC: &[u8; 4] = b"ABX\0";
const OP_SYSTEM_ALERT_WINDOW: u32 = 24;
const OP_READ_WRITE_HEALTH_DATA: u32 = 126;
const OPSTR_READ_WRITE_HEALTH_DATA: &str = "android:read_write_health_data";

// Mechanical projection of the non-null `AppOpsManager.sAppOpInfos[].restriction` entries in
// API 34. AppOps owns this mapping; UserManager supplies enabled restriction names and must not
// duplicate the operation fan-out in its client.
const USER_RESTRICTION_OPS: &[(u32, &str)] = &[
    (0, "no_share_location"),
    (1, "no_share_location"),
    (2, "no_share_location"),
    (6, "no_outgoing_calls"),
    (7, "no_outgoing_calls"),
    (10, "no_share_location"),
    (14, "no_sms"),
    (15, "no_sms"),
    (16, "no_sms"),
    (18, "no_sms"),
    (20, "no_sms"),
    (21, "no_sms"),
    (22, "no_sms"),
    (24, "no_create_windows"),
    (26, "no_camera"),
    (27, "no_record_audio"),
    (33, "no_adjust_volume"),
    (34, "no_adjust_volume"),
    (35, "no_adjust_volume"),
    (36, "no_adjust_volume"),
    (37, "no_adjust_volume"),
    (38, "no_adjust_volume"),
    (39, "no_adjust_volume"),
    (41, "no_share_location"),
    (42, "no_share_location"),
    (44, "no_unmute_microphone"),
    (45, "no_create_windows"),
    (48, "no_wallpaper"),
    (64, "no_adjust_volume"),
    (80, "no_sms"),
];

// Mechanical projections of AppOpsManager.APP_OP_PERMISSION_PACKAGE_OPS and
// APP_OP_PERMISSION_UID_OPS. These classifications belong to AppOps metadata; Permission only
// owns the live grant flags consulted by resetAllModes.
const PACKAGE_APP_OP_PERMISSION_OPS: &[u32] = &[23, 24, 25, 66, 68, 75, 76, 80, 95];
const UID_APP_OP_PERMISSION_OPS: &[u32] =
    &[61, 92, 93, 103, 105, 107, 110, 122, 123, 127, 131, 133];

// Mechanical projection of API-34 AppOpsManager.sAppOpInfos[].defaultMode. Index 24 is replaced
// with the product-derived low-RAM/leanback value held by AppOpCatalog.
const DEFAULT_MODES: [i32; NUM_OPS as usize] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 3, 0, 0,
    0, 0, 3, 0, 3, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 3, 0, 2, 0, 2, 0, 2, 3, 0, 2, 0, 3, 3, 3, 1, 3,
    1, 3, 0, 2, 0, 0, 0, 3, 3, 3, 0, 3, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 3, 0, 3,
    3, 3, 3, 3, 1, 3, 0, 0,
];

// Mechanical projection of API-34 AppOpsManager.sAppOpInfos[].name.
const OP_NAMES: [&str; NUM_OPS as usize] = [
    "android:coarse_location",
    "android:fine_location",
    "android:gps",
    "android:vibrate",
    "android:read_contacts",
    "android:write_contacts",
    "android:read_call_log",
    "android:write_call_log",
    "android:read_calendar",
    "android:write_calendar",
    "android:wifi_scan",
    "android:post_notification",
    "android:neighboring_cells",
    "android:call_phone",
    "android:read_sms",
    "android:write_sms",
    "android:receive_sms",
    "android:receive_emergency_broadcast",
    "android:receive_mms",
    "android:receive_wap_push",
    "android:send_sms",
    "android:read_icc_sms",
    "android:write_icc_sms",
    "android:write_settings",
    "android:system_alert_window",
    "android:access_notifications",
    "android:camera",
    "android:record_audio",
    "android:play_audio",
    "android:read_clipboard",
    "android:write_clipboard",
    "android:take_media_buttons",
    "android:take_audio_focus",
    "android:audio_master_volume",
    "android:audio_voice_volume",
    "android:audio_ring_volume",
    "android:audio_media_volume",
    "android:audio_alarm_volume",
    "android:audio_notification_volume",
    "android:audio_bluetooth_volume",
    "android:wake_lock",
    "android:monitor_location",
    "android:monitor_location_high_power",
    "android:get_usage_stats",
    "android:mute_microphone",
    "android:toast_window",
    "android:project_media",
    "android:activate_vpn",
    "android:write_wallpaper",
    "android:assist_structure",
    "android:assist_screenshot",
    "android:read_phone_state",
    "android:add_voicemail",
    "android:use_sip",
    "android:process_outgoing_calls",
    "android:use_fingerprint",
    "android:body_sensors",
    "android:read_cell_broadcasts",
    "android:mock_location",
    "android:read_external_storage",
    "android:write_external_storage",
    "android:turn_screen_on",
    "android:get_accounts",
    "android:run_in_background",
    "android:audio_accessibility_volume",
    "android:read_phone_numbers",
    "android:request_install_packages",
    "android:picture_in_picture",
    "android:instant_app_start_foreground",
    "android:answer_phone_calls",
    "android:run_any_in_background",
    "android:change_wifi_state",
    "android:request_delete_packages",
    "android:bind_accessibility_service",
    "android:accept_handover",
    "android:manage_ipsec_tunnels",
    "android:start_foreground",
    "android:bluetooth_scan",
    "android:use_biometric",
    "android:activity_recognition",
    "android:sms_financial_transactions",
    "android:read_media_audio",
    "android:write_media_audio",
    "android:read_media_video",
    "android:write_media_video",
    "android:read_media_images",
    "android:write_media_images",
    "android:legacy_storage",
    "android:access_accessibility",
    "android:read_device_identifiers",
    "android:access_media_location",
    "android:query_all_packages",
    "android:manage_external_storage",
    "android:interact_across_profiles",
    "android:activate_platform_vpn",
    "android:loader_usage_stats",
    "",
    "android:auto_revoke_permissions_if_unused",
    "android:auto_revoke_managed_by_installer",
    "android:no_isolated_storage",
    "android:phone_call_microphone",
    "android:phone_call_camera",
    "android:record_audio_hotword",
    "android:manage_ongoing_calls",
    "android:manage_credentials",
    "android:use_icc_auth_with_device_identifier",
    "android:record_audio_output",
    "android:schedule_exact_alarm",
    "android:fine_location_source",
    "android:coarse_location_source",
    "android:manage_media",
    "android:bluetooth_connect",
    "android:uwb_ranging",
    "android:activity_recognition_source",
    "android:bluetooth_advertise",
    "android:record_incoming_phone_audio",
    "android:nearby_wifi_devices",
    "android:establish_vpn_service",
    "android:establish_vpn_manager",
    "android:access_restricted_settings",
    "android:receive_ambient_trigger_audio",
    "android:receive_explicit_user_interaction_audio",
    "android:run_user_initiated_jobs",
    "android:read_media_visual_user_selected",
    "android:system_exempt_from_suspension",
    "android:system_exempt_from_dismissible_notifications",
    "android:read_write_health_data",
    "android:foreground_service_special_use",
    "android:system_exempt_from_power_restrictions",
    "android:system_exempt_from_hibernation",
    "android:system_exempt_from_activity_bg_start_restriction",
    "android:capture_consentless_bugreport_on_userdebug_build",
    "android:deprecated_2",
    "android:use_full_screen_intent",
    "android:camera_sandboxed",
    "android:record_audio_sandboxed",
];

// Mechanical projection of API-34 AppOpsManager.sAppOpInfos[].switchCode.
const SWITCH_CODES: [u32; NUM_OPS as usize] = [
    0, 1, 0, 3, 4, 5, 6, 7, 8, 9, 0, 11, 0, 13, 14, 15, 16, 16, 18, 19, 20, 14, 15, 23, 24, 25, 26,
    27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 0, 0, 43, 44, 45, 46, 47, 48, 49, 50,
    51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74,
    75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98,
    99, 100, 101, 102, 103, 104, 105, 106, 107, 1, 0, 110, 111, 112, 79, 114, 115, 116, 117, 118,
    119, 120, 121, 122, 123, 124, 125, 126, 127, 128, 129, 130, 131, 132, 133, 134, 135,
];

// Exact union of API-34 RUNTIME_PERMISSION_OPS, APP_OP_PERMISSION_PACKAGE_OPS, and
// APP_OP_PERMISSION_UID_OPS entries that carry a permission. Health permissions are supplied by
// their owner and map dynamically to op 126.
use native_framework::native_appops_framework_metadata_client as permission_metadata;

/// Package properties that may bypass an API-34 user restriction for one operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpRestrictionBypass {
    /// System UID package bypass.
    pub system_uid: bool,
    /// Privileged package bypass.
    pub privileged: bool,
    /// Record-audio-restriction exception bypass.
    pub record_audio_restriction_except: bool,
}

/// Product-specific API-34 AppOps metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpCatalog {
    system_alert_window_default: i32,
}

impl AppOpCatalog {
    /// Creates the API-34 catalog from the dynamic low-RAM overlay result.
    /// Permission-to-op conversion belongs to the shared Framework AppOpsManager, including
    /// its lazy HealthConnectManager lookup; it is not AppOpsService constructor state.
    pub fn api34(system_alert_window_default: i32) -> Result<Self, String> {
        if !valid_mode(system_alert_window_default) {
            return Err(format!(
                "invalid SYSTEM_ALERT_WINDOW default mode {system_alert_window_default}"
            ));
        }
        Ok(Self {
            system_alert_window_default,
        })
    }

    /// Resolves a supported permission-backed op string to its numeric code.
    pub fn permission_op_code(&self, op_name: &str) -> Option<u32> {
        permission_metadata::permission_op_code(op_name)
            .or_else(|| {
                (op_name == OPSTR_READ_WRITE_HEALTH_DATA).then_some(OP_READ_WRITE_HEALTH_DATA)
            })
    }

    /// Returns the API-34 `opToPermission` mapping owned by AppOps.
    pub fn permission_for_code(&self, code: u32) -> Option<&'static str> {
        permission_metadata::permission_for_code(code)
    }

    /// Resolves any API-34 public app-op name, including the internal empty `OP_NONE` slot.
    pub fn code_for_name(&self, op_name: &str) -> Option<u32> {
        OP_NAMES
            .iter()
            .position(|candidate| *candidate == op_name)
            .and_then(|code| u32::try_from(code).ok())
    }

    /// Returns the public `android:*` name for any API-34 app-op code.
    pub fn public_name(&self, code: u32) -> Result<&'static str, AppOpsStateError> {
        OP_NAMES
            .get(code as usize)
            .copied()
            .ok_or(AppOpsStateError::UnknownOpCode(code))
    }

    /// Returns the API-34 UserManager restriction key associated with an operation.
    pub fn user_restriction(&self, code: u32) -> Result<Option<&'static str>, AppOpsStateError> {
        self.public_name(code)?;
        Ok(USER_RESTRICTION_OPS
            .iter()
            .find_map(|(candidate, restriction)| (*candidate == code).then_some(*restriction)))
    }

    /// Returns all API-34 operation/restriction mappings in operation-code order.
    pub fn user_restriction_operations(&self) -> &'static [(u32, &'static str)] {
        USER_RESTRICTION_OPS
    }

    /// Returns the operation whose mode switch controls this API-34 app-op.
    pub fn switch_code(&self, code: u32) -> Result<u32, AppOpsStateError> {
        SWITCH_CODES
            .get(code as usize)
            .copied()
            .ok_or(AppOpsStateError::UnknownOpCode(code))
    }

    /// Returns API-34 operations controlled by one switch operation in numeric order.
    pub fn switched_codes(&self, switch_code: u32) -> Result<Vec<u32>, AppOpsStateError> {
        self.public_name(switch_code)?;
        Ok(SWITCH_CODES
            .iter()
            .enumerate()
            .filter_map(|(code, candidate)| {
                (*candidate == switch_code).then(|| u32::try_from(code).unwrap())
            })
            .collect())
    }

    /// Whether `resetAllModes` may reset this API-34 operation.
    pub fn allows_reset(&self, code: u32) -> Result<bool, AppOpsStateError> {
        self.public_name(code)?;
        Ok(!matches!(
            code,
            14 | 15
                | 16
                | 19
                | 20
                | 57
                | 84
                | 86
                | 87
                | 99
                | 103
                | 105
                | 119
                | 124
                | 125
                | 128
                | 129
                | 130
        ))
    }

    /// Whether API 34 classifies this as a package-scoped app-op permission.
    pub fn is_package_app_op_permission(&self, code: u32) -> Result<bool, AppOpsStateError> {
        self.public_name(code)?;
        Ok(PACKAGE_APP_OP_PERMISSION_OPS.contains(&code))
    }

    /// Whether API 34 classifies this as a UID-scoped app-op permission.
    pub fn is_uid_app_op_permission(&self, code: u32) -> Result<bool, AppOpsStateError> {
        self.public_name(code)?;
        Ok(UID_APP_OP_PERMISSION_OPS.contains(&code))
    }

    /// Whether reading this API-34 operation requires manage-app-ops authority.
    pub fn restricts_read(&self, code: u32) -> Result<bool, AppOpsStateError> {
        self.public_name(code)?;
        Ok(code == 119)
    }

    /// Whether note calls must always be collected for this API-34 operation.
    pub fn force_collect_notes(&self, code: u32) -> Result<bool, AppOpsStateError> {
        self.public_name(code)?;
        Ok(code == 120)
    }

    /// Returns the API-34 user-restriction bypass metadata for one operation.
    pub fn restriction_bypass(
        &self,
        code: u32,
    ) -> Result<Option<AppOpRestrictionBypass>, AppOpsStateError> {
        self.public_name(code)?;
        Ok(match code {
            0 | 1 => Some(AppOpRestrictionBypass {
                system_uid: true,
                privileged: false,
                record_audio_restriction_except: false,
            }),
            10 | 24 | 45 | 77 => Some(AppOpRestrictionBypass {
                system_uid: false,
                privileged: true,
                record_audio_restriction_except: false,
            }),
            27 => Some(AppOpRestrictionBypass {
                system_uid: false,
                privileged: false,
                record_audio_restriction_except: true,
            }),
            _ => None,
        })
    }

    /// Returns the product-specific default mode for one API-34 code.
    pub fn default_mode(&self, code: u32) -> Result<i32, AppOpsStateError> {
        if code >= NUM_OPS {
            return Err(AppOpsStateError::UnknownOpCode(code));
        }
        if code == OP_SYSTEM_ALERT_WINDOW {
            Ok(self.system_alert_window_default)
        } else {
            Ok(DEFAULT_MODES[code as usize])
        }
    }
}

/// One optimistic UID-mode mutation from PermissionController.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UidModeMutation {
    /// Public permission-backed app-op string.
    pub op_name: String,
    /// Raw mode observed by the planner.
    pub expected_mode: i32,
    /// Desired UID mode.
    pub mode: i32,
}

type UidModes = BTreeMap<u32, BTreeMap<u32, i32>>;
type UserPackageModes = BTreeMap<u32, BTreeMap<String, BTreeMap<u32, i32>>>;

/// Complete persisted AppOps mode document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsState {
    version_at_boot: i32,
    // Reader and writer snapshots share the accepted state. UID and package transactions
    // detach only the collection they actually modify.
    uid_modes: Arc<UidModes>,
    user_package_modes: Arc<UserPackageModes>,
}

impl Default for AppOpsState {
    fn default() -> Self {
        Self {
            version_at_boot: NO_FILE_VERSION,
            uid_modes: Arc::default(),
            user_package_modes: Arc::default(),
        }
    }
}

impl AppOpsState {
    /// Parses Android 14 ABX or upgrade-compatible text XML.
    pub fn parse(mut input: impl Read, catalog: &AppOpCatalog) -> Result<Self, AppOpsParseError> {
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes)?;
        let root = if bytes.starts_with(ABX_MAGIC) {
            parse_abx_tree(&bytes)?
        } else {
            parse_text_tree(&bytes)?
        };
        parse_state(root, catalog)
    }

    /// Serializes current non-default modes as Android 14 ABX version 4.
    pub fn write_abx(&self, output: impl Write) -> io::Result<()> {
        let mut writer = Writer::new(output)?;
        writer.start_document()?;
        writer.start_tag("app-ops")?;
        writer.attribute_int("v", CURRENT_VERSION)?;
        for (uid, modes) in self.uid_modes.iter() {
            writer.start_tag("uid")?;
            writer.attribute_int("n", checked_i32(*uid, "UID")?)?;
            for (code, mode) in modes {
                writer.start_tag("op")?;
                writer.attribute_int("n", checked_i32(*code, "op code")?)?;
                writer.attribute_int("m", *mode)?;
                writer.end_tag("op")?;
            }
            writer.end_tag("uid")?;
        }
        for (user_id, packages) in self.user_package_modes.iter() {
            writer.start_tag("user")?;
            writer.attribute_int("n", checked_i32(*user_id, "user ID")?)?;
            for (package_name, modes) in packages {
                writer.start_tag("pkg")?;
                writer.attribute_string("n", package_name)?;
                for (code, mode) in modes {
                    writer.start_tag("op")?;
                    writer.attribute_int("n", checked_i32(*code, "op code")?)?;
                    writer.attribute_int("m", *mode)?;
                    writer.end_tag("op")?;
                }
                writer.end_tag("pkg")?;
            }
            writer.end_tag("user")?;
        }
        writer.end_tag("app-ops")?;
        writer.end_document()
    }

    /// Version observed while loading the authority document.
    pub fn version_at_boot(&self) -> i32 {
        self.version_at_boot
    }

    /// Non-default UID modes keyed by full Android UID and op code.
    pub fn uid_modes(&self) -> &BTreeMap<u32, BTreeMap<u32, i32>> {
        &self.uid_modes
    }

    /// Non-default package modes keyed by user, package, and op code.
    pub fn user_package_modes(&self) -> &BTreeMap<u32, BTreeMap<String, BTreeMap<u32, i32>>> {
        &self.user_package_modes
    }

    /// Returns raw UID override, then package override, then the op default.
    pub fn raw_mode(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        catalog: &AppOpCatalog,
    ) -> Result<i32, AppOpsStateError> {
        if let Some(mode) = self.uid_modes.get(&uid).and_then(|modes| modes.get(&code)) {
            return Ok(*mode);
        }
        let user_id = uid / PER_USER_RANGE;
        if let Some(mode) = self
            .user_package_modes
            .get(&user_id)
            .and_then(|packages| packages.get(package_name))
            .and_then(|modes| modes.get(&code))
        {
            return Ok(*mode);
        }
        catalog.default_mode(code)
    }

    /// Applies one UID-level mode and prunes a persisted default entry.
    pub fn set_uid_mode(
        &mut self,
        uid: u32,
        code: u32,
        mode: i32,
        catalog: &AppOpCatalog,
    ) -> Result<bool, AppOpsStateError> {
        validate_uid(uid)?;
        validate_mode(mode)?;
        let default_mode = catalog.default_mode(code)?;
        if self
            .uid_modes
            .get(&uid)
            .and_then(|modes| modes.get(&code))
            .copied()
            .unwrap_or(default_mode)
            == mode
        {
            return Ok(false);
        }
        let uid_modes = Arc::make_mut(&mut self.uid_modes);
        if mode == default_mode {
            if let Some(modes) = uid_modes.get_mut(&uid) {
                modes.remove(&code);
                if modes.is_empty() {
                    uid_modes.remove(&uid);
                }
            }
        } else {
            uid_modes.entry(uid).or_default().insert(code, mode);
        }
        Ok(true)
    }

    /// Applies one per-user package mode and prunes a persisted default entry.
    pub fn set_package_mode(
        &mut self,
        user_id: u32,
        package_name: &str,
        code: u32,
        mode: i32,
        catalog: &AppOpCatalog,
    ) -> Result<bool, AppOpsStateError> {
        validate_user_id(user_id)?;
        validate_mode(mode)?;
        let default_mode = catalog.default_mode(code)?;
        let actual = self
            .user_package_modes
            .get(&user_id)
            .and_then(|packages| packages.get(package_name))
            .and_then(|modes| modes.get(&code))
            .copied()
            .unwrap_or(default_mode);
        if actual == mode {
            return Ok(false);
        }
        let user_package_modes = Arc::make_mut(&mut self.user_package_modes);
        if mode == default_mode {
            let mut remove_user = false;
            if let Some(packages) = user_package_modes.get_mut(&user_id) {
                if let Some(modes) = packages.get_mut(package_name) {
                    modes.remove(&code);
                    if modes.is_empty() {
                        packages.remove(package_name);
                    }
                }
                remove_user = packages.is_empty();
            }
            if remove_user {
                user_package_modes.remove(&user_id);
            }
        } else {
            user_package_modes
                .entry(user_id)
                .or_default()
                .entry(package_name.to_owned())
                .or_default()
                .insert(code, mode);
        }
        Ok(true)
    }

    /// Removes every UID-level override for one full Android UID.
    pub fn remove_uid(&mut self, uid: u32) -> bool {
        self.uid_modes.contains_key(&uid) && Arc::make_mut(&mut self.uid_modes).remove(&uid).is_some()
    }

    /// Removes every package-level override for one package and Android user.
    pub fn remove_package(&mut self, user_id: u32, package_name: &str) -> bool {
        if !self.user_package_modes.contains_key(&user_id) {
            return false;
        }
        let user_package_modes = Arc::make_mut(&mut self.user_package_modes);
        let mut removed = false;
        let mut remove_user = false;
        if let Some(packages) = user_package_modes.get_mut(&user_id) {
            removed = packages.remove(package_name).is_some();
            remove_user = packages.is_empty();
        }
        if remove_user {
            user_package_modes.remove(&user_id);
        }
        removed
    }

    /// Removes every UID and package mode belonging to one Android user.
    pub fn remove_user(&mut self, user_id: u32) -> bool {
        let uid_changed = self.uid_modes.keys().any(|uid| *uid / PER_USER_RANGE == user_id);
        if uid_changed {
            Arc::make_mut(&mut self.uid_modes).retain(|uid, _| *uid / PER_USER_RANGE != user_id);
        }
        let packages_changed = self.user_package_modes.contains_key(&user_id);
        if packages_changed {
            Arc::make_mut(&mut self.user_package_modes).remove(&user_id);
        }
        packages_changed || uid_changed
    }

    /// Clears UID and package modes without implicitly scheduling persistence.
    pub fn clear_all_modes(&mut self) {
        self.uid_modes = Arc::default();
        self.user_package_modes = Arc::default();
    }

    /// Validates and atomically applies a PermissionController UID-mode batch.
    pub fn apply_uid_mode_batch(
        &mut self,
        uid: u32,
        package_name: &str,
        mutations: &[UidModeMutation],
        catalog: &AppOpCatalog,
    ) -> Result<bool, AppOpsMutationError> {
        validate_uid(uid).map_err(AppOpsMutationError::State)?;
        // PermissionController plans against the raw mode returned for each permission name.
        // Several API-34 permissions can map to distinct public ops controlled by the same
        // switch (notably coarse/fine location). AppOpsService applies both setUidMode calls to
        // that one switch; the second is an ordinary no-op when both requests agree. Fold only
        // that agreeing form here. Conflicting requests for one switch are malformed and must
        // not be resolved by request order inside the Native batch.
        let mut seen = BTreeMap::<u32, (String, i32, i32)>::new();
        let mut resolved = Vec::with_capacity(mutations.len());
        for mutation in mutations {
            validate_mode(mutation.mode).map_err(AppOpsMutationError::State)?;
            let requested_code =
                catalog
                    .permission_op_code(&mutation.op_name)
                    .ok_or_else(|| {
                        AppOpsMutationError::UnknownPermissionOp(mutation.op_name.clone())
                    })?;
            let code = catalog
                .switch_code(requested_code)
                .map_err(AppOpsMutationError::State)?;
            if let Some((_, expected_mode, mode)) = seen.get(&code) {
                if *expected_mode != mutation.expected_mode || *mode != mutation.mode {
                    return Err(AppOpsMutationError::DuplicateOp(mutation.op_name.clone()));
                }
                continue;
            }
            let actual = self
                .raw_mode(uid, package_name, code, catalog)
                .map_err(AppOpsMutationError::State)?;
            if actual != mutation.expected_mode {
                return Err(AppOpsMutationError::StaleMode {
                    op_name: mutation.op_name.clone(),
                    expected: mutation.expected_mode,
                    actual,
                });
            }
            seen.insert(
                code,
                (
                    mutation.op_name.clone(),
                    mutation.expected_mode,
                    mutation.mode,
                ),
            );
            resolved.push((code, mutation.mode));
        }

        if resolved.is_empty() {
            return Ok(false);
        }
        let mut next = self.clone();
        let uid_modes = Arc::make_mut(&mut next.uid_modes);
        for (code, mode) in resolved {
            let default_mode = catalog
                .default_mode(code)
                .map_err(AppOpsMutationError::State)?;
            if mode == default_mode {
                if let Some(modes) = uid_modes.get_mut(&uid) {
                    modes.remove(&code);
                    if modes.is_empty() {
                        uid_modes.remove(&uid);
                    }
                }
            } else {
                uid_modes.entry(uid).or_default().insert(code, mode);
            }
        }
        if next == *self {
            return Ok(false);
        }
        *self = next;
        Ok(true)
    }
}

/// Invalid AppOps catalog or state lookup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsStateError {
    /// Op code is outside the API-34 catalog.
    UnknownOpCode(u32),
    /// A caller supplied an integer outside Android's signed UID storage range.
    InvalidUid(u32),
    /// A caller supplied an integer outside Android's signed user-ID storage range.
    InvalidUserId(u32),
    /// A caller supplied a value outside `AppOpsManager.Mode`.
    InvalidMode(i32),
}

impl fmt::Display for AppOpsStateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOpCode(code) => write!(formatter, "unknown API-34 app-op code {code}"),
            Self::InvalidUid(uid) => write!(formatter, "AppOps UID {uid} exceeds i32"),
            Self::InvalidUserId(user_id) => {
                write!(formatter, "AppOps user ID {user_id} exceeds i32")
            }
            Self::InvalidMode(mode) => write!(formatter, "invalid AppOps mode {mode}"),
        }
    }
}

impl std::error::Error for AppOpsStateError {}

/// Rejected optimistic one-time UID-mode mutation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsMutationError {
    /// Mutation references an op outside the PermissionController surface.
    UnknownPermissionOp(String),
    /// Batch contains conflicting requests for one controlling switch operation.
    DuplicateOp(String),
    /// Raw state changed after the planner snapshot.
    StaleMode {
        /// Public app-op string.
        op_name: String,
        /// Planner-observed mode.
        expected: i32,
        /// Current owner mode.
        actual: i32,
    },
    /// State lookup failed.
    State(AppOpsStateError),
}

impl fmt::Display for AppOpsMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPermissionOp(name) => {
                write!(formatter, "unknown permission app-op {name:?}")
            }
            Self::DuplicateOp(name) => {
                write!(formatter, "conflicting app-op switch mutation {name:?}")
            }
            Self::StaleMode {
                op_name,
                expected,
                actual,
            } => write!(
                formatter,
                "stale app-op {op_name:?}: expected mode {expected}, found {actual}"
            ),
            Self::State(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for AppOpsMutationError {}

/// Invalid AppOps XML or ABX authority document.
#[derive(Debug)]
pub struct AppOpsParseError(String);

impl fmt::Display for AppOpsParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for AppOpsParseError {}

impl From<io::Error> for AppOpsParseError {
    fn from(error: io::Error) -> Self {
        Self(error.to_string())
    }
}

#[derive(Clone, Debug)]
struct Node {
    name: String,
    attributes: BTreeMap<String, AttributeValue>,
    children: Vec<Node>,
}

impl Node {
    fn required_i32(&self, name: &str) -> Result<i32, AppOpsParseError> {
        self.optional_i32(name)?.ok_or_else(|| {
            AppOpsParseError(format!(
                "<{0}> is missing integer attribute {name:?}",
                self.name
            ))
        })
    }

    fn optional_i32(&self, name: &str) -> Result<Option<i32>, AppOpsParseError> {
        let Some(value) = self.attributes.get(name) else {
            return Ok(None);
        };
        value.as_i32().map(Some).ok_or_else(|| {
            AppOpsParseError(format!(
                "<{0}> attribute {name:?} is not an integer",
                self.name
            ))
        })
    }

    fn required_string(&self, name: &str) -> Result<String, AppOpsParseError> {
        self.attributes
            .get(name)
            .and_then(AttributeValue::as_string)
            .ok_or_else(|| {
                AppOpsParseError(format!(
                    "<{0}> is missing string attribute {name:?}",
                    self.name
                ))
            })
    }
}

fn parse_state(root: Node, catalog: &AppOpCatalog) -> Result<AppOpsState, AppOpsParseError> {
    // readState consumes the first start tag and its v attribute without checking
    // the tag's name. Unlike recent accesses, this owner does consume the version.
    let mut state = AppOpsState {
        version_at_boot: root.optional_i32("v")?.unwrap_or(NO_VERSION),
        ..AppOpsState::default()
    };
    for child in &root.children {
        match child.name.as_str() {
            "uid" => parse_uid(child, &mut state, catalog)?,
            "user" => parse_user(child, &mut state, catalog)?,
            "pkg" => parse_legacy_package(child, &mut state, catalog)?,
            _ => warn_unknown_mode_element("app-ops", child),
        }
    }
    Ok(state)
}

fn parse_uid(
    node: &Node,
    state: &mut AppOpsState,
    catalog: &AppOpCatalog,
) -> Result<(), AppOpsParseError> {
    let uid = nonnegative(node.required_i32("n")?, "UID")?;
    let modes = Arc::make_mut(&mut state.uid_modes).entry(uid).or_default();
    for op in mode_children(node, "op", "uid") {
        let code = nonnegative(op.required_i32("n")?, "op code")?;
        let mode = op.required_i32("m")?;
        if mode != default_mode_for_parse(catalog, code)? {
            modes.insert(code, mode);
        }
    }
    Ok(())
}

fn parse_user(
    node: &Node,
    state: &mut AppOpsState,
    catalog: &AppOpCatalog,
) -> Result<(), AppOpsParseError> {
    let user_id = nonnegative(node.required_i32("n")?, "user ID")?;
    for package in mode_children(node, "pkg", "user") {
        parse_package_modes(package, user_id, state, catalog)?;
    }
    Ok(())
}

fn parse_legacy_package(
    node: &Node,
    state: &mut AppOpsState,
    catalog: &AppOpCatalog,
) -> Result<(), AppOpsParseError> {
    let package_name = node.required_string("n")?;
    for uid in mode_children(node, "uid", "pkg") {
        let full_uid = nonnegative(uid.required_i32("n")?, "legacy UID")?;
        parse_package_op_children(
            uid,
            full_uid / PER_USER_RANGE,
            &package_name,
            state,
            catalog,
        )?;
    }
    Ok(())
}

fn parse_package_modes(
    node: &Node,
    user_id: u32,
    state: &mut AppOpsState,
    catalog: &AppOpCatalog,
) -> Result<(), AppOpsParseError> {
    let package_name = node.required_string("n")?;
    parse_package_op_children(node, user_id, &package_name, state, catalog)
}

fn parse_package_op_children(
    node: &Node,
    user_id: u32,
    package_name: &str,
    state: &mut AppOpsState,
    catalog: &AppOpCatalog,
) -> Result<(), AppOpsParseError> {
    for op in mode_children(node, "op", "pkg") {
        let code = nonnegative(op.required_i32("n")?, "op code")?;
        let default_mode = default_mode_for_parse(catalog, code)?;
        let mode = op.optional_i32("m")?.unwrap_or(default_mode);
        if mode != default_mode {
            Arc::make_mut(&mut state.user_package_modes)
                .entry(user_id)
                .or_default()
                .entry(package_name.to_owned())
                .or_default()
                .insert(code, mode);
        }
    }
    Ok(())
}

fn warn_unknown_mode_element(parent: &str, node: &Node) {
    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
        "LegacyAppOpsServiceInterfaceImpl",
        &format!("Unknown element under <{parent}>: {}", node.name));
}

fn mode_children<'a>(node: &'a Node, expected: &'static str, parent: &'static str)
    -> impl Iterator<Item = &'a Node> {
    node.children.iter().filter(move |child| {
        if child.name == expected { true } else {
            warn_unknown_mode_element(parent, child);
            false // XmlUtils.skipCurrentTag: do not visit the unknown subtree.
        }
    })
}

fn default_mode_for_parse(catalog: &AppOpCatalog, code: u32) -> Result<i32, AppOpsParseError> {
    catalog
        .default_mode(code)
        .map_err(|error| AppOpsParseError(error.to_string()))
}

fn nonnegative(value: i32, label: &str) -> Result<u32, AppOpsParseError> {
    u32::try_from(value)
        .map_err(|_| AppOpsParseError(format!("negative {label} {value} in AppOps state")))
}

fn parse_abx_tree(bytes: &[u8]) -> Result<Node, AppOpsParseError> {
    let mut reader = AbxReader::new(Cursor::new(bytes))?;
    let mut stack = Vec::new();
    let mut root = None;
    loop {
        match reader.next_event()? {
            AbxEvent::Start(element) => stack.push(Node {
                name: element.name,
                attributes: element.attributes,
                children: Vec::new(),
            }),
            AbxEvent::End { .. } => finish_node(&mut stack, &mut root)?,
            AbxEvent::Text(_) => {}
            AbxEvent::EndDocument => break,
        }
    }
    finish_tree(stack, root)
}

fn parse_text_tree(bytes: &[u8]) -> Result<Node, AppOpsParseError> {
    let parser = EventReader::new(Cursor::new(bytes));
    let mut stack = Vec::new();
    let mut root = None;
    for event in parser {
        match event.map_err(|error| AppOpsParseError(error.to_string()))? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => stack.push(Node {
                name: name.local_name,
                attributes: attributes
                    .into_iter()
                    .map(|attribute| {
                        (
                            attribute.name.local_name,
                            AttributeValue::String(attribute.value),
                        )
                    })
                    .collect(),
                children: Vec::new(),
            }),
            XmlEvent::EndElement { .. } => finish_node(&mut stack, &mut root)?,
            _ => {}
        }
    }
    finish_tree(stack, root)
}

fn finish_node(stack: &mut Vec<Node>, root: &mut Option<Node>) -> Result<(), AppOpsParseError> {
    let node = stack
        .pop()
        .ok_or_else(|| AppOpsParseError("AppOps XML tag stack underflow".to_owned()))?;
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else if root.replace(node).is_some() {
        return Err(AppOpsParseError(
            "AppOps XML contains multiple document roots".to_owned(),
        ));
    }
    Ok(())
}

fn finish_tree(stack: Vec<Node>, root: Option<Node>) -> Result<Node, AppOpsParseError> {
    if !stack.is_empty() {
        return Err(AppOpsParseError(
            "AppOps XML ended inside an open tag".to_owned(),
        ));
    }
    root.ok_or_else(|| AppOpsParseError("AppOps XML has no document root".to_owned()))
}

fn valid_mode(mode: i32) -> bool {
    (MODE_ALLOWED..=MODE_FOREGROUND).contains(&mode)
}

fn validate_uid(uid: u32) -> Result<(), AppOpsStateError> {
    i32::try_from(uid)
        .map(|_| ())
        .map_err(|_| AppOpsStateError::InvalidUid(uid))
}

fn validate_user_id(user_id: u32) -> Result<(), AppOpsStateError> {
    i32::try_from(user_id)
        .map(|_| ())
        .map_err(|_| AppOpsStateError::InvalidUserId(user_id))
}

fn validate_mode(mode: i32) -> Result<(), AppOpsStateError> {
    valid_mode(mode)
        .then_some(())
        .ok_or(AppOpsStateError::InvalidMode(mode))
}

fn checked_i32(value: u32, label: &str) -> io::Result<i32> {
    i32::try_from(value).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("AppOps {label} {value} exceeds i32"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> AppOpCatalog {
        AppOpCatalog::api34(MODE_DEFAULT).unwrap()
    }

    #[test]
    fn api34_catalog_preserves_operation_metadata() {
        let catalog = catalog();
        assert_eq!(catalog.code_for_name(OPSTR_READ_WRITE_HEALTH_DATA), Some(126));
        assert_eq!(catalog.default_mode(15).unwrap(), MODE_IGNORED);
        assert_eq!(catalog.default_mode(58).unwrap(), MODE_ERRORED);
        assert_eq!(catalog.default_mode(26).unwrap(), MODE_ALLOWED);
        assert_eq!(catalog.default_mode(24).unwrap(), MODE_DEFAULT);
        assert_eq!(catalog.code_for_name("android:camera"), Some(26));
        assert_eq!(
            catalog.public_name(135).unwrap(),
            "android:record_audio_sandboxed"
        );
        assert_eq!(catalog.switch_code(2).unwrap(), 0);
        assert_eq!(catalog.switch_code(10).unwrap(), 0);
        assert_eq!(catalog.switch_code(108).unwrap(), 1);
        assert_eq!(catalog.switch_code(109).unwrap(), 0);
        assert_eq!(catalog.switch_code(113).unwrap(), 79);
        assert!(!catalog.allows_reset(119).unwrap());
        assert!(catalog.restricts_read(119).unwrap());
        assert!(catalog.force_collect_notes(120).unwrap());
        assert_eq!(catalog.user_restriction(26).unwrap(), Some("no_camera"));
        assert_eq!(catalog.user_restriction(80).unwrap(), Some("no_sms"));
        assert_eq!(catalog.user_restriction(25).unwrap(), None);
        assert_eq!(catalog.user_restriction_operations().len(), 30);
        assert_eq!(
            AppOpCatalog::api34(MODE_IGNORED)
                .unwrap()
                .default_mode(24)
                .unwrap(),
            MODE_IGNORED
        );
    }

    #[test]
    fn parses_current_abx_uid_and_package_modes_and_drops_defaults() {
        let mut bytes = Vec::new();
        let mut writer = Writer::new(&mut bytes).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("app-ops").unwrap();
        writer.attribute_int("v", 4).unwrap();
        writer.start_tag("uid").unwrap();
        writer.attribute_int("n", 10_123).unwrap();
        writer.start_tag("op").unwrap();
        writer.attribute_int("n", 26).unwrap();
        writer.attribute_int("m", MODE_FOREGROUND).unwrap();
        writer.end_tag("op").unwrap();
        writer.start_tag("op").unwrap();
        writer.attribute_int("n", 27).unwrap();
        writer.attribute_int("m", MODE_ALLOWED).unwrap();
        writer.end_tag("op").unwrap();
        writer.end_tag("uid").unwrap();
        writer.start_tag("user").unwrap();
        writer.attribute_int("n", 0).unwrap();
        writer.start_tag("pkg").unwrap();
        writer.attribute_string("n", "com.example.app").unwrap();
        writer.start_tag("op").unwrap();
        writer.attribute_int("n", 27).unwrap();
        writer.attribute_int("m", MODE_IGNORED).unwrap();
        writer.end_tag("op").unwrap();
        writer.end_tag("pkg").unwrap();
        writer.end_tag("user").unwrap();
        writer.end_tag("app-ops").unwrap();
        writer.end_document().unwrap();

        let state = AppOpsState::parse(bytes.as_slice(), &catalog()).unwrap();
        assert_eq!(state.version_at_boot(), 4);
        assert_eq!(state.uid_modes()[&10_123].len(), 1);
        assert_eq!(state.uid_modes()[&10_123][&26], MODE_FOREGROUND);
        assert_eq!(
            state.user_package_modes()[&0]["com.example.app"][&27],
            MODE_IGNORED
        );
    }

    #[test]
    fn parses_legacy_package_uid_and_current_text_user_shapes() {
        let xml = br#"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>
            <ignored-root>
              <pkg n="com.example.legacy"><uid n="1010123"><op n="26" m="4"/></uid></pkg>
              <user n="11"><pkg n="com.example.current"><op n="27" m="1"/></pkg></user>
              <unknown n="ignored"><op n="999" m="9"/></unknown>
            </ignored-root>"#;
        let state = AppOpsState::parse(xml.as_slice(), &catalog()).unwrap();
        assert_eq!(state.version_at_boot(), NO_VERSION);
        assert_eq!(
            state.user_package_modes()[&10]["com.example.legacy"][&26],
            MODE_FOREGROUND
        );
        assert_eq!(
            state.user_package_modes()[&11]["com.example.current"][&27],
            MODE_IGNORED
        );
    }

    #[test]
    fn raw_snapshot_and_optimistic_uid_batch_follow_owner_precedence_atomically() {
        let catalog = catalog();
        let mut state = AppOpsState::default();
        state.set_package_mode(10, "com.example.app", 26, MODE_FOREGROUND, &catalog).unwrap();
        let uid = 1_010_123;
        assert_eq!(state.raw_mode(uid, "com.example.app", 26, &catalog).unwrap(),
            MODE_FOREGROUND);
        assert_eq!(state.raw_mode(uid, "com.example.app", OP_READ_WRITE_HEALTH_DATA, &catalog)
            .unwrap(), MODE_ALLOWED);

        let original = state.clone();
        assert_eq!(
            state
                .apply_uid_mode_batch(
                    uid,
                    "com.example.app",
                    &[
                        UidModeMutation {
                            op_name: "android:camera".to_owned(),
                            expected_mode: MODE_ALLOWED,
                            mode: MODE_IGNORED,
                        },
                        UidModeMutation {
                            op_name: "android:record_audio".to_owned(),
                            expected_mode: MODE_ALLOWED,
                            mode: MODE_IGNORED,
                        },
                    ],
                    &catalog,
                )
                .unwrap_err(),
            AppOpsMutationError::StaleMode {
                op_name: "android:camera".to_owned(),
                expected: MODE_ALLOWED,
                actual: MODE_FOREGROUND,
            }
        );
        assert_eq!(state, original);

        assert!(state
            .apply_uid_mode_batch(
                uid,
                "com.example.app",
                &[UidModeMutation {
                    op_name: "android:camera".to_owned(),
                    expected_mode: MODE_FOREGROUND,
                    mode: MODE_IGNORED,
                }],
                &catalog,
            )
            .unwrap());
        assert_eq!(
            state
                .raw_mode(uid, "com.example.app", 26, &catalog)
                .unwrap(),
            MODE_IGNORED
        );
        assert_eq!(
            original.raw_mode(uid, "com.example.app", 26, &catalog).unwrap(),
            MODE_FOREGROUND
        );
        assert!(state
            .apply_uid_mode_batch(
                uid,
                "com.example.app",
                &[UidModeMutation {
                    op_name: "android:camera".to_owned(),
                    expected_mode: MODE_IGNORED,
                    mode: MODE_ALLOWED,
                }],
                &catalog,
            )
            .unwrap());
        assert_eq!(
            state
                .raw_mode(uid, "com.example.app", 26, &catalog)
                .unwrap(),
            MODE_FOREGROUND
        );
    }

    #[test]
    fn current_abx_round_trip_preserves_non_default_state() {
        let catalog = catalog();
        let xml = br#"<app-ops v="4"><uid n="10123"><op n="26" m="4"/></uid>
            <user n="0"><pkg n="com.example.app"><op n="27" m="1"/></pkg></user></app-ops>"#;
        let state = AppOpsState::parse(xml.as_slice(), &catalog).unwrap();
        let mut encoded = Vec::new();
        state.write_abx(&mut encoded).unwrap();
        assert!(encoded.starts_with(ABX_MAGIC));
        assert_eq!(
            AppOpsState::parse(encoded.as_slice(), &catalog).unwrap(),
            state
        );
    }

    #[cfg(target_os = "android")]
    #[test]
    fn parses_live_reference_appops_v4_read_only() {
        let bytes = std::fs::read("/data/system/appops.xml").unwrap();
        let state = AppOpsState::parse(bytes.as_slice(), &catalog()).unwrap();
        assert_eq!(state.version_at_boot(), CURRENT_VERSION);
        let persisted_modes = state.uid_modes().values().map(BTreeMap::len).sum::<usize>()
            + state
                .user_package_modes()
                .values()
                .flat_map(BTreeMap::values)
                .map(BTreeMap::len)
                .sum::<usize>();
        assert!(persisted_modes > 0);
    }
}
