// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/Protocol.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/Protocol.java.
//! Numeric protocol bases only; these names do not instantiate or admit services.
/// Original stateless holder, including its implicit public constructor.
pub struct Protocol;
impl Protocol {
    /// Original empty constructor; no reference fields or GC dependency.
    pub fn new() -> Self {
        Self
    }
    /// Original per-protocol message mask.
    pub const MAX_MESSAGE: i32 = 0x0000ffff;
    /// Original reserved base.
    pub const BASE_SYSTEM_RESERVED: i32 = 0x00010000;
    /// Original AsyncChannel base.
    pub const BASE_SYSTEM_ASYNC_CHANNEL: i32 = 0x00011000;
    /// Original Wi-Fi base.
    pub const BASE_WIFI: i32 = 0x00020000;
    /// Original watchdog base.
    pub const BASE_WIFI_WATCHDOG: i32 = 0x00021000;
    /// Original P2P manager base.
    pub const BASE_WIFI_P2P_MANAGER: i32 = 0x00022000;
    /// Original P2P service base.
    pub const BASE_WIFI_P2P_SERVICE: i32 = 0x00023000;
    /// Original monitor base.
    pub const BASE_WIFI_MONITOR: i32 = 0x00024000;
    /// Original manager base.
    pub const BASE_WIFI_MANAGER: i32 = 0x00025000;
    /// Original controller base.
    pub const BASE_WIFI_CONTROLLER: i32 = 0x00026000;
    /// Original scanner base.
    pub const BASE_WIFI_SCANNER: i32 = 0x00027000;
    /// Original scanner service base.
    pub const BASE_WIFI_SCANNER_SERVICE: i32 = 0x00027100;
    /// Original RTT manager base.
    pub const BASE_WIFI_RTT_MANAGER: i32 = 0x00027200;
    /// Original RTT service base.
    pub const BASE_WIFI_RTT_SERVICE: i32 = 0x00027300;
    /// Original Passpoint manager base.
    pub const BASE_WIFI_PASSPOINT_MANAGER: i32 = 0x00028000;
    /// Original Passpoint service base.
    pub const BASE_WIFI_PASSPOINT_SERVICE: i32 = 0x00028100;
    /// Original logging base.
    pub const BASE_WIFI_LOGGER: i32 = 0x00028300;
    /// Original data connection base.
    pub const BASE_DATA_CONNECTION: i32 = 0x00040000;
    /// Original data connection AsyncChannel base.
    pub const BASE_DATA_CONNECTION_AC: i32 = 0x00041000;
    /// Original data tracker base.
    pub const BASE_DATA_CONNECTION_TRACKER: i32 = 0x00042000;
    /// Original tethering base.
    pub const BASE_TETHERING: i32 = 0x00050000;
    /// Original NSD manager base.
    pub const BASE_NSD_MANAGER: i32 = 0x00060000;
    /// Original network tracker base.
    pub const BASE_NETWORK_STATE_TRACKER: i32 = 0x00070000;
    /// Original network factory base.
    pub const BASE_NETWORK_FACTORY: i32 = 0x00083000;
    /// Original Ethernet base.
    pub const BASE_ETHERNET: i32 = 0x00084000;
    /// Original lowpan base.
    pub const BASE_LOWPAN: i32 = 0x00085000;
}
