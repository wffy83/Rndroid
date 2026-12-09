// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/ContentCaptureOptions.java
// Copyright (C) 2018 The Android Open Source Project

//! android.content.ContentCaptureOptions's original per-package value object.
//! No ContentCaptureManager, service lookup, global options owner or APP ABI is introduced.

#[cfg(not(native_framework_libcore))]
extern crate self as native_content_capture_options;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

use crate::native_intent::Utf16ComponentName;
use std::sync::Arc;

/// Complete original bind/Parcel value; lite is a real source field, not an inference from
/// zero limits. Nullable whitelist means the original whole-package allowance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentCaptureOptionsValue {
    /// Original lite field; not inferred from buffer limits.
    pub lite: bool,
    /// Original loggingLevel.
    pub logging_level: i32,
    /// Original maxBufferSize.
    pub max_buffer_size: i32,
    /// Original idleFlushingFrequencyMs.
    pub idle_flushing_frequency_ms: i32,
    /// Original textChangeFlushingFrequencyMs.
    pub text_change_flushing_frequency_ms: i32,
    /// Original logHistorySize.
    pub log_history_size: i32,
    /// Original disableFlushForViewTreeAppearing.
    pub disable_flush_for_view_tree_appearing: bool,
    /// Nullable original activity allowlist copied only for transport.
    pub whitelisted_components: Option<Vec<Utf16ComponentName>>,
}

/// Same options object shared by the original Context-derived references. Its final
/// whitelist reference still owns the original mutable ArraySet contents.
pub struct ContentCaptureOptions {
    /// Original lite field; not inferred from buffer limits.
    pub lite: bool,
    /// Original loggingLevel.
    pub logging_level: i32,
    /// Original maxBufferSize.
    pub max_buffer_size: i32,
    /// Original idleFlushingFrequencyMs.
    pub idle_flushing_frequency_ms: i32,
    /// Original textChangeFlushingFrequencyMs.
    pub text_change_flushing_frequency_ms: i32,
    /// Original logHistorySize.
    pub log_history_size: i32,
    /// Original disableFlushForViewTreeAppearing.
    pub disable_flush_for_view_tree_appearing: bool,
    /// Same original final ArraySet's contents, shared through this options object.
    pub whitelisted_components: std::sync::Mutex<Option<Vec<Utf16ComponentName>>>,
}

impl ContentCaptureOptions {
    /// Original isWhitelisted short-circuit: a null final whitelist allows
    /// the whole package without reading the outer Context's client.
    pub fn is_package_whitelisted(&self) -> bool {
        self.whitelisted_components.lock().unwrap_or_else(|error| error.into_inner()).is_none()
    }

    /// The original ArraySet.contains after the SAME outer client's component
    /// getter. No lock spans that getter and no old contents are copied.
    pub fn is_component_whitelisted(&self, component: &crate::native_intent::ComponentName) -> bool {
        self.whitelisted_components.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().map_or(true, |components| components.iter().any(|candidate|
                component.package_name().encode_utf16().eq(candidate.package_utf16().iter().copied())
                    && component.class_name().encode_utf16().eq(candidate.class_utf16().iter().copied())))
    }

    /// One decoded original options object. No absent producer or missing manager can
    /// synthesize this value or substitute the separate lite constructor's zero fields.
    pub fn from_binding(value: ContentCaptureOptionsValue) -> Arc<Self> {
        Arc::new(Self { lite: value.lite, logging_level: value.logging_level,
            max_buffer_size: value.max_buffer_size,
            idle_flushing_frequency_ms: value.idle_flushing_frequency_ms,
            text_change_flushing_frequency_ms: value.text_change_flushing_frequency_ms,
            log_history_size: value.log_history_size,
            disable_flush_for_view_tree_appearing: value.disable_flush_for_view_tree_appearing,
            whitelisted_components: std::sync::Mutex::new(value.whitelisted_components) })
    }

    /// Original lite constructor, never an outer nullable bind default.
    pub fn new_lite(logging_level: i32) -> Arc<Self> {
        Self::from_binding(ContentCaptureOptionsValue { lite: true, logging_level,
            max_buffer_size: 0, idle_flushing_frequency_ms: 0,
            text_change_flushing_frequency_ms: 0, log_history_size: 0,
            disable_flush_for_view_tree_appearing: false, whitelisted_components: None })
    }

    /// Full wire copy at the original transport boundary; ordinary Arc cloning remains
    /// same-object retention, not a new options allocation or whitelist cache.
    pub fn binding_value(&self) -> ContentCaptureOptionsValue {
        ContentCaptureOptionsValue { lite: self.lite, logging_level: self.logging_level,
            max_buffer_size: self.max_buffer_size,
            idle_flushing_frequency_ms: self.idle_flushing_frequency_ms,
            text_change_flushing_frequency_ms: self.text_change_flushing_frequency_ms,
            log_history_size: self.log_history_size,
            disable_flush_for_view_tree_appearing: self.disable_flush_for_view_tree_appearing,
            whitelisted_components: self.whitelisted_components.lock()
                .unwrap_or_else(|error| error.into_inner()).clone() }
    }
}
