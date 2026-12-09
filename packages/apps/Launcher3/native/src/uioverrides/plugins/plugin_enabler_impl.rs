// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher-specific PluginEnablerImpl device SharedPreferences field.
use native_utf16::ascii_utf16;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
pub struct PluginEnablerImpl { _prefs: NativeSharedPreferences }
impl PluginEnablerImpl {
    pub fn new(context: &InwardApplicationContext) -> Result<Self, CallbackFailure> {
        let application = context.rooted()?;
        // LauncherPrefs.getDevicePrefs uses the SAME Application Context cache;
        // this is not the device-protected boot-aware preference file.
        const DEVICE_PREFS: [u16; 34] = ascii_utf16(b"com.android.launcher3.device.prefs");
        let prefs = Context::from(&application).shared_preferences(&DEVICE_PREFS, 0)
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Self { _prefs: prefs })
    }
}
