// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DropBox's two live phase-500 Resources.getSystem reads; no snapshot or private AssetManager.
use native_framework::native_system_resources::published_assets;

mod ids {
    include!(concat!(env!("OUT_DIR"), "/dropbox_resource_ids.rs"));
}

pub(super) fn low_priority_broadcast_rate_limit_period() -> Result<i32, String> {
    published_assets()
        .integer(ids::CONFIG_DROPBOXLOWPRIORITYBROADCASTRATELIMITPERIOD)
        .map_err(|error| error.to_string())
}

pub(super) fn low_priority_tags() -> Result<Vec<Option<String>>, String> {
    published_assets()
        .string_array(ids::CONFIG_DROPBOXLOWPRIORITYTAGS)
        .map_err(|error| error.to_string())
}
