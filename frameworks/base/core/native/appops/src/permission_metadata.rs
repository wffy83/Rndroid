// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManager's API-34 immutable metadata, shared by Framework and service consumers.
// Original sAppOpInfos order and nullable names; independent of the permission-bearing subset.

#[cfg(not(native_framework_libcore))]
extern crate self as native_appops_framework_metadata;

static OP_NAMES: &[Option<&str>] = &[
    Some("android:coarse_location"), // 0 OP_COARSE_LOCATION
    Some("android:fine_location"), // 1 OP_FINE_LOCATION
    Some("android:gps"), // 2 OP_GPS
    Some("android:vibrate"), // 3 OP_VIBRATE
    Some("android:read_contacts"), // 4 OP_READ_CONTACTS
    Some("android:write_contacts"), // 5 OP_WRITE_CONTACTS
    Some("android:read_call_log"), // 6 OP_READ_CALL_LOG
    Some("android:write_call_log"), // 7 OP_WRITE_CALL_LOG
    Some("android:read_calendar"), // 8 OP_READ_CALENDAR
    Some("android:write_calendar"), // 9 OP_WRITE_CALENDAR
    Some("android:wifi_scan"), // 10 OP_WIFI_SCAN
    Some("android:post_notification"), // 11 OP_POST_NOTIFICATION
    Some("android:neighboring_cells"), // 12 OP_NEIGHBORING_CELLS
    Some("android:call_phone"), // 13 OP_CALL_PHONE
    Some("android:read_sms"), // 14 OP_READ_SMS
    Some("android:write_sms"), // 15 OP_WRITE_SMS
    Some("android:receive_sms"), // 16 OP_RECEIVE_SMS
    Some("android:receive_emergency_broadcast"), // 17 OP_RECEIVE_EMERGECY_SMS
    Some("android:receive_mms"), // 18 OP_RECEIVE_MMS
    Some("android:receive_wap_push"), // 19 OP_RECEIVE_WAP_PUSH
    Some("android:send_sms"), // 20 OP_SEND_SMS
    Some("android:read_icc_sms"), // 21 OP_READ_ICC_SMS
    Some("android:write_icc_sms"), // 22 OP_WRITE_ICC_SMS
    Some("android:write_settings"), // 23 OP_WRITE_SETTINGS
    Some("android:system_alert_window"), // 24 OP_SYSTEM_ALERT_WINDOW
    Some("android:access_notifications"), // 25 OP_ACCESS_NOTIFICATIONS
    Some("android:camera"), // 26 OP_CAMERA
    Some("android:record_audio"), // 27 OP_RECORD_AUDIO
    Some("android:play_audio"), // 28 OP_PLAY_AUDIO
    Some("android:read_clipboard"), // 29 OP_READ_CLIPBOARD
    Some("android:write_clipboard"), // 30 OP_WRITE_CLIPBOARD
    Some("android:take_media_buttons"), // 31 OP_TAKE_MEDIA_BUTTONS
    Some("android:take_audio_focus"), // 32 OP_TAKE_AUDIO_FOCUS
    Some("android:audio_master_volume"), // 33 OP_AUDIO_MASTER_VOLUME
    Some("android:audio_voice_volume"), // 34 OP_AUDIO_VOICE_VOLUME
    Some("android:audio_ring_volume"), // 35 OP_AUDIO_RING_VOLUME
    Some("android:audio_media_volume"), // 36 OP_AUDIO_MEDIA_VOLUME
    Some("android:audio_alarm_volume"), // 37 OP_AUDIO_ALARM_VOLUME
    Some("android:audio_notification_volume"), // 38 OP_AUDIO_NOTIFICATION_VOLUME
    Some("android:audio_bluetooth_volume"), // 39 OP_AUDIO_BLUETOOTH_VOLUME
    Some("android:wake_lock"), // 40 OP_WAKE_LOCK
    Some("android:monitor_location"), // 41 OP_MONITOR_LOCATION
    Some("android:monitor_location_high_power"), // 42 OP_MONITOR_HIGH_POWER_LOCATION
    Some("android:get_usage_stats"), // 43 OP_GET_USAGE_STATS
    Some("android:mute_microphone"), // 44 OP_MUTE_MICROPHONE
    Some("android:toast_window"), // 45 OP_TOAST_WINDOW
    Some("android:project_media"), // 46 OP_PROJECT_MEDIA
    Some("android:activate_vpn"), // 47 OP_ACTIVATE_VPN
    Some("android:write_wallpaper"), // 48 OP_WRITE_WALLPAPER
    Some("android:assist_structure"), // 49 OP_ASSIST_STRUCTURE
    Some("android:assist_screenshot"), // 50 OP_ASSIST_SCREENSHOT
    Some("android:read_phone_state"), // 51 OP_READ_PHONE_STATE
    Some("android:add_voicemail"), // 52 OP_ADD_VOICEMAIL
    Some("android:use_sip"), // 53 OP_USE_SIP
    Some("android:process_outgoing_calls"), // 54 OP_PROCESS_OUTGOING_CALLS
    Some("android:use_fingerprint"), // 55 OP_USE_FINGERPRINT
    Some("android:body_sensors"), // 56 OP_BODY_SENSORS
    Some("android:read_cell_broadcasts"), // 57 OP_READ_CELL_BROADCASTS
    Some("android:mock_location"), // 58 OP_MOCK_LOCATION
    Some("android:read_external_storage"), // 59 OP_READ_EXTERNAL_STORAGE
    Some("android:write_external_storage"), // 60 OP_WRITE_EXTERNAL_STORAGE
    Some("android:turn_screen_on"), // 61 OP_TURN_SCREEN_ON
    Some("android:get_accounts"), // 62 OP_GET_ACCOUNTS
    Some("android:run_in_background"), // 63 OP_RUN_IN_BACKGROUND
    Some("android:audio_accessibility_volume"), // 64 OP_AUDIO_ACCESSIBILITY_VOLUME
    Some("android:read_phone_numbers"), // 65 OP_READ_PHONE_NUMBERS
    Some("android:request_install_packages"), // 66 OP_REQUEST_INSTALL_PACKAGES
    Some("android:picture_in_picture"), // 67 OP_PICTURE_IN_PICTURE
    Some("android:instant_app_start_foreground"), // 68 OP_INSTANT_APP_START_FOREGROUND
    Some("android:answer_phone_calls"), // 69 OP_ANSWER_PHONE_CALLS
    Some("android:run_any_in_background"), // 70 OP_RUN_ANY_IN_BACKGROUND
    Some("android:change_wifi_state"), // 71 OP_CHANGE_WIFI_STATE
    Some("android:request_delete_packages"), // 72 OP_REQUEST_DELETE_PACKAGES
    Some("android:bind_accessibility_service"), // 73 OP_BIND_ACCESSIBILITY_SERVICE
    Some("android:accept_handover"), // 74 OP_ACCEPT_HANDOVER
    Some("android:manage_ipsec_tunnels"), // 75 OP_MANAGE_IPSEC_TUNNELS
    Some("android:start_foreground"), // 76 OP_START_FOREGROUND
    Some("android:bluetooth_scan"), // 77 OP_BLUETOOTH_SCAN
    Some("android:use_biometric"), // 78 OP_USE_BIOMETRIC
    Some("android:activity_recognition"), // 79 OP_ACTIVITY_RECOGNITION
    Some("android:sms_financial_transactions"), // 80 OP_SMS_FINANCIAL_TRANSACTIONS
    Some("android:read_media_audio"), // 81 OP_READ_MEDIA_AUDIO
    Some("android:write_media_audio"), // 82 OP_WRITE_MEDIA_AUDIO
    Some("android:read_media_video"), // 83 OP_READ_MEDIA_VIDEO
    Some("android:write_media_video"), // 84 OP_WRITE_MEDIA_VIDEO
    Some("android:read_media_images"), // 85 OP_READ_MEDIA_IMAGES
    Some("android:write_media_images"), // 86 OP_WRITE_MEDIA_IMAGES
    Some("android:legacy_storage"), // 87 OP_LEGACY_STORAGE
    Some("android:access_accessibility"), // 88 OP_ACCESS_ACCESSIBILITY
    Some("android:read_device_identifiers"), // 89 OP_READ_DEVICE_IDENTIFIERS
    Some("android:access_media_location"), // 90 OP_ACCESS_MEDIA_LOCATION
    Some("android:query_all_packages"), // 91 OP_QUERY_ALL_PACKAGES
    Some("android:manage_external_storage"), // 92 OP_MANAGE_EXTERNAL_STORAGE
    Some("android:interact_across_profiles"), // 93 OP_INTERACT_ACROSS_PROFILES
    Some("android:activate_platform_vpn"), // 94 OP_ACTIVATE_PLATFORM_VPN
    Some("android:loader_usage_stats"), // 95 OP_LOADER_USAGE_STATS
    Some(""), // 96 OP_NONE
    Some("android:auto_revoke_permissions_if_unused"), // 97 OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED
    Some("android:auto_revoke_managed_by_installer"), // 98 OP_AUTO_REVOKE_MANAGED_BY_INSTALLER
    Some("android:no_isolated_storage"), // 99 OP_NO_ISOLATED_STORAGE
    Some("android:phone_call_microphone"), // 100 OP_PHONE_CALL_MICROPHONE
    Some("android:phone_call_camera"), // 101 OP_PHONE_CALL_CAMERA
    Some("android:record_audio_hotword"), // 102 OP_RECORD_AUDIO_HOTWORD
    Some("android:manage_ongoing_calls"), // 103 OP_MANAGE_ONGOING_CALLS
    Some("android:manage_credentials"), // 104 OP_MANAGE_CREDENTIALS
    Some("android:use_icc_auth_with_device_identifier"), // 105 OP_USE_ICC_AUTH_WITH_DEVICE_IDENTIFIER
    Some("android:record_audio_output"), // 106 OP_RECORD_AUDIO_OUTPUT
    Some("android:schedule_exact_alarm"), // 107 OP_SCHEDULE_EXACT_ALARM
    Some("android:fine_location_source"), // 108 OP_FINE_LOCATION_SOURCE
    Some("android:coarse_location_source"), // 109 OP_COARSE_LOCATION_SOURCE
    Some("android:manage_media"), // 110 OP_MANAGE_MEDIA
    Some("android:bluetooth_connect"), // 111 OP_BLUETOOTH_CONNECT
    Some("android:uwb_ranging"), // 112 OP_UWB_RANGING
    Some("android:activity_recognition_source"), // 113 OP_ACTIVITY_RECOGNITION_SOURCE
    Some("android:bluetooth_advertise"), // 114 OP_BLUETOOTH_ADVERTISE
    Some("android:record_incoming_phone_audio"), // 115 OP_RECORD_INCOMING_PHONE_AUDIO
    Some("android:nearby_wifi_devices"), // 116 OP_NEARBY_WIFI_DEVICES
    Some("android:establish_vpn_service"), // 117 OP_ESTABLISH_VPN_SERVICE
    Some("android:establish_vpn_manager"), // 118 OP_ESTABLISH_VPN_MANAGER
    Some("android:access_restricted_settings"), // 119 OP_ACCESS_RESTRICTED_SETTINGS
    Some("android:receive_ambient_trigger_audio"), // 120 OP_RECEIVE_AMBIENT_TRIGGER_AUDIO
    Some("android:receive_explicit_user_interaction_audio"), // 121 OP_RECEIVE_EXPLICIT_USER_INTERACTION_AUDIO
    Some("android:run_user_initiated_jobs"), // 122 OP_RUN_USER_INITIATED_JOBS
    Some("android:read_media_visual_user_selected"), // 123 OP_READ_MEDIA_VISUAL_USER_SELECTED
    Some("android:system_exempt_from_suspension"), // 124 OP_SYSTEM_EXEMPT_FROM_SUSPENSION
    Some("android:system_exempt_from_dismissible_notifications"), // 125 OP_SYSTEM_EXEMPT_FROM_DISMISSIBLE_NOTIFICATIONS
    Some("android:read_write_health_data"), // 126 OP_READ_WRITE_HEALTH_DATA
    Some("android:foreground_service_special_use"), // 127 OP_FOREGROUND_SERVICE_SPECIAL_USE
    Some("android:system_exempt_from_power_restrictions"), // 128 OP_SYSTEM_EXEMPT_FROM_POWER_RESTRICTIONS
    Some("android:system_exempt_from_hibernation"), // 129 OP_SYSTEM_EXEMPT_FROM_HIBERNATION
    Some("android:system_exempt_from_activity_bg_start_restriction"), // 130 OP_SYSTEM_EXEMPT_FROM_ACTIVITY_BG_START_RESTRICTION
    Some("android:capture_consentless_bugreport_on_userdebug_build"), // 131 OP_CAPTURE_CONSENTLESS_BUGREPORT_ON_USERDEBUG_BUILD
    Some("android:deprecated_2"), // 132 OP_DEPRECATED_2
    Some("android:use_full_screen_intent"), // 133 OP_USE_FULL_SCREEN_INTENT
    Some("android:camera_sandboxed"), // 134 OP_CAMERA_SANDBOXED
    Some("android:record_audio_sandboxed"), // 135 OP_RECORD_AUDIO_SANDBOXED
];

/// Original AppOpsManager.opToPublicName indexed read; Err carries the array length.
pub fn op_to_public_name(code: i32) -> Result<Option<&'static str>, usize> {
    OP_NAMES.get(code as usize).copied().ok_or(OP_NAMES.len())
}

/// Original sOpStrToOp projection: null names are absent and the last put wins.
/// This borrows the SAME immutable owner table, without another map or cache.
pub fn str_op_to_op(name: Option<&str>) -> Option<i32> {
    let name = name?;
    OP_NAMES.iter().rposition(|entry| *entry == Some(name)).map(|index| index as i32)
}

/// Original indexed op-name read. -1 is out of bounds; 0 is null; 1 is a name.
/// # Safety
/// Output pointers must be writable. Returned bytes have this linked DSO's lifetime.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_appops_metadata_op_name(code: i32,
    bytes: *mut *const u8, length: *mut usize) -> i32 {
    *bytes = std::ptr::null();
    *length = 0;
    match op_to_public_name(code) {
        Err(_) => -1,
        Ok(None) => 0,
        Ok(Some(name)) => { *bytes = name.as_ptr(); *length = name.len(); 1 }
    }
}
// Exact original sPermToOp entries (runtime, package app-op and UID app-op permission union).
static PERMISSION_OPS: &[(u32, &str, &str)] = &[
    (
        0,
        "android.permission.ACCESS_COARSE_LOCATION",
        "android:coarse_location",
    ),
    (
        1,
        "android.permission.ACCESS_FINE_LOCATION",
        "android:fine_location",
    ),
    (
        4,
        "android.permission.READ_CONTACTS",
        "android:read_contacts",
    ),
    (
        5,
        "android.permission.WRITE_CONTACTS",
        "android:write_contacts",
    ),
    (
        6,
        "android.permission.READ_CALL_LOG",
        "android:read_call_log",
    ),
    (
        7,
        "android.permission.WRITE_CALL_LOG",
        "android:write_call_log",
    ),
    (
        8,
        "android.permission.READ_CALENDAR",
        "android:read_calendar",
    ),
    (
        9,
        "android.permission.WRITE_CALENDAR",
        "android:write_calendar",
    ),
    (
        11,
        "android.permission.POST_NOTIFICATIONS",
        "android:post_notification",
    ),
    (13, "android.permission.CALL_PHONE", "android:call_phone"),
    (14, "android.permission.READ_SMS", "android:read_sms"),
    (16, "android.permission.RECEIVE_SMS", "android:receive_sms"),
    (18, "android.permission.RECEIVE_MMS", "android:receive_mms"),
    (
        19,
        "android.permission.RECEIVE_WAP_PUSH",
        "android:receive_wap_push",
    ),
    (20, "android.permission.SEND_SMS", "android:send_sms"),
    (
        23,
        "android.permission.WRITE_SETTINGS",
        "android:write_settings",
    ),
    (
        24,
        "android.permission.SYSTEM_ALERT_WINDOW",
        "android:system_alert_window",
    ),
    (
        25,
        "android.permission.ACCESS_NOTIFICATIONS",
        "android:access_notifications",
    ),
    (26, "android.permission.CAMERA", "android:camera"),
    (
        27,
        "android.permission.RECORD_AUDIO",
        "android:record_audio",
    ),
    (
        51,
        "android.permission.READ_PHONE_STATE",
        "android:read_phone_state",
    ),
    (
        52,
        "android.permission.ADD_VOICEMAIL",
        "android:add_voicemail",
    ),
    (53, "android.permission.USE_SIP", "android:use_sip"),
    (
        54,
        "android.permission.PROCESS_OUTGOING_CALLS",
        "android:process_outgoing_calls",
    ),
    (
        56,
        "android.permission.BODY_SENSORS",
        "android:body_sensors",
    ),
    (
        57,
        "android.permission.READ_CELL_BROADCASTS",
        "android:read_cell_broadcasts",
    ),
    (
        59,
        "android.permission.READ_EXTERNAL_STORAGE",
        "android:read_external_storage",
    ),
    (
        60,
        "android.permission.WRITE_EXTERNAL_STORAGE",
        "android:write_external_storage",
    ),
    (
        61,
        "android.permission.TURN_SCREEN_ON",
        "android:turn_screen_on",
    ),
    (
        62,
        "android.permission.GET_ACCOUNTS",
        "android:get_accounts",
    ),
    (
        65,
        "android.permission.READ_PHONE_NUMBERS",
        "android:read_phone_numbers",
    ),
    (
        66,
        "android.permission.REQUEST_INSTALL_PACKAGES",
        "android:request_install_packages",
    ),
    (
        68,
        "android.permission.INSTANT_APP_FOREGROUND_SERVICE",
        "android:instant_app_start_foreground",
    ),
    (
        69,
        "android.permission.ANSWER_PHONE_CALLS",
        "android:answer_phone_calls",
    ),
    (
        74,
        "android.permission.ACCEPT_HANDOVER",
        "android:accept_handover",
    ),
    (
        75,
        "android.permission.MANAGE_IPSEC_TUNNELS",
        "android:manage_ipsec_tunnels",
    ),
    (
        76,
        "android.permission.FOREGROUND_SERVICE",
        "android:start_foreground",
    ),
    (
        77,
        "android.permission.BLUETOOTH_SCAN",
        "android:bluetooth_scan",
    ),
    (
        79,
        "android.permission.ACTIVITY_RECOGNITION",
        "android:activity_recognition",
    ),
    (
        80,
        "android.permission.SMS_FINANCIAL_TRANSACTIONS",
        "android:sms_financial_transactions",
    ),
    (
        81,
        "android.permission.READ_MEDIA_AUDIO",
        "android:read_media_audio",
    ),
    (
        83,
        "android.permission.READ_MEDIA_VIDEO",
        "android:read_media_video",
    ),
    (
        85,
        "android.permission.READ_MEDIA_IMAGES",
        "android:read_media_images",
    ),
    (
        90,
        "android.permission.ACCESS_MEDIA_LOCATION",
        "android:access_media_location",
    ),
    (
        92,
        "android.permission.MANAGE_EXTERNAL_STORAGE",
        "android:manage_external_storage",
    ),
    (
        93,
        "android.permission.INTERACT_ACROSS_PROFILES",
        "android:interact_across_profiles",
    ),
    (
        95,
        "android.permission.LOADER_USAGE_STATS",
        "android:loader_usage_stats",
    ),
    (
        103,
        "android.permission.MANAGE_ONGOING_CALLS",
        "android:manage_ongoing_calls",
    ),
    (
        105,
        "android.permission.USE_ICC_AUTH_WITH_DEVICE_IDENTIFIER",
        "android:use_icc_auth_with_device_identifier",
    ),
    (
        107,
        "android.permission.SCHEDULE_EXACT_ALARM",
        "android:schedule_exact_alarm",
    ),
    (
        110,
        "android.permission.MANAGE_MEDIA",
        "android:manage_media",
    ),
    (
        111,
        "android.permission.BLUETOOTH_CONNECT",
        "android:bluetooth_connect",
    ),
    (112, "android.permission.UWB_RANGING", "android:uwb_ranging"),
    (
        114,
        "android.permission.BLUETOOTH_ADVERTISE",
        "android:bluetooth_advertise",
    ),
    (
        116,
        "android.permission.NEARBY_WIFI_DEVICES",
        "android:nearby_wifi_devices",
    ),
    (
        123,
        "android.permission.READ_MEDIA_VISUAL_USER_SELECTED",
        "android:read_media_visual_user_selected",
    ),
    (
        127,
        "android.permission.FOREGROUND_SERVICE_SPECIAL_USE",
        "android:foreground_service_special_use",
    ),
    (
        131,
        "android.permission.CAPTURE_CONSENTLESS_BUGREPORT_ON_USERDEBUG_BUILD",
        "android:capture_consentless_bugreport_on_userdebug_build",
    ),
    (
        133,
        "android.permission.USE_FULL_SCREEN_INTENT",
        "android:use_full_screen_intent",
    ),
];

fn permission_entry(permission: &[u8]) -> Option<&'static (u32, &'static str, &'static str)> {
    PERMISSION_OPS.iter().find(|(_, name, _)| name.as_bytes() == permission)
}

fn code_entry(code: u32) -> Option<&'static (u32, &'static str, &'static str)> {
    PERMISSION_OPS.iter().find(|(value, _, _)| *value == code)
}

fn name_entry(name: &[u8]) -> Option<&'static (u32, &'static str, &'static str)> {
    PERMISSION_OPS.iter().find(|(_, _, value)| value.as_bytes() == name)
}

/// Built-in permission mapping. The AppOpsManager owner separately queries Health membership.
pub fn permission_to_op(permission: &str) -> Option<(u32, &'static str)> {
    permission_entry(permission.as_bytes()).map(|&(code, _, name)| (code, name))
}

/// Original permission attached to a permission-bearing operation.
pub fn permission_for_code(code: u32) -> Option<&'static str> {
    code_entry(code).map(|&(_, permission, _)| permission)
}

/// Numeric code for a permission-bearing operation name.
pub fn permission_op_code(name: &str) -> Option<u32> {
    name_entry(name.as_bytes()).map(|&(code, _, _)| code)
}

/// Original indexed operation name, with its index on error.
pub fn op_name(code: i32) -> Result<Option<&'static str>, i32> {
    op_to_public_name(code).map_err(|_| code)
}

/// Immutable C view of one Framework-owned entry; all bytes have the linked DSO's lifetime.
#[cfg(not(native_framework_libcore))]
#[repr(C)]
pub struct PermissionMetadata {
    /// OP_NONE for a missing entry.
    pub code: i32,
    /// Permission UTF-8 bytes, not NUL terminated.
    pub permission: *const u8,
    /// Permission byte length.
    pub permission_length: usize,
    /// Op-name UTF-8 bytes, not NUL terminated.
    pub name: *const u8,
    /// Op-name byte length.
    pub name_length: usize,
}

#[cfg(not(native_framework_libcore))]
fn entry(value: Option<&(u32, &str, &str)>) -> PermissionMetadata {
    match value {
        Some((code, permission, name)) => PermissionMetadata { code: *code as i32,
            permission: permission.as_ptr(), permission_length: permission.len(),
            name: name.as_ptr(), name_length: name.len() },
        None => PermissionMetadata { code: -1, permission: std::ptr::null(),
            permission_length: 0, name: std::ptr::null(), name_length: 0 },
    }
}

/// Original permission-map lookup, excluding dynamic Health membership.
/// # Safety
/// bytes must be valid for length bytes; zero length permits null. Returned bytes are borrowed
/// from this linked Framework DSO, and must never be freed or retained after unloading it.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_appops_metadata_permission(bytes: *const u8, length: usize)
    -> PermissionMetadata {
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(bytes, length) };
    entry(permission_entry(bytes))
}

/// Returns a permission-bearing op entry, with the linked DSO's immutable byte lifetime.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_appops_metadata_code(code: u32) -> PermissionMetadata {
    entry(code_entry(code))
}

/// Permission-bearing op-string lookup (other AppOps metadata remains outside this surface).
/// # Safety
/// Same byte and linked-DSO lifetime requirements as native_appops_metadata_permission.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_appops_metadata_name(bytes: *const u8, length: usize)
    -> PermissionMetadata {
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(bytes, length) };
    entry(name_entry(bytes))
}

// Original AppOpInfo.simpleName order, distinct from the public android:* names.
static OP_DEBUG_NAMES:[&str;136]=[
    "COARSE_LOCATION", // 0 OP_COARSE_LOCATION
    "FINE_LOCATION", // 1 OP_FINE_LOCATION
    "GPS", // 2 OP_GPS
    "VIBRATE", // 3 OP_VIBRATE
    "READ_CONTACTS", // 4 OP_READ_CONTACTS
    "WRITE_CONTACTS", // 5 OP_WRITE_CONTACTS
    "READ_CALL_LOG", // 6 OP_READ_CALL_LOG
    "WRITE_CALL_LOG", // 7 OP_WRITE_CALL_LOG
    "READ_CALENDAR", // 8 OP_READ_CALENDAR
    "WRITE_CALENDAR", // 9 OP_WRITE_CALENDAR
    "WIFI_SCAN", // 10 OP_WIFI_SCAN
    "POST_NOTIFICATION", // 11 OP_POST_NOTIFICATION
    "NEIGHBORING_CELLS", // 12 OP_NEIGHBORING_CELLS
    "CALL_PHONE", // 13 OP_CALL_PHONE
    "READ_SMS", // 14 OP_READ_SMS
    "WRITE_SMS", // 15 OP_WRITE_SMS
    "RECEIVE_SMS", // 16 OP_RECEIVE_SMS
    "RECEIVE_EMERGENCY_BROADCAST", // 17 OP_RECEIVE_EMERGECY_SMS
    "RECEIVE_MMS", // 18 OP_RECEIVE_MMS
    "RECEIVE_WAP_PUSH", // 19 OP_RECEIVE_WAP_PUSH
    "SEND_SMS", // 20 OP_SEND_SMS
    "READ_ICC_SMS", // 21 OP_READ_ICC_SMS
    "WRITE_ICC_SMS", // 22 OP_WRITE_ICC_SMS
    "WRITE_SETTINGS", // 23 OP_WRITE_SETTINGS
    "SYSTEM_ALERT_WINDOW", // 24 OP_SYSTEM_ALERT_WINDOW
    "ACCESS_NOTIFICATIONS", // 25 OP_ACCESS_NOTIFICATIONS
    "CAMERA", // 26 OP_CAMERA
    "RECORD_AUDIO", // 27 OP_RECORD_AUDIO
    "PLAY_AUDIO", // 28 OP_PLAY_AUDIO
    "READ_CLIPBOARD", // 29 OP_READ_CLIPBOARD
    "WRITE_CLIPBOARD", // 30 OP_WRITE_CLIPBOARD
    "TAKE_MEDIA_BUTTONS", // 31 OP_TAKE_MEDIA_BUTTONS
    "TAKE_AUDIO_FOCUS", // 32 OP_TAKE_AUDIO_FOCUS
    "AUDIO_MASTER_VOLUME", // 33 OP_AUDIO_MASTER_VOLUME
    "AUDIO_VOICE_VOLUME", // 34 OP_AUDIO_VOICE_VOLUME
    "AUDIO_RING_VOLUME", // 35 OP_AUDIO_RING_VOLUME
    "AUDIO_MEDIA_VOLUME", // 36 OP_AUDIO_MEDIA_VOLUME
    "AUDIO_ALARM_VOLUME", // 37 OP_AUDIO_ALARM_VOLUME
    "AUDIO_NOTIFICATION_VOLUME", // 38 OP_AUDIO_NOTIFICATION_VOLUME
    "AUDIO_BLUETOOTH_VOLUME", // 39 OP_AUDIO_BLUETOOTH_VOLUME
    "WAKE_LOCK", // 40 OP_WAKE_LOCK
    "MONITOR_LOCATION", // 41 OP_MONITOR_LOCATION
    "MONITOR_HIGH_POWER_LOCATION", // 42 OP_MONITOR_HIGH_POWER_LOCATION
    "GET_USAGE_STATS", // 43 OP_GET_USAGE_STATS
    "MUTE_MICROPHONE", // 44 OP_MUTE_MICROPHONE
    "TOAST_WINDOW", // 45 OP_TOAST_WINDOW
    "PROJECT_MEDIA", // 46 OP_PROJECT_MEDIA
    "ACTIVATE_VPN", // 47 OP_ACTIVATE_VPN
    "WRITE_WALLPAPER", // 48 OP_WRITE_WALLPAPER
    "ASSIST_STRUCTURE", // 49 OP_ASSIST_STRUCTURE
    "ASSIST_SCREENSHOT", // 50 OP_ASSIST_SCREENSHOT
    "READ_PHONE_STATE", // 51 OP_READ_PHONE_STATE
    "ADD_VOICEMAIL", // 52 OP_ADD_VOICEMAIL
    "USE_SIP", // 53 OP_USE_SIP
    "PROCESS_OUTGOING_CALLS", // 54 OP_PROCESS_OUTGOING_CALLS
    "USE_FINGERPRINT", // 55 OP_USE_FINGERPRINT
    "BODY_SENSORS", // 56 OP_BODY_SENSORS
    "READ_CELL_BROADCASTS", // 57 OP_READ_CELL_BROADCASTS
    "MOCK_LOCATION", // 58 OP_MOCK_LOCATION
    "READ_EXTERNAL_STORAGE", // 59 OP_READ_EXTERNAL_STORAGE
    "WRITE_EXTERNAL_STORAGE", // 60 OP_WRITE_EXTERNAL_STORAGE
    "TURN_SCREEN_ON", // 61 OP_TURN_SCREEN_ON
    "GET_ACCOUNTS", // 62 OP_GET_ACCOUNTS
    "RUN_IN_BACKGROUND", // 63 OP_RUN_IN_BACKGROUND
    "AUDIO_ACCESSIBILITY_VOLUME", // 64 OP_AUDIO_ACCESSIBILITY_VOLUME
    "READ_PHONE_NUMBERS", // 65 OP_READ_PHONE_NUMBERS
    "REQUEST_INSTALL_PACKAGES", // 66 OP_REQUEST_INSTALL_PACKAGES
    "PICTURE_IN_PICTURE", // 67 OP_PICTURE_IN_PICTURE
    "INSTANT_APP_START_FOREGROUND", // 68 OP_INSTANT_APP_START_FOREGROUND
    "ANSWER_PHONE_CALLS", // 69 OP_ANSWER_PHONE_CALLS
    "RUN_ANY_IN_BACKGROUND", // 70 OP_RUN_ANY_IN_BACKGROUND
    "CHANGE_WIFI_STATE", // 71 OP_CHANGE_WIFI_STATE
    "REQUEST_DELETE_PACKAGES", // 72 OP_REQUEST_DELETE_PACKAGES
    "BIND_ACCESSIBILITY_SERVICE", // 73 OP_BIND_ACCESSIBILITY_SERVICE
    "ACCEPT_HANDOVER", // 74 OP_ACCEPT_HANDOVER
    "MANAGE_IPSEC_TUNNELS", // 75 OP_MANAGE_IPSEC_TUNNELS
    "START_FOREGROUND", // 76 OP_START_FOREGROUND
    "BLUETOOTH_SCAN", // 77 OP_BLUETOOTH_SCAN
    "USE_BIOMETRIC", // 78 OP_USE_BIOMETRIC
    "ACTIVITY_RECOGNITION", // 79 OP_ACTIVITY_RECOGNITION
    "SMS_FINANCIAL_TRANSACTIONS", // 80 OP_SMS_FINANCIAL_TRANSACTIONS
    "READ_MEDIA_AUDIO", // 81 OP_READ_MEDIA_AUDIO
    "WRITE_MEDIA_AUDIO", // 82 OP_WRITE_MEDIA_AUDIO
    "READ_MEDIA_VIDEO", // 83 OP_READ_MEDIA_VIDEO
    "WRITE_MEDIA_VIDEO", // 84 OP_WRITE_MEDIA_VIDEO
    "READ_MEDIA_IMAGES", // 85 OP_READ_MEDIA_IMAGES
    "WRITE_MEDIA_IMAGES", // 86 OP_WRITE_MEDIA_IMAGES
    "LEGACY_STORAGE", // 87 OP_LEGACY_STORAGE
    "ACCESS_ACCESSIBILITY", // 88 OP_ACCESS_ACCESSIBILITY
    "READ_DEVICE_IDENTIFIERS", // 89 OP_READ_DEVICE_IDENTIFIERS
    "ACCESS_MEDIA_LOCATION", // 90 OP_ACCESS_MEDIA_LOCATION
    "QUERY_ALL_PACKAGES", // 91 OP_QUERY_ALL_PACKAGES
    "MANAGE_EXTERNAL_STORAGE", // 92 OP_MANAGE_EXTERNAL_STORAGE
    "INTERACT_ACROSS_PROFILES", // 93 OP_INTERACT_ACROSS_PROFILES
    "ACTIVATE_PLATFORM_VPN", // 94 OP_ACTIVATE_PLATFORM_VPN
    "LOADER_USAGE_STATS", // 95 OP_LOADER_USAGE_STATS
    "", // 96 OP_NONE
    "AUTO_REVOKE_PERMISSIONS_IF_UNUSED", // 97 OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED
    "AUTO_REVOKE_MANAGED_BY_INSTALLER", // 98 OP_AUTO_REVOKE_MANAGED_BY_INSTALLER
    "NO_ISOLATED_STORAGE", // 99 OP_NO_ISOLATED_STORAGE
    "PHONE_CALL_MICROPHONE", // 100 OP_PHONE_CALL_MICROPHONE
    "PHONE_CALL_CAMERA", // 101 OP_PHONE_CALL_CAMERA
    "RECORD_AUDIO_HOTWORD", // 102 OP_RECORD_AUDIO_HOTWORD
    "MANAGE_ONGOING_CALLS", // 103 OP_MANAGE_ONGOING_CALLS
    "MANAGE_CREDENTIALS", // 104 OP_MANAGE_CREDENTIALS
    "USE_ICC_AUTH_WITH_DEVICE_IDENTIFIER", // 105 OP_USE_ICC_AUTH_WITH_DEVICE_IDENTIFIER
    "RECORD_AUDIO_OUTPUT", // 106 OP_RECORD_AUDIO_OUTPUT
    "SCHEDULE_EXACT_ALARM", // 107 OP_SCHEDULE_EXACT_ALARM
    "FINE_LOCATION_SOURCE", // 108 OP_FINE_LOCATION_SOURCE
    "COARSE_LOCATION_SOURCE", // 109 OP_COARSE_LOCATION_SOURCE
    "MANAGE_MEDIA", // 110 OP_MANAGE_MEDIA
    "BLUETOOTH_CONNECT", // 111 OP_BLUETOOTH_CONNECT
    "UWB_RANGING", // 112 OP_UWB_RANGING
    "ACTIVITY_RECOGNITION_SOURCE", // 113 OP_ACTIVITY_RECOGNITION_SOURCE
    "BLUETOOTH_ADVERTISE", // 114 OP_BLUETOOTH_ADVERTISE
    "RECORD_INCOMING_PHONE_AUDIO", // 115 OP_RECORD_INCOMING_PHONE_AUDIO
    "NEARBY_WIFI_DEVICES", // 116 OP_NEARBY_WIFI_DEVICES
    "ESTABLISH_VPN_SERVICE", // 117 OP_ESTABLISH_VPN_SERVICE
    "ESTABLISH_VPN_MANAGER", // 118 OP_ESTABLISH_VPN_MANAGER
    "ACCESS_RESTRICTED_SETTINGS", // 119 OP_ACCESS_RESTRICTED_SETTINGS
    "RECEIVE_SOUNDTRIGGER_AUDIO", // 120 OP_RECEIVE_AMBIENT_TRIGGER_AUDIO
    "RECEIVE_EXPLICIT_USER_INTERACTION_AUDIO", // 121 OP_RECEIVE_EXPLICIT_USER_INTERACTION_AUDIO
    "RUN_USER_INITIATED_JOBS", // 122 OP_RUN_USER_INITIATED_JOBS
    "READ_MEDIA_VISUAL_USER_SELECTED", // 123 OP_READ_MEDIA_VISUAL_USER_SELECTED
    "SYSTEM_EXEMPT_FROM_SUSPENSION", // 124 OP_SYSTEM_EXEMPT_FROM_SUSPENSION
    "SYSTEM_EXEMPT_FROM_DISMISSIBLE_NOTIFICATIONS", // 125 OP_SYSTEM_EXEMPT_FROM_DISMISSIBLE_NOTIFICATIONS
    "READ_WRITE_HEALTH_DATA", // 126 OP_READ_WRITE_HEALTH_DATA
    "FOREGROUND_SERVICE_SPECIAL_USE", // 127 OP_FOREGROUND_SERVICE_SPECIAL_USE
    "SYSTEM_EXEMPT_FROM_POWER_RESTRICTIONS", // 128 OP_SYSTEM_EXEMPT_FROM_POWER_RESTRICTIONS
    "SYSTEM_EXEMPT_FROM_HIBERNATION", // 129 OP_SYSTEM_EXEMPT_FROM_HIBERNATION
    "SYSTEM_EXEMPT_FROM_ACTIVITY_BG_START_RESTRICTION", // 130 OP_SYSTEM_EXEMPT_FROM_ACTIVITY_BG_START_RESTRICTION
    "CAPTURE_CONSENTLESS_BUGREPORT_ON_USERDEBUG_BUILD", // 131 OP_CAPTURE_CONSENTLESS_BUGREPORT_ON_USERDEBUG_BUILD
    "DEPRECATED_2", // 132 OP_DEPRECATED_2
    "USE_FULL_SCREEN_INTENT", // 133 OP_USE_FULL_SCREEN_INTENT
    "CAMERA_SANDBOXED", // 134 OP_CAMERA_SANDBOXED
    "RECORD_AUDIO_SANDBOXED", // 135 OP_RECORD_AUDIO_SANDBOXED
];
/// Original AppOpsManager.opToName. OP_NONE is special; other negative indices
/// retain the original array-bounds error, while high indices return Unknown(n).
/// Err carries the actual original array length for its typed caller exception.
pub fn op_to_debug_name(code:i32)->Result<std::borrow::Cow<'static,str>,usize>{
    if code == -1{return Ok(std::borrow::Cow::Borrowed("NONE"));}
    if code < OP_DEBUG_NAMES.len() as i32{
        OP_DEBUG_NAMES.get(code as usize).map(|name|std::borrow::Cow::Borrowed(*name))
            .ok_or(OP_DEBUG_NAMES.len())
    }else{Ok(std::borrow::Cow::Owned(format!("Unknown({code})")))}
}
