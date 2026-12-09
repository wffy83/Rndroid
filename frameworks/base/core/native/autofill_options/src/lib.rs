// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/AutofillOptions.java
// Copyright (C) 2018 The Android Open Source Project

//! android.content.AutofillOptions's original per-package value object.
//! This is a same-platform owner, not an AutofillManager service, APP ABI or option cache.

#[cfg(not(native_framework_libcore))]
extern crate self as native_autofill_options;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

use crate::native_intent::Utf16ComponentName;
use std::sync::{Arc, Mutex};

/// Complete original bind/Parcel value. Snapshotting is only for the actual wire copy;
/// ContextWrapper/Activity retain the object below rather than copying these fields.
pub struct AutofillOptionsValue {
    /// Original loggingLevel.
    pub logging_level: i32,
    /// Original compatModeEnabled.
    pub compat_mode_enabled: bool,
    /// Original augmentedAutofillEnabled.
    pub augmented_autofill_enabled: bool,
    /// Nullable original augmented-autofill activity allowlist at the wire copy.
    pub whitelisted_activities: Option<Vec<Utf16ComponentName>>,
    /// Original appDisabledExpiration elapsed-realtime deadline.
    pub app_disabled_expiration: i64,
    /// Nullable original component/deadline map at the wire copy.
    pub disabled_activities: Option<Vec<(Vec<u16>, i64)>>,
}

struct MutableFields {
    augmented_autofill_enabled: bool,
    whitelisted_activities: Option<Vec<Utf16ComponentName>>,
    app_disabled_expiration: i64,
    disabled_activities: Option<Vec<(Vec<u16>, i64)>>,
}

/// The same original options object; an Arc clone retains identity and mutable state.
pub struct AutofillOptions {
    /// Original loggingLevel.
    pub logging_level: i32,
    /// Original compatModeEnabled.
    pub compat_mode_enabled: bool,
    fields: Mutex<MutableFields>,
}

impl AutofillOptions {
    /// Original constructor initial values. A missing bind producer does not call this
    /// constructor to manufacture options; the original outer nullable value remains separate.
    pub fn new(logging_level: i32, compat_mode_enabled: bool) -> Arc<Self> {
        Arc::new(Self { logging_level, compat_mode_enabled, fields: Mutex::new(MutableFields {
            augmented_autofill_enabled: false, whitelisted_activities: None,
            app_disabled_expiration: 0, disabled_activities: None,
        }) })
    }

    /// Original receiver construction after one successful full wire decode. No field is
    /// selected from an Activity name, target SDK, runtime default, or provider absence.
    pub fn from_binding(value: AutofillOptionsValue) -> Arc<Self> {
        Arc::new(Self { logging_level: value.logging_level,
            compat_mode_enabled: value.compat_mode_enabled, fields: Mutex::new(MutableFields {
                augmented_autofill_enabled: value.augmented_autofill_enabled,
                whitelisted_activities: value.whitelisted_activities,
                app_disabled_expiration: value.app_disabled_expiration,
                disabled_activities: value.disabled_activities,
            }) })
    }

    /// Original Context/client/ComponentName allowlist check. Preserve both
    /// field read points around the real client getter; never hold this mutex
    /// across another owner or copy the mutable options into a new value.
    pub fn is_augmented_autofill_enabled<E>(&self,
        client: impl FnOnce() -> Result<Option<Utf16ComponentName>, E>) -> Result<bool, E> {
        if !self.fields.lock().unwrap_or_else(|error| error.into_inner()).augmented_autofill_enabled {
            return Ok(false);
        }
        let Some(component) = client()? else { return Ok(false); };
        Ok(self.fields.lock().unwrap_or_else(|error| error.into_inner()).whitelisted_activities.as_ref()
            .map_or(true, |allowed| allowed.contains(&component)))
    }

    /// Immutable transport copy made only at the original Binder/Parcel boundary.
    pub fn binding_value(&self) -> AutofillOptionsValue {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        AutofillOptionsValue { logging_level: self.logging_level,
            compat_mode_enabled: self.compat_mode_enabled,
            augmented_autofill_enabled: fields.augmented_autofill_enabled,
            whitelisted_activities: fields.whitelisted_activities.clone(),
            app_disabled_expiration: fields.app_disabled_expiration,
            disabled_activities: fields.disabled_activities.clone() }
    }
}
