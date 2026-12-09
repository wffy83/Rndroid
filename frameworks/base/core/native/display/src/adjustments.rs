// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Display.java
// Copyright (C) 2006 The Android Open Source Project

//! Original internal DisplayAdjustments and the same-platform Resources parent reader.
//! The APP-facing Display reference carries neither this state nor Configuration's owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_adjustments;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_default_compatibility_info_client;

use crate::native_configuration::Configuration;
#[cfg(not(native_framework_libcore))]
use crate::native_configuration::wire::ConfigurationWire;
#[cfg(native_framework_libcore)]
use crate::native_system_resources::DisplayResources as Resources;
#[cfg(not(native_framework_libcore))]
use native_display_client::Resources;
use std::sync::{Arc, RwLock};

/// The original DisplayAdjustments object. Its final Configuration is distinct
/// from ResourcesImpl.mConfiguration, and compatibility remains a live reference.
pub struct DisplayAdjustments {
    compatibility: RwLock<Option<crate::native_default_compatibility_info_client::CompatibilityInfo>>,
    configuration: crate::native_configuration::ConfigurationReference,
}
impl DisplayAdjustments {
    /// Original constructor: a nullable input copies into the final EMPTY field.
    pub fn new(configuration: Option<&Configuration>) -> Self {
        let field = crate::native_configuration::ConfigurationReference::new();
        if let Some(configuration) = configuration { field.set_to(configuration); }
        Self { compatibility: RwLock::new(None), configuration: field }
    }
    /// Original copy constructor rereads this same source, compatibility first.
    pub fn copy_of(source: &Self) -> Self {
        let result = Self::new(None);
        result.set_compatibility_info(source.compatibility_override().as_ref());
        result.configuration.set_to(&source.configuration());
        result
    }
    /// Original setCompatibilityInfo selects DEFAULT unless scaling/screen support requires it.
    pub fn set_compatibility_info(&self,
        value: Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>) {
        *self.compatibility.write().unwrap_or_else(std::sync::PoisonError::into_inner) =
            value.filter(|value| value.compatibility_flags & 1 != 0 || !value.supports_screen()).copied();
    }
    /// Same volatile field; None denotes the original immutable DEFAULT object.
    pub fn compatibility_override(&self)
        -> Option<crate::native_default_compatibility_info_client::CompatibilityInfo> {
        *self.compatibility.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original getCompatibilityInfo, including its shared default reference.
    pub fn compatibility_info(&self)
        -> crate::native_default_compatibility_info_client::CompatibilityInfo {
        self.compatibility_override()
            .unwrap_or_else(crate::native_default_compatibility_info_client::default_compatibility_info)
    }
    /// Field read of the same final Configuration, not ResourcesImpl.mConfiguration.
    pub fn configuration(&self) -> Configuration { self.configuration.snapshot() }
    /// Original setConfiguration preserves this final field's object identity.
    pub fn set_configuration(&self, value: Option<&Configuration>) {
        match value {
            Some(value) => self.configuration.set_to(value),
            None => self.configuration.set_to(&crate::native_configuration::ConfigurationReference::empty().snapshot()),
        }
    }
    /// Original equals reads the other compat first and only then compares configurations.
    pub fn equals(&self, other: &Self) -> bool {
        let other_compatibility = other.compatibility_info();
        if other_compatibility != self.compatibility_info() { return false; }
        other.configuration().equals_exact(&self.configuration())
    }
}

/// Typed same-platform access to the original Resources parent retained by
/// Display. This capability contains no configuration or compatibility cache;
/// its implementation reads the same Resources/replaceable ResourcesImpl.
#[cfg(not(native_framework_libcore))]
pub trait ResourcesParent: Send + Sync {
    /// Current original ResourcesImpl configuration for the existing SDK reader.
    fn display_configuration(&self) -> Configuration;
    /// Selects the current Impl once and retains its original DisplayAdjustments object.
    fn display_adjustments(&self) -> Arc<DisplayAdjustments>;
}

/// Reads the original Resources parent's same final DisplayAdjustments object.
/// The opaque client reference retains that parent throughout this typed Framework call.
pub fn resources_adjustments(resources: &Resources) -> Arc<DisplayAdjustments> {
    #[cfg(native_framework_libcore)]
    return resources.adjustments();
    #[cfg(not(native_framework_libcore))]
    {
        let parent = unsafe {
            &*resources.borrowed_parent_handle().cast::<Arc<dyn ResourcesParent>>()
        };
        parent.display_adjustments()
    }
}

/// Original synchronous configuration callback, preserving snapshot/wire-copy and errors.
/// Configuration decoding belongs to Framework, never to the APP's stateless Display SDK.
pub fn resources_configuration(resources: &Resources) -> Result<Configuration, String> {
    #[cfg(native_framework_libcore)]
    return Ok(resources.configuration());
    #[cfg(not(native_framework_libcore))]
    resources.with_configuration(|wire| unsafe {
        (*wire.cast::<ConfigurationWire>()).copy_value()
    })
}
