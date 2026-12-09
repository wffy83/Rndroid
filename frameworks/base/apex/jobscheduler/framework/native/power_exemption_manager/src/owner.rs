// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/framework/java/android/os/PowerExemptionManager.java
// Copyright (C) 2021 The Android Open Source Project

//! Original PowerExemptionManager instance; Context performs the nested manager lookups.
use crate::native_context_impl::ManagerOuterContext;
use crate::native_device_idle_manager::DeviceIdleControllerWire;
use binder::SpIBinder;
use std::sync::Arc;

/// Original metadata value; delaying app freezing is not a power/FGS exemption.
pub const TEMPORARY_ALLOW_LIST_TYPE_APP_FREEZING_DELAYED: i32 = 1 << 2;

/// Original PowerExemptionManager.reasonCodeToString value projection used by policy logs.
/// Unknown values retain the original parenthesized decimal form; this adds no APP ABI.
pub fn reason_code_to_string(reason: i32) -> String {
    match reason {
        -1 => "DENIED".to_owned(),
        0 => "UNKNOWN".to_owned(),
        1 => "OTHER".to_owned(),
        10 => "PROC_STATE_PERSISTENT".to_owned(),
        11 => "PROC_STATE_PERSISTENT_UI".to_owned(),
        12 => "PROC_STATE_TOP".to_owned(),
        13 => "PROC_STATE_BTOP".to_owned(),
        14 => "PROC_STATE_FGS".to_owned(),
        15 => "PROC_STATE_BFGS".to_owned(),
        50 => "UID_VISIBLE".to_owned(),
        51 => "SYSTEM_UID".to_owned(),
        52 => "ACTIVITY_STARTER".to_owned(),
        53 => "START_ACTIVITY_FLAG".to_owned(),
        54 => "FGS_BINDING".to_owned(),
        55 => "DEVICE_OWNER".to_owned(),
        56 => "PROFILE_OWNER".to_owned(),
        57 => "COMPANION_DEVICE_MANAGER".to_owned(),
        58 => "BACKGROUND_ACTIVITY_PERMISSION".to_owned(),
        59 => "BACKGROUND_FGS_PERMISSION".to_owned(),
        60 => "INSTR_BACKGROUND_ACTIVITY_PERMISSION".to_owned(),
        61 => "INSTR_BACKGROUND_FGS_PERMISSION".to_owned(),
        62 => "SYSTEM_ALERT_WINDOW_PERMISSION".to_owned(),
        63 => "DEVICE_DEMO_MODE".to_owned(),
        65 => "ALLOWLISTED_PACKAGE".to_owned(),
        66 => "APPOP".to_owned(),
        67 => "ACTIVITY_VISIBILITY_GRACE_PERIOD".to_owned(),
        68 => "OP_ACTIVATE_VPN".to_owned(),
        69 => "OP_ACTIVATE_PLATFORM_VPN".to_owned(),
        71 => "CURRENT_INPUT_METHOD".to_owned(),
        70 => "TEMP_ALLOWED_WHILE_IN_USE".to_owned(),
        100 => "GEOFENCING".to_owned(),
        101 => "PUSH_MESSAGING".to_owned(),
        102 => "PUSH_MESSAGING_OVER_QUOTA".to_owned(),
        103 => "ACTIVITY_RECOGNITION".to_owned(),
        104 => "REASON_ACCOUNT_TRANSFER".to_owned(),
        105 => "PUSH_MESSAGING_DEFERRABLE".to_owned(),
        200 => "BOOT_COMPLETED".to_owned(),
        201 => "PRE_BOOT_COMPLETED".to_owned(),
        202 => "LOCKED_BOOT_COMPLETED".to_owned(),
        203 => "BLUETOOTH_BROADCAST".to_owned(),
        204 => "TIMEZONE_CHANGED".to_owned(),
        205 => "TIME_CHANGED".to_owned(),
        206 => "LOCALE_CHANGED".to_owned(),
        207 => "REASON_SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED".to_owned(),
        208 => "REASON_REFRESH_SAFETY_SOURCES".to_owned(),
        300 => "SYSTEM_ALLOW_LISTED".to_owned(),
        301 => "ALARM_MANAGER_ALARM_CLOCK".to_owned(),
        302 => "ALARM_MANAGER_WHILE_IDLE".to_owned(),
        303 => "SERVICE_LAUNCH".to_owned(),
        304 => "KEY_CHAIN".to_owned(),
        305 => "PACKAGE_VERIFIER".to_owned(),
        306 => "SYNC_MANAGER".to_owned(),
        307 => "DOMAIN_VERIFICATION_V1".to_owned(),
        308 => "DOMAIN_VERIFICATION_V2".to_owned(),
        309 => "VPN".to_owned(),
        310 => "NOTIFICATION_SERVICE".to_owned(),
        311 => "PACKAGE_REPLACED".to_owned(),
        312 => "LOCATION_PROVIDER".to_owned(),
        313 => "MEDIA_BUTTON".to_owned(),
        314 => "EVENT_SMS".to_owned(),
        315 => "EVENT_MMS".to_owned(),
        316 => "SHELL".to_owned(),
        317 => "MEDIA_SESSION_CALLBACK".to_owned(),
        318 => "ROLE_DIALER".to_owned(),
        319 => "ROLE_EMERGENCY".to_owned(),
        320 => "SYSTEM_MODULE".to_owned(),
        321 => "CARRIER_PRIVILEGED_APP".to_owned(),
        322 => "DPO_PROTECTED_APP".to_owned(),
        323 => "DISALLOW_APPS_CONTROL".to_owned(),
        324 => "ACTIVE_DEVICE_ADMIN".to_owned(),
        1000 => "REASON_OPT_OUT_REQUESTED".to_owned(),
        325 => "REASON_MEDIA_NOTIFICATION_TRANSFER".to_owned(),
        326 => "REASON_PACKAGE_INSTALLER".to_owned(),
        value => format!("(unknown:{value})"),
    }
}

pub(crate) struct PowerExemptionManager {
    _context: Arc<ManagerOuterContext>,
    service: DeviceIdleControllerWire,
}

impl PowerExemptionManager {
    pub(crate) fn new(context: Arc<ManagerOuterContext>, service: SpIBinder) -> Arc<Self> {
        Arc::new(Self {
            _context: context,
            service: DeviceIdleControllerWire::new(service),
        })
    }

    /// Original getAllowListedAppIds and RemoteException.rethrowFromSystemServer boundary.
    pub(crate) fn app_ids(&self, including_idle: bool) -> binder::Result<Vec<i32>> {
        self.service.app_id_whitelist(including_idle).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else {
                error
            }
        })
    }
}
