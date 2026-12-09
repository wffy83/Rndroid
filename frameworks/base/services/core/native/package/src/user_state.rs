// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Per-user Package state persisted in `users/<id>/package-restrictions.xml`.
//!
//! The Package query surface needs installed and instant-app state before it may expose an
//! `ApplicationInfo`, `PackageInfo`, installer, signer, or UID name to a caller. Android 14 writes
//! this file as ABX and accepts text XML while upgrading.

use super::abx::{AttributeValue, Element, Event, Writer};
use super::android_collections::insert_array_order;
use super::settings::PreservedAttributes;
use std::sync::Arc;
use super::resilient::{ReadOutcome, ResilientFileSet, ResilientReadError, WriteOutcome};
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Cursor, Read, Write};
use std::path::Path;
use xml::reader::{EventReader, XmlEvent};

const ABX_MAGIC: &[u8; 4] = b"ABX\0";
const PACKAGE_RESTRICTIONS_MODE: u32 = 0o660;
const MAX_PRESERVED_DEPTH: usize = 64;

/// `PackageManager.COMPONENT_ENABLED_STATE_DEFAULT`.
pub const COMPONENT_ENABLED_STATE_DEFAULT: i32 = 0;
/// `PackageManager.COMPONENT_ENABLED_STATE_ENABLED`.
pub const COMPONENT_ENABLED_STATE_ENABLED: i32 = 1;
/// `PackageManager.COMPONENT_ENABLED_STATE_DISABLED`.
pub const COMPONENT_ENABLED_STATE_DISABLED: i32 = 2;
/// `PackageManager.COMPONENT_ENABLED_STATE_DISABLED_USER`.
pub const COMPONENT_ENABLED_STATE_DISABLED_USER: i32 = 3;
/// `PackageManager.COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED`.
pub const COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED: i32 = 4;

/// The three states accepted by PackageSetting's component mutators. Package-level
/// DISABLED_USER/UNTIL_USED are not component transitions; PMS handles those separately.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComponentEnabledState {
    /// Remove both explicit overrides and use the manifest.
    Default,
    /// Explicitly enable, removing an explicit disable first.
    Enabled,
    /// Explicitly disable, removing an explicit enable first.
    Disabled,
}

/// The per-user Package facts consumed by Native Package and AppOps queries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageUserState {
    /// Whether this package is installed for the user.
    pub installed: bool,
    /// Whether this installation is an instant app.
    pub instant_app: bool,
    /// Whether at least one Package-owned suspend parameter applies to this package.
    pub suspended: bool,
    /// Whether this user installation is a virtual preload.
    pub virtual_preload: bool,
    /// `PackageUserStateInternal.getFirstInstallTimeMillis()` for this exact Android user.
    /// Zero preserves AOSP's unknown/pre-migration value.
    pub first_install_time_millis: i64,
    /// Persisted `PackageUserState.getCeDataInode()` for this exact Android user.
    ///
    /// A zero value keeps Android's unknown-inode fallback for old restrictions records.  The
    /// value is Package-owned and is required when `AppDataHelper` later destroys this user's
    /// CE namespace during an uninstall.
    pub ce_data_inode: i64,
}

impl Default for PackageUserState {
    fn default() -> Self {
        Self {
            installed: true,
            instant_app: false,
            suspended: false,
            virtual_preload: false,
            first_install_time_millis: 0,
            ce_data_inode: 0,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ComponentPresentationOverride {
    label: Option<Vec<u16>>,
    icon: Option<i32>,
}

/// Immutable state for one Android user.
#[derive(Clone, Debug, Default)]
pub struct PackageUserStateRegistry {
    states: BTreeMap<String, PackageUserState>,
    // PackageUserStateImpl's transient OverlayPaths, rebuilt by OMS, never restrictions XML.
    overlay_states: BTreeMap<String, PackageOverlayState>,
    component_states: BTreeMap<String, PackageComponentState>,
    // PackageUserStateImpl.mComponentLabelIconOverrideMap is transient.
    component_presentations: BTreeMap<String, BTreeMap<String, ComponentPresentationOverride>>,
    root_attributes: BTreeMap<String, AttributeValue>,
    // Read-only Computer and overlay snapshots share the original preserved XML.
    // The first restrictions mutation detaches this owner's complete document.
    contents: Arc<Vec<PreservedContent>>,
    // Matching projection of the same Settings-owned persistent records. Their complete XML
    // remains in contents for lossless writes; no component/preference authority moves here.
    persistent_preferred_matches: Vec<(bool, native_framework::native_intent::IntentFilter)>,
    // Query projection of these same preserved Settings records, in resolver insertion order.
    // Complete owner/access-control XML remains in contents; no routing authority moves here.
    cross_profile_matches: Vec<CrossProfileIntentFilterRecord>,
}

/// The original CrossProfileIntentFilter fields used by Package's HOME query. This immutable
/// projection borrows no User state and grants no permission to modify the preserved filter.
#[derive(Clone, Debug)]
pub struct CrossProfileIntentFilterRecord {
    /// Original target user, including USER_NULL for a missing XML attribute.
    pub target_user_id: i32,
    /// SKIP_CURRENT_PROFILE, ONLY_IF_NO_MATCH_FOUND and chained-resolution flags.
    pub flags: u32,
    filter: native_framework::native_intent::IntentFilter,
}

/// API-34 OverlayPaths value carried by ApplicationInfo, not OverlayManager authority.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OverlayPaths {
    resource_dirs: Vec<String>,
    overlay_paths: Vec<String>,
}

impl OverlayPaths {
    /// APK-only resourceDirs, in builder order.
    pub fn resource_dirs(&self) -> &[String] { &self.resource_dirs }
    /// Combined APK and non-APK overlayPaths, in builder order.
    pub fn overlay_paths(&self) -> &[String] { &self.overlay_paths }
    /// Original empty-path equivalence used by PackageUserStateImpl setters.
    pub fn is_empty(&self) -> bool {
        self.resource_dirs.is_empty() && self.overlay_paths.is_empty()
    }
    /// OverlayPaths.Builder.addApkPath preserves first occurrence in both lists.
    pub fn add_apk_path(&mut self, path: String) {
        if !self.resource_dirs.contains(&path) { self.resource_dirs.push(path.clone()); }
        if !self.overlay_paths.contains(&path) { self.overlay_paths.push(path); }
    }
    /// Original addNonApkPath does not deduplicate until addAll composes the paths.
    pub fn add_non_apk_path(&mut self, path: String) { self.overlay_paths.push(path); }
    /// OverlayPaths.Builder.addAll independently deduplicates both lists.
    pub fn add_all(&mut self, other: &Self) {
        for path in &other.resource_dirs {
            if !self.resource_dirs.contains(path) { self.resource_dirs.push(path.clone()); }
        }
        for path in &other.overlay_paths {
            if !self.overlay_paths.contains(path) { self.overlay_paths.push(path.clone()); }
        }
    }
}

#[derive(Clone, Debug, Default)]
struct PackageOverlayState {
    paths: Option<OverlayPaths>,
    library_paths: Option<BTreeMap<String, OverlayPaths>>,
    library_order: Vec<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct PackageComponentState {
    enabled_state: i32,
    enabled_components: Vec<String>,
    disabled_components: Vec<String>,
    hidden: bool,
    stopped: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum PreservedContent {
    Element(PreservedElement),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
struct PreservedElement {
    name: String,
    attributes: PreservedAttributes,
    contents: Vec<PreservedContent>,
}

fn preferred_filter(item: &PreservedElement) -> Option<native_framework::native_intent::IntentFilter> {
    let filter_element = item.contents.iter().find_map(|child| match child {
        PreservedContent::Element(child) if child.name == "filter" => Some(child),
        _ => None,
    })?;
    let mut filter = native_framework::native_intent::IntentFilter::default();
    for child in &filter_element.contents {
        let PreservedContent::Element(child) = child else { continue; };
        // The same owner parser already uses read_xml_match_field for persistent records. A
        // malformed field is rejected as a malformed preferred resolver row, not reinterpreted
        // by the Home consumer. Unknown tags are ignored by the original IntentFilter reader.
        if filter.read_xml_match_field(&child.name, |name|
            child.attributes.get(name).and_then(AttributeValue::as_string)).is_err() {
            return None;
        }
    }
    Some(filter)
}

fn preferred_match_attribute(value: &AttributeValue) -> Option<i32> {
    match value {
        AttributeValue::Int(value) => Some(*value),
        // TypedXmlPullParser.getAttributeIntHex parses legacy text XML in base 16, even when
        // no `0x` prefix appears. AttributeValue::as_i32 would incorrectly use decimal.
        AttributeValue::String(value) => i32::from_str_radix(
            value.strip_prefix("0x").unwrap_or(value), 16).ok(),
        AttributeValue::Utf16(value) => String::from_utf16(value).ok()
            .and_then(|value| i32::from_str_radix(
                value.strip_prefix("0x").unwrap_or(&value), 16).ok()),
        _ => None,
    }
}

fn read_preferred_activity(
    outer_index: usize,
    item_index: usize,
    content: &PreservedContent,
) -> Option<PreferredActivityRecord> {
    use native_framework::native_intent::ComponentName;

    let PreservedContent::Element(item) = content else { return None; };
    if item.name != "item" {
        return None;
    }
    let component = ComponentName::unflatten(&item.attributes.get("name")?.as_string()?)?;
    let filter = preferred_filter(item)?;
    let count = usize::try_from(
        item.attributes.get("set").and_then(AttributeValue::as_i32).unwrap_or(0)
    ).ok()?;
    let set: Option<Vec<_>> = item.contents.iter().filter_map(|child| match child {
        PreservedContent::Element(child) if child.name == "set" => Some(child),
        _ => None,
    }).map(|child| ComponentName::unflatten(&child.attributes.get("name")?.as_string()?))
        .collect();
    let set = set?;
    if set.len() != count {
        return None;
    }
    Some(PreferredActivityRecord {
        outer_index,
        item_index,
        component,
        filter,
        match_category: item.attributes.get("match").and_then(preferred_match_attribute)
            .unwrap_or(0),
        always: item.attributes.get("always").and_then(AttributeValue::as_bool)
            .unwrap_or(true),
        set,
    })
}

fn named_preferred_element(tag: &str, name: String) -> PreservedContent {
    PreservedContent::Element(PreservedElement {
        name: tag.to_owned(),
        attributes: BTreeMap::from([("name".to_owned(), AttributeValue::String(name))]).into(),
        contents: Vec::new(),
    })
}

/// One Settings-owned preferred resolver row. Its filter and candidate set are read from the
/// same preserved restrictions document used for writes; this is only a query projection.
#[derive(Clone, Debug)]
pub struct PreferredActivityRecord {
    /// Position of the selected resolver element in this document.
    pub outer_index: usize,
    /// Position of its item in the resolver.
    pub item_index: usize,
    /// Chosen component identity.
    pub component: native_framework::native_intent::ComponentName,
    /// Matched IntentFilter, retained to reject stale mutation targets.
    pub filter: native_framework::native_intent::IntentFilter,
    /// PreferredComponent.mMatch after category masking.
    pub match_category: i32,
    /// PreferredComponent.mAlways.
    pub always: bool,
    /// Original preferred candidate identities, in persisted order.
    pub set: Vec<native_framework::native_intent::ComponentName>,
}
/// PreferredActivityHelper's two in-place resolver updates after a changed candidate set.
pub enum PreferredActivityMutation {
    /// Retain the chosen always-preference with only the still-present candidates.
    RefreshSet(Vec<native_framework::native_intent::ComponentName>),
    /// Re-add the filter as a last-chosen (non-always) entry with no candidate set.
    LastChosen,
}

/// Immutable per-user Package state snapshot. User existence remains owned by UserManager and is
/// supplied explicitly when that owner publishes a new snapshot.
#[derive(Clone, Debug, Default)]
pub struct PackageUserStates {
    users: Arc<BTreeMap<u32, Arc<PackageUserStateRegistry>>>,
}

impl PackageUserStates {
    /// Records a known user and its validated restrictions (empty means first-boot defaults).
    pub fn insert(&mut self, user_id: u32, registry: PackageUserStateRegistry) {
        Arc::make_mut(&mut self.users).insert(user_id, Arc::new(registry));
    }

    /// Removes a deleted Android user.
    pub fn remove(&mut self, user_id: u32) {
        Arc::make_mut(&mut self.users).remove(&user_id);
    }

    /// Whether UserManager currently exposes this user.
    pub fn contains_user(&self, user_id: u32) -> bool {
        self.users.contains_key(&user_id)
    }

    /// Returns package state only for a currently known user.
    pub fn state(&self, user_id: u32, package_name: &str) -> Option<PackageUserState> {
        self.users
            .get(&user_id)
            .map(|registry| registry.state(package_name))
    }

    /// PackageUserStateUtils.isAvailable for queries without MATCH_ANY_USER or
    /// MATCH_UNINSTALLED_PACKAGES, including ordinary PackageInfo/ApplicationInfo metadata.
    /// Hidden is persisted in this same user's restrictions, independently of installed.
    pub fn is_available_for_installed_query(&self, user_id: u32, package_name: &str) -> bool {
        self.users.get(&user_id).map_or(false, |registry| {
            registry.state(package_name).installed && !registry.is_hidden(package_name)
        })
    }

    pub(crate) fn component_presentation(&self, user: u32, package: &str, class: &str,
        original_label: Option<&str>, original_icon: i32) -> (Option<Vec<u16>>, i32) {
        let presentation = self.registry(user)
            .and_then(|registry| registry.component_presentation_override(package, class));
        let label = presentation.and_then(|value| value.label.clone())
            .or_else(|| original_label.map(|label| label.encode_utf16().collect()));
        let icon = presentation.and_then(|value| value.icon).unwrap_or(original_icon);
        (label, icon)
    }

    pub(crate) fn clear_component_presentations_after_replace(&mut self, package: &str) {
        for user in Arc::make_mut(&mut self.users).values_mut() {
            if user.component_presentations.contains_key(package) {
                Arc::make_mut(user).clear_component_presentations(package);
            }
        }
    }

    /// Known Android user IDs in stable order.
    pub fn user_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.users.keys().copied()
    }

    /// Exact restrictions document for one known user.
    pub fn registry(&self, user_id: u32) -> Option<&PackageUserStateRegistry> {
        self.users.get(&user_id).map(Arc::as_ref)
    }

    /// Mutable access used only by PackageManager's owner-side transaction lock.
    ///
    /// Cross-owner consumers receive immutable snapshots and cannot call this without already
    /// holding PackageManager's mutation authority.
    pub fn registry_mut(&mut self, user_id: u32) -> Option<&mut PackageUserStateRegistry> {
        Arc::make_mut(&mut self.users).get_mut(&user_id).map(Arc::make_mut)
    }

    pub(crate) fn is_installed_for_any_user(&self, package_name: &str) -> bool {
        self.users
            .values()
            .any(|registry| registry.state(package_name).installed)
    }
}

impl PackageUserStateRegistry {
    fn component_presentation_override(&self, package: &str, class: &str)
        -> Option<&ComponentPresentationOverride> {
        self.component_presentations.get(package)?.get(class)
    }

    pub(crate) fn set_component_presentation(&mut self, package: &str, class: &str,
        label: Option<Vec<u16>>, icon: Option<i32>) -> bool {
        let old = self.component_presentation_override(package, class);
        if old.and_then(|value| value.label.as_ref()) == label.as_ref()
            && old.and_then(|value| value.icon) == icon {
            return false;
        }
        if label.is_none() && icon.is_none() {
            if let Some(components) = self.component_presentations.get_mut(package) {
                components.remove(class);
                if components.is_empty() { self.component_presentations.remove(package); }
            }
        } else {
            self.component_presentations.entry(package.to_owned()).or_default().insert(
                class.to_owned(), ComponentPresentationOverride { label, icon });
        }
        true
    }

    pub(crate) fn clear_component_presentations(&mut self, package: &str) -> bool {
        self.component_presentations.remove(package).is_some()
    }

    fn preferred_activity_rows(&self) -> impl Iterator<Item = PreferredActivityRecord> + '_ {
        self.contents.iter().enumerate().filter_map(|(outer_index, content)| match content {
            PreservedContent::Element(element) if element.name == "preferred-activities" =>
                Some((outer_index, element)),
            _ => None,
        }).flat_map(|(outer_index, resolver)| {
            resolver.contents.iter().enumerate().filter_map(move |(item_index, content)| {
                read_preferred_activity(outer_index, item_index, content)
            })
        })
    }

    /// PreferredIntentResolver.queryIntent's matching rows in persisted order. Invalid component
    /// or set identities are ignored just as Settings' PreferredActivity reader rejects them;
    /// the preserved document remains untouched for its normal writer/recovery path.
    pub fn preferred_activity_records(&self,
        query: &native_framework::native_intent::IntentQuery, default_only: bool) -> Vec<PreferredActivityRecord> {
        self.preferred_activity_rows()
            .filter(|record| record.filter.match_query_result(query, default_only) >= 0)
            .collect()
    }

    /// PreferredActivityHelper.replacePreferredActivity for RoleController's filters.
    /// Reads and updates the same restrictions section used by the preferred resolver.
    pub fn replace_role_preferred_activity(
        &mut self,
        filter: &native_framework::native_intent::IntentFilter,
        match_category: i32,
        candidates: &[native_framework::native_intent::ComponentName],
        component: &native_framework::native_intent::ComponentName,
    ) -> Result<bool, String> {
        let count = i32::try_from(candidates.len())
            .map_err(|_| "preferred set too large".to_owned())?;
        if filter.actions.len() != 1
            || filter.schemes.len() > 1
            || !filter.mime_types.is_empty()
            || !filter.authorities.is_empty()
            || !filter.paths.is_empty()
            || !filter.scheme_specific_parts.is_empty()
        {
            return Err("invalid RoleController preferred filter".to_owned());
        }
        // IntentFilter.filterEquals compares membership rather than insertion order or priority.
        let matches = |record: &PreferredActivityRecord| {
            let existing = &record.filter;
            existing.actions.len() == 1
                && filter.actions.iter().all(|action| existing.actions.contains(action))
                && existing.categories.len() == filter.categories.len()
                && filter.categories.iter().all(|category| existing.categories.contains(category))
                && existing.schemes == filter.schemes
                && existing.mime_types.is_empty()
                && existing.authorities.is_empty()
                && existing.paths.is_empty()
        };
        let resolver_index = self.contents.iter().position(|content| matches!(content,
            PreservedContent::Element(element) if element.name == "preferred-activities"));
        let exact: Vec<_> = self.preferred_activity_rows().filter(matches).collect();
        let match_category = match_category & 0x0fff_0000;
        if let [record] = exact.as_slice() {
            if record.always && record.component == *component
                && record.match_category == match_category
                && record.set.len() == candidates.len()
                && !record.set.is_empty()
                && candidates.iter().all(|candidate| record.set.contains(candidate))
            {
                return Ok(false);
            }
        }
        let contents = Arc::make_mut(&mut self.contents);
        // Remove in reverse document order so each captured item index remains valid.
        for record in exact.iter().rev() {
            let PreservedContent::Element(resolver) = &mut contents[record.outer_index] else {
                unreachable!("validated preferred resolver");
            };
            resolver.contents.remove(record.item_index);
        }
        let resolver_index = resolver_index.unwrap_or_else(|| {
            contents.push(PreservedContent::Element(PreservedElement {
                name: "preferred-activities".to_owned(),
                attributes: PreservedAttributes::default(),
                contents: Vec::new(),
            }));
            contents.len() - 1
        });
        let PreservedContent::Element(resolver) = &mut contents[resolver_index] else {
            unreachable!("validated preferred resolver");
        };
        let mut children: Vec<_> = candidates.iter().map(|candidate| {
            named_preferred_element("set", candidate.flatten_to_short_string())
        }).collect();
        let filter_children = filter.actions.iter().map(|action| ("action", action))
            .chain(filter.categories.iter().map(|category| ("cat", category)))
            .chain(filter.schemes.iter().map(|scheme| ("scheme", scheme)))
            .map(|(tag, value)| named_preferred_element(tag, value.to_owned()))
            .collect();
        children.push(PreservedContent::Element(PreservedElement {
            name: "filter".to_owned(),
            attributes: PreservedAttributes::default(),
            contents: filter_children,
        }));
        resolver.contents.push(PreservedContent::Element(PreservedElement {
            name: "item".to_owned(),
            attributes: BTreeMap::from([
                ("name".to_owned(), AttributeValue::String(component.flatten_to_short_string())),
                ("match".to_owned(), AttributeValue::String(format!("{match_category:x}"))),
                ("always".to_owned(), AttributeValue::Boolean(true)),
                ("set".to_owned(), AttributeValue::Int(count)),
            ]).into(),
            contents: children,
        }));
        Ok(true)
    }

    /// PersistentPreferredIntentResolver.queryIntent's matching component identities, in row
    /// order. The same preserved restrictions document remains the sole state authority.
    pub fn persistent_preferred_activity_components(&self,
        query: &native_framework::native_intent::IntentQuery, default_only: bool)
        -> Vec<native_framework::native_intent::ComponentName> {
        self.contents.iter().filter_map(|content| match content {
            PreservedContent::Element(element) if element.name == "persistent-preferred-activities" =>
                Some(element),
            _ => None,
        }).flat_map(|resolver| resolver.contents.iter()).filter_map(|content| {
            let PreservedContent::Element(item) = content else { return None; };
            if item.name != "item" { return None; }
            let component = native_framework::native_intent::ComponentName::unflatten(
                &item.attributes.get("name")?.as_string()?)?;
            let filter = preferred_filter(item)?;
            (filter.match_query_result(query, default_only) >= 0).then_some(component)
        }).collect()
    }

    /// PackageUserState.getInstallReason, only needed when PreferredComponent.sameSet inspects
    /// an already selected candidate; no second per-user package state is introduced.
    pub fn preferred_install_reason(&self, package_name: &str) -> i32 {
        self.contents.iter().filter_map(|content| match content {
            PreservedContent::Element(element) if element.name == "pkg"
                && element.attributes.get("name").and_then(AttributeValue::as_string)
                    .as_deref() == Some(package_name) =>
                Some(element.attributes.get("install-reason")
                    .and_then(AttributeValue::as_i32).unwrap_or(0)),
            _ => None,
        }).last().unwrap_or(0)
    }

    /// Original PackageUserState.getSplashScreenTheme from this user's last parsed
    /// package restriction. Null/absent stays null; present UTF-16 units are preserved.
    pub fn splash_screen_theme(&self, package_name: &str) -> Option<Vec<u16>> {
        self.contents.iter().rev().find_map(|content| match content {
            PreservedContent::Element(element) if element.name == "pkg"
                && element.attributes.get("name").and_then(AttributeValue::as_string)
                    .as_deref() == Some(package_name) =>
                Some(element.attributes.get("splash-screen-theme")),
            _ => None,
        }).flatten().and_then(AttributeValue::as_utf16)
    }

    /// ComputerEngine.getHarmfulAppWarning reads this user's last parsed `<pkg>` restriction,
    /// not ApplicationInfo or an ATMS cache. Keep a present non-scalar UTF-16 attribute distinct
    /// from null until a code-unit-preserving CharSequence transport is available.
    pub fn harmful_app_warning(&self, package_name: &str) -> Result<Option<String>, String> {
        let attribute = self.contents.iter().rev().find_map(|content| match content {
            PreservedContent::Element(element) if element.name == "pkg"
                && element.attributes.get("name").and_then(AttributeValue::as_string)
                    .as_deref() == Some(package_name) =>
                Some(element.attributes.get("harmful-app-warning")),
            _ => None,
        }).flatten();
        match attribute {
            None | Some(AttributeValue::Null) => Ok(None),
            Some(value) => value.as_string().map(Some).ok_or_else(|| format!(
                "harmful-app-warning for {package_name} contains unpaired UTF-16 units")),
        }
    }

    /// Mutates the same Settings restrictions owner under PMS mLock. The caller must have
    /// selected a record from this generation and schedules the original restrictions write.
    pub fn mutate_preferred_activity(&mut self, record: &PreferredActivityRecord,
        mutation: PreferredActivityMutation) -> Result<(), String> {
        if let PreferredActivityMutation::RefreshSet(components) = &mutation {
            if components.len() > i32::MAX as usize {
                return Err("preferred set too large".to_owned());
            }
        }
        let parent = match Arc::make_mut(&mut self.contents).get_mut(record.outer_index) {
            Some(PreservedContent::Element(parent)) if parent.name == "preferred-activities" =>
                parent,
            _ => return Err("preferred activity resolver changed before update".to_owned()),
        };
        let same_record = match parent.contents.get(record.item_index) {
            Some(PreservedContent::Element(item)) if item.name == "item" => {
                let current = item.attributes.get("name").and_then(AttributeValue::as_string)
                    .and_then(|name| native_framework::native_intent::ComponentName::unflatten(&name));
                current.as_ref() == Some(&record.component)
                    && preferred_filter(item).as_ref() == Some(&record.filter)
            }
            _ => false,
        };
        if !same_record {
            return Err("preferred activity record changed before update".to_owned());
        }
        let PreservedContent::Element(mut item) = parent.contents.remove(record.item_index)
        else { unreachable!("validated preferred item") };
        item.contents.retain(|child| !matches!(child,
            PreservedContent::Element(element) if element.name == "set"));
        match mutation {
            PreferredActivityMutation::RefreshSet(components) => {
                item.attributes.insert("set".to_owned(), AttributeValue::Int(components.len() as i32));
                let insert_at = item.contents.iter().position(|child| matches!(child,
                    PreservedContent::Element(element) if element.name == "filter"))
                    .unwrap_or(item.contents.len());
                for (index, component) in components.into_iter().enumerate() {
                    item.contents.insert(insert_at + index,
                        named_preferred_element("set", component.flatten_to_short_string()));
                }
            }
            PreferredActivityMutation::LastChosen => {
                item.attributes.insert("always".to_owned(), AttributeValue::Boolean(false));
                item.attributes.insert("set".to_owned(), AttributeValue::Int(0));
            }
        }
        parent.contents.push(PreservedContent::Element(item));
        Ok(())
    }
    /// Direct per-user overlay paths, excluding overlays inherited from shared libraries.
    pub fn overlay_paths(&self, package: &str) -> Option<&OverlayPaths> {
        self.overlay_states.get(package).and_then(|state| state.paths.as_ref())
    }

    /// Per-user paths for a particular shared-library dependency.
    pub fn shared_library_overlay_paths(&self, package: &str, library: &str)
        -> Option<&OverlayPaths>
    {
        self.overlay_states.get(package).and_then(|state| state.library_paths.as_ref())
            .and_then(|paths| paths.get(library))
    }

    /// PackageUserStateImpl.getAllOverlayPaths, including ArrayMap library iteration order.
    pub fn all_overlay_paths(&self, package: &str) -> Option<OverlayPaths> {
        let state = self.overlay_states.get(package)?;
        if state.paths.is_none() && state.library_paths.is_none() { return None; }
        let mut result = OverlayPaths::default();
        if let Some(paths) = &state.paths { result.add_all(paths); }
        if let Some(libraries) = &state.library_paths {
            for name in &state.library_order {
                if let Some(paths) = libraries.get(name) { result.add_all(paths); }
            }
        }
        Some(result)
    }

    /// Owner-side transient mutation; null and empty are equivalent for the direct paths.
    pub fn set_overlay_paths(&mut self, package: &str, paths: Option<OverlayPaths>) -> bool {
        let current = self.overlay_paths(package);
        if current == paths.as_ref()
            || (current.is_none() && paths.as_ref().map_or(false, OverlayPaths::is_empty))
            || (paths.is_none() && current.map_or(false, OverlayPaths::is_empty))
        { return false; }
        self.overlay_states.entry(package.to_owned()).or_default().paths = paths;
        true
    }

    /// Owner-side shared-library mutation, retaining original null/empty removal semantics.
    pub fn set_shared_library_overlay_paths(&mut self, package: &str, library: &str,
        paths: Option<OverlayPaths>) -> bool
    {
        let state = self.overlay_states.entry(package.to_owned()).or_default();
        let libraries = state.library_paths.get_or_insert_with(BTreeMap::new);
        if libraries.get(library) == paths.as_ref() { return false; }
        if paths.as_ref().map_or(true, OverlayPaths::is_empty) {
            state.library_order.retain(|name| name != library);
            libraries.remove(library).is_some()
        } else {
            insert_array_order(&mut state.library_order, library.to_owned());
            libraries.insert(library.to_owned(), paths.expect("nonempty paths"));
            true
        }
    }

    /// ComputerEngine's pre-resolution camera exception. This does not select an activity or
    /// require that the preferred component still exists: AOSP asks only whether a matching
    /// persistent filter was set by DPM, before adding MATCH_SYSTEM_ONLY.
    pub fn is_implicit_camera_preferred_by_dpm(&self, intent: &native_framework::native_intent::Intent,
        flags: u32) -> bool {
        if !intent.is_implicit_image_capture_intent() { return false; }
        let query = intent.query();
        self.persistent_preferred_matches.iter().any(|(by_dpm, filter)|
            *by_dpm && filter.match_query_result(&query,
                flags & super::component_resolver::MATCH_DEFAULT_ONLY != 0) >= 0)
    }

    /// CrossProfileIntentResolver.queryIntent(intent, type, false, user) membership.
    /// Unrelated persisted filters do not become dependencies of this intent query.
    pub fn has_matching_cross_profile_filter(&self, intent: &native_framework::native_intent::IntentQuery) -> bool {
        self.matching_cross_profile_filters(intent).next().is_some()
    }

    /// CrossProfileIntentResolver deliberately preserves insertion order rather than sorting
    /// matches by priority. These are the same records used by the membership query above.
    pub fn matching_cross_profile_filters<'a>(&'a self,
        intent: &'a native_framework::native_intent::IntentQuery)
        -> impl Iterator<Item = &'a CrossProfileIntentFilterRecord> {
        self.cross_profile_matches.iter().filter(move |record|
            record.filter.match_query_result(intent, false) >= 0)
    }

    /// Component identities in the Settings-owned preferred-activity records. The filter and
    /// candidate set remain in this same restrictions authority; this does not create a resolver.
    /// Unrecognized records are left to their reader rather than treated as dangling components.
    pub fn preferred_activity_components(&self) -> Vec<native_framework::native_intent::ComponentName> {
        self.contents
            .iter()
            .filter_map(|content| match content {
                PreservedContent::Element(element) if element.name == "preferred-activities" => {
                    Some(element)
                }
                _ => None,
            })
            .flat_map(|element| &element.contents)
            .filter_map(|content| match content {
                PreservedContent::Element(element) if element.name == "item" => element
                    .attributes
                    .get("name")
                    .and_then(AttributeValue::as_string)
                    .and_then(|name| native_framework::native_intent::ComponentName::unflatten(&name)),
                _ => None,
            })
            .collect()
    }

    /// Settings.clearPackagePreferredActivities' package-removal predicate. Only ordinary
    /// "always" entries are removed; recent choices, persistent and cross-profile entries stay.
    pub fn clear_boot_package_preferred_activities(&mut self, package_name: &str) -> bool {
        let mut changed = false;
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(element) = content else { continue; };
            if element.name != "preferred-activities" { continue; }
            element.contents.retain(|content| {
                let PreservedContent::Element(item) = content else { return true; };
                let matches = item.name == "item"
                    && item.attributes.get("name").and_then(AttributeValue::as_string)
                        .and_then(|name| native_framework::native_intent::ComponentName::unflatten(&name))
                        .map_or(false, |component| component.package_name() == package_name)
                    && item.attributes.get("always").and_then(AttributeValue::as_bool)
                        .unwrap_or(true);
                changed |= matches;
                !matches
            });
        }
        changed
    }

    /// Whether Settings has a preferred resolver for this user, including an empty one.
    pub fn has_preferred_activity_resolver(&self) -> bool {
        self.contents.iter().any(|content| matches!(content,
            PreservedContent::Element(element) if element.name == "preferred-activities"))
    }

    /// Removes all preferred filters for one dangling component, leaving persistent preferred
    /// activities, cross-profile filters, unrelated restrictions, and retained filter data intact.
    pub fn remove_preferred_activity(&mut self, component: &native_framework::native_intent::ComponentName) {
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(element) = content else { continue; };
            if element.name != "preferred-activities" {
                continue;
            }
            element.contents.retain(|content| {
                let PreservedContent::Element(item) = content else { return true; };
                item.name != "item"
                    || item
                        .attributes
                        .get("name")
                        .and_then(AttributeValue::as_string)
                        .and_then(|name| native_framework::native_intent::ComponentName::unflatten(&name))
                        .as_ref()
                        != Some(component)
            });
        }
    }

    /// Reads an individual ABX or legacy text restrictions file without recovery.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, UserStateLoadError> {
        Self::parse(std::fs::File::open(path)?)
    }

    /// Runs PackageManager's destructive backup/main/reserve recovery state machine.
    pub fn load_resilient(
        system_dir: impl AsRef<Path>,
        user_id: u32,
    ) -> Result<ReadOutcome<Self>, ResilientReadError> {
        ResilientFileSet::package_restrictions(system_dir, user_id).read_with(Self::parse)
    }

    /// Parses a complete per-user restrictions stream.
    pub fn parse(mut reader: impl Read) -> Result<Self, UserStateLoadError> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        if bytes.starts_with(ABX_MAGIC) {
            parse_abx(&bytes)
        } else {
            parse_text_xml(&bytes)
        }
    }

    /// Replaces the install/instant state of one package while preserving suspension and every
    /// unrelated attribute and nested Package restriction owned by other APIs.
    pub fn set_state(
        &mut self,
        package_name: impl Into<String>,
        mut state: PackageUserState,
    ) -> Result<(), UserStateMutationError> {
        let package_name = package_name.into();
        if package_name.is_empty() {
            return Err(UserStateMutationError("empty package name".to_owned()));
        }

        let existing = Arc::make_mut(&mut self.contents).iter_mut().rev().find_map(|content| {
            let PreservedContent::Element(element) = content else {
                return None;
            };
            (element.name == "pkg"
                && element
                    .attributes
                    .get("name")
                    .and_then(AttributeValue::as_string)
                    .as_deref()
                    == Some(package_name.as_str()))
            .then_some(element)
        });
        let component_state;
        if let Some(element) = existing {
            apply_query_state(element, state);
            state = state_from_preserved_package(element);
            component_state = component_state_from_preserved_package(element);
        } else {
            let mut element = PreservedElement {
                name: "pkg".to_owned(),
                attributes: (BTreeMap::from([(
                    "name".to_owned(),
                    AttributeValue::String(package_name.clone()),
                )])).into(),
                contents: Vec::new(),
            };
            apply_query_state(&mut element, state);
            state = state_from_preserved_package(&element);
            component_state = component_state_from_preserved_package(&element);
            Arc::make_mut(&mut self.contents).push(PreservedContent::Element(element));
        }
        self.states.insert(package_name.clone(), state);
        self.component_states.insert(package_name, component_state);
        Ok(())
    }

    /// Applies `PackageManagerService.setPackageStoppedState` to one package record.
    ///
    /// The restrictions document omits false `stopped`/`nl` values. Android clears
    /// `notLaunched` only when the stopped bit actually changes, including a transition to the
    /// stopped state. The boolean result tells PackageManager whether persistence is required.
    pub fn set_stopped_state(
        &mut self,
        package_name: impl Into<String>,
        stopped: bool,
    ) -> Result<bool, UserStateMutationError> {
        let package_name = package_name.into();
        if package_name.is_empty() {
            return Err(UserStateMutationError("empty package name".to_owned()));
        }

        let existing = Arc::make_mut(&mut self.contents).iter_mut().rev().find_map(|content| {
            let PreservedContent::Element(element) = content else {
                return None;
            };
            (element.name == "pkg"
                && element
                    .attributes
                    .get("name")
                    .and_then(AttributeValue::as_string)
                    .as_deref()
                    == Some(package_name.as_str()))
            .then_some(element)
        });
        let current_stopped = existing.as_ref().map_or(false, |element| {
            element
                .attributes
                .get("stopped")
                .and_then(AttributeValue::as_bool)
                .unwrap_or(false)
        });
        if current_stopped == stopped {
            return Ok(false);
        }

        let element = if let Some(element) = existing {
            element
        } else {
            Arc::make_mut(&mut self.contents).push(PreservedContent::Element(PreservedElement {
                    name: "pkg".to_owned(),
                    attributes: (BTreeMap::from([(
                        "name".to_owned(),
                        AttributeValue::String(package_name.clone()),
                    )])).into(),
                    contents: Vec::new(),
                }));
            let Some(PreservedContent::Element(element)) = Arc::make_mut(&mut self.contents).last_mut() else {
                unreachable!("new Package restriction is not an element")
            };
            element
        };
        if stopped {
            element
                .attributes
                .insert("stopped".to_owned(), AttributeValue::Boolean(true));
        } else {
            element.attributes.remove("stopped");
        }
        element.attributes.remove("nl");

        self.states
            .insert(package_name.clone(), state_from_preserved_package(element));
        self.component_states.insert(
            package_name,
            component_state_from_preserved_package(element),
        );
        Ok(true)
    }

    /// PackageSetting.setEnabled's two original per-user fields. The enclosing PMS method
    /// checks unchanged state before calling, supplies each original onChanged notification,
    /// and owns sequence, installer refresh,
    /// persistence and broadcasts. No component overrides or unrelated restrictions are lost.
    pub fn set_application_enabled_state(
        &mut self,
        package_name: &str,
        new_state: i32,
        calling_package: Option<&str>,
        mut changed: impl FnMut(),
    ) -> Result<(), UserStateMutationError> {
        // Materialize only this user's original state, preserving all existing child records.
        // setEnabled itself does not short-circuit equal values: lastDisableAppCaller is written.
        let existed = self.states.contains_key(package_name);
        self.set_state(package_name, self.state(package_name))?;
        if !existed { changed(); } // PackageSetting.modifyUserState's initial onChanged.
        let element = Arc::make_mut(&mut self.contents).iter_mut().rev().find_map(|content| match content {
            PreservedContent::Element(element) if element.name == "pkg"
                && element.attributes.get("name").and_then(AttributeValue::as_string)
                    .as_deref() == Some(package_name) => Some(element),
            _ => None,
        }).expect("set_state materializes the package restrictions record");
        if new_state == COMPONENT_ENABLED_STATE_DEFAULT {
            element.attributes.remove("enabled");
        } else {
            element.attributes.insert("enabled".to_owned(), AttributeValue::Int(new_state));
        }
        self.states.insert(package_name.to_owned(), state_from_preserved_package(element));
        changed(); // PackageUserStateImpl.setEnabledState dispatches even when equal.
        match calling_package {
            Some(package) => {
                element.attributes.insert("enabledCaller".to_owned(),
                    AttributeValue::String(package.to_owned()));
            }
            None => { element.attributes.remove("enabledCaller"); }
        }
        self.states.insert(package_name.to_owned(), state_from_preserved_package(element));
        self.component_states.insert(package_name.to_owned(),
            component_state_from_preserved_package(element));
        changed(); // PackageUserStateImpl.setLastDisableAppCaller.
        changed(); // PackageSetting.setEnabled's final onChanged.
        Ok(())
    }

    /// PackageSetting.enableComponentLPw/disableComponentLPw/restoreComponentLPw.
    ///
    /// The caller owns PMS validation, mLock, onChanged/sequence updates, persistence scheduling
    /// and broadcasts. This updates the original user's query and restrictions representations
    /// together; it neither changes application-level enabled state nor performs I/O.
    pub fn set_component_enabled_state(
        &mut self,
        package_name: &str,
        class_name: &str,
        new_state: ComponentEnabledState,
    ) -> Result<bool, UserStateMutationError> {
        if package_name.is_empty() {
            return Err(UserStateMutationError("empty package name".to_owned()));
        }
        let mut components = self.component_states.get(package_name).cloned().unwrap_or_default();
        let remove = |values: &mut Vec<String>| {
            let before = values.len();
            values.retain(|value| value != class_name);
            values.len() != before
        };
        // Do not short-circuit: malformed/legacy input may contain a name in both sets.
        let changed = match new_state {
            ComponentEnabledState::Enabled => {
                let removed = remove(&mut components.disabled_components);
                insert_array_order(&mut components.enabled_components, class_name.to_owned()) | removed
            }
            ComponentEnabledState::Disabled => {
                let removed = remove(&mut components.enabled_components);
                insert_array_order(&mut components.disabled_components, class_name.to_owned()) | removed
            }
            ComponentEnabledState::Default => {
                remove(&mut components.disabled_components) | remove(&mut components.enabled_components)
            }
        };
        if !changed { return Ok(false); }

        // Materialize a missing record with the existing PackageUserState defaults. For an
        // existing record set_state preserves all unrelated attributes and nested owner data.
        self.set_state(package_name, self.state(package_name))?;
        let element = Arc::make_mut(&mut self.contents).iter_mut().rev().find_map(|content| match content {
            PreservedContent::Element(element) if element.name == "pkg"
                && element.attributes.get("name").and_then(AttributeValue::as_string)
                    .as_deref() == Some(package_name) => Some(element),
            _ => None,
        }).expect("set_state materializes the package restrictions record");
        element.contents.retain(|content| !matches!(content,
            PreservedContent::Element(child)
                if child.name == "enabled-components" || child.name == "disabled-components"));
        for (tag, values) in [
            ("enabled-components", &components.enabled_components),
            ("disabled-components", &components.disabled_components),
        ] {
            if values.is_empty() { continue; }
            element.contents.push(PreservedContent::Element(PreservedElement {
                name: tag.to_owned(),
                attributes: (BTreeMap::new()).into(),
                contents: values.iter().map(|name| PreservedContent::Element(PreservedElement {
                    name: "item".to_owned(),
                    attributes: (BTreeMap::from([("name".to_owned(), AttributeValue::String(name.clone()))])).into(),
                    contents: Vec::new(),
                })).collect(),
            }));
        }
        self.component_states.insert(package_name.to_owned(), components);
        Ok(true)
    }

    /// Removes every explicit record for a fully uninstalled package. A later query then observes
    /// the default only if the global Package owner reintroduces that package.
    pub fn remove_state(&mut self, package_name: &str) -> bool {
        let had_overlay_state = self.overlay_states.remove(package_name).is_some();
        let had_state = self.states.remove(package_name).is_some();
        let had_component_state = self.component_states.remove(package_name).is_some();
        let had_presentation = self.clear_component_presentations(package_name);
        let previous_len = self.contents.len();
        Arc::make_mut(&mut self.contents).retain(|content| {
            let PreservedContent::Element(element) = content else {
                return true;
            };
            !(element.name == "pkg"
                && element
                    .attributes
                    .get("name")
                    .and_then(AttributeValue::as_string)
                    .as_deref()
                    == Some(package_name))
        });
        had_overlay_state || had_state || had_component_state || had_presentation
            || self.contents.len() != previous_len
    }

    /// Applies Android's uninstall reset for a package that remains known globally: installed is
    /// false, stopped/not-launched are true, instant state and all nested component restrictions
    /// are cleared.
    pub fn mark_uninstalled(
        &mut self,
        package_name: impl Into<String>,
    ) -> Result<(), UserStateMutationError> {
        let package_name = package_name.into();
        if package_name.is_empty() {
            return Err(UserStateMutationError("empty package name".to_owned()));
        }
        Arc::make_mut(&mut self.contents).retain(|content| {
            let PreservedContent::Element(element) = content else {
                return true;
            };
            !(element.name == "pkg"
                && element
                    .attributes
                    .get("name")
                    .and_then(AttributeValue::as_string)
                    .as_deref()
                    == Some(package_name.as_str()))
        });
        Arc::make_mut(&mut self.contents).push(PreservedContent::Element(PreservedElement {
                name: "pkg".to_owned(),
                attributes: (BTreeMap::from([
                    (
                        "name".to_owned(),
                        AttributeValue::String(package_name.clone()),
                    ),
                    ("inst".to_owned(), AttributeValue::Boolean(false)),
                    ("stopped".to_owned(), AttributeValue::Boolean(true)),
                    ("nl".to_owned(), AttributeValue::Boolean(true)),
                    ("first-install-time".to_owned(), AttributeValue::Long(0)),
                ])).into(),
                contents: Vec::new(),
            }));
        self.states.insert(
            package_name.clone(),
            PackageUserState {
                installed: false,
                instant_app: false,
                suspended: false,
                virtual_preload: false,
                first_install_time_millis: 0,
                ce_data_inode: 0,
            },
        );
        self.component_states
            .insert(package_name, PackageComponentState::default());
        Ok(())
    }

    /// Serializes the complete preserved restrictions document as Android Binary XML.
    pub fn write_abx(&self, output: impl Write) -> io::Result<()> {
        let mut writer = Writer::new(output)?;
        writer.start_document()?;
        writer.start_tag("package-restrictions")?;
        write_attributes(&mut writer, &self.root_attributes)?;
        for content in self.contents.iter() {
            write_content(&mut writer, content)?;
        }
        writer.end_tag("package-restrictions")?;
        writer.end_document()?;
        let _output = writer.into_inner()?;
        Ok(())
    }

    /// Settings.writePackageRestrictions writes the current mPackages set, not the package
    /// records which happened to exist in the last file. The caller supplies that live ArrayMap
    /// traversal while holding the PMS lock. Missing per-package records use the original
    /// PackageUserStateInternal.DEFAULT; no new persisted or cached state is created here.
    pub fn write_abx_for_packages<'a>(
        &self, output: impl Write, packages: impl Iterator<Item = &'a str>,
    ) -> io::Result<()> {
        let mut writer = Writer::new(output)?;
        writer.start_document()?;
        writer.start_tag("package-restrictions")?;
        for name in packages {
            let original = self.contents.iter().rev().find_map(|content| match content {
                PreservedContent::Element(element) if element.name == "pkg"
                    && element.attributes.get("name").and_then(AttributeValue::as_string)
                        .as_deref() == Some(name) => Some(element),
                _ => None,
            });
            writer.start_tag("pkg")?;
            writer.attribute_string("name", name)?;
            if let Some(element) = original {
                // Preserve the same owner's non-query fields and nested state. Those fields
                // must not disappear merely because grantDefaultPermissions triggered a write.
                for (attribute, value) in &element.attributes {
                    if attribute != "name" && attribute != "first-install-time" {
                        writer.attribute_value(attribute, value)?;
                    }
                }
            }
            writer.attribute_long_hex("first-install-time", self.state(name).first_install_time_millis)?;
            if let Some(element) = original {
                for content in &element.contents { write_content(&mut writer, content)?; }
            }
            writer.end_tag("pkg")?;
        }
        for tag in ["preferred-activities", "persistent-preferred-activities", "crossProfile-intent-filters"] {
            writer.start_tag(tag)?;
            for content in self.contents.iter() {
                if let PreservedContent::Element(element) = content {
                    if element.name == tag {
                        for child in &element.contents {
                            if matches!(child, PreservedContent::Element(item) if item.name == "item") {
                                write_content(&mut writer, child)?;
                            }
                        }
                    }
                }
            }
            writer.end_tag(tag)?;
        }
        writer.start_tag("default-apps")?;
        let mut browser = None;
        let mut blocked = None;
        for content in self.contents.iter() {
            let PreservedContent::Element(element) = content else { continue; };
            if element.name == "default-apps" {
                for child in &element.contents {
                    if let PreservedContent::Element(child) = child {
                        if child.name == "default-browser" {
                            browser = child.attributes.get("packageName").and_then(AttributeValue::as_string);
                        }
                    }
                }
            } else if element.name == "block-uninstall-packages" {
                blocked = Some(element);
            }
        }
        if let Some(browser) = browser.filter(|name| !name.is_empty()) {
            writer.start_tag("default-browser")?;
            writer.attribute_string("packageName", &browser)?;
            writer.end_tag("default-browser")?;
        }
        writer.end_tag("default-apps")?;
        if let Some(blocked) = blocked.filter(|element| element.contents.iter().any(|child| {
            matches!(child, PreservedContent::Element(item) if item.name == "block-uninstall")
        })) {
            write_content(&mut writer, &PreservedContent::Element(blocked.clone()))?;
        }
        writer.end_tag("package-restrictions")?;
        writer.end_document()?;
        let _output = writer.into_inner()?;
        Ok(())
    }

    /// Commits the complete per-user document with AOSP backup/main/reserve and fs-verity order.
    pub fn write_resilient(
        &self,
        system_dir: impl AsRef<Path>,
        user_id: u32,
    ) -> io::Result<WriteOutcome<()>> {
        ResilientFileSet::package_restrictions(system_dir, user_id)
            .write_with(PACKAGE_RESTRICTIONS_MODE, |output| self.write_abx(output))
    }

    /// Explicitly serialized package count. Missing entries use AOSP's installed/non-instant
    /// default.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Returns whether the file contained no package records.
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// State for a known package, including the first-boot/default-user fallback.
    pub fn state(&self, package_name: &str) -> PackageUserState {
        self.states.get(package_name).copied().unwrap_or_default()
    }

    /// Original per-user distractionFlags, retained in this owner's parsed restrictions
    /// record. Missing state is PackageUserState.DEFAULT/RESTRICTION_NONE. Query-only install
    /// mutations preserve this same attribute; no consumer invents a parallel flags map.
    pub fn distraction_flags(&self, package_name: &str) -> i32 {
        self.contents.iter().rev().find_map(|content| {
            let PreservedContent::Element(element) = content else { return None; };
            if element.name != "pkg" || element.attributes.get("name")
                .and_then(AttributeValue::as_string).as_deref() != Some(package_name) {
                return None;
            }
            Some(element.attributes.get("distraction_flags")
                .and_then(AttributeValue::as_i32).unwrap_or(0))
        }).unwrap_or(0)
    }

    /// Applies API-34's one-time migration from a Package setting's old global first-install
    /// timestamp to an explicit per-user restriction record.
    ///
    /// `Settings.readPackageRestrictionsLPr` uses the global `packages.xml` `it` value only when
    /// an already-present `<pkg>` record has `first-install-time == 0`.  It does not synthesize a
    /// record for a package absent from this user's restrictions, and it never overwrites a
    /// nonzero per-user value.  The caller supplies only nonzero global values from the already
    /// recovered Package settings authority; this registry retains no reference or second copy.
    pub fn inherit_legacy_first_install_times(
        &mut self,
        global_first_install_times: &BTreeMap<String, i64>,
    ) -> Result<bool, UserStateMutationError> {
        let replacements = self
            .states
            .iter()
            .filter_map(|(package_name, state)| {
                (state.first_install_time_millis == 0)
                    .then(|| {
                        global_first_install_times
                            .get(package_name)
                            .copied()
                            .filter(|time| *time != 0)
                            .map(|time| (package_name.clone(), time))
                    })
                    .flatten()
            })
            .collect::<Vec<_>>();
        for (package_name, first_install_time_millis) in &replacements {
            let mut state = self.state(package_name);
            state.first_install_time_millis = *first_install_time_millis;
            self.set_state(package_name.clone(), state)?;
        }
        Ok(!replacements.is_empty())
    }

    /// Removes and returns this user's legacy default-browser value.
    ///
    /// API-34 `Settings.readDefaultAppsLPw()` keeps only the last direct
    /// `<default-browser>` child it sees below a `<default-apps>` section.  The corresponding
    /// `removeDefaultBrowserPackageNameLPw()` mutation removes that in-memory map entry rather
    /// than selecting or validating a package.  Package preserves the unmodelled neighboring
    /// settings XML, but removes every contributing browser element so a later normal
    /// restrictions write cannot resurrect the one-shot migration input.
    ///
    /// The outer `Option` distinguishes no persisted browser entry from a persisted malformed
    /// entry whose `packageName` attribute was absent, matching the Java map's nullable value.
    pub fn take_legacy_default_browser_package_name(&mut self) -> Option<Option<String>> {
        let mut saw_default_browser = false;
        let mut package_name = None;
        for content in Arc::make_mut(&mut self.contents) {
            let PreservedContent::Element(default_apps) = content else {
                continue;
            };
            if default_apps.name != "default-apps" {
                continue;
            }
            default_apps.contents.retain(|content| {
                let PreservedContent::Element(default_browser) = content else {
                    return true;
                };
                if default_browser.name != "default-browser" {
                    return true;
                }
                saw_default_browser = true;
                package_name = default_browser
                    .attributes
                    .get("packageName")
                    .and_then(AttributeValue::as_string);
                false
            });
        }
        saw_default_browser.then_some(package_name)
    }

    /// Android's per-user package enabled state; missing records use manifest defaults.
    pub fn enabled_state(&self, package_name: &str) -> i32 {
        self.component_states
            .get(package_name)
            .map(|state| state.enabled_state)
            .unwrap_or(COMPONENT_ENABLED_STATE_DEFAULT)
    }

    /// Explicitly enabled components in AOSP `ArraySet.valueAt()` order.
    pub fn enabled_components(&self, package_name: &str) -> &[String] {
        self.component_states
            .get(package_name)
            .map(|state| state.enabled_components.as_slice())
            .unwrap_or(&[])
    }

    /// Explicitly disabled components in AOSP `ArraySet.valueAt()` order.
    pub fn disabled_components(&self, package_name: &str) -> &[String] {
        self.component_states
            .get(package_name)
            .map(|state| state.disabled_components.as_slice())
            .unwrap_or(&[])
    }

    /// `PackageUserStateUtils.isPackageEnabled()` without disabled-component match flags.
    pub fn is_application_enabled(&self, package_name: &str, manifest_enabled: bool) -> bool {
        match self.enabled_state(package_name) {
            COMPONENT_ENABLED_STATE_ENABLED => true,
            COMPONENT_ENABLED_STATE_DISABLED
            | COMPONENT_ENABLED_STATE_DISABLED_USER
            | COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED => false,
            _ => manifest_enabled,
        }
    }

    /// `PackageUserStateUtils.isEnabled()` for normal component queries (no disabled flags).
    pub fn is_component_enabled(
        &self,
        package_name: &str,
        component_name: &str,
        application_manifest_enabled: bool,
        component_manifest_enabled: bool,
    ) -> bool {
        self.is_component_enabled_with_flags(
            package_name,
            component_name,
            application_manifest_enabled,
            component_manifest_enabled,
            0,
        )
    }

    /// `PackageUserStateUtils.isEnabled()` including disabled-component query flags.
    pub fn is_component_enabled_with_flags(
        &self,
        package_name: &str,
        component_name: &str,
        application_manifest_enabled: bool,
        component_manifest_enabled: bool,
        flags: u32,
    ) -> bool {
        const MATCH_DISABLED_COMPONENTS: u32 = 0x0000_0200;
        const MATCH_DISABLED_UNTIL_USED_COMPONENTS: u32 = 0x0000_8000;
        if flags & MATCH_DISABLED_COMPONENTS != 0 {
            return true;
        }
        let Some(state) = self.component_states.get(package_name) else {
            return application_manifest_enabled && component_manifest_enabled;
        };
        match state.enabled_state {
            COMPONENT_ENABLED_STATE_DISABLED | COMPONENT_ENABLED_STATE_DISABLED_USER => {
                return false
            }
            COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED
                if flags & MATCH_DISABLED_UNTIL_USED_COMPONENTS == 0 =>
            {
                return false
            }
            COMPONENT_ENABLED_STATE_DEFAULT if !application_manifest_enabled => return false,
            _ => {}
        }
        if state
            .enabled_components
            .iter()
            .any(|name| name == component_name)
        {
            true
        } else if state
            .disabled_components
            .iter()
            .any(|name| name == component_name)
        {
            false
        } else {
            component_manifest_enabled
        }
    }

    /// Whether Package settings hide an otherwise installed package for this user.
    pub fn is_hidden(&self, package_name: &str) -> bool {
        self.component_states
            .get(package_name)
            .map_or(false, |state| state.hidden)
    }

    /// Whether Package settings mark the package stopped for implicit-intent delivery.
    pub fn is_stopped(&self, package_name: &str) -> bool {
        self.component_states
            .get(package_name)
            .map_or(false, |state| state.stopped)
    }

    /// Original PackageUserStateImpl.notLaunched from the last matching restrictions record.
    /// It is cleared only by an actual stopped-state transition, not a redundant request.
    pub fn is_not_launched(&self, package_name: &str) -> bool {
        self.contents.iter().rev().find_map(|content| {
            let PreservedContent::Element(element) = content else { return None; };
            (element.name == "pkg" && element.attributes.get("name")
                .and_then(AttributeValue::as_string).as_deref() == Some(package_name))
                .then(|| element.attributes.get("nl")
                    .and_then(AttributeValue::as_bool).unwrap_or(false))
        }).unwrap_or(false)
    }
}

/// Invalid in-memory mutation requested for Package per-user state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserStateMutationError(String);

impl fmt::Display for UserStateMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid package user-state mutation: {}", self.0)
    }
}

impl std::error::Error for UserStateMutationError {}

/// Failure to read or validate one package-restrictions document.
#[derive(Debug)]
pub enum UserStateLoadError {
    /// Filesystem or ABX failure.
    Io(io::Error),
    /// Text XML tokenizer failure.
    Xml(xml::reader::Error),
    /// Structurally invalid Package owner state.
    Invalid(String),
}

impl fmt::Display for UserStateLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "package user state I/O/ABX: {error}"),
            Self::Xml(error) => write!(formatter, "package user state XML: {error}"),
            Self::Invalid(message) => write!(formatter, "invalid package user state: {message}"),
        }
    }
}

impl std::error::Error for UserStateLoadError {}

impl From<io::Error> for UserStateLoadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<xml::reader::Error> for UserStateLoadError {
    fn from(error: xml::reader::Error) -> Self {
        Self::Xml(error)
    }
}

fn parse_abx(bytes: &[u8]) -> Result<PackageUserStateRegistry, UserStateLoadError> {
    let mut reader = super::abx::Reader::new(Cursor::new(bytes))?.with_utf16_attributes();
    let mut parser = UserStateParser::default();
    loop {
        let event = reader.next_event()?;
        if let Event::Start(element) = &event {
            // Only this paired PackageUserState String reader admits non-scalar units.
            // Other fields retain their existing, still-unpaired Native scalar boundary.
            if element.attributes.iter().any(|(name, value)|
                matches!(value, AttributeValue::Utf16(_))
                    && !(element.depth == 2 && element.name == "pkg"
                        && name == "splash-screen-theme")) {
                return Err(io::Error::new(io::ErrorKind::InvalidData,
                    "unpaired modified UTF-8 surrogate").into());
            }
        }
        let done = event == Event::EndDocument;
        parser.consume(event)?;
        if done {
            break;
        }
    }
    parser.finish()
}

fn parse_text_xml(bytes: &[u8]) -> Result<PackageUserStateRegistry, UserStateLoadError> {
    let mut parser = UserStateParser::default();
    let mut depth = 0;
    for event in EventReader::new(Cursor::new(bytes)) {
        match event? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                depth += 1;
                parser.consume(Event::Start(Element {
                    name: name.local_name,
                    attribute_types: BTreeMap::new(), // Text XML has no ABX wire type facts.
                    attributes: attributes
                        .into_iter()
                        .map(|attribute| {
                            (
                                attribute.name.local_name,
                                AttributeValue::String(attribute.value),
                            )
                        })
                        .collect(),
                    depth,
                }))?;
            }
            XmlEvent::EndElement { name } => {
                parser.consume(Event::End {
                    name: name.local_name,
                    depth,
                })?;
                depth = depth.checked_sub(1).ok_or_else(|| {
                    UserStateLoadError::Invalid("text XML depth underflow".into())
                })?;
            }
            XmlEvent::Characters(text) | XmlEvent::CData(text) | XmlEvent::Whitespace(text) => {
                parser.consume(Event::Text(text))?;
            }
            XmlEvent::EndDocument => parser.consume(Event::EndDocument)?,
            _ => {}
        }
    }
    parser.finish()
}

#[derive(Default)]
struct UserStateParser {
    registry: PackageUserStateRegistry,
    element_stack: Vec<PreservedElement>,
    root_seen: bool,
    root_closed: bool,
    document_ended: bool,
}

impl UserStateParser {
    fn consume(&mut self, event: Event) -> Result<(), UserStateLoadError> {
        match event {
            Event::Start(element) => self.start(element),
            Event::End { name, depth } => self.end(&name, depth),
            Event::Text(text) => {
                if let Some(element) = self.element_stack.last_mut() {
                    element.contents.push(PreservedContent::Text(text));
                }
                Ok(())
            }
            Event::EndDocument => {
                self.document_ended = true;
                Ok(())
            }
        }
    }

    fn start(&mut self, element: Element) -> Result<(), UserStateLoadError> {
        if element.depth > MAX_PRESERVED_DEPTH {
            return Err(invalid(format!(
                "package-restrictions depth {} exceeds {MAX_PRESERVED_DEPTH}",
                element.depth
            )));
        }
        if element.depth == 1 {
            if self.root_seen || element.name != "package-restrictions" {
                return Err(invalid(format!(
                    "expected one <package-restrictions> root, found <{}>",
                    element.name
                )));
            }
            self.root_seen = true;
            self.registry.root_attributes = element.attributes;
            return Ok(());
        }

        if element.depth == 2 && element.name == "pkg" {
            element
                .string("name")
                .filter(|name| !name.is_empty())
                .ok_or_else(|| invalid("<pkg> has no non-empty name"))?;
        }
        self.element_stack.push(PreservedElement {
            name: element.name,
            attributes: (element.attributes).into(),
            contents: Vec::new(),
        });
        Ok(())
    }

    fn end(&mut self, name: &str, depth: usize) -> Result<(), UserStateLoadError> {
        if depth == 1 {
            if name != "package-restrictions" || !self.element_stack.is_empty() {
                return Err(invalid("mismatched package-restrictions root end"));
            }
            self.root_closed = true;
            return Ok(());
        }

        let element = self
            .element_stack
            .pop()
            .ok_or_else(|| invalid(format!("closing <{name}> without a preserved element")))?;
        if element.name != name || depth != self.element_stack.len() + 2 {
            return Err(invalid(format!(
                "mismatched preserved end <{name}> at depth {depth}"
            )));
        }
        // Settings derives suspension from the non-empty suspend-params map. The legacy
        // `suspended` attribute remains sufficient because AOSP synthesizes a platform entry when
        // reading old state without nested parameters.
        let package_state = if depth == 2 && element.name == "pkg" {
            let package_name = element
                .attributes
                .get("name")
                .and_then(AttributeValue::as_string)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| invalid("<pkg> has no non-empty name"))?;
            Some((
                package_name,
                state_from_preserved_package(&element),
                component_state_from_preserved_package(&element),
            ))
        } else {
            None
        };
        if depth == 3 && element.name == "item" && self.element_stack.last()
            .map_or(false, |parent| matches!(parent.name.as_str(),
                "persistent-preferred-activities" | "crossProfile-intent-filters")) {
            let cross_profile = self.element_stack.last().expect("checked parent").name
                == "crossProfile-intent-filters";
            let by_dpm = element.attributes.get("set-by-dpm")
                .and_then(AttributeValue::as_bool).unwrap_or(false);
            let mut filter = native_framework::native_intent::IntentFilter::default();
            if let Some(filter_element) = element.contents.iter().find_map(|child| match child {
                PreservedContent::Element(child) if child.name == "filter" => Some(child),
                _ => None,
            }) {
                for child in &filter_element.contents {
                    let PreservedContent::Element(child) = child else { continue; };
                    let known = filter.read_xml_match_field(&child.name, |name|
                        child.attributes.get(name).and_then(AttributeValue::as_string))
                        .map_err(invalid)?;
                    if !known {
                        #[cfg(target_os = "android")]
                        log::warn!("Unknown tag parsing IntentFilter: {}", child.name);
                    }
                }
            }
            if cross_profile {
                let integer = |name: &str, default| element.attributes.get(name)
                    .map(|value| value.as_i32().ok_or_else(|| invalid(format!(
                        "invalid CrossProfileIntentFilter {name}"))))
                    .transpose().map(|value| value.unwrap_or(default));
                self.registry.cross_profile_matches.push(CrossProfileIntentFilterRecord {
                    target_user_id: integer("targetUserId", -10_000)?,
                    flags: integer("flags", 0)? as u32,
                    filter,
                });
            } else {
                self.registry.persistent_preferred_matches.push((by_dpm, filter));
            }
        }
        let content = PreservedContent::Element(element);
        if let Some(parent) = self.element_stack.last_mut() {
            parent.contents.push(content);
        } else {
            Arc::make_mut(&mut self.registry.contents).push(content);
        }
        if let Some((package_name, state, component_state)) = package_state {
            // Repeated legacy records are applied in stream order, so the final record wins just
            // as repeated `setUserState` calls do in AOSP.
            self.registry.states.insert(package_name.clone(), state);
            self.registry
                .component_states
                .insert(package_name, component_state);
        }
        Ok(())
    }

    fn finish(self) -> Result<PackageUserStateRegistry, UserStateLoadError> {
        if !self.root_seen
            || !self.root_closed
            || !self.document_ended
            || !self.element_stack.is_empty()
        {
            return Err(invalid("incomplete package-restrictions document"));
        }
        Ok(self.registry)
    }
}

fn apply_query_state(element: &mut PreservedElement, state: PackageUserState) {
    if state.installed {
        element.attributes.remove("inst");
    } else {
        element
            .attributes
            .insert("inst".to_owned(), AttributeValue::Boolean(false));
    }
    if state.instant_app {
        element
            .attributes
            .insert("instant-app".to_owned(), AttributeValue::Boolean(true));
    } else {
        element.attributes.remove("instant-app");
    }
    if state.virtual_preload {
        element
            .attributes
            .insert("virtual-preload".to_owned(), AttributeValue::Boolean(true));
    } else {
        element.attributes.remove("virtual-preload");
    }
    element.attributes.insert(
        "first-install-time".to_owned(),
        AttributeValue::Long(state.first_install_time_millis),
    );
    if state.ce_data_inode == 0 {
        element.attributes.remove("ceDataInode");
    } else {
        element.attributes.insert(
            "ceDataInode".to_owned(),
            AttributeValue::Long(state.ce_data_inode),
        );
    }
}

fn state_from_preserved_package(element: &PreservedElement) -> PackageUserState {
    let boolean = |name: &str, default| {
        element
            .attributes
            .get(name)
            .and_then(AttributeValue::as_bool)
            .unwrap_or(default)
    };
    let has_suspend_params = element.contents.iter().any(|content| {
        matches!(content, PreservedContent::Element(child) if child.name == "suspend-params")
    });
    PackageUserState {
        installed: boolean("inst", true),
        instant_app: boolean("instant-app", false),
        suspended: boolean("suspended", false) || has_suspend_params,
        virtual_preload: boolean("virtual-preload", false),
        first_install_time_millis: element
            .attributes
            .get("first-install-time")
            .and_then(optional_long_hex)
            .unwrap_or(0),
        ce_data_inode: element
            .attributes
            .get("ceDataInode")
            .and_then(optional_long_decimal)
            .unwrap_or(0),
    }
}

/// `Settings.readPackageRestrictionsLPr` reads this value with
/// `TypedXmlPullParser.getAttributeLongHex`. ABX values retain their numeric representation;
/// upgrade-compatible text values use the same unsigned hexadecimal spelling as AOSP's writer.
fn optional_long_hex(value: &AttributeValue) -> Option<i64> {
    match value {
        // XmlUtils's typed adapter uses Long.parseLong(text, 16), including digit-only
        // strings. Do not first pass text through decimal as_i64, or accept a 0x prefix.
        AttributeValue::String(text) => i64::from_str_radix(text, 16).ok(),
        _ => value.as_i64(),
    }
}

/// `Settings.readPackageRestrictionsLPr` reads `ceDataInode` with
/// `TypedXmlPullParser.getAttributeLong`; text upgrades therefore use decimal spelling rather
/// than the hexadecimal `first-install-time` convention above.
fn optional_long_decimal(value: &AttributeValue) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_string().and_then(|text| text.parse::<i64>().ok()))
}

fn component_state_from_preserved_package(element: &PreservedElement) -> PackageComponentState {
    let enabled_state = element
        .attributes
        .get("enabled")
        .and_then(AttributeValue::as_i32)
        .unwrap_or(COMPONENT_ENABLED_STATE_DEFAULT);
    let mut enabled_components = Vec::new();
    let mut disabled_components = Vec::new();
    for content in &element.contents {
        let PreservedContent::Element(container) = content else {
            continue;
        };
        let destination = match container.name.as_str() {
            "enabled-components" => &mut enabled_components,
            "disabled-components" => &mut disabled_components,
            _ => continue,
        };
        for child in &container.contents {
            let PreservedContent::Element(item) = child else {
                continue;
            };
            if item.name != "item" {
                continue;
            }
            if let Some(name) = item
                .attributes
                .get("name")
                .and_then(AttributeValue::as_string)
                .filter(|name| !name.is_empty())
            {
                insert_array_order(destination, name);
            }
        }
    }
    PackageComponentState {
        enabled_state,
        enabled_components,
        disabled_components,
        hidden: element
            .attributes
            .get("hidden")
            .and_then(AttributeValue::as_bool)
            .unwrap_or(false),
        stopped: element
            .attributes
            .get("stopped")
            .and_then(AttributeValue::as_bool)
            .unwrap_or(false),
    }
}

fn write_content<W: Write>(writer: &mut Writer<W>, content: &PreservedContent) -> io::Result<()> {
    match content {
        PreservedContent::Text(text) => writer.text(text),
        PreservedContent::Element(element) => {
            writer.start_tag(&element.name)?;
            write_attributes(writer, &element.attributes)?;
            for content in &element.contents {
                write_content(writer, content)?;
            }
            writer.end_tag(&element.name)
        }
    }
}

fn write_attributes<'a, W: Write>(
    writer: &mut Writer<W>,
    attributes: impl IntoIterator<Item = (&'a String, &'a AttributeValue)>,
) -> io::Result<()> {
    for (name, value) in attributes {
        writer.attribute_value(name, value)?;
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> UserStateLoadError {
    UserStateLoadError::Invalid(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_paths_preserve_order_removal_and_transient_user_state() {
        let mut registry = PackageUserStateRegistry::default();
        assert!(!registry.set_overlay_paths("target", Some(OverlayPaths::default())));
        assert!(registry.all_overlay_paths("target").is_none());
        let mut direct = OverlayPaths::default();
        direct.add_apk_path("/product/overlay/base.apk".to_owned());
        direct.add_apk_path("/product/overlay/base.apk".to_owned());
        direct.add_non_apk_path("/data/resource-cache/theme.frro".to_owned());
        direct.add_non_apk_path("/data/resource-cache/theme.frro".to_owned());
        assert_eq!(direct.overlay_paths().len(), 3); // addNonApkPath does not deduplicate.
        assert!(registry.set_overlay_paths("target", Some(direct.clone())));
        assert!(!registry.set_overlay_paths("target", Some(direct)));
        let mut library = OverlayPaths::default();
        library.add_apk_path("/product/overlay/library.apk".to_owned());
        assert!(registry.set_shared_library_overlay_paths("target", "Aa", Some(library)));
        let mut second = OverlayPaths::default();
        second.add_apk_path("/product/overlay/second.apk".to_owned());
        assert!(registry.set_shared_library_overlay_paths("target", "BB", Some(second)));
        let paths = registry.all_overlay_paths("target").unwrap();
        assert_eq!(paths.overlay_paths(), ["/product/overlay/base.apk",
            "/data/resource-cache/theme.frro", "/product/overlay/library.apk",
            "/product/overlay/second.apk"]);
        assert_eq!(paths.resource_dirs(), ["/product/overlay/base.apk",
            "/product/overlay/library.apk", "/product/overlay/second.apk"]);
        let retained_snapshot = registry.clone();
        assert!(registry.set_shared_library_overlay_paths("target", "Aa", None));
        assert_eq!(retained_snapshot.all_overlay_paths("target").unwrap(), paths);
        assert!(registry.set_overlay_paths("target", None));
        let mut bytes = Vec::new();
        registry.write_abx_for_packages(&mut bytes, ["target"].into_iter()).unwrap();
        assert!(PackageUserStateRegistry::parse(bytes.as_slice()).unwrap()
            .all_overlay_paths("target").is_none());
        assert!(registry.remove_state("target"));
        assert!(registry.all_overlay_paths("target").is_none());
    }
    use super::super::abx::Writer;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn home_cross_profile_filters_keep_original_targets_flags_and_order_after_persistence() {
        // DefaultCrossProfileIntentFiltersUtils.HOME (TO_PARENT + SKIP_CURRENT_PROFILE),
        // followed by a chained conditional record in the same Settings resolver.
        let registry = PackageUserStateRegistry::parse(br#"<package-restrictions>
            <crossProfile-intent-filters>
                <item targetUserId="0" flags="2" ownerPackage="android"><filter>
                    <action name="android.intent.action.MAIN"/>
                    <cat name="android.intent.category.DEFAULT"/><cat name="android.intent.category.HOME"/>
                </filter></item>
                <item targetUserId="11" flags="20" ownerPackage="android"><filter>
                    <action name="android.intent.action.MAIN"/>
                    <cat name="android.intent.category.DEFAULT"/><cat name="android.intent.category.HOME"/>
                </filter></item>
                <item targetUserId="12" flags="0"><filter><action name="android.intent.action.SEND"/></filter></item>
            </crossProfile-intent-filters>
        </package-restrictions>"#.as_slice()).unwrap();
        let mut home = native_intent::Intent::with_action("android.intent.action.MAIN");
        home.add_category("android.intent.category.DEFAULT");
        home.add_category("android.intent.category.HOME");
        let query = home.query();
        let matches = |registry: &PackageUserStateRegistry| registry.matching_cross_profile_filters(&query)
            .map(|record| (record.target_user_id, record.flags)).collect::<Vec<_>>();
        assert_eq!(matches(&registry), [(0, 2), (11, 20)]);
        let mut bytes = Vec::new();
        registry.write_abx(&mut bytes).unwrap();
        assert_eq!(matches(&PackageUserStateRegistry::parse(bytes.as_slice()).unwrap()), matches(&registry));
        assert!(PackageUserStateRegistry::parse(br#"<package-restrictions><crossProfile-intent-filters>
            <item targetUserId="invalid"><filter/></item>
        </crossProfile-intent-filters></package-restrictions>"#.as_slice()).is_err());
    }

    #[test]
    fn role_preferred_activity_replaces_duplicate_filters_and_round_trips() {
        use native_intent::{ComponentName, Intent, IntentFilter, MATCH_CATEGORY_EMPTY};

        let mut registry = PackageUserStateRegistry::parse(br#"<package-restrictions>
            <preferred-activities>
                <item name="old/.Home"><filter>
                    <action name="android.intent.action.MAIN"/>
                    <cat name="android.intent.category.HOME"/>
                    <cat name="android.intent.category.DEFAULT"/>
                </filter></item>
                <item name="other/.View"><filter>
                    <action name="android.intent.action.VIEW"/>
                    <cat name="android.intent.category.DEFAULT"/>
                </filter></item>
            </preferred-activities>
            <preferred-activities>
                <item name="old/.Alternate"><filter>
                    <action name="android.intent.action.MAIN"/>
                    <cat name="android.intent.category.DEFAULT"/>
                    <cat name="android.intent.category.HOME"/>
                </filter></item>
            </preferred-activities>
        </package-restrictions>"#.as_slice()).unwrap();
        let prior = registry.clone();
        let home = ComponentName::new("launcher", "launcher.Home");
        let settings = ComponentName::new("settings", "settings.FallbackHome");
        let mut filter = IntentFilter::default();
        filter.actions.insert("android.intent.action.MAIN".to_owned());
        filter.categories.insert("android.intent.category.DEFAULT".to_owned());
        filter.categories.insert("android.intent.category.HOME".to_owned());
        assert!(registry.replace_role_preferred_activity(&filter, MATCH_CATEGORY_EMPTY,
            &[home.clone(), settings.clone()], &home).unwrap());
        let mut bytes = Vec::new();
        registry.write_abx(&mut bytes).unwrap();
        let mut recovered = PackageUserStateRegistry::parse(bytes.as_slice()).unwrap();
        let mut query = Intent::with_action("android.intent.action.MAIN");
        query.add_category("android.intent.category.HOME");
        let records = recovered.preferred_activity_records(&query.query(), true);
        assert_eq!(prior.preferred_activity_records(&query.query(), true).len(), 2);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].component, home);
        assert_eq!(records[0].match_category, MATCH_CATEGORY_EMPTY);
        assert!(records[0].always);
        assert_eq!(records[0].set, [home.clone(), settings.clone()]);
        assert!(!recovered.replace_role_preferred_activity(&filter, MATCH_CATEGORY_EMPTY,
            &[settings, home.clone()], &home).unwrap());
        let view = Intent::with_action("android.intent.action.VIEW");
        assert_eq!(recovered.preferred_activity_records(&view.query(), true)[0].component,
            ComponentName::new("other", "other.View"));
    }

    #[test]
    fn boot_package_preferred_cleanup_preserves_recent_persistent_and_retained_snapshot() {
        // Settings.clearPackagePreferredActivitiesLPw, used by removePackageDataLIF's
        // nullable parsed-package branch. It must not become removePreferredActivity(all).
        let mut registry = PackageUserStateRegistry::parse(br#"<package-restrictions>
            <pkg name="gone" stopped="true"/>
            <preferred-activities>
                <item name="gone/.Always" always="true"/>
                <item name="gone/.DefaultAlways"/>
                <item name="gone/.Recent" always="false"/>
                <item name="other/.Always" always="true"/>
            </preferred-activities>
            <persistent-preferred-activities><item name="gone/.Always" set-by-dpm="true"/>
                </persistent-preferred-activities>
            <crossProfile-intent-filters><item targetUserId="10"/></crossProfile-intent-filters>
        </package-restrictions>"#.as_slice()).unwrap();
        let old = registry.clone();
        assert!(registry.clear_boot_package_preferred_activities("gone"));
        assert!(!registry.clear_boot_package_preferred_activities("gone"));
        assert!(registry.has_preferred_activity_resolver());
        assert_eq!(registry.preferred_activity_components(), vec![
            native_intent::ComponentName::new("gone", "gone.Recent"),
            native_intent::ComponentName::new("other", "other.Always"),
        ]);
        assert_eq!(old.preferred_activity_components().len(), 4);
        for content in old.contents.iter() {
            if matches!(content, PreservedContent::Element(element) if element.name != "preferred-activities") {
                assert!(registry.contents.contains(content));
            }
        }
    }

    #[test]
    fn dangling_preferred_cleanup_preserves_other_filters_and_restrictions() {
        let mut registry = PackageUserStateRegistry::parse(br#"<package-restrictions>
            <pkg name="live" stopped="true"/>
            <preferred-activities>
                <item name="gone/.Activity"><filter><action name="one"/></filter></item>
                <item name="live/.Activity" set="1"><set name="live/.Activity"/>
                    <filter><action name="keep"/></filter></item>
                <item name="gone/gone.Activity"><filter><action name="two"/></filter></item>
            </preferred-activities>
            <persistent-preferred-activities>
                <item name="gone/.Activity" set-by-dpm="true"><filter>
                    <action name="android.media.action.IMAGE_CAPTURE"/>
                    <staticType name="malformed"/>
                </filter></item>
                <item name="other/.Activity"><filter>
                    <action name="android.media.action.VIDEO_CAPTURE"/>
                </filter></item>
            </persistent-preferred-activities>
            <crossProfile-intent-filters><item targetUserId="10"/></crossProfile-intent-filters>
        </package-restrictions>"#.as_slice()).unwrap();
        let before = registry.contents.clone();
        let mut camera = native_intent::Intent::with_action("android.media.action.IMAGE_CAPTURE");
        assert!(registry.is_implicit_camera_preferred_by_dpm(&camera, 0));
        assert!(!registry.is_implicit_camera_preferred_by_dpm(&camera,
            super::super::component_resolver::MATCH_DEFAULT_ONLY));
        assert!(!registry.is_implicit_camera_preferred_by_dpm(
            &native_intent::Intent::with_action("android.media.action.VIDEO_CAPTURE"), 0));
        camera.package_name = Some(String::new());
        assert!(!registry.is_implicit_camera_preferred_by_dpm(&camera, 0));
        camera.package_name = None;
        let gone = native_intent::ComponentName::new("gone", "gone.Activity");
        assert_eq!(registry.preferred_activity_components().len(), 3);
        registry.remove_preferred_activity(&gone);
        assert_eq!(
            registry.preferred_activity_components(),
            vec![native_intent::ComponentName::new("live", "live.Activity")]
        );
        for content in before.iter() {
            if let PreservedContent::Element(element) = content {
                if element.name != "preferred-activities" {
                    assert!(registry.contents.contains(content));
                } else {
                    let retained = element
                        .contents
                        .iter()
                        .find(|content| match content {
                            PreservedContent::Element(item) => {
                                item.attributes
                                    .get("name")
                                    .and_then(AttributeValue::as_string)
                                    .as_deref()
                                    == Some("live/.Activity")
                            }
                            _ => false,
                        })
                        .unwrap();
                    assert!(registry.contents.iter().any(|content| match content {
                        PreservedContent::Element(element) => element.contents.contains(retained),
                        _ => false,
                    }));
                }
            }
        }
        let mut bytes = Vec::new();
        registry.write_abx(&mut bytes).unwrap();
        let restored = PackageUserStateRegistry::parse(bytes.as_slice()).unwrap();
        assert_eq!(restored.contents, registry.contents);
        assert!(restored.is_stopped("live"));
        assert!(restored.is_implicit_camera_preferred_by_dpm(&camera, 0));
    }

    #[test]
    fn parses_abx_defaults_and_user_visibility_fields() {
        let mut writer = Writer::new(Vec::new()).unwrap();
        writer.start_document().unwrap();
        writer.start_tag("package-restrictions").unwrap();
        writer.start_tag("pkg").unwrap();
        writer.attribute_string("name", "installed.normal").unwrap();
        writer.end_tag("pkg").unwrap();
        writer.start_tag("pkg").unwrap();
        writer.attribute_string("name", "removed.instant").unwrap();
        writer.attribute_boolean("inst", false).unwrap();
        writer.attribute_boolean("instant-app", true).unwrap();
        writer.attribute_long("first-install-time", 0x1234).unwrap();
        writer.attribute_long("ceDataInode", 42).unwrap();
        writer.end_tag("pkg").unwrap();
        writer.end_tag("package-restrictions").unwrap();
        writer.end_document().unwrap();
        let registry =
            PackageUserStateRegistry::parse(writer.into_inner().unwrap().as_slice()).unwrap();

        assert_eq!(registry.len(), 2);
        assert_eq!(
            registry.state("installed.normal"),
            PackageUserState::default()
        );
        assert_eq!(
            registry.state("removed.instant"),
            PackageUserState {
                installed: false,
                instant_app: true,
                suspended: false,
                virtual_preload: false,
                first_install_time_millis: 0x1234,
                ce_data_inode: 42,
            }
        );
        assert_eq!(registry.state("missing"), PackageUserState::default());
        let mut persisted = Vec::new();
        registry.write_abx_for_packages(&mut persisted,
            ["new.default", "removed.instant"].into_iter()).unwrap();
        let persisted = PackageUserStateRegistry::parse(persisted.as_slice()).unwrap();
        assert_eq!(persisted.len(), 2);
        assert!(!persisted.states.contains_key("installed.normal"));
        assert_eq!(persisted.state("new.default"), PackageUserState::default());
        assert_eq!(persisted.state("removed.instant"), registry.state("removed.instant"));
        let tags = persisted.contents.iter().filter_map(|content| match content {
            PreservedContent::Element(element) => Some(element.name.as_str()),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(tags, ["pkg", "pkg", "preferred-activities",
            "persistent-preferred-activities", "crossProfile-intent-filters", "default-apps"]);
        let legacy = PackageUserStateRegistry::parse(br#"<package-restrictions>
            <pkg name="digits" first-install-time="10"/>
            <pkg name="invalid.prefix" first-install-time="0x10"/>
        </package-restrictions>"#.as_slice()).unwrap();
        assert_eq!(legacy.state("digits").first_install_time_millis, 16);
        assert_eq!(legacy.state("invalid.prefix").first_install_time_millis, 0);
    }

    #[test]
    fn legacy_global_first_install_time_only_fills_zero_existing_user_records() {
        let mut registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="needs.migration" inst="false" first-install-time="0"/>
                <pkg name="already.per.user" first-install-time="2a"/>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        let global = BTreeMap::from([
            ("needs.migration".to_owned(), 0x1234),
            ("already.per.user".to_owned(), 0x5678),
            ("absent.record".to_owned(), 0x9abc),
        ]);

        assert!(registry
            .inherit_legacy_first_install_times(&global)
            .unwrap());
        assert_eq!(
            registry.state("needs.migration").first_install_time_millis,
            0x1234
        );
        assert_eq!(
            registry.state("already.per.user").first_install_time_millis,
            0x2a
        );
        assert_eq!(registry.state("absent.record").first_install_time_millis, 0);
        assert!(!registry
            .inherit_legacy_first_install_times(&global)
            .unwrap());
    }

    #[test]
    fn component_lists_reconstruct_array_set_collision_order() {
        let mut registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="com.example">
                    <enabled-components>
                        <item name="com.example.BB"/>
                        <item name="com.example.Aa"/>
                    </enabled-components>
                    <disabled-components>
                        <item name="com.example.DisabledBB"/>
                        <item name="com.example.DisabledAa"/>
                    </disabled-components>
                </pkg>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        assert_eq!(
            registry.enabled_components("com.example"),
            &["com.example.BB".to_owned(), "com.example.Aa".to_owned()]
        );
        assert_eq!(
            registry.disabled_components("com.example"),
            &[
                "com.example.DisabledBB".to_owned(),
                "com.example.DisabledAa".to_owned(),
            ]
        );
        // Reuse the original collision-order fixture for the mutator and real Settings writer:
        // removal followed by reinsertion appends within the equal-hash chain, not lexical order.
        assert!(registry.set_component_enabled_state("com.example", "com.example.BB",
            ComponentEnabledState::Disabled).unwrap());
        assert!(!registry.set_component_enabled_state("com.example", "com.example.BB",
            ComponentEnabledState::Disabled).unwrap());
        assert!(registry.set_component_enabled_state("com.example", "com.example.BB",
            ComponentEnabledState::Enabled).unwrap());
        assert_eq!(registry.enabled_components("com.example"), ["com.example.Aa", "com.example.BB"]);
        let mut bytes = Vec::new();
        registry.write_abx_for_packages(&mut bytes, ["com.example"].into_iter()).unwrap();
        let mut restored = PackageUserStateRegistry::parse(bytes.as_slice()).unwrap();
        assert_eq!(restored.enabled_components("com.example"), registry.enabled_components("com.example"));
        assert_eq!(restored.disabled_components("com.example"), registry.disabled_components("com.example"));
        assert!(restored.set_component_enabled_state("com.example", "com.example.BB",
            ComponentEnabledState::Default).unwrap());
        assert!(!restored.set_component_enabled_state("com.example", "com.example.BB",
            ComponentEnabledState::Default).unwrap());
        assert!(!restored.is_component_enabled("com.example", "com.example.BB", true, false));
        assert!(restored.is_component_enabled("com.example", "com.example.BB", true, true));
        assert!(!restored.set_component_enabled_state("missing", "Component",
            ComponentEnabledState::Default).unwrap());
        assert!(restored.set_component_enabled_state("missing", "Component",
            ComponentEnabledState::Disabled).unwrap());
        assert!(!restored.is_component_enabled("missing", "Component", true, true));
    }

    #[test]
    fn text_xml_uses_last_record_and_boolean_defaults() {
        let registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="duplicate" inst="false" instant-app="true"/>
                <preferred-activities/>
                <pkg name="duplicate"/>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        assert_eq!(registry.state("duplicate"), PackageUserState::default());
    }

    #[test]
    fn harmful_warning_reads_last_preserved_user_package_record() {
        let registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="warn" harmful-app-warning="old"/>
                <pkg name="warn" harmful-app-warning="new"/>
                <pkg name="empty" harmful-app-warning=""/>
                <pkg name="absent"/>
            </package-restrictions>"#.as_slice(),
        ).unwrap();
        assert_eq!(registry.harmful_app_warning("warn").unwrap().as_deref(), Some("new"));
        assert_eq!(registry.harmful_app_warning("empty").unwrap().as_deref(), Some(""));
        assert_eq!(registry.harmful_app_warning("absent").unwrap(), None);
        assert_eq!(registry.harmful_app_warning("missing").unwrap(), None);
    }

    #[test]
    fn suspension_comes_from_legacy_flag_or_suspend_params_and_survives_install_mutation() {
        let mut registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="legacy" suspended="true"/>
                <pkg name="mapped"><suspend-params suspending-package="android"/></pkg>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        assert!(registry.state("legacy").suspended);
        assert!(registry.state("mapped").suspended);

        registry
            .set_state(
                "mapped",
                PackageUserState {
                    installed: false,
                    instant_app: true,
                    suspended: false,
                    virtual_preload: false,
                    first_install_time_millis: 0,
                    ce_data_inode: 0,
                },
            )
            .unwrap();
        let state = registry.state("mapped");
        assert!(!state.installed);
        assert!(state.instant_app);
        assert!(state.suspended);

        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageUserStateRegistry::parse(encoded.as_slice()).unwrap();
        assert!(round_trip.state("legacy").suspended);
        assert!(round_trip.state("mapped").suspended);
    }

    #[test]
    fn mutation_abx_round_trip_preserves_unrelated_package_and_root_state() {
        let mut registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions generation="7">
                <pkg name="example" stopped="true" enabled="2">
                    <enabled-components><item name="example.Component"/></enabled-components>
                </pkg>
                <preferred-activities><item name="preserved"/></preferred-activities>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();
        assert_eq!(
            registry.enabled_state("example"),
            COMPONENT_ENABLED_STATE_DISABLED
        );
        assert!(!registry.is_application_enabled("example", true));
        assert!(!registry.is_component_enabled("example", "example.Component", true, true));
        assert!(registry.set_component_enabled_state("example", "example.Component",
            ComponentEnabledState::Disabled).unwrap());
        assert!(registry.set_component_enabled_state("example", "example.Component",
            ComponentEnabledState::Default).unwrap());
        assert!(registry.set_component_enabled_state("example", "example.Component",
            ComponentEnabledState::Enabled).unwrap());
        registry
            .set_state(
                "example",
                PackageUserState {
                    installed: false,
                    instant_app: true,
                    suspended: false,
                    virtual_preload: false,
                    first_install_time_millis: 0,
                    ce_data_inode: 0,
                },
            )
            .unwrap();

        let mut output = Vec::new();
        registry.write_abx(&mut output).unwrap();
        let round_trip = PackageUserStateRegistry::parse(output.as_slice()).unwrap();
        assert_eq!(
            round_trip.state("example"),
            PackageUserState {
                installed: false,
                instant_app: true,
                suspended: false,
                virtual_preload: false,
                first_install_time_millis: 0,
                ce_data_inode: 0,
            }
        );
        assert_eq!(
            round_trip
                .root_attributes
                .get("generation")
                .and_then(AttributeValue::as_string)
                .as_deref(),
            Some("7")
        );
        let package = round_trip
            .contents
            .iter()
            .find_map(|content| match content {
                PreservedContent::Element(element) if element.name == "pkg" => Some(element),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            package
                .attributes
                .get("stopped")
                .and_then(AttributeValue::as_bool),
            Some(true)
        );
        assert!(package.contents.iter().any(|content| {
            matches!(content, PreservedContent::Element(element) if element.name == "enabled-components")
        }));
        assert!(round_trip.contents.iter().any(|content| {
            matches!(content, PreservedContent::Element(element) if element.name == "preferred-activities")
        }));
    }

    #[test]
    fn component_enabled_state_matches_package_user_state_precedence() {
        let registry = PackageUserStateRegistry::parse(
            br#"<package-restrictions>
                <pkg name="forced" enabled="1">
                    <enabled-components><item name="forced.Enabled"/></enabled-components>
                    <disabled-components><item name="forced.Disabled"/></disabled-components>
                </pkg>
                <pkg name="manifest-disabled">
                    <enabled-components><item name="manifest-disabled.Enabled"/></enabled-components>
                </pkg>
                <pkg name="until-used" enabled="4"/>
            </package-restrictions>"#
                .as_slice(),
        )
        .unwrap();

        assert!(registry.is_application_enabled("forced", false));
        assert!(registry.is_component_enabled("forced", "forced.Enabled", false, false));
        assert!(!registry.is_component_enabled("forced", "forced.Disabled", true, true));
        assert!(registry.is_component_enabled("forced", "forced.Manifest", false, true));
        assert!(!registry.is_component_enabled(
            "manifest-disabled",
            "manifest-disabled.Enabled",
            false,
            true
        ));
        assert!(!registry.is_application_enabled("until-used", true));
    }

    #[test]
    fn aggregate_distinguishes_unknown_user_from_default_package_state() {
        let mut users = PackageUserStates::default();
        users.insert(0, PackageUserStateRegistry::default());
        assert_eq!(
            users.state(0, "new.system.package"),
            Some(PackageUserState::default())
        );
        assert_eq!(users.state(10, "new.system.package"), None);
        users.remove(0);
        assert!(!users.contains_user(0));
    }

    #[test]
    fn changing_one_user_preserves_the_other_users_in_a_snapshot() {
        let mut users = PackageUserStates::default();
        users.insert(0, PackageUserStateRegistry::default());
        users.insert(10, PackageUserStateRegistry::default());
        let snapshot = users.clone();
        assert!(Arc::ptr_eq(&users.users, &snapshot.users));

        users.registry_mut(0).unwrap().states.insert("example".to_owned(), PackageUserState {
            installed: false,
            ..PackageUserState::default()
        });
        assert!(!users.state(0, "example").unwrap().installed);
        assert!(snapshot.state(0, "example").unwrap().installed);
        assert!(Arc::ptr_eq(&users.users[&10], &snapshot.users[&10]));
    }

    #[test]
    fn resilient_user_state_falls_back_from_corrupt_main_to_reserve() {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let system_dir = std::env::temp_dir().join(format!(
            "native-package-user-state-{}-{serial}",
            std::process::id()
        ));
        let user_dir = system_dir.join("users/10");
        fs::create_dir_all(&user_dir).unwrap();
        fs::write(user_dir.join("package-restrictions.xml"), "corrupt").unwrap();
        fs::write(
            user_dir.join("package-restrictions.xml.reservecopy"),
            r#"<package-restrictions><pkg name="kept" inst="false"/></package-restrictions>"#,
        )
        .unwrap();

        let outcome = PackageUserStateRegistry::load_resilient(&system_dir, 10).unwrap();
        assert_eq!(
            outcome.source,
            Some(super::super::resilient::ReadSource::ReserveCopy)
        );
        let mut registry = outcome.value.unwrap();
        assert!(!registry.state("kept").installed);
        assert_eq!(outcome.discarded.len(), 1);
        assert!(!user_dir.join("package-restrictions.xml").exists());
        registry
            .set_state(
                "kept",
                PackageUserState {
                    installed: true,
                    instant_app: true,
                    suspended: false,
                    virtual_preload: false,
                    first_install_time_millis: 0,
                    ce_data_inode: 0,
                },
            )
            .unwrap();
        let committed = registry.write_resilient(&system_dir, 10).unwrap();
        assert!(committed.reserve_copy_error.is_none());
        let main =
            PackageUserStateRegistry::load(user_dir.join("package-restrictions.xml")).unwrap();
        let reserve =
            PackageUserStateRegistry::load(user_dir.join("package-restrictions.xml.reservecopy"))
                .unwrap();
        assert_eq!(main.state("kept"), reserve.state("kept"));
        assert_eq!(
            main.state("kept"),
            PackageUserState {
                installed: true,
                instant_app: true,
                suspended: false,
                virtual_preload: false,
                first_install_time_millis: 0,
                ce_data_inode: 0,
            }
        );
        fs::remove_dir_all(system_dir).unwrap();
    }

    #[cfg(target_os = "android")]
    #[test]
    fn loads_live_android_14_user_zero_restrictions() {
        let registry =
            PackageUserStateRegistry::load("/data/system/users/0/package-restrictions.xml")
                .unwrap();
        assert!(registry.len() > 100);
        assert!(registry.state("com.android.launcher3").installed);
    }

    #[cfg(target_os = "android")]
    #[test]
    fn round_trips_every_live_user_zero_restriction_in_memory() {
        let registry =
            PackageUserStateRegistry::load("/data/system/users/0/package-restrictions.xml")
                .unwrap();
        let mut encoded = Vec::new();
        registry.write_abx(&mut encoded).unwrap();
        let round_trip = PackageUserStateRegistry::parse(encoded.as_slice()).unwrap();
        assert_eq!(round_trip.states, registry.states);
        assert_eq!(round_trip.root_attributes, registry.root_attributes);
        assert_eq!(round_trip.contents, registry.contents);
    }
}
