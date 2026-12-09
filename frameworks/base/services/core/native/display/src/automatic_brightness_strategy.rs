// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/brightness/strategy/AutomaticBrightnessStrategy.java
// Copyright (C) 2023 The Android Open Source Project

//! Original brightness.strategy.AutomaticBrightnessStrategy settings/adjustment state.
//! AutomaticBrightnessController configuration is still pending, not replaced by this state.
#![allow(missing_docs)]
use crate::display_service::display_device_config::Result;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeDisplaySettingsClient;
use std::sync::{Arc, Mutex, MutexGuard};

pub struct AutomaticBrightnessStrategy {
    _context: NativeApplicationContext,
    display_id: i32,
    settings: NativeDisplaySettingsClient,
    state: Mutex<State>,
}
#[allow(dead_code)]
struct State {
    adjustment: f32, pending: f32, temporary: f32,
    applied_temporary: bool, adjustment_changed: bool, adjustment_reason_flags: i32,
    reset_short_term_model: bool, applied_auto: bool, use_auto: bool,
    enabled: bool, short_term_model_active: bool,
}
fn clamp(value: f32) -> f32 { value.clamp(-1.0, 1.0) }
impl AutomaticBrightnessStrategy {
    pub fn new(context: NativeApplicationContext, display_id: i32, settings: NativeDisplaySettingsClient) -> Result<Arc<Self>> {
        let value = settings.auto_brightness_adjustment()?;
        Ok(Arc::new(Self { _context: context, display_id, settings, state: Mutex::new(State {
            adjustment: if value.is_nan() { 0.0 } else { clamp(value) }, pending: f32::NAN,
            temporary: f32::NAN, applied_temporary: false, adjustment_changed: false,
            adjustment_reason_flags: 0, reset_short_term_model: false, applied_auto: false,
            use_auto: false, enabled: false, short_term_model_active: false,
        }) }))
    }
    fn state(&self) -> MutexGuard<'_, State> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn process_pending(&self) -> bool {
        let mut s = self.state();
        s.adjustment_changed = false;
        if s.pending.is_nan() { return false; }
        if s.adjustment == s.pending { s.pending = f32::NAN; return false; }
        s.adjustment = s.pending; s.pending = f32::NAN; s.temporary = f32::NAN;
        s.adjustment_changed = true;
        true
    }
    pub fn update_pending(&self, user_switch: bool) -> Result<()> {
        let adjustment = self.settings.auto_brightness_adjustment()?;
        self.state().pending = if adjustment.is_nan() { f32::NAN } else { clamp(adjustment) };
        if user_switch { self.process_pending(); }
        Ok(())
    }
    pub fn set_temporary(&self, adjustment: f32) { self.state().temporary = adjustment; }
    pub fn apply_temporary(&self) -> f32 {
        let mut s = self.state();
        s.applied_temporary = !s.temporary.is_nan();
        if s.applied_temporary { s.temporary } else { s.adjustment }
    }
    pub fn put_adjustment(&self, adjustment: f32) -> Result<()> {
        if self.display_id == 0 {
            self.state().adjustment = adjustment;
            self.settings.put_auto_brightness_adjustment(adjustment)?; // original ignores bool
        }
        Ok(())
    }
    pub fn set_use_auto(&self, enabled: bool) { self.state().use_auto = enabled; }
    pub fn should_use_auto(&self) -> bool { self.state().use_auto }
}
