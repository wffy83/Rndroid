// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SDK filters/rules/predicates. No rule policy is moved into the OEM owner.
use native_application_abi::{Reference, SharedReference};
use native_application_client::ApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_window_extensions_abi::{ActivityView, Rule};
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Original ActivityFilter value. Its strings preserve all UTF-16 code units.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityFilter {
    /// Original ComponentName package, including the original terminal wildcard.
    pub package: Vec<u16>,
    /// Original ComponentName class.
    pub class: Vec<u16>,
    /// Nullable Intent action. Null short-circuits reading Activity.getIntent.
    pub action: Option<Vec<u16>>,
}
impl ActivityFilter {
    /// Non-null, known Settings class filter constructed by the APP's own policy.
    pub fn component(package: &str, class: &str) -> Self {
        Self { package: package.encode_utf16().collect(), class: class.encode_utf16().collect(), action: None }
    }
    /// Original wildcard component filter paired with a nullable search Intent action.
    pub fn action(action: Option<&[u16]>) -> Self {
        Self { package: vec![42], class: vec![42], action: action.map(<[u16]>::to_vec) }
    }
}
/// Original selected rule subclasses, not a backend availability flag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleKind {
    /// ActivityRule: no split dimensions/placeholder are used.
    Activity,
    /// SplitPlaceholderRule: retains its actual original Intent allocation.
    Placeholder,
}
/// SDK-held reference to the original Framework Intent, allocated once by the APP.
pub struct PlaceholderIntent(Arc<Mutex<PlaceholderObject>>);
/// _intent: Framework Intent / member / original placeholder object / final rule or OEM lease release.
/// _extras: Framework Bundle / member / existing second-layer flag retention / same final release.
/// P1: the pre-existing separate Bundle is not attached to Intent by this path.
struct PlaceholderObject {
    _intent: native_intent_sdk::Intent,
    _extras: Option<native_bundle_object_client::Bundle>,
}
impl Clone for PlaceholderIntent { fn clone(&self) -> Self { Self(self.0.clone()) } }
impl PartialEq for PlaceholderIntent { fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) } }
impl Eq for PlaceholderIntent {}
impl PlaceholderIntent {
    /// Adopts the original Intent reference and existing opaque Bundle retention.
    pub fn new(intent: native_intent_sdk::Intent,
        extras: Option<native_bundle_object_client::Bundle>) -> Self {
        Self(Arc::new(Mutex::new(PlaceholderObject { _intent: intent, _extras: extras })))
    }
}
/// Original ActivityRule/SplitPlaceholderRule values used by the same SDK rule tracker.
#[derive(Clone)]
pub struct EmbeddingRule {
    /// Original nullable tag; independent null tags do not collide in the tag map.
    pub tag: Option<Vec<u16>>,
    /// Selected original subclass.
    pub kind: RuleKind,
    /// Original filter value set (duplicate filters are eliminated by the constructor).
    pub filters: Vec<ActivityFilter>,
    /// ActivityRule.alwaysExpand.
    pub always_expand: bool,
    /// Original SplitRule bounds, in density-independent units.
    pub min_width_dp: i32,
    /// Original height constraint, independently held.
    pub min_height_dp: i32,
    /// Original minimum smallest display width.
    pub min_smallest_width_dp: i32,
    /// Original portrait aspect ratio constraint; zero is ALWAYS_ALLOW.
    pub max_aspect_ratio_portrait: f32,
    /// Original default landscape constraint, independently held.
    pub max_aspect_ratio_landscape: f32,
    /// Default split ratio.
    pub split_ratio: f32,
    /// Original SplitAttributes direction, not a device-wide layout guess.
    pub layout_direction: i32,
    /// Original placeholder sticky flag.
    pub sticky: bool,
    /// Original FinishBehavior translated to OEM enum.
    pub finish_primary_with_placeholder: i32,
    /// Original nullable placeholder Intent object.
    pub placeholder_intent: Option<PlaceholderIntent>,
}
impl PartialEq for EmbeddingRule {
    fn eq(&self, other: &Self) -> bool {
        // Original Set equality is independent of filter iteration order. Preserve
        // that order for predicate evaluation instead of sorting the stored set.
        self.tag == other.tag && self.kind == other.kind
            && self.filters.len() == other.filters.len()
            && self.filters.iter().all(|filter| other.filters.contains(filter))
            && self.always_expand == other.always_expand
            && self.min_width_dp == other.min_width_dp && self.min_height_dp == other.min_height_dp
            && self.min_smallest_width_dp == other.min_smallest_width_dp
            && self.max_aspect_ratio_portrait == other.max_aspect_ratio_portrait
            && self.max_aspect_ratio_landscape == other.max_aspect_ratio_landscape
            && self.split_ratio == other.split_ratio && self.layout_direction == other.layout_direction
            && self.sticky == other.sticky
            && self.finish_primary_with_placeholder == other.finish_primary_with_placeholder
            && self.placeholder_intent == other.placeholder_intent
    }
}
impl EmbeddingRule {
    /// Original SplitAttributes.SplitType.ratio with STRICT validation, before rule build.
    /// A rejected ratio leaves the builder's previous ratio unchanged.
    pub fn set_split_ratio(&mut self, ratio: f32) -> Result<(), CallbackFailure> {
        if !(ratio > 0.0 && ratio < 1.0) {
            let message = format!("Ratio must be in range (0.0, 1.0). Use SplitType.expandContainers() instead of 0 or 1. value: {}",
                native_float_sdk::to_string(ratio));
            let units: Vec<_> = message.encode_utf16().collect();
            let failure = native_throwable_sdk::exception_message(Some(&units),
                Some("androidx.window.core.WindowStrictModeException"))?;
            // The original drop(2) hid Java specification-helper frames. Native
            // diagnostics retain the actual failure-site capture: two Java
            // frames do not identify two Native frames or an equivalent caller.
            return Err(failure.into_callback_failure());
        }
        self.split_ratio = ratio;
        Ok(())
    }
    /// Original ActivityRule.Builder(filters).setAlwaysExpand(...).build().
    pub fn activity(filters: Vec<ActivityFilter>, always_expand: bool) -> Self {
        Self { tag: None, kind: RuleKind::Activity, filters: unique_filters(filters), always_expand,
            min_width_dp: 0, min_height_dp: 0, min_smallest_width_dp: 0,
            max_aspect_ratio_portrait: 0.0, max_aspect_ratio_landscape: 0.0,
            split_ratio: 0.5, layout_direction: 3, sticky: false,
            finish_primary_with_placeholder: 2, placeholder_intent: None }
    }
    /// Original selected placeholder builder defaults, before APP-specified changes.
    pub fn placeholder(filters: Vec<ActivityFilter>, intent: PlaceholderIntent) -> Self {
        Self { kind: RuleKind::Placeholder, min_width_dp: 600, min_smallest_width_dp: 600,
            max_aspect_ratio_portrait: 1.4, max_aspect_ratio_landscape: 0.0,
            placeholder_intent: Some(intent), ..Self::activity(filters, false) }
    }
}
fn unique_filters(filters: Vec<ActivityFilter>) -> Vec<ActivityFilter> {
    let mut values = Vec::new();
    for filter in filters { if !values.contains(&filter) { values.push(filter); } }
    values
}
struct Predicate { rule: EmbeddingRule, _context: ApplicationContext }
pub(crate) fn translate(rule: &EmbeddingRule, context: &ApplicationContext) -> Rule {
    let owner = Arc::new(Predicate { rule: rule.clone(), _context: context.clone() });
    let has_placeholder_intent = rule.placeholder_intent.is_some();
    let placeholder_intent = unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        rule.placeholder_intent.as_ref()
            .map_or(std::ptr::null(), |intent| Arc::into_raw(intent.0.clone()).cast()),
        retain_intent, release_intent,
    )) };
    Rule { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(owner).cast(), retain_rule, release_rule,
    )) },
        kind: if rule.kind == RuleKind::Activity { 0 } else { 1 }, tag,
        matches_activity, always_expand: rule.always_expand, min_width_dp: rule.min_width_dp,
        min_height_dp: rule.min_height_dp, min_smallest_width_dp: rule.min_smallest_width_dp,
        max_aspect_ratio_portrait: rule.max_aspect_ratio_portrait,
        max_aspect_ratio_landscape: rule.max_aspect_ratio_landscape, split_ratio: rule.split_ratio,
        layout_direction: rule.layout_direction, sticky: rule.sticky,
        finish_primary_with_placeholder: rule.finish_primary_with_placeholder, placeholder_intent, has_placeholder_intent,
        source: context.shared_application_reference() }
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setEmbeddingRules(Set):retainPredicate
unsafe extern "C" fn retain_rule(data: *const c_void) { Arc::increment_strong_count(data.cast::<Predicate>()); }
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setEmbeddingRules(Set):releasePredicate
unsafe extern "C" fn release_rule(data: *const c_void) { drop(Arc::from_raw(data.cast::<Predicate>())); }
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setEmbeddingRules(Set):getTag
unsafe extern "C" fn tag(data: *const c_void, out: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool)) {
    let tag = (*data.cast::<Predicate>()).rule.tag.as_deref();
    let units = tag.unwrap_or(&[]);
    emit(out, units.as_ptr(), units.len(), tag.is_some());
}
// ABI-WINDOW: androidx.window.extensions.embedding.SplitPlaceholderRule#getPlaceholderIntent():retain
unsafe extern "C" fn retain_intent(data: *const c_void) {
    if !data.is_null() { Arc::increment_strong_count(data.cast::<Mutex<PlaceholderObject>>()); }
}
// ABI-WINDOW: androidx.window.extensions.embedding.SplitPlaceholderRule#getPlaceholderIntent():release
unsafe extern "C" fn release_intent(data: *const c_void) {
    if !data.is_null() { drop(Arc::from_raw(data.cast::<Mutex<PlaceholderObject>>())); }
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityEmbeddingComponent#setEmbeddingRules(Set):matchesActivity
unsafe extern "C" fn matches_activity(data: *const c_void, activity: *const ActivityView, output: *mut bool) -> *mut c_void {
    let rule = &(*data.cast::<Predicate>()).rule;
    let result = (|| {
        for filter in &rule.filters {
            let view = &*activity;
            let mut component: Option<(Vec<u16>, Vec<u16>)> = None;
            super::failure_handle((view.component)(view.activity,
                (&mut component as *mut Option<(Vec<u16>, Vec<u16>)>).cast(), receive_component))?;
            let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut matches = components_matching(Some(&component), filter)?;
            if !matches {
                // Original Activity.getIntent()?.let { isIntentMatching(...) }.
                let mut intent: (bool, Option<(Vec<u16>, Vec<u16>)>) = (false, None);
                super::failure_handle((view.intent_component)(view.activity,
                    (&mut intent as *mut (bool, Option<(Vec<u16>, Vec<u16>)>)).cast(), receive_intent_component))?;
                if intent.0 {
                    matches = components_matching(intent.1.as_ref(), filter)?;
                    if !matches && intent.1.is_none() {
                        let mut package: Option<Vec<u16>> = None;
                        super::failure_handle((view.intent_package)(view.activity,
                            (&mut package as *mut Option<Vec<u16>>).cast(), receive_intent_package))?;
                        if let Some(package) = package {
                            matches = wildcard(&package, &filter.package)? && filter.class == [42];
                        }
                    }
                }
            }
            if !matches { continue; }
            if let Some(expected) = &filter.action {
                let mut action: Option<Vec<u16>> = None;
                super::failure_handle((view.intent_action)(view.activity,
                    (&mut action as *mut Option<Vec<u16>>).cast(), receive_action))?;
                if action.as_ref() != Some(expected) { continue; }
            }
            return Ok::<bool, CallbackFailure>(true);
        }
        Ok(false)
    })();
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):receiveComponentName
unsafe extern "C" fn receive_component(out: *mut c_void, package: *const u16, package_len: usize,
    class: *const u16, class_len: usize, present: bool) {
    let copy = |data: *const u16, len: usize| if len == 0 { Vec::new() }
        else { std::slice::from_raw_parts(data, len).to_vec() };
    *out.cast::<Option<(Vec<u16>, Vec<u16>)>>() = present.then(|| (copy(package, package_len), copy(class, class_len)));
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):receiveIntentAction
unsafe extern "C" fn receive_action(out: *mut c_void, data: *const u16, len: usize, present: bool) {
    *out.cast::<Option<Vec<u16>>>() = present.then(|| if len == 0 { Vec::new() }
        else { std::slice::from_raw_parts(data, len).to_vec() });
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):receiveIntentComponent
unsafe extern "C" fn receive_intent_component(out: *mut c_void, package: *const u16, package_len: usize,
    class: *const u16, class_len: usize, present: bool, intent_present: bool) {
    let copy = |ptr: *const u16, len: usize| if len == 0 { Vec::new() }
        else { std::slice::from_raw_parts(ptr, len).to_vec() };
    *out.cast::<(bool, Option<(Vec<u16>, Vec<u16>)>)>() = (intent_present,
        present.then(|| (copy(package, package_len), copy(class, class_len))));
}
// ABI-WINDOW: androidx.window.extensions.embedding.ActivityRule#matchesActivity(Activity):receiveIntentPackage
unsafe extern "C" fn receive_intent_package(out: *mut c_void, data: *const u16, len: usize, present: bool) {
    *out.cast::<Option<Vec<u16>>>() = present.then(|| if len == 0 { Vec::new() }
        else { std::slice::from_raw_parts(data, len).to_vec() });
}
fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
fn components_matching(component: Option<&(Vec<u16>, Vec<u16>)>, filter: &ActivityFilter)
    -> Result<bool, CallbackFailure> {
    let (package, class) = match component {
        None => return Ok(filter.package == [42] && filter.class == [42]),
        Some(value) => value,
    };
    if package.contains(&42) || class.contains(&42) {
        return Err(argument("Wildcard can only be part of the rule."));
    }
    // Kotlin computes both locals before its Boolean conjunction.
    let packages = wildcard(package, &filter.package)?;
    let classes = wildcard(class, &filter.class)?;
    Ok(packages && classes)
}
fn wildcard(actual: &[u16], rule: &[u16]) -> Result<bool, CallbackFailure> {
    if actual == rule || rule == [42] { return Ok(true); }
    if !rule.contains(&42) { return Ok(false); }
    if rule.iter().filter(|unit| **unit == 42).count() != 1 || rule.last() != Some(&42) {
        return Err(argument("Name pattern with a wildcard must only contain a single wildcard in the end"));
    }
    Ok(actual.starts_with(&rule[..rule.len() - 1]))
}
