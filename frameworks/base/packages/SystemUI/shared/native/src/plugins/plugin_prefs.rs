// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/plugins/PluginPrefs.java
// Copyright (C) 2016 The Android Open Source Project

//! Original SystemUI shared PluginPrefs owns its independent ArraySet, not the stored Set.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::InwardApplicationContext;
use native_array_set_sdk::StringArraySet;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_shared_preferences_client::NativeSharedPreferences;
/// Original plugin preference owner, with its own copied action ArraySet.
pub struct PluginPrefs { monitor: Monitor, actions: StringArraySet, prefs: NativeSharedPreferences }
impl PluginPrefs {
    /// Reads the original preference file and copies its stored set into this owner.
    pub fn new(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        let prefs = Context::from_borrowed(application.as_abi())
            .shared_preferences(&"plugin_prefs".to_utf16_vec(), 0)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let stored = prefs.get_string_set("actions")?;
        let actions = StringArraySet::from_collection(stored.as_ref())?;
        Ok(Self { monitor: Monitor::new(), actions, prefs })
    }
    /// Adds this action under the original monitor and applies only a changed set.
    pub fn add_action(&self, action: &[u16]) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.actions.add(Some(action))? {
            self.prefs.edit()?.put_string_set("actions", Some(self.actions.as_collection()))?.apply()?;
        }
        Ok(())
    }
}
