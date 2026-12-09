// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ManagedServices' approval/default fields. These are per ManagedServices instance, not a
//! PackageManager permission store. Service binding and policy-file transactions stay outside
//! these field operations, at their original call sites.
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_xml::{serializer::ResolvedSerializer, TypedElement};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Original ManagedServices approval granularity.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ApprovalLevel {
    /// Approval covers a package, as used by ConditionProviders.
    Package,
    /// Approval names individual service components, the ManagedServices default.
    Component,
}

#[derive(Default)]
struct Defaults {
    components: Vec<Utf16ComponentName>,
    packages: Vec<Vec<u16>>,
}
#[derive(Default)]
struct UserApproval {
    // Boolean.hashCode sorts true (1231) before false (1237).
    primary: Option<Vec<Vec<u16>>>,
    secondary: Option<Vec<Vec<u16>>>,
}
impl UserApproval {
    fn lists(&self) -> impl Iterator<Item = (bool, &Vec<Vec<u16>>)> {
        self.primary.as_ref().map(|v| (true, v)).into_iter()
            .chain(self.secondary.as_ref().map(|v| (false, v)))
    }
}
#[derive(Default)]
struct Approved {
    // Integer.hashCode is the user id: BTreeMap retains ArrayMap's signed-hash order.
    users: BTreeMap<i32, UserApproval>,
    user_set: BTreeMap<i32, Vec<Vec<u16>>>,
    user_changed: BTreeMap<i32, bool>,
}

/// Original mDefaultsLock and mApproved, with their respective fields kept under the same locks.
/// Constructing this storage does not perform ManagedServices' Context/Handler/User setup.
pub struct ApprovalState {
    level: ApprovalLevel,
    defaults: Mutex<Defaults>,
    approved: Mutex<Approved>,
}
impl ApprovalState {
    /// The concrete constructor selects its original approval level before consuming lists.
    pub fn new(level: ApprovalLevel) -> Self {
        Self { level, defaults: Mutex::new(Defaults::default()),
            approved: Mutex::new(Approved::default()) }
    }

    /// addDefaultComponentOrPackage: package approval retains the entire supplied string;
    /// component approval unflattens it and stores both the component and its package.
    pub fn add_default(&self, value: &[u16]) {
        if value.is_empty() { return; }
        let mut defaults = self.defaults.lock().unwrap_or_else(|e| e.into_inner());
        if self.level == ApprovalLevel::Package {
            add_text(&mut defaults.packages, value.to_vec());
        } else if let Some(component) = Utf16ComponentName::unflatten_utf16(value) {
            add_text(&mut defaults.packages, component.package_utf16().to_vec());
            add_component(&mut defaults.components, component);
        }
    }

    /// XML defaults deliberately accept component strings even for package approval. A repeated
    /// read adds to the existing sets rather than replacing or clearing them.
    pub fn read_defaults(&self, element: &impl TypedElement) -> std::io::Result<()> {
        let Some(value) = element.read_utf16("defaults")? else { return Ok(()); };
        if value.is_empty() { return Ok(()); }
        let mut defaults = self.defaults.lock().unwrap_or_else(|e| e.into_inner());
        for item in split_colon(&value).into_iter().filter(|item| !item.is_empty()) {
            if let Some(component) = Utf16ComponentName::unflatten_utf16(item) {
                add_text(&mut defaults.packages, component.package_utf16().to_vec());
                add_component(&mut defaults.components, component);
            } else { add_text(&mut defaults.packages, item.to_vec()); }
        }
        Ok(())
    }

    /// Original isDefaultComponentOrPackage selects the set by parse success, not approval level.
    pub fn is_default(&self, value: &[u16]) -> bool {
        let defaults = self.defaults.lock().unwrap_or_else(|e| e.into_inner());
        match Utf16ComponentName::unflatten_utf16(value) {
            Some(component) => defaults.components.contains(&component),
            None => defaults.packages.iter().any(|item| item == value),
        }
    }

    /// Returns original ArraySet iteration order, for upgradeDefaultsXmlVersion's empty check.
    pub fn default_packages(&self) -> Vec<Vec<u16>> {
        self.defaults.lock().unwrap_or_else(|e| e.into_inner()).packages.clone()
    }
    /// Returns original ComponentName hash order, with equal-hash insertion order retained.
    pub fn default_components(&self) -> Vec<Utf16ComponentName> {
        self.defaults.lock().unwrap_or_else(|e| e.into_inner()).components.clone()
    }

    /// NotificationAssistants.resetDefaultFromConfig clears both default sets under the
    /// original defaults lock before its resource-derived reload.
    pub fn clear_defaults(&self) {
        let mut defaults = self.defaults.lock().unwrap_or_else(|e| e.into_inner());
        defaults.components.clear();
        defaults.packages.clear();
    }

    // Original upgradeDefaultsXmlVersion's base portion. No mDefaultsLock is held while
    // reading mApproved or calling the subclass resource loader afterward.
    pub(crate) fn upgrade_defaults_from_approved(&self) -> bool {
        let empty = || {
            let defaults = self.defaults.lock().unwrap_or_else(|e| e.into_inner());
            defaults.components.is_empty() && defaults.packages.is_empty()
        };
        if empty() {
            match self.level {
                ApprovalLevel::Component => {
                    for component in self.allowed_components(0) { self.add_default(&component.flatten_utf16()); }
                }
                ApprovalLevel::Package => {
                    for package in self.allowed_packages(0) { self.add_default(&package); }
                }
            }
        }
        empty()
    }

    /// addApprovedList's four-argument path. Null userSet uses approved; explicit empty does not.
    /// Empty approved still creates the user/primary entry and the user's user-set entry.
    pub fn add_approved_list(&self, approved: Option<&[u16]>, user: i32, primary: bool,
        user_set: Option<&[u16]>) {
        let approved = approved.unwrap_or_default();
        let user_set = user_set.unwrap_or(approved);
        let mut state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        let by_type = state.users.entry(user).or_default();
        let list = if primary { &mut by_type.primary } else { &mut by_type.secondary }
            .get_or_insert_with(Vec::new);
        for item in split_colon(approved) {
            if let Some(item) = self.approved_value(item) { add_text(list, item); }
        }
        let list = state.user_set.entry(user).or_default();
        for item in split_colon(user_set) {
            if let Some(item) = self.approved_value(item) { add_text(list, item); }
        }
    }

    fn approved_value(&self, value: &[u16]) -> Option<Vec<u16>> {
        match self.level {
            ApprovalLevel::Component => Utf16ComponentName::unflatten_utf16(value)
                .map(|_| value.to_vec()), // Preserve the original relative spelling.
            ApprovalLevel::Package => Some(package_name(value)),
        }
    }

    /// Exact membership, without normalizing the caller's string or checking package grants.
    pub fn is_allowed(&self, value: &[u16], user: i32) -> bool {
        self.approved.lock().unwrap_or_else(|e| e.into_inner()).users.get(&user)
            .map_or(false, |u| u.lists().any(|(_, list)| list.iter().any(|item| item == value)))
    }
    /// Original isPackageAllowed, including a component approval for this package.
    pub fn is_package_allowed(&self, package: &[u16], user: i32) -> bool {
        self.approved.lock().unwrap_or_else(|error| error.into_inner()).users.get(&user)
            .is_some_and(|user| user.lists().any(|(_, values)| values.iter().any(|value|
                value.split(|unit| *unit == u16::from(b'/')).next() == Some(package))))
    }
    /// Original user-set membership is separate from approval membership.
    pub fn is_user_set(&self, value: &[u16], user: i32) -> bool {
        self.approved.lock().unwrap_or_else(|e| e.into_inner()).user_set.get(&user)
            .map_or(false, |list| list.iter().any(|item| item == value))
    }
    /// getAllowedPackages excludes empty packages but does not deduplicate across primary lists.
    pub fn allowed_packages(&self, user: i32) -> Vec<Vec<u16>> {
        let state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        state.users.get(&user).into_iter().flat_map(|u| u.lists())
            .flat_map(|(_, list)| list.iter().map(|v| package_name(v)))
            .filter(|v| !v.is_empty()).collect()
    }
    /// getAllowedComponents likewise retains duplicates across primary and secondary lists.
    pub fn allowed_components(&self, user: i32) -> Vec<Utf16ComponentName> {
        let state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        state.users.get(&user).into_iter().flat_map(|u| u.lists())
            .flat_map(|(_, list)| list.iter().filter_map(|v| Utf16ComponentName::unflatten_utf16(v)))
            .collect()
    }

    /// Original getAllowedComponents(userIds), including live package-to-service resolution
    /// under mApproved for each user. Empty profile input naturally performs no queries;
    /// it is not a special readiness branch or an invented current-user value.
    pub fn allowed_components_by_user(&self, users: &[i32], context: &crate::native_managed_services::ContextFields)
        -> binder::Result<BTreeMap<i32, Vec<Utf16ComponentName>>> {
        let mut result: BTreeMap<i32, Vec<Utf16ComponentName>> = BTreeMap::new();
        for user in users {
            let state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(approved) = state.users.get(user) {
                for (_, list) in approved.lists() {
                    let components = result.entry(*user).or_default();
                    for value in list.iter().filter(|value| !value.is_empty()) {
                        if let Some(component) = Utf16ComponentName::unflatten_utf16(value) {
                            add_component(components, component);
                        } else {
                            for component in context.query_package_for_services(Some(value), *user)? {
                                add_component(components, component);
                            }
                        }
                    }
                }
            }
        }
        Ok(result)
    }
    /// getApproved joins the actual set order rather than sorting by lexical name.
    pub fn approved(&self, user: i32, primary: bool) -> Vec<u16> {
        let state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        let list = state.users.get(&user).and_then(|u|
            if primary { u.primary.as_ref() } else { u.secondary.as_ref() });
        list.map_or_else(Vec::new, |list| join_colon(list))
    }
    /// readXml stores this flag before the package predicate and user-existence checks.
    pub fn set_user_changed_from_xml(&self, user: i32, changed: bool) {
        self.approved.lock().unwrap_or_else(|e| e.into_inner()).user_changed.insert(user, changed);
    }

    /// Assistant.hasUserSet consults only mIsUserChanged, not the separately retained
    /// mUserSetServices membership. An absent Boolean is false.
    pub fn has_user_changed(&self, user: i32) -> bool {
        self.approved.lock().unwrap_or_else(|e| e.into_inner()).user_changed
            .get(&user).copied().unwrap_or(false)
    }

    /// NotificationAssistants.upgradeUserSet iterates existing approved user keys and records
    /// whether each user's ArraySet of user-set services is nonempty, without replacing it.
    pub fn upgrade_assistant_user_set(&self) {
        let mut state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        let users: Vec<_> = state.users.keys().copied().collect();
        for user in users {
            let changed = state.user_set.get(&user).map_or(false, |values| !values.is_empty());
            state.user_changed.insert(user, changed);
        }
    }

    /// Inherited setPackageOrComponentEnabled's mApproved mutation only. The concrete owner
    /// performs its original log, Listener broadcast, and rebindServices after this returns.
    /// mUserSetServices stores the caller's raw spelling, not getApprovedValue's canonical form.
    pub fn set_package_or_component_enabled(&self, value: &[u16], user: i32,
        primary: bool, enabled: bool, user_set: bool) {
        let mut state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        let by_type = state.users.entry(user).or_default();
        let list = if primary { &mut by_type.primary } else { &mut by_type.secondary }
            .get_or_insert_with(Vec::new);
        if let Some(approved) = self.approved_value(value) {
            if enabled { add_text(list, approved); }
            else { list.retain(|item| item != &approved); }
        }
        let list = state.user_set.entry(user).or_default();
        if user_set { add_text(list, value.to_vec()); }
        else { list.retain(|item| item.as_slice() != value); }
    }

    /// Original default attribute writer. ConditionProviders overrides the base component list
    /// with the package list; this choice is independent of approval granularity.
    pub fn write_defaults(&self, out: &mut ResolvedSerializer<'_>,
        packages: bool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let defaults = self.defaults.lock().unwrap_or_else(|e| e.into_inner());
        let values = if packages { defaults.packages.clone() } else {
            defaults.components.iter().map(Utf16ComponentName::flatten_utf16).collect()
        };
        out.attribute_utf16("defaults", &join_colon(&values))
    }

    /// Base service_listing body for owners without Settings reflection, with the original
    /// per-entry subclass extension point. Caller owns root/defaults, backup trimming and tails.
    /// The first extension executes under mApproved at writeExtraAttributes; the second runs
    /// after each endTag, still under mApproved, where Listener reflects primary values to
    /// Settings for not-yet-migrated observers. Neither is batched after the loop.
    pub fn write_listings(&self, out: &mut ResolvedSerializer<'_>,
        backup_user: Option<i32>,
        mut extra: impl FnMut(&mut ResolvedSerializer<'_>, i32)
            -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
        mut after_listing: impl FnMut(i32, bool, &[u16])
            -> Result<(), Box<dyn std::error::Error + Send + Sync>>)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let state = self.approved.lock().unwrap_or_else(|e| e.into_inner());
        for (user, by_type) in &state.users {
            if backup_user.map_or(false, |id| id != *user) { continue; }
            for (primary, list) in by_type.lists() {
                let allowed_items = join_colon(list);
                out.start_tag("service_listing")?;
                out.attribute_utf16("approved", &allowed_items)?;
                out.attribute_int("user", *user)?;
                out.attribute_boolean("primary", primary)?;
                if let Some(changed) = state.user_changed.get(user) {
                    out.attribute_boolean("user_changed", *changed)?;
                } else if let Some(user_set) = state.user_set.get(user) {
                    out.attribute_utf16("user_set_services", &join_colon(user_set))?;
                }
                extra(out, *user)?;
                out.end_tag("service_listing")?;
                // ManagedServices reflects primary approvals to Settings only after endTag,
                // still within the same mApproved monitor and before the next listing.
                after_listing(*user, primary, &allowed_items)?;
            }
        }
        Ok(())
    }
}

fn package_name(value: &[u16]) -> Vec<u16> {
    Utf16ComponentName::unflatten_utf16(value)
        .map_or_else(|| value.to_vec(), |c| c.package_utf16().to_vec())
}
fn text_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(*c)))
}
fn add_text(values: &mut Vec<Vec<u16>>, value: Vec<u16>) {
    if values.contains(&value) { return; }
    let hash = text_hash(&value);
    let position = values.partition_point(|v| text_hash(v) <= hash);
    values.insert(position, value);
}
fn add_component(values: &mut Vec<Utf16ComponentName>, value: Utf16ComponentName) {
    if values.contains(&value) { return; }
    let hash = |c: &Utf16ComponentName|
        text_hash(c.package_utf16()).wrapping_add(text_hash(c.class_utf16()));
    let position = values.partition_point(|v| hash(v) <= hash(&value));
    values.insert(position, value);
}
fn split_colon(value: &[u16]) -> Vec<&[u16]> {
    // Java split with limit=0 keeps the sole empty element for an empty input, but drops
    // trailing empty elements when a separator matched.
    let mut parts: Vec<_> = value.split(|u| *u == u16::from(b':')).collect();
    if !value.is_empty() { while parts.last().map_or(false, |p| p.is_empty()) { parts.pop(); } }
    parts
}
fn join_colon(values: &[Vec<u16>]) -> Vec<u16> { values.join(&u16::from(b':')) }
