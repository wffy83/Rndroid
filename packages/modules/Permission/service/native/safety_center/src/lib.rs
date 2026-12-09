// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SafetyCenter's ordered API-34 configuration and the original raw-resource parser.

mod parser;
mod resources;
#[cfg(test)]
mod tests;
pub use parser::{parse, ConfigError, ParseError, StringResources};
pub use resources::{device_supports_safety_center, SafetyCenterResources, RESOURCES_ACTION};

/// Ordered validated SafetyCenterConfig, as loaded by SafetyCenterConfigReader.
#[derive(Debug, Eq, PartialEq)]
pub struct Config {
    /// Groups in the configuration's document order.
    pub groups: Vec<Group>,
}

/// Original SafetySourcesGroup values after builder validation.
#[derive(Debug, Eq, PartialEq)]
pub struct Group {
    /// Validated unique group identifier.
    pub id: String,
    /// Explicit or inferred original group type.
    pub kind: GroupKind,
    /// Group title, or Resources.ID_NULL.
    pub title: u32,
    /// Optional group summary resource ID.
    pub summary: u32,
    /// Original stateless icon selector.
    pub stateless_icon: StatelessIcon,
    /// Sources in document order, across all source kinds.
    pub sources: Vec<Source>,
}

/// Original SafetySourcesGroup type values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum GroupKind {
    /// Stateful/collapsible group.
    Stateful = 0,
    /// Stateless/rigid group.
    Stateless = 1,
    /// Group admitting only issue-only sources.
    Hidden = 2,
}

/// Stateless group icon selection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(i32)]
pub enum StatelessIcon {
    /// No stateless icon.
    #[default]
    None = 0,
    /// Android privacy icon selection.
    Privacy = 1,
}

/// API-34 SafetySource values after its original builder checks.
#[derive(Debug, Eq, PartialEq)]
pub struct Source {
    /// Original source type.
    pub kind: SourceKind,
    /// Source identifier unique across the entire configuration.
    pub id: String,
    /// Calling package for an external source, or the optional static source package.
    pub package_name: Option<String>,
    /// Title resource ID, or Resources.ID_NULL.
    pub title: u32,
    /// Work-profile title resource ID, or Resources.ID_NULL.
    pub title_for_work: u32,
    /// Summary resource ID, or Resources.ID_NULL.
    pub summary: u32,
    /// Implicit intent action used to open the source.
    pub intent_action: Option<String>,
    /// Profile applicability in the original builder.
    pub profile: Profile,
    /// Initial entry visibility and enabled state.
    pub initial_display: InitialDisplay,
    /// Source's configured severity upper bound.
    pub max_severity: i32,
    /// Search terms resource ID, or Resources.ID_NULL.
    pub search_terms: u32,
    /// Whether this source participates in SafetyCenter logging.
    pub logging_allowed: bool,
    /// Whether opening the page refreshes this source.
    pub refresh_on_page_open: bool,
    /// Whether this source can send SafetyCenter notifications.
    pub notifications_allowed: bool,
    /// API-34 issue deduplication group.
    pub deduplication_group: Option<String>,
    /// Original set of caller certificate hashes, with duplicates removed.
    pub certificate_hashes: std::collections::BTreeSet<String>,
}

/// Original SafetySource type discriminants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum SourceKind {
    /// Static display entry.
    Static = 1,
    /// External source with a dynamic display entry.
    Dynamic = 2,
    /// External source that provides issues only.
    IssueOnly = 3,
}

/// Original SafetySource profile restriction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Profile {
    /// Source applies to the parent profile only.
    Primary = 1,
    /// Source applies to parent and work profiles.
    All = 2,
}

/// Original SafetySource initial display state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(i32)]
pub enum InitialDisplay {
    /// Entry displayed and enabled initially.
    #[default]
    Enabled = 0,
    /// Entry displayed and disabled initially.
    Disabled = 1,
    /// Entry hidden initially.
    Hidden = 2,
}
