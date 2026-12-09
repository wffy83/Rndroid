// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Configuration.java
// Copyright (C) 2008 The Android Open Source Project

//! Original MergedConfiguration and its three distinct final Configuration objects.
use super::{Configuration, ConfigurationReference};
use native_handler_runtime::CallbackFailure;
use binder::binder_impl::BorrowedParcel;

/// The three original retained Configuration values, not another global configuration owner.
pub struct MergedConfiguration {
    global: ConfigurationReference,
    override_config: ConfigurationReference,
    merged: ConfigurationReference,
}

// The existing platform value-clone callers take an independent field copy;
// cloning a wrapper must not accidentally alias three mutable Configurations.
// Java's MergedConfiguration(copy) is the explicit, fallible copy_of below and
// recomputes mMerged rather than copying a possibly divergent Parcel value.
impl Clone for MergedConfiguration {
    fn clone(&self) -> Self {
        Self { global: ConfigurationReference::copy_of(&self.global.snapshot()),
            override_config: ConfigurationReference::copy_of(&self.override_config.snapshot()),
            merged: ConfigurationReference::copy_of(&self.merged.snapshot()) }
    }
}
impl std::fmt::Debug for MergedConfiguration {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MergedConfiguration")
            .field("global", &self.global.snapshot())
            .field("override_config", &self.override_config.snapshot())
            .field("merged", &self.merged.snapshot()).finish()
    }
}

impl MergedConfiguration {
    /// Original no-argument constructor: three separate empty Configuration values.
    /// No merge/update is performed until one of the original setters is called.
    pub fn empty() -> Self {
        Self { global: ConfigurationReference::new(), override_config: ConfigurationReference::new(),
            merged: ConfigurationReference::new() }
    }

    /// Original constructor with a global value and the new object's empty override.
    pub fn from_global(global: &Configuration, is_system: bool) -> Result<Self, String> {
        Self::new(global, &Configuration::default(), is_system)
    }

    /// Copies the actual global and override inputs, in the original setter order.
    pub fn new(global: &Configuration, override_config: &Configuration, is_system: bool)
        -> Result<Self, String> {
        let mut value = Self::empty();
        value.set_configuration(global, override_config, is_system)?;
        Ok(value)
    }

    /// Original setConfiguration commits both inputs before recomputing the merged value.
    pub fn set_configuration(&mut self, global: &Configuration,
        override_config: &Configuration, is_system: bool) -> Result<(), String> {
        self.global.set_to(global);
        self.override_config.set_to(override_config);
        self.update_merged(is_system)
    }

    /// Original setGlobalConfiguration retains the existing override, including idle reports.
    pub fn set_global_configuration(&mut self, global: &Configuration, is_system: bool)
        -> Result<(), String> {
        self.global.set_to(global);
        self.update_merged(is_system)
    }

    /// Original setOverrideConfiguration retains the existing global value.
    pub fn set_override_configuration(&mut self, override_config: &Configuration,
        is_system: bool) -> Result<(), String> {
        self.override_config.set_to(override_config);
        self.update_merged(is_system)
    }

    /// The retained global value, not ResourcesManager's current configuration.
    pub fn global_configuration(&self) -> Configuration { self.global.snapshot() }

    /// The retained merged-override value, not a reconstruction from the full value.
    pub fn override_configuration(&self) -> Configuration { self.override_config.snapshot() }

    /// The original global-plus-override merge product.
    pub fn merged_configuration(&self) -> Configuration { self.merged.snapshot() }

    /// Original getGlobalConfiguration, retaining the same mutable object.
    pub fn global_reference(&self) -> ConfigurationReference { self.global.clone() }
    /// Original getOverrideConfiguration, not a copy of the current fields.
    pub fn override_reference(&self) -> ConfigurationReference { self.override_config.clone() }
    /// Original getMergedConfiguration, including a distinct value read from Parcel.
    pub fn merged_reference(&self) -> ConfigurationReference { self.merged.clone() }

    /// Original copy constructor: global setTo, override setTo, then merged
    /// setTo/updateFrom. The source's third configuration is not copied.
    pub fn copy_of(source: &Self, is_system: bool) -> Result<Self, CallbackFailure> {
        let value = Self::empty();
        value.set_to_owned(source, is_system)?;
        Ok(value)
    }
    /// Original setTo leaves all three final object identities unchanged.
    pub fn set_to_owned(&self, source: &Self, is_system: bool) -> Result<(), CallbackFailure> {
        self.global.set_to(&source.global.snapshot());
        self.override_config.set_to(&source.override_config.snapshot());
        self.merged.set_to(&self.global.snapshot());
        self.merged.update_from_owned(&self.override_config.snapshot(), is_system)?;
        Ok(())
    }
    /// Original setOverrideConfiguration over the retained override and
    /// merged instances. The override commits before any updateFrom failure.
    pub fn set_override_configuration_owned(&self, override_config: &Configuration,
        is_system: bool) -> Result<(), CallbackFailure> {
        self.override_config.set_to(override_config);
        self.merged.set_to(&self.global.snapshot());
        self.merged.update_from_owned(&self.override_config.snapshot(), is_system)?;
        Ok(())
    }
    /// Owned-error setter for the actual Root/Parcelable consumers. Both
    /// inputs commit before merging; a failed update retains that prefix.
    pub fn set_configuration_owned(&self, global: &Configuration, override_config: &Configuration,
        is_system: bool) -> Result<(), CallbackFailure> {
        self.global.set_to(global);
        self.override_config.set_to(override_config);
        self.merged.set_to(&self.global.snapshot());
        self.merged.update_from_owned(&self.override_config.snapshot(), is_system)?;
        Ok(())
    }
    /// Same setConfiguration with original Configuration argument identities.
    /// Read the override only after committing global; do not capture both
    /// source values before the first setTo/old-value release.
    pub fn set_configuration_from_references(&self, global: &ConfigurationReference,
        override_config: &ConfigurationReference, is_system: bool) -> Result<(), CallbackFailure> {
        self.global.set_to(&global.snapshot());
        self.override_config.set_to(&override_config.snapshot());
        self.merged.set_to(&self.global.snapshot());
        self.merged.update_from_owned(&self.override_config.snapshot(), is_system)?;
        Ok(())
    }
    /// Original equals compares only mMergedConfig and treats a null argument as false.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.map_or(false, |other| std::ptr::eq(self, other)
            || self.merged.snapshot().equals_exact(&other.merged.snapshot()))
    }
    /// Original three readInto operations. Never recompute the third value or
    /// roll back earlier fields when the next reader fails.
    pub fn read_from_parcel(&self, parcel: &BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        self.global.read_from_parcel(parcel)?;
        self.override_config.read_from_parcel(parcel)?;
        self.merged.read_from_parcel(parcel)
    }
    /// Original writeToParcel forwards the caller's flags to all three values.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        self.global.write_to_parcel(parcel, flags)?;
        self.override_config.write_to_parcel(parcel, flags)?;
        self.merged.write_to_parcel(parcel, flags)
    }

    fn update_merged(&mut self, is_system: bool) -> Result<(), String> {
        self.merged.set_to(&self.global.snapshot());
        self.merged.update_from(&self.override_config.snapshot(), is_system)?;
        Ok(())
    }
}
