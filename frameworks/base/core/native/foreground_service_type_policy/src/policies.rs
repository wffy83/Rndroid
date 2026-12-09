// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 policy entries; FILE_MANAGEMENT intentionally absent from the default policy.
use Permission::*;
pub enum Permission {
    Regular(&'static str),
    AppOp(i32, &'static str),
    Role(&'static str),
    UsbDevice,
    UsbAccessory,
}
impl Permission {
    fn name(&self) -> &'static str {
        match self {
            Regular(s) | Role(s) | AppOp(_, s) => s,
            UsbDevice => "USB Device",
            UsbAccessory => "USB Accessory",
        }
    }
}
pub struct Specification {
    pub kind: i32,
    pub deprecated: i64,
    pub disabled: i64,
    pub all: &'static [Permission],
    pub any: Option<&'static [Permission]>,
    pub flag: Option<&'static str>,
    pub foreground_only: bool,
}
impl Specification {
    pub fn permission_string(&self) -> String {
        let mut output = String::new();
        if !self.all.is_empty() {
            output.push_str(&format!(
                "all of the permissions allOf=true [{}] ",
                self.all
                    .iter()
                    .map(Permission::name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(any) = self.any {
            output.push_str(&format!(
                "any of the permissions allOf=false [{}] ",
                any.iter()
                    .map(Permission::name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        output
    }
}
macro_rules! r {
    ($s:literal) => {
        Regular(concat!("android.permission.", $s))
    };
}
macro_rules! rule {
    ($kind:expr,$suffix:literal,$perm:literal,$any:expr,$fg:expr) => {
        Specification {
            kind: $kind,
            deprecated: 0,
            disabled: 0,
            all: &[r!($perm)],
            any: $any,
            foreground_only: $fg,
            flag: Some(concat!("fgs_type_perm_enforcement_flag_", $suffix)),
        }
    };
}
pub fn specifications() -> Vec<Specification> {
    let mut values = vec![
        Specification {
            kind: -1,
            deprecated: 255042465,
            disabled: 255038118,
            all: &[],
            any: None,
            flag: None,
            foreground_only: false,
        },
        Specification {
            kind: 0,
            deprecated: 255042465,
            disabled: 255038118,
            all: &[],
            any: None,
            flag: None,
            foreground_only: false,
        },
        rule!(1, "data_sync", "FOREGROUND_SERVICE_DATA_SYNC", None, false),
        rule!(
            2,
            "media_playback",
            "FOREGROUND_SERVICE_MEDIA_PLAYBACK",
            None,
            false
        ),
        rule!(
            4,
            "phone_call",
            "FOREGROUND_SERVICE_PHONE_CALL",
            Some(&[r!("MANAGE_OWN_CALLS"), Role("android.app.role.DIALER")]),
            false
        ),
        rule!(
            8,
            "location",
            "FOREGROUND_SERVICE_LOCATION",
            Some(&[r!("ACCESS_COARSE_LOCATION"), r!("ACCESS_FINE_LOCATION")]),
            true
        ),
        rule!(
            16,
            "connected_device",
            "FOREGROUND_SERVICE_CONNECTED_DEVICE",
            Some(&[
                r!("BLUETOOTH_ADVERTISE"),
                r!("BLUETOOTH_CONNECT"),
                r!("BLUETOOTH_SCAN"),
                r!("CHANGE_NETWORK_STATE"),
                r!("CHANGE_WIFI_STATE"),
                r!("CHANGE_WIFI_MULTICAST_STATE"),
                r!("NFC"),
                r!("TRANSMIT_IR"),
                r!("UWB_RANGING"),
                UsbDevice,
                UsbAccessory
            ]),
            false
        ),
        rule!(
            32,
            "media_projection",
            "FOREGROUND_SERVICE_MEDIA_PROJECTION",
            Some(&[
                r!("CAPTURE_VIDEO_OUTPUT"),
                AppOp(46, "android:project_media")
            ]),
            false
        ),
        rule!(
            64,
            "camera",
            "FOREGROUND_SERVICE_CAMERA",
            Some(&[r!("CAMERA"), r!("SYSTEM_CAMERA")]),
            true
        ),
        rule!(
            128,
            "microphone",
            "FOREGROUND_SERVICE_MICROPHONE",
            Some(&[
                r!("CAPTURE_AUDIO_HOTWORD"),
                r!("CAPTURE_AUDIO_OUTPUT"),
                r!("CAPTURE_MEDIA_OUTPUT"),
                r!("CAPTURE_TUNER_AUDIO_INPUT"),
                r!("CAPTURE_VOICE_COMMUNICATION_OUTPUT"),
                r!("RECORD_AUDIO")
            ]),
            true
        ),
        rule!(
            256,
            "health",
            "FOREGROUND_SERVICE_HEALTH",
            Some(&[
                r!("ACTIVITY_RECOGNITION"),
                r!("BODY_SENSORS"),
                r!("HIGH_SAMPLING_RATE_SENSORS")
            ]),
            false
        ),
        rule!(
            512,
            "remote_messaging",
            "FOREGROUND_SERVICE_REMOTE_MESSAGING",
            None,
            false
        ),
        rule!(
            1024,
            "system_exempted",
            "FOREGROUND_SERVICE_SYSTEM_EXEMPTED",
            Some(&[
                r!("SCHEDULE_EXACT_ALARM"),
                r!("USE_EXACT_ALARM"),
                AppOp(47, "android:activate_vpn")
            ]),
            false
        ),
        Specification {
            kind: 2048,
            deprecated: 0,
            disabled: 0,
            all: &[],
            any: None,
            flag: None,
            foreground_only: false,
        },
        rule!(
            1 << 30,
            "special_use",
            "FOREGROUND_SERVICE_SPECIAL_USE",
            None,
            false
        ),
    ];
    values[2].deprecated = 255039210;
    values[2].disabled = 255659651;
    values
}
