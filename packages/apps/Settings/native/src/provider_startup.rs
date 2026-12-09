// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings providers' reached subclass construction/onCreate work.
//!
//! This file does not attach or publish a Provider. ActivityThread's original
//! `ContentProvider.attachInfo` sequence, including the superclass checks and the subclass
//! `onCreate` call inside `super.attachInfo`, remains the image/Framework boundary. FileProvider,
//! BatteryUsageContentProvider and SettingsSliceProvider require their own attached Context
//! paths and cannot use the no-work subclass bodies below.

use crate::provider_classes::SettingsProviderClass;

/// The provider subclass whose API-34 `onCreate` body returns true without additional work.
/// This is not a substitute for the superclass `attachInfo` or any request method.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoWorkProvider {
    /// `BugReportContentProvider.onCreate`.
    BugReport,
    /// `ModuleLicenseProvider.onCreate`.
    ModuleLicense,
    /// `EmergencyActionContentProvider.onCreate`.
    EmergencyAction,
    /// `SuggestionStateProvider.onCreate`.
    SuggestionState,
    /// `SummaryProvider.onCreate`.
    Summary,
    /// `CardContentProvider.onCreate`.
    CardContent,
    /// Packaged ContextualCardProvider superclass `onCreate`.
    ContextualCard,
}

impl NoWorkProvider {
    /// Selects only a class with the original no-work subclass/superclass body.
    pub fn from_class(class: SettingsProviderClass) -> Option<Self> {
        Some(match class {
            SettingsProviderClass::BugReport => Self::BugReport,
            SettingsProviderClass::ModuleLicense => Self::ModuleLicense,
            SettingsProviderClass::EmergencyAction => Self::EmergencyAction,
            SettingsProviderClass::SuggestionState => Self::SuggestionState,
            SettingsProviderClass::Summary => Self::Summary,
            SettingsProviderClass::CardContent => Self::CardContent,
            SettingsProviderClass::ContextualCard => Self::ContextualCard,
            SettingsProviderClass::BatteryUsage
            | SettingsProviderClass::File
            | SettingsProviderClass::SearchIndexables
            | SettingsProviderClass::Slice => return None,
        })
    }

    /// Execute the original subclass `onCreate` body from inside `super.attachInfo`.
    pub fn on_create_during_super_attach(&self) -> bool {
        true
    }
}

/// `SettingsSearchIndexablesProvider` owns its category enabled map. The original static
/// INVALID_KEYS set contains null and empty string; it has no mutation at provider creation.
/// Search requests later mutate/read this same instance, not a process-global substitute.
pub struct SettingsSearchIndexablesStartup {
    search_enabled_by_category_key: Option<Vec<(String, bool)>>,
}

impl SettingsSearchIndexablesStartup {
    /// Constructor before superclass `SearchIndexablesProvider.attachInfo` validation.
    pub fn new() -> Self {
        Self {
            search_enabled_by_category_key: None,
        }
    }

    /// Original subclass `onCreate` from inside `super.attachInfo`: allocate a new empty
    /// ArrayMap and return true.
    pub fn on_create_during_super_attach(&mut self) -> bool {
        self.search_enabled_by_category_key = Some(Vec::new());
        true
    }
}

impl Default for SettingsSearchIndexablesStartup {
    fn default() -> Self {
        Self::new()
    }
}
