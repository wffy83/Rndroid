// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C-ABI client of the shared FeatureFlagUtils owner, not another policy/default cache.

#[cfg(not(native_framework_libcore))]
extern crate self as native_feature_flag_utils_client;

use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_feature_flag_lockscreen_transfer(setting: *const u8, length: usize, present: bool,
        error: *mut *mut c_void) -> bool;
    fn native_feature_flag_error_message(error: *const c_void, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_feature_flag_error_release(error: *mut c_void);
    fn native_feature_flag_new_keyboard_ui(setting: *const u8, length: usize, present: bool,
        error: *mut *mut c_void) -> bool;
    fn native_feature_flag_new_keyboard_modifier_key(setting: *const u8, length: usize,
        present: bool, error: *mut *mut c_void) -> bool;
    fn native_feature_flag_settings_enable_spa_metrics(setting: *const u8, length: usize,
        present: bool, error: *mut *mut c_void) -> bool;
    fn native_feature_flag_settings_support_large_screen(setting: *const u8, length: usize,
        present: bool, error: *mut *mut c_void) -> bool;
    fn native_feature_flag_settings_search_always_expand(setting: *const u8, length: usize,
        present: bool, error: *mut *mut c_void) -> bool;
}
/// Original SystemProperties failure, retained at its allocating owner rather than treated as
/// an absent override. The existing shared SystemProperties boundary still lacks full Throwable.
#[derive(Debug)]
pub struct PropertyError(NonNull<c_void>);
// The owner stores an immutable SystemProperties Error/String; readout retains this handle.
unsafe impl Send for PropertyError {}
unsafe impl Sync for PropertyError {}
impl std::fmt::Display for PropertyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn emit(context: *mut c_void, text: *const u8, length: usize) {
            (*context.cast::<String>()).push_str(std::str::from_utf8(
                std::slice::from_raw_parts(text, length)).expect("original property error UTF-8"));
        }
        let mut message = String::new();
        unsafe { native_feature_flag_error_message(self.0.as_ptr(),
            (&mut message as *mut String).cast(), emit); }
        f.write_str(&message)
    }
}
impl std::error::Error for PropertyError {}
impl Drop for PropertyError {
    fn drop(&mut self) { unsafe { native_feature_flag_error_release(self.0.as_ptr()); } }
}
/// Continue original isEnabled after the real Context's Settings.Global.getString. Null or
/// empty values proceed to the property lookup; a Settings error must propagate before this call.
pub fn lockscreen_transfer_enabled(setting: Option<&str>) -> Result<bool, PropertyError> {
    let mut error = std::ptr::null_mut();
    let text = setting.unwrap_or_default();
    let value = unsafe { native_feature_flag_lockscreen_transfer(text.as_ptr(), text.len(),
        setting.is_some(), &mut error) };
    match NonNull::new(error) { Some(error) => Err(PropertyError(error)), None => Ok(value) }
}

fn keyboard_flag_enabled(setting: Option<&str>, call: unsafe extern "C" fn(*const u8, usize,
    bool, *mut *mut c_void) -> bool) -> Result<bool, PropertyError> {
    let mut error = std::ptr::null_mut();
    let text = setting.unwrap_or_default();
    let value = unsafe { call(text.as_ptr(), text.len(), setting.is_some(), &mut error) };
    match NonNull::new(error) { Some(error) => Err(PropertyError(error)), None => Ok(value) }
}

/// `FeatureFlagUtils.SETTINGS_NEW_KEYBOARD_UI`, after the real Context Global read.
pub fn new_keyboard_ui_enabled(setting: Option<&str>) -> Result<bool, PropertyError> {
    keyboard_flag_enabled(setting, native_feature_flag_new_keyboard_ui)
}

/// `FeatureFlagUtils.SETTINGS_NEW_KEYBOARD_MODIFIER_KEY`, after the real Context Global read.
pub fn new_keyboard_modifier_key_enabled(setting: Option<&str>) -> Result<bool, PropertyError> {
    keyboard_flag_enabled(setting, native_feature_flag_new_keyboard_modifier_key)
}

/// SettingsApplication's Spa logger flag, after this Context's Global Settings read.
pub fn settings_enable_spa_metrics(setting: Option<&str>) -> Result<bool, PropertyError> {
    keyboard_flag_enabled(setting, native_feature_flag_settings_enable_spa_metrics)
}

/// SettingsApplication's large-screen flag, after this Context's Global Settings read.
pub fn settings_support_large_screen(setting: Option<&str>) -> Result<bool, PropertyError> {
    keyboard_flag_enabled(setting, native_feature_flag_settings_support_large_screen)
}

/// Original search flag decision after this actual Context's Settings.Global read.
pub fn settings_search_always_expand(setting: Option<&str>) -> Result<bool, PropertyError> {
    keyboard_flag_enabled(setting, native_feature_flag_settings_search_always_expand)
}
