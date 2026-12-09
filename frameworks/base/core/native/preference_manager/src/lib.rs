// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/preference/PreferenceManager.java
// Copyright (C) 2007 The Android Open Source Project

//! PreferenceManager's original default-file selection. ContextImpl retains the cache,
//! SharedPreferencesImpl state and file authority; this owner adds neither state nor a cache.
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;

/// The actual Context operations evaluated by the original static methods.
pub trait PreferenceContext {
    /// Original getPackageName on this same Context.
    fn package_name(&self) -> Result<String, CallbackFailure>;
    /// Original getSharedPreferences on the same object, with its original cache and mode.
    fn shared_preferences(&self, name: &str, mode: u32)
        -> Result<NativeSharedPreferences, CallbackFailure>;
}

/// Original public default file name, after the actual Context's package-name getter.
pub fn get_default_shared_preferences_name(context: &impl PreferenceContext)
    -> Result<String, CallbackFailure> {
    Ok(context.package_name()? + "_preferences")
}

/// Original PreferenceManager.getDefaultSharedPreferences: name first, then MODE_PRIVATE,
/// then the same Context's shared instance. No APP-owned map or path is introduced.
pub fn get_default_shared_preferences(context: &impl PreferenceContext)
    -> Result<NativeSharedPreferences, CallbackFailure> {
    let name = get_default_shared_preferences_name(context)?;
    context.shared_preferences(&name, 0)
}
