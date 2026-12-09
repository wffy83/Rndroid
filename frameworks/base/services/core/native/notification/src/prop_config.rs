// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/PropConfig.java
// Copyright (C) 2014 The Android Open Source Project

//! Notification's original PropConfig, using existing property and Context Resources owners.
pub fn string_array(context: &native_framework::native_context_impl::NativeApplicationContext,
    property: &str, resource: u32) -> Result<Vec<Option<String>>, String> {
    let value = rustutils::system_properties::read(property).map_err(|error| error.to_string())?;
    // SystemProperties.get(key, default) also substitutes the default for an empty value.
    match value.as_deref().filter(|value| !value.is_empty() && *value != "UNSET") {
        Some(value) => {
            // String.split(",", 0): discard trailing empty fields, do not trim or discard
            // leading/interior empty fields. A separator-only value yields an empty array.
            let mut values: Vec<_> = value.split(',').map(|s| Some(s.to_owned())).collect();
            while values.last().map_or(false, |value| value.as_deref() == Some("")) { values.pop(); }
            Ok(values)
        }
        None => context.system_context_string_array(resource),
    }
}
