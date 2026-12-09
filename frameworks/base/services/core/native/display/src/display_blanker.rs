// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/DisplayBlanker.java
// Copyright (C) 2012 The Android Open Source Project

//! A handle to the one DMS DisplayBlanker; synchronization and display bookkeeping stay in DMS.
use crate::display_service::{display_device_config::Result, service::DisplayManagerService};
use std::sync::Arc;
#[derive(Clone)]
/// Reference to DMS's single synchronized DisplayBlanker, shared by all controllers.
pub struct DisplayBlanker { pub(in crate::display_service) owner: Arc<DisplayManagerService> }
impl DisplayBlanker {
    /// Apply the requested state/brightness with the original OFF/non-OFF callback order.
    pub fn request_display_state(&self, id: i32, state: i32, brightness: f32, sdr: f32) -> Result<()> {
        self.owner.blank_display(id, state, brightness, sdr)
    }
}
