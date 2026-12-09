// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/layout/Layout.java
// Copyright (C) 2021 The Android Open Source Project

//! Original Layout and immutable physical-display entries. Mapper owns ID allocation;
//! configuration selection/XML loading and device-state transitions are not implemented here.
#![allow(missing_docs, clippy::too_many_arguments)]
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
pub struct Display {
    pub address: i64,
    pub id: i32,
    pub enabled: bool,
    pub group_name: Vec<u16>,
    pub position: i32,
    pub lead: i32,
    pub thermal_brightness_id: Option<Vec<u16>>,
    pub refresh_rate_zone_id: Option<Vec<u16>>,
    pub thermal_refresh_rate_id: Option<Vec<u16>>,
}
#[derive(Default, PartialEq, Eq)]
pub struct Layout { displays: Vec<Arc<Display>> }
impl Layout {
    pub fn new() -> Self { Self::default() }
    pub fn by_id(&self, id: i32) -> Option<Arc<Display>> {
        self.displays.iter().find(|display| display.id == id).cloned()
    }
    pub fn by_address(&self, address: i64) -> Option<Arc<Display>> {
        self.displays.iter().find(|display| display.address == address).cloned()
    }
    pub fn size(&self) -> usize { self.displays.len() }
    pub fn at(&self, index: usize) -> Arc<Display> { self.displays[index].clone() }
    pub fn remove(&mut self, id: i32) {
        if let Some(index) = self.displays.iter().position(|display| display.id == id) {
            self.displays.remove(index);
        }
    }
    pub fn create_default(&mut self, address: i64, producer: impl FnMut(bool) -> i32) -> binder::Result<()> {
        self.create_display(address, true, true, Some(Vec::new()), producer, -1, -1, None, None, None)
    }
    pub fn create_display(&mut self, address: i64, is_default: bool, enabled: bool,
        group_name: Option<Vec<u16>>, mut producer: impl FnMut(bool) -> i32, position: i32, lead: i32,
        thermal_brightness_id: Option<Vec<u16>>, refresh_rate_zone_id: Option<Vec<u16>>,
        thermal_refresh_rate_id: Option<Vec<u16>>) -> binder::Result<()> {
        if self.by_address(address).is_some() {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "Layout", &format!(
                "Attempting to add second definition for display-device: {}",
                native_framework::native_display_client::physical_address_to_string(address)));
            return Ok(());
        }
        if is_default && self.by_id(0).is_some() {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "Layout", &format!(
                "Ignoring attempt to add a second default display: {}",
                native_framework::native_display_client::physical_address_to_string(address)));
            return Ok(());
        }
        let group_name = group_name.unwrap_or_default();
        if is_default && !group_name.is_empty() {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Default display should own DEFAULT_DISPLAY_GROUP")));
        }
        // No ID is consumed by either duplicate branch or by the invalid default-group branch.
        let id = producer(is_default);
        self.displays.push(Arc::new(Display { address, id, enabled, group_name, position,
            lead: if is_default { -1 } else { lead }, thermal_brightness_id,
            refresh_rate_zone_id, thermal_refresh_rate_id }));
        Ok(())
    }
}
impl std::fmt::Display for Layout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}]", self.displays.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))
    }
}
impl std::fmt::Display for Display {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = |v: &Option<Vec<u16>>| v.as_ref().map_or_else(|| "null".to_owned(), |v| String::from_utf16_lossy(v));
        write!(f, "{{dispId: {}({}), displayGroupName: {}, addr: {}", self.id,
            if self.enabled { "ON" } else { "OFF" }, String::from_utf16_lossy(&self.group_name),
            native_framework::native_display_client::physical_address_to_string(self.address))?;
        if self.position != -1 { write!(f, ", position: {}", self.position)?; }
        write!(f, ", mThermalBrightnessThrottlingMapId: {}, mRefreshRateZoneId: {}, mLeadDisplayId: {}, mThermalRefreshRateThrottlingMapId: {}}}",
            text(&self.thermal_brightness_id), text(&self.refresh_rate_zone_id), self.lead, text(&self.thermal_refresh_rate_id))
    }
}
