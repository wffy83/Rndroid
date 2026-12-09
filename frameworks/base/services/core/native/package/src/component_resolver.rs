// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 Package component intent resolution.
//!
//! This is PackageManager's owner-side resolver state, shared by D03 component launch and real
//! Package consumers such as RoleController. It returns Android component facts rather than a
//! Java `ResolveInfo` object graph.

#![allow(missing_docs)]

use super::apps_filter::AppsFilterState;
use super::manifest::{ComponentKind, ManifestComponent, PackageManifestRegistry};
use super::settings::PackageSettingsRegistry;
use super::user_state::{PackageUserState, PackageUserStateRegistry, PackageUserStates};
use native_framework::native_intent::intent_filter_match;
pub use native_framework::native_intent::{IntentData, IntentQuery};
use std::cmp::Ordering;

pub const MATCH_DISABLED_COMPONENTS: u32 = 0x0000_0200;
pub const MATCH_UNINSTALLED_PACKAGES: u32 = 0x0000_2000;
pub const MATCH_DISABLED_UNTIL_USED_COMPONENTS: u32 = 0x0000_8000;
pub const MATCH_DEFAULT_ONLY: u32 = 0x0001_0000;
pub const MATCH_DIRECT_BOOT_UNAWARE: u32 = 0x0004_0000;
pub const MATCH_DIRECT_BOOT_AWARE: u32 = 0x0008_0000;
pub const MATCH_SYSTEM_ONLY: u32 = 0x0010_0000;
pub const MATCH_ANY_USER: u32 = 0x0040_0000;
pub const MATCH_INSTANT: u32 = 0x0080_0000;
pub const MATCH_KNOWN_PACKAGES: u32 = MATCH_UNINSTALLED_PACKAGES | MATCH_ANY_USER;

const PER_USER_RANGE: u32 = 100_000;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComponentQuery {
    pub intent: IntentQuery,
    pub kind: ComponentKind,
    pub flags: u32,
    pub user_id: u32,
    /// Binder caller UID after isolated-UID normalization by ActivityManager.
    pub calling_uid: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedComponent {
    /// The actual ApplicationInfo constructed for this ActivityInfo result, not at registration.
    #[cfg(target_os = "android")]
    pub application_info: Option<native_framework::native_application_info_client::ApplicationInfoReference>,
    pub application_name: Option<String>,
    pub application_package_name: String,
    pub application_enabled: bool,
    pub application_installed: bool,
    pub component_enabled: bool,
    pub package_name: String,
    pub class_name: String,
    pub activity_split_name: Option<String>,
    pub activity_attribution_tags: Vec<String>,
    pub process_name: String,
    pub uid: u32,
    pub target_sdk_version: i32,
    pub activity_theme_resource_id: u32,
    pub application_theme_resource_id: u32,
    pub application_label_resource_id: u32,
    pub application_non_localized_label: Option<String>,
    pub application_icon_resource_id: u32,
    pub activity_launch_mode: i32,
    pub activity_soft_input_mode: i32,
    pub activity_config_changes: i32,
    pub activity_color_mode: i32,
    pub activity_ui_options: i32,
    /// Same nullable display category from the selected parsed component.
    pub activity_required_display_category: Option<String>,
    pub activity_document_launch_mode: i32,
    pub activity_max_recents: i32,
    pub activity_persistable_mode: i32,
    pub activity_screen_orientation: i32,
    pub activity_resize_mode: i32,
    pub activity_lock_task_launch_mode: i32,
    pub activity_requested_vr_component: Option<String>,
    pub activity_task_affinity: Option<String>,
    pub activity_target_activity: Option<String>,
    pub activity_rotation_animation: i32,
    pub activity_private_flags: u32,
    pub activity_icon_resource_id: u32,
    /// Lease of the same WindowLayout object, not a resolver-owned copy.
    pub activity_window_layout: Option<super::manifest::SharedManifestWindowLayout>,
    /// Maximum aspect ratio after the original Package metadata pass.
    pub activity_max_aspect_ratio_bits: u32,
    /// Minimum aspect ratio after the original Package metadata pass.
    pub activity_min_aspect_ratio_bits: u32,
    /// Same parsed supportsSizeChanges from the selected Package generation.
    pub activity_supports_size_changes: bool,
    /// Nullable expanded parent class from the selected parsed component.
    pub activity_parent_activity_name: Option<String>,
    pub component_flags: u32,
    pub application_flags: u32,
    pub application_private_flags: u32,
    pub application_long_version_code: i64,
    pub application_compile_sdk_version: i32,
    pub application_compile_sdk_codename: Option<String>,
    pub application_requires_smallest_width_dp: i32,
    pub application_primary_cpu_abi: Option<String>,
    pub application_secondary_cpu_abi: Option<String>,
    /// Named PRIVATE_FLAG_EXT_CPU_OVERRIDE fact, not a partial complete extension mask.
    pub application_cpu_abi_override: bool,
    /// Original generated ApplicationInfo.scanSourceDir from the same PackageSetting.
    pub application_code_path: Option<String>,
    pub activity_label_resource_id: u32,
    pub activity_non_localized_label: Option<String>,
    /// Label of the same first matching ParsedIntentInfo selected by resolver cut order.
    pub resolve_label_resource_id: u32,
    pub resolve_non_localized_label: Option<String>,
    /// Icons declared on the same winning intent filter.
    pub resolve_icon_resource_id: u32,
    pub resolve_round_icon_resource_id: u32,
    /// Position of the winning ParsedIntentInfo in the matched component declaration.
    pub matched_filter_index: Option<usize>,
    pub foreground_service_type: u32,
    pub permission: Option<String>,
    /// Key order matches the manifest. `None` records a non-boolean value.
    pub boolean_meta_data: Vec<(String, Option<bool>)>,
    pub exported: bool,
    pub visible_to_instant_apps: bool,
    pub direct_boot_aware: bool,
    pub priority: i32,
    pub match_value: i32,
    pub is_default: bool,
    pub handles_all_web_data: bool,
    pub system: bool,
}

fn handles_all_web_data(filter: &native_framework::native_intent::IntentFilter) -> bool {
    filter.categories.contains("android.intent.category.APP_BROWSER")
        || (filter.actions.contains("android.intent.action.VIEW")
            && filter.categories.contains("android.intent.category.BROWSABLE")
            && filter.schemes.iter().any(|scheme| matches!(scheme.as_str(), "http" | "https"))
            && filter.authorities.is_empty())
}

pub struct ComponentResolver<'a> {
    settings: &'a PackageSettingsRegistry,
    manifests: &'a PackageManifestRegistry,
    user_states: &'a PackageUserStates,
    apps_filter: &'a AppsFilterState,
}

impl<'a> ComponentResolver<'a> {
    pub fn new(
        settings: &'a PackageSettingsRegistry,
        manifests: &'a PackageManifestRegistry,
        user_states: &'a PackageUserStates,
        apps_filter: &'a AppsFilterState,
    ) -> Self {
        Self {
            settings,
            manifests,
            user_states,
            apps_filter,
        }
    }

    /// `ComponentResolverBase.isActivityDefined`: definition presence only, without per-user,
    /// enabled-state, intent, direct-Boot, or caller-visibility filtering.
    pub fn is_activity_defined(&self, name: &native_framework::native_intent::ComponentName) -> bool {
        self.manifests
            .package(name.package_name())
            .map_or(false, |manifest| {
                manifest.components.iter().any(|component| {
                    component.kind == ComponentKind::Activity
                        && component.class_name == name.class_name()
                })
            })
    }

    /// Queries one component class and applies Package user state, direct-Boot flags, instant-app
    /// filtering, AppsFilter visibility, filter de-duplication, and ResolveInfo ordering.
    pub fn query(&self, query: &ComponentQuery) -> Vec<ResolvedComponent> {
        let Some(user_registry) = self.user_states.registry(query.user_id) else {
            return Vec::new();
        };
        if let Some(component_name) = query.intent.component.as_ref() {
            return self
                .explicit_component(user_registry, component_name, query)
                .into_iter()
                .collect();
        }
        let mut results = Vec::new();
        for (package_name, manifest) in self.manifests.packages() {
            if query
                .intent
                .package_name
                .as_deref()
                .map_or(false, |requested| requested != package_name)
            {
                continue;
            }
            let Some(setting) = self.settings.package(package_name) else {
                continue;
            };
            let state = user_registry.state(package_name);
            if !package_is_available(
                user_registry,
                package_name,
                state,
                setting.is_system(),
                query.flags,
            ) || query.flags & MATCH_SYSTEM_ONLY != 0 && !setting.is_system()
                || state.instant_app && query.flags & MATCH_INSTANT == 0
                || self.apps_filter.should_filter_application(
                    query.calling_uid,
                    package_name,
                    query.user_id,
                )
                || query.intent.exclude_stopped_packages && user_registry.is_stopped(package_name)
            {
                continue;
            }
            let Some(uid) = query
                .user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(setting.app_id() % PER_USER_RANGE))
            else {
                continue;
            };
            let application_enabled = manifest.application_enabled.unwrap_or(true);
            for component in manifest
                .components
                .iter()
                .filter(|component| component.kind == query.kind)
            {
                if !component_matches_user_state(
                    user_registry,
                    package_name,
                    component,
                    application_enabled,
                    query.flags,
                ) {
                    continue;
                }
                // IntentResolver visits MIME cuts before the scheme cut. The first matching
                // filter wins allowFilterResult's component de-duplication, not necessarily
                // the first filter in manifest order or the one with the highest priority.
                let Some((cut, filter_index, filter, match_value)) = component
                    .intent_filters
                    .iter()
                    .enumerate()
                    .filter_map(|(filter_index, filter)| {
                        let cut = resolver_cut(filter, &query.intent)?;
                        intent_filter_match(
                            filter,
                            &query.intent,
                            query.flags & MATCH_DEFAULT_ONLY != 0,
                        )
                            .map(|match_value| (cut, filter_index, filter, match_value))
                    })
                    .min_by_key(|(cut, _, _, _)| *cut)
                else {
                    continue;
                };
                results.push((cut, ResolvedComponent {
                    #[cfg(target_os = "android")]
                    application_info: if component.kind == ComponentKind::Activity {
                        Some(native_framework::native_application_info_client::ApplicationInfoReference::new())
                    } else { None },
                    application_name: manifest.application_class_name.clone(),
                    application_package_name: if manifest.static_shared_library_name.is_some() {
                        manifest.manifest_package_name.clone()
                    } else { manifest.package_name.clone() },
                    application_enabled: application_info_enabled(user_registry, package_name,
                        manifest.application_enabled.unwrap_or(true), query.flags),
                    application_installed: state.installed,
                    component_enabled: component.enabled,
                    package_name: package_name.to_owned(),
                    class_name: component.class_name.clone(),
                    process_name: component.process_name.to_string(),
                    uid,
                    target_sdk_version: manifest.target_sdk_version,
                    activity_theme_resource_id: component.activity_theme_resource_id,
                    application_theme_resource_id: manifest.application_theme_resource_id,
                    application_label_resource_id: manifest.application_label_resource_id,
                    application_non_localized_label:
                        manifest.application_non_localized_label.clone(),
                    application_icon_resource_id: manifest.application_icon_resource_id,
                    activity_launch_mode: component.activity_launch_mode,
                    activity_soft_input_mode: component.activity_soft_input_mode,
                    activity_config_changes: component.activity_config_changes,
                    activity_color_mode: component.activity_color_mode,
                    activity_ui_options: component.activity_ui_options,
                    activity_required_display_category: component.activity_required_display_category.clone(),
                    activity_document_launch_mode: component.activity_document_launch_mode,
                    activity_max_recents: component.activity_max_recents,
                    activity_persistable_mode: component.activity_persistable_mode,
                    activity_screen_orientation: component.activity_screen_orientation,
                    activity_resize_mode: component.activity_resize_mode,
                    activity_lock_task_launch_mode: component.activity_lock_task_launch_mode,
                    activity_requested_vr_component:
                        component.activity_requested_vr_component.clone(),
                    activity_task_affinity: component.activity_task_affinity.clone(),
                    activity_target_activity: component.activity_target_activity.clone(),
                    activity_rotation_animation: component.activity_rotation_animation,
                    activity_private_flags: component.activity_private_flags,
                    activity_icon_resource_id: component.activity_icon_resource_id,
                    activity_window_layout: component.activity_window_layout.clone(),
                    activity_max_aspect_ratio_bits: component.activity_max_aspect_ratio_bits,
                    activity_supports_size_changes: component.activity_supports_size_changes,
                    activity_min_aspect_ratio_bits: component.activity_min_aspect_ratio_bits,
                    activity_parent_activity_name: component.activity_parent_activity_name.clone(),
                    component_flags: component.flags,
                    application_flags: setting.public_flags()
                        | if user_registry.is_stopped(package_name) { 1 << 21 } else { 0 },
                    application_private_flags: setting.private_flags()
                        | if state.instant_app { 1 << 7 } else { 0 },
                    application_long_version_code: manifest.version_code,
                    application_compile_sdk_version: manifest.compile_sdk_version,
                    application_compile_sdk_codename: manifest.compile_sdk_version_codename.clone(),
                    application_requires_smallest_width_dp: manifest.requires_smallest_width_dp,
                    application_primary_cpu_abi: setting.primary_cpu_abi().map(str::to_owned),
                    application_secondary_cpu_abi: setting.secondary_cpu_abi().map(str::to_owned),
                    application_cpu_abi_override: setting.cpu_abi_override().is_some(),
                    application_code_path: Some(setting.code_path().to_owned()),
                    activity_label_resource_id: component.label_resource_id,
                    activity_split_name: component.split_name.as_deref().map(str::to_owned),
                    activity_attribution_tags: component.attribution_tags.to_vec(),
                    activity_non_localized_label: component.non_localized_label.clone(),
                    resolve_label_resource_id: component.intent_filter_presentation[filter_index].label_resource_id,
                    resolve_non_localized_label: component.intent_filter_presentation[filter_index].non_localized_label.clone(),
                    resolve_icon_resource_id: component.intent_filter_presentation[filter_index].icon,
                    resolve_round_icon_resource_id: component.intent_filter_presentation[filter_index].round_icon,
                    matched_filter_index: Some(filter_index),
                    foreground_service_type: component.foreground_service_type,
                    permission: component.permission.as_deref().map(str::to_owned),
                    boolean_meta_data: project_boolean_metadata(component),
                    exported: component.exported,
                    visible_to_instant_apps: component.visible_to_instant_apps,
                    direct_boot_aware: component.direct_boot_aware,
                    priority: filter.priority,
                    match_value,
                    is_default: filter
                        .categories
                        .contains("android.intent.category.DEFAULT"),
                    handles_all_web_data: handles_all_web_data(filter),
                    system: setting.is_system(),
                }));
            }
        }
        // Keep resolver cut order as the tiebreaker and preserve manifest order
        // when both the ResolveInfo comparison and the cut match.
        native_framework::native_arrays::stable_sort_by(&mut results, |(first_cut, first), (second_cut, second)| {
            resolve_priority_order(first, second).then_with(|| first_cut.cmp(second_cut))
        });
        results.into_iter().map(|(_, result)| result).collect()
    }

    fn explicit_component(
        &self,
        user_registry: &PackageUserStateRegistry,
        component_name: &native_framework::native_intent::ComponentName,
        query: &ComponentQuery,
    ) -> Option<ResolvedComponent> {
        let package_name = component_name.package_name();
        let manifest = self.manifests.package(package_name)?;
        let setting = self.settings.package(package_name)?;
        let state = user_registry.state(package_name);
        if !package_is_available(
            user_registry,
            package_name,
            state,
            setting.is_system(),
            query.flags,
        ) || query.flags & MATCH_SYSTEM_ONLY != 0 && !setting.is_system()
            || state.instant_app && query.flags & MATCH_INSTANT == 0
            || self.apps_filter.should_filter_application(
                query.calling_uid,
                package_name,
                query.user_id,
            )
        {
            return None;
        }
        let component = manifest.components.iter().find(|component| {
            component.kind == query.kind && component.class_name == component_name.class_name()
        })?;
        if !component_matches_user_state(
            user_registry,
            package_name,
            component,
            manifest.application_enabled.unwrap_or(true),
            query.flags,
        ) {
            return None;
        }
        let uid = query
            .user_id
            .checked_mul(PER_USER_RANGE)?
            .checked_add(setting.app_id() % PER_USER_RANGE)?;
        Some(ResolvedComponent {
            #[cfg(target_os = "android")]
            application_info: if component.kind == ComponentKind::Activity {
                Some(native_framework::native_application_info_client::ApplicationInfoReference::new())
            } else { None },
            application_name: manifest.application_class_name.clone(),
            application_package_name: if manifest.static_shared_library_name.is_some() {
                manifest.manifest_package_name.clone()
            } else { manifest.package_name.clone() },
            application_enabled: application_info_enabled(user_registry, package_name,
                manifest.application_enabled.unwrap_or(true), query.flags),
            application_installed: state.installed,
            component_enabled: component.enabled,
            package_name: package_name.to_owned(),
            class_name: component.class_name.clone(),
            process_name: component.process_name.to_string(),
            uid,
            target_sdk_version: manifest.target_sdk_version,
            activity_theme_resource_id: component.activity_theme_resource_id,
            application_theme_resource_id: manifest.application_theme_resource_id,
            application_label_resource_id: manifest.application_label_resource_id,
            application_non_localized_label:
                manifest.application_non_localized_label.clone(),
            application_icon_resource_id: manifest.application_icon_resource_id,
            activity_launch_mode: component.activity_launch_mode,
            activity_soft_input_mode: component.activity_soft_input_mode,
            activity_config_changes: component.activity_config_changes,
            activity_color_mode: component.activity_color_mode,
            activity_ui_options: component.activity_ui_options,
            activity_required_display_category: component.activity_required_display_category.clone(),
            activity_document_launch_mode: component.activity_document_launch_mode,
            activity_max_recents: component.activity_max_recents,
            activity_persistable_mode: component.activity_persistable_mode,
            activity_screen_orientation: component.activity_screen_orientation,
            activity_resize_mode: component.activity_resize_mode,
            activity_lock_task_launch_mode: component.activity_lock_task_launch_mode,
            activity_requested_vr_component:
                component.activity_requested_vr_component.clone(),
            activity_task_affinity: component.activity_task_affinity.clone(),
            activity_target_activity: component.activity_target_activity.clone(),
            activity_rotation_animation: component.activity_rotation_animation,
            activity_private_flags: component.activity_private_flags,
            activity_icon_resource_id: component.activity_icon_resource_id,
            activity_window_layout: component.activity_window_layout.clone(),
            activity_max_aspect_ratio_bits: component.activity_max_aspect_ratio_bits,
            activity_supports_size_changes: component.activity_supports_size_changes,
            activity_min_aspect_ratio_bits: component.activity_min_aspect_ratio_bits,
            activity_parent_activity_name: component.activity_parent_activity_name.clone(),
            component_flags: component.flags,
            application_flags: setting.public_flags()
                | if user_registry.is_stopped(package_name) { 1 << 21 } else { 0 },
            application_private_flags: setting.private_flags()
                | if state.instant_app { 1 << 7 } else { 0 },
            application_long_version_code: manifest.version_code,
            application_compile_sdk_version: manifest.compile_sdk_version,
            application_compile_sdk_codename: manifest.compile_sdk_version_codename.clone(),
            application_requires_smallest_width_dp: manifest.requires_smallest_width_dp,
            application_primary_cpu_abi: setting.primary_cpu_abi().map(str::to_owned),
            application_secondary_cpu_abi: setting.secondary_cpu_abi().map(str::to_owned),
            application_cpu_abi_override: setting.cpu_abi_override().is_some(),
            application_code_path: Some(setting.code_path().to_owned()),
            activity_label_resource_id: component.label_resource_id,
            activity_split_name: component.split_name.as_deref().map(str::to_owned),
            activity_attribution_tags: component.attribution_tags.to_vec(),
            activity_non_localized_label: component.non_localized_label.clone(),
            resolve_label_resource_id: 0,
            resolve_non_localized_label: None,
            resolve_icon_resource_id: 0,
            resolve_round_icon_resource_id: 0,
            matched_filter_index: None,
            foreground_service_type: component.foreground_service_type,
            permission: component.permission.as_deref().map(str::to_owned),
            boolean_meta_data: project_boolean_metadata(component),
            exported: component.exported,
            visible_to_instant_apps: component.visible_to_instant_apps,
            direct_boot_aware: component.direct_boot_aware,
            priority: 0,
            match_value: 0,
            is_default: false,
            handles_all_web_data: false,
            system: setting.is_system(),
        })
    }
}

/// PackageUserStateUtils.isMatch availability, including its system known-package exception.
/// Shared by original intent resolution and Computer.getServiceInfo, not an instant-app filter.
pub fn package_is_available(
    user_state: &PackageUserStateRegistry,
    package_name: &str,
    state: PackageUserState,
    system: bool,
    flags: u32,
) -> bool {
    let match_any_user = flags & MATCH_ANY_USER != 0;
    let match_uninstalled = flags & MATCH_UNINSTALLED_PACKAGES != 0;
    let available = match_any_user
        || state.installed && (!user_state.is_hidden(package_name) || match_uninstalled);
    // PackageUserStateUtils.isMatch checks either known-package bit, not both. In
    // particular default grants request MATCH_UNINSTALLED_PACKAGES without MATCH_ANY_USER.
    available || system && flags & MATCH_KNOWN_PACKAGES != 0
}

/// PackageUserStateUtils.isMatch's enabled and direct-boot predicates for the same declaration.
/// The caller retains the separate package availability and MATCH_SYSTEM_ONLY checks.
pub fn component_matches_user_state(
    user_state: &PackageUserStateRegistry,
    package_name: &str,
    component: &ManifestComponent,
    application_enabled: bool,
    flags: u32,
) -> bool {
    if !user_state.is_component_enabled_with_flags(
        package_name,
        &component.class_name,
        application_enabled,
        component.enabled,
        flags,
    ) {
        return false;
    }
    flags & MATCH_DIRECT_BOOT_AWARE != 0 && component.direct_boot_aware
        || flags & MATCH_DIRECT_BOOT_UNAWARE != 0 && !component.direct_boot_aware
}

// Index membership equivalent to IntentResolver.queryIntent/register_mime_types. Native
// IntentFilter stores wildcard types as "base/*", whereas Java stores their bare base.
// A package-restricted query uses queryIntentFromList and skips global index cuts entirely.
fn resolver_cut(filter: &native_framework::native_intent::IntentFilter, query: &IntentQuery) -> Option<u8> {
    if query.package_name.is_some() { return Some(0); }
    let mut cut = None;
    if let Some(mime) = query.data.mime_type.as_deref() {
        if let Some((base, subtype)) = mime.split_once('/').filter(|(base, _)| !base.is_empty()) {
            if base == "*" {
                if !filter.mime_types.is_empty()
                    && query.action.as_ref().map_or(false, |action| filter.actions.contains(action)) {
                    cut = Some(0);
                }
            } else {
                for declared in &filter.mime_types {
                    let Some((declared_base, declared_subtype)) = declared.split_once('/') else { continue; };
                    let candidate = if subtype != "*" && declared == mime
                        || subtype == "*" && declared_base == base && declared_subtype != "*" {
                        Some(0)
                    } else if declared_base == base && declared_subtype == "*" {
                        Some(1)
                    } else if declared_base == "*" && declared_subtype == "*" {
                        Some(2)
                    } else { None };
                    if let Some(candidate) = candidate {
                        cut = Some(cut.map_or(candidate, |old: u8| old.min(candidate)));
                    }
                }
            }
        }
    } else if query.data.scheme.is_none() && filter.mime_types.is_empty() && filter.schemes.is_empty()
        && query.action.as_ref().map_or(false, |action| filter.actions.contains(action)) {
        cut = Some(0);
    }
    if cut.is_none() && query.data.scheme.as_ref()
        .map_or(false, |scheme| filter.schemes.contains(scheme)) { cut = Some(3); }
    cut
}

fn project_boolean_metadata(component: &ManifestComponent) -> Vec<(String, Option<bool>)> {
    component.meta_data.iter().map(|(name, value)| {
        let value = match value {
            super::manifest::ManifestMetaDataValue::Boolean(value) => Some(*value),
            _ => None,
        };
        (name.clone(), value)
    }).collect()
}

/// Original ResolvePrioritySorter, also used when Computer combines HOME cross-profile results.
pub fn resolve_priority_order(first: &ResolvedComponent, second: &ResolvedComponent) -> Ordering {
    second
        .priority
        .cmp(&first.priority)
        .then_with(|| second.is_default.cmp(&first.is_default))
        .then_with(|| second.match_value.cmp(&first.match_value))
        .then_with(|| second.system.cmp(&first.system))
        .then_with(|| first.package_name.cmp(&second.package_name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::apps_filter::AppsFilterConfig;
    use super::super::manifest::{PackageManifest, PackageManifestRegistry};
    use super::super::package_list::PackageRegistry;
    use super::super::settings::PackageSettingsRegistry;
    use native_intent::{
        ComponentName, DataAuthority, DataPattern, IntentFilter, PatternKind,
        MATCH_ADJUSTMENT_NORMAL, MATCH_CATEGORY_EMPTY, MATCH_CATEGORY_TYPE,
    };

    fn activity(name: &str, priority: i32, direct_boot_aware: bool) -> ManifestComponent {
        let mut filter = IntentFilter {
            priority,
            ..IntentFilter::default()
        };
        filter.actions.insert("example.ACTION".to_owned());
        filter
            .categories
            .insert("android.intent.category.DEFAULT".to_owned());
        ManifestComponent {
            kind: ComponentKind::Activity,
            class_name: name.to_owned(),
            process_name: "example.target".into(),
            enabled: true,
            direct_boot_aware,
            flags: 0,
            activity_theme_resource_id: 0,
            activity_launch_mode: 0,
            activity_soft_input_mode: 0,
            activity_config_changes: 0x3,
            activity_color_mode: 0,
            activity_ui_options: 0,
            activity_required_display_category: None,
            activity_document_launch_mode: 0,
            activity_max_recents: 8,
            activity_persistable_mode: 0,
            activity_screen_orientation: -1,
            activity_resize_mode: 4,
            activity_lock_task_launch_mode: 0,
            activity_requested_vr_component: None,
            activity_task_affinity: None,
            activity_target_activity: None,
            activity_rotation_animation: -1,
            activity_private_flags: 0,
            activity_icon_resource_id: 0,
            activity_window_layout: None,
            activity_max_aspect_ratio_bits: 0, activity_min_aspect_ratio_bits: 0,
            activity_supports_size_changes: false,
            activity_parent_activity_name: None,
            foreground_service_type: 0,
            service_presentation: None,
            permission: None,
            meta_data: Default::default(),
            label_resource_id: 0,
            non_localized_label: None,
            exported: true,
            visible_to_instant_apps: false,
            authorities: Box::default(),
            provider: None,
            split_name: None,
            attribution_tags: Box::default(),
            intent_filters: vec![filter].into(),
            intent_filter_presentation: vec![Default::default()].into(),
        }
    }

    fn fixture() -> (
        PackageSettingsRegistry,
        PackageManifestRegistry,
        PackageUserStates,
        AppsFilterState,
    ) {
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="android" codePath="/system/framework/framework-res.apk"
                    publicFlags="1" privateFlags="0" userId="1000"/>
                <package name="system.pkg" codePath="/system/app/System"
                    publicFlags="1" privateFlags="0" userId="10001"/>
                <package name="third.pkg" codePath="/data/app/Third"
                    publicFlags="0" privateFlags="0" userId="10002"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let packages = PackageRegistry::parse(
            concat!(
                "android 1000 0 /data/system default:targetSdkVersion=34 none 0 1 0 @system\n",
                "system.pkg 10001 0 /data/user/0/system.pkg default:targetSdkVersion=34 none 0 1 0 @system\n",
                "third.pkg 10002 0 /data/user/0/third.pkg default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        manifests
            .insert(PackageManifest {
                package_name: "android".to_owned(),
                target_sdk_version: 34,
                ..PackageManifest::default()
            })
            .unwrap();
        manifests
            .insert(PackageManifest {
                package_name: "system.pkg".to_owned(),
                target_sdk_version: 34,
                components: vec![activity("system.pkg.High", 10, true)],
                ..PackageManifest::default()
            })
            .unwrap();
        manifests
            .insert(PackageManifest {
                package_name: "third.pkg".to_owned(),
                target_sdk_version: 33,
                components: vec![activity("third.pkg.Low", 1, false)],
                ..PackageManifest::default()
            })
            .unwrap();
        let mut users = PackageUserStates::default();
        users.insert(0, PackageUserStateRegistry::default());
        let apps_filter = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        (settings, manifests, users, apps_filter)
    }

    fn activity_query(flags: u32) -> ComponentQuery {
        ComponentQuery {
            intent: IntentQuery {
                action: Some("example.ACTION".to_owned()),
                ..IntentQuery::default()
            },
            kind: ComponentKind::Activity,
            flags,
            user_id: 0,
            calling_uid: 1000,
        }
    }

    #[test]
    fn applies_direct_boot_default_and_resolve_priority_order() {
        let (settings, manifests, users, apps_filter) = fixture();
        let resolver = ComponentResolver::new(&settings, &manifests, &users, &apps_filter);
        let results = resolver.query(&activity_query(
            MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
        ));
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].class_name, "system.pkg.High");
        assert_eq!(results[1].class_name, "third.pkg.Low");
        assert_eq!(results[0].uid, 10_001);
        assert_eq!(
            results[0].match_value,
            MATCH_CATEGORY_EMPTY + MATCH_ADJUSTMENT_NORMAL
        );

        let aware = resolver.query(&activity_query(
            MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE,
        ));
        assert_eq!(aware.len(), 1);
        assert_eq!(aware[0].class_name, "system.pkg.High");

        // IntentResolver's indexed type cuts precede manifest-first wildcard filters.
        // This changes ResolveInfo priority, which the default-permission handler choice reads.
        let mut manifests = manifests;
        let mut system = manifests.remove("system.pkg").unwrap().as_ref().clone();
        let mut wildcard = system.components[0].intent_filters[0].clone();
        wildcard.add_data_type("audio/*").unwrap();
        wildcard.priority = 40;
        let mut exact = wildcard.clone();
        exact.mime_types.clear();
        exact.add_data_type("audio/mpeg").unwrap();
        exact.priority = 10;
        system.components[0].intent_filters = vec![wildcard, exact].into();
        system.components[0].intent_filter_presentation = vec![Default::default(), Default::default()].into();
        manifests.insert(system).unwrap();
        let resolver = ComponentResolver::new(&settings, &manifests, &users, &apps_filter);
        let mut query = activity_query(MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE);
        query.intent.data.mime_type = Some("audio/mpeg".to_owned());
        let results = resolver.query(&query);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].priority, 10);
        query.intent.data.mime_type = Some("audio/*".to_owned());
        assert_eq!(resolver.query(&query)[0].priority, 10);
        // A package-restricted query uses the original list order, without index cuts.
        query.intent.package_name = Some("system.pkg".to_owned());
        assert_eq!(resolver.query(&query)[0].priority, 40);
        query.intent.package_name = None;
        query.intent.data.mime_type = None;
        query.intent.action = None;
        assert!(resolver.query(&query).is_empty());
    }

    #[test]
    fn disabled_hidden_and_instant_user_state_follow_match_flags() {
        let (settings, mut manifests, mut users, apps_filter) = fixture();
        let mut third = manifests.remove("third.pkg").unwrap().as_ref().clone();
        third.application_enabled = Some(false);
        manifests.insert(third).unwrap();
        let registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="system.pkg" hidden="true"/>
                <pkg name="third.pkg" instant-app="true"/>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        users.insert(0, registry);
        let resolver = ComponentResolver::new(&settings, &manifests, &users, &apps_filter);
        assert!(resolver
            .query(&activity_query(
                MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
            ))
            .is_empty());
        let results = resolver.query(&activity_query(
            MATCH_DEFAULT_ONLY
                | MATCH_DIRECT_BOOT_AWARE
                | MATCH_DIRECT_BOOT_UNAWARE
                | MATCH_UNINSTALLED_PACKAGES
                | MATCH_DISABLED_COMPONENTS
                | MATCH_INSTANT,
        ));
        assert_eq!(results.len(), 2);

        users.insert(0, PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="system.pkg" inst="false"/>
                <pkg name="third.pkg" inst="false"/>
            </package-restrictions>"#.as_slice(),
        ).unwrap());
        let resolver = ComponentResolver::new(&settings, &manifests, &users, &apps_filter);
        let base = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE
            | MATCH_DISABLED_COMPONENTS;
        for (flags, count) in [(0, 0), (MATCH_UNINSTALLED_PACKAGES, 1),
            (MATCH_ANY_USER, 2), (MATCH_KNOWN_PACKAGES, 2)] {
            let results = resolver.query(&activity_query(base | flags));
            assert_eq!(results.len(), count, "flags={flags:#x}");
            if count > 0 { assert_eq!(results[0].package_name, "system.pkg"); }
            let mut explicit = activity_query(base | flags);
            explicit.intent.component = Some(ComponentName::new("system.pkg", "system.pkg.High"));
            assert_eq!(resolver.query(&explicit).len(), usize::from(flags != 0),
                "explicit flags={flags:#x}");
        }
    }

    #[test]
    fn scheme_mime_authority_path_and_categories_match_intent_filter() {
        let mut filter = IntentFilter::default();
        filter
            .actions
            .insert("android.intent.action.VIEW".to_owned());
        filter.categories.insert("example.CATEGORY".to_owned());
        filter.mime_types.push("image/*".to_owned());
        filter.schemes.push("https".to_owned());
        filter.authorities.push(DataAuthority {
            host: "*.example.test".to_owned(),
            port: Some(443),
        });
        filter.paths.push(DataPattern {
            kind: PatternKind::Prefix,
            value: "/images".to_owned(),
        });
        let query = IntentQuery {
            action: Some("android.intent.action.VIEW".to_owned()),
            categories: ["example.CATEGORY".to_owned()].into(),
            data: IntentData {
                mime_type: Some("image/png".to_owned()),
                scheme: Some("https".to_owned()),
                host: Some("sub.example.test".to_owned()),
                port: Some(443),
                path: Some("/images/1".to_owned()),
                scheme_specific_part: Some("//sub.example.test/images/1".to_owned()),
                has_uri: true,
            },
            ..IntentQuery::default()
        };
        assert_eq!(
            intent_filter_match(&filter, &query, false),
            Some(MATCH_CATEGORY_TYPE + MATCH_ADJUSTMENT_NORMAL)
        );
        let mut wrong = query;
        wrong.categories.insert("missing.CATEGORY".to_owned());
        assert_eq!(intent_filter_match(&filter, &wrong, false), None);
    }

    #[test]
    fn explicit_component_bypasses_filter_and_package_restriction_but_keeps_user_policy() {
        let (settings, manifests, mut users, apps_filter) = fixture();
        let resolver = ComponentResolver::new(&settings, &manifests, &users, &apps_filter);
        let mut query = activity_query(MATCH_DIRECT_BOOT_AWARE);
        query.intent.action = Some("does.not.match.filter".to_owned());
        query.intent.package_name = Some("third.pkg".to_owned());
        query.intent.component = Some(ComponentName::new("system.pkg", "system.pkg.High"));
        let result = resolver.query(&query);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].class_name, "system.pkg.High");
        assert_eq!(result[0].priority, 0);
        assert_eq!(result[0].match_value, 0);

        users.insert(
            0,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions>
                    <pkg name="system.pkg" hidden="true"/>
                </package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        let resolver = ComponentResolver::new(&settings, &manifests, &users, &apps_filter);
        assert!(resolver.query(&query).is_empty());
    }
}

/// Original PackageInfoUtils.updateApplicationInfo effective enabled field. Both
/// ActivityInfo generation and existing LauncherApps generation use this same policy.
pub fn application_info_enabled(state: &PackageUserStateRegistry, name: &str,
    manifest_enabled: bool, flags: u32) -> bool {
    match state.enabled_state(name) {
        1 => true, 2 | 3 => false, 4 => flags & MATCH_DISABLED_UNTIL_USED_COMPONENTS != 0,
        _ => manifest_enabled,
    }
}
