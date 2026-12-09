// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Exact manifest class selection for Settings' same-process provider image components.
//!
//! This is only the AppComponentFactory selection table. It grants no provider publication,
//! onCreate result, or endpoint behavior without that class's actual attach/startup object.

/// One expanded class name in Settings' API-34 merged provider manifest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsProviderClass {
    /// Battery usage history provider; work-profile and lazy Room configuration are reached.
    BatteryUsage,
    /// Battery bugreport dump provider.
    BugReport,
    /// AndroidX FileProvider; attach parses its declared `file_paths` XML.
    File,
    /// Module license file provider.
    ModuleLicense,
    /// Emergency-action provider.
    EmergencyAction,
    /// SearchIndexablesProvider subclass with superclass attach validation.
    SearchIndexables,
    /// Suggestion-state provider.
    SuggestionState,
    /// Dashboard summary provider.
    Summary,
    /// AndroidX SliceProvider wrapped by CoreComponentFactory on API 34.
    Slice,
    /// Contextual-card database provider.
    CardContent,
    /// Contextual card-list provider from the packaged AAR superclass.
    ContextualCard,
}

impl SettingsProviderClass {
    /// Selects only the original expanded manifest class; no suffix/prefix guesses or
    /// default provider are permitted at ActivityThread's instantiateProvider slot.
    pub fn from_expanded_name(name: &str) -> Option<Self> {
        Some(match name {
            "com.android.settings.fuelgauge.batteryusage.BatteryUsageContentProvider" => {
                Self::BatteryUsage
            }
            "com.android.settings.fuelgauge.batteryusage.bugreport.BugReportContentProvider" => {
                Self::BugReport
            }
            "androidx.core.content.FileProvider" => Self::File,
            "com.android.settings.deviceinfo.legal.ModuleLicenseProvider" => Self::ModuleLicense,
            "com.android.settings.emergency.EmergencyActionContentProvider" => {
                Self::EmergencyAction
            }
            "com.android.settings.search.SettingsSearchIndexablesProvider" => {
                Self::SearchIndexables
            }
            "com.android.settings.dashboard.suggestions.SuggestionStateProvider" => {
                Self::SuggestionState
            }
            "com.android.settings.dashboard.SummaryProvider" => Self::Summary,
            "com.android.settings.slices.SettingsSliceProvider" => Self::Slice,
            "com.android.settings.homepage.contextualcards.CardContentProvider" => {
                Self::CardContent
            }
            "com.android.settings.homepage.contextualcards.SettingsContextualCardProvider" => {
                Self::ContextualCard
            }
            _ => return None,
        })
    }

    /// The actual allocation's exact manifest name; no suffix or generic provider is emitted.
    pub fn name(self) -> &'static str {
        match self {
            Self::BatteryUsage => "com.android.settings.fuelgauge.batteryusage.BatteryUsageContentProvider",
            Self::BugReport => "com.android.settings.fuelgauge.batteryusage.bugreport.BugReportContentProvider",
            Self::File => "androidx.core.content.FileProvider",
            Self::ModuleLicense => "com.android.settings.deviceinfo.legal.ModuleLicenseProvider",
            Self::EmergencyAction => "com.android.settings.emergency.EmergencyActionContentProvider",
            Self::SearchIndexables => "com.android.settings.search.SettingsSearchIndexablesProvider",
            Self::SuggestionState => "com.android.settings.dashboard.suggestions.SuggestionStateProvider",
            Self::Summary => "com.android.settings.dashboard.SummaryProvider",
            Self::Slice => "com.android.settings.slices.SettingsSliceProvider",
            Self::CardContent => "com.android.settings.homepage.contextualcards.CardContentProvider",
            Self::ContextualCard => "com.android.settings.homepage.contextualcards.SettingsContextualCardProvider",
        }
    }

    /// The same live API object and original superclass receipt used by this cohort.
    /// SearchIndexables selects its resident prefix, before concrete onCreate.
    pub fn image_interface_abi(self) -> u32 {
        match self {
            Self::SearchIndexables => native_content_provider_image_abi::SEARCH_INDEXABLES_VERSION,
            _ => native_content_provider_image_abi::VERSION,
        }
    }
}
