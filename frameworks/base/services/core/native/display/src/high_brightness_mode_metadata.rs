// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The DMS-owned physical-device metadata map. Logical displays sharing a unique id share
//! the same record; removing/changing a logical display does not discard this history.
#![allow(missing_docs)]
use crate::display_service::{SyncRoot, logical_display::LogicalDisplay};
use std::{collections::{BTreeMap, VecDeque}, sync::{Arc, Mutex}};
#[derive(Clone, Copy)]
pub struct HbmEvent { pub start_time_millis: i64, pub end_time_millis: i64 }
pub struct HighBrightnessModeMetadata {
    pub events: VecDeque<HbmEvent>,
    pub running_start_time_millis: i64,
}
impl Default for HighBrightnessModeMetadata {
    fn default() -> Self { Self { events: VecDeque::new(), running_start_time_millis: -1 } }
}
pub struct HighBrightnessModeMetadataMapper {
    sync_root: Arc<SyncRoot>,
    values: Mutex<BTreeMap<String, Arc<Mutex<HighBrightnessModeMetadata>>>>,
}
impl HighBrightnessModeMetadataMapper {
    pub fn new(sync_root: Arc<SyncRoot>) -> Self { Self { sync_root, values: Mutex::new(BTreeMap::new()) } }
    pub fn get(&self, display: &LogicalDisplay) -> Option<Arc<Mutex<HighBrightnessModeMetadata>>> {
        let _root = self.sync_root.enter();
        let Some(device) = display.primary_device() else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "HighBrightnessModeMetadataMapper",
                &format!("Display Device is null in DisplayPowerController for display: {}", display.id()), None);
            return None;
        };
        // Despite the Java comment, the implementation does not filter internal displays.
        let mut values = self.values.lock().unwrap_or_else(|e| e.into_inner());
        Some(values.entry(device.unique_id().to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(HighBrightnessModeMetadata::default()))).clone())
    }
}
