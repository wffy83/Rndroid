// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/notification/ZenModeDiff.java
// Copyright (C) 2023 The Android Open Source Project

//! Android 14 `ZenModeDiff.ConfigDiff` used by the original ZenLog traceConfig call.
//!
//! This is the Framework value owner, not a second NMS config authority. It observes the
//! supplied config/rule values at construction and preserves Java ArrayMap/ArraySet hash order.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_zen_mode_config::{
    config::{RuleRef, ZenModeConfig},
    rule::ZenRule,
};
use std::sync::Arc;

type JavaString = Vec<u16>;

fn units(value: &str) -> JavaString {
    value.to_utf16_vec()
}

fn java_hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}

fn optional<T: ?Sized>(value: Option<&T>, format: impl FnOnce(&T) -> JavaString) -> JavaString {
    value.map_or_else(|| units("null"), format)
}

struct FieldDiff {
    name: &'static str,
    // FieldDiff captures the original field values in its constructor, but Java formats
    // mFrom/mTo only in toString, after traceConfig has formatted newConfig.toString().
    from: Box<dyn Fn() -> JavaString>,
    to: Box<dyn Fn() -> JavaString>,
}

fn add_if_changed<T: Clone + PartialEq + 'static>(
    fields: &mut Vec<FieldDiff>,
    name: &'static str,
    from: &T,
    to: &T,
    format: fn(&T) -> JavaString,
) {
    if from != to {
        let from = from.clone();
        let to = to.clone();
        fields.push(FieldDiff {
            name,
            from: Box::new(move || format(&from)),
            to: Box::new(move || format(&to)),
        });
    }
}

fn sort_fields(fields: &mut [FieldDiff]) {
    // ArrayMap stores keys by signed Java String hash. Stable collision order is insertion order.
    fields.sort_by_key(|field| java_hash(&units(field.name)));
}

fn append_field(out: &mut JavaString, field: &FieldDiff) {
    out.extend(units(field.name));
    out.push(u16::from(b':'));
    out.extend((field.from)());
    out.extend(units("->"));
    out.extend((field.to)());
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Existence {
    Neither,
    Added,
    Removed,
}

impl Existence {
    fn between<T>(from: Option<&T>, to: Option<&T>) -> Self {
        match (from.is_some(), to.is_some()) {
            (false, true) => Self::Added,
            (true, false) => Self::Removed,
            _ => Self::Neither,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Neither => "",
            Self::Added => "added",
            Self::Removed => "removed",
        }
    }
}

struct RuleDiff {
    existence: Existence,
    fields: Vec<FieldDiff>,
    active_to: Option<bool>,
}

impl RuleDiff {
    fn from_refs(from: Option<&RuleRef>, to: Option<&RuleRef>) -> Self {
        match (from, to) {
            (None, None) => Self::new(None, None),
            (Some(from), None) => {
                let from = from.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                Self::new(Some(&from), None)
            }
            (None, Some(to)) => {
                let to = to.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                Self::new(None, Some(&to))
            }
            (Some(from), Some(to)) if Arc::ptr_eq(from, to) => {
                let rule = from.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                Self::new(Some(&rule), Some(&rule))
            }
            (Some(from), Some(to)) => {
                // The two original live rule objects are not copied. Stable address order
                // prevents an inversion between callers while the surrounding config owner
                // retains the original setConfig monitor and RuleDiff reads its fields.
                if Arc::as_ptr(from) < Arc::as_ptr(to) {
                    let from = from.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    let to = to.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    Self::new(Some(&from), Some(&to))
                } else {
                    let to = to.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    let from = from.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    Self::new(Some(&from), Some(&to))
                }
            }
        }
    }

    fn new(from: Option<&ZenRule>, to: Option<&ZenRule>) -> Self {
        let existence = Existence::between(from, to);
        // Original RuleDiff computes automatic-active change even for add/remove, but its
        // `hasDiff()` deliberately does not count an active-only change.
        let old_active = from.map_or(false, ZenRule::is_automatic_active);
        let new_active = to.map_or(false, ZenRule::is_automatic_active);
        let active_to = (old_active != new_active).then_some(new_active);
        let mut fields = Vec::new();
        if let (Some(from), Some(to)) = (from, to) {
            macro_rules! scalar {
                ($name:literal, $member:ident) => {
                    add_if_changed(&mut fields, $name, &from.$member, &to.$member, |value| {
                        units(&value.to_string())
                    });
                };
            }
            macro_rules! string {
                ($name:literal, $member:ident) => {
                    add_if_changed(&mut fields, $name, &from.$member, &to.$member, |value| {
                        optional(value.as_deref(), |text: &[u16]| text.to_vec())
                    });
                };
            }
            scalar!("enabled", enabled);
            scalar!("snoozing", snoozing);
            string!("name", name);
            scalar!("zenMode", zen_mode);
            add_if_changed(
                &mut fields,
                "conditionId",
                &from.condition_id,
                &to.condition_id,
                |value| optional(value.as_ref(), |uri| uri.as_utf16().to_vec()),
            );
            add_if_changed(
                &mut fields,
                "condition",
                &from.condition,
                &to.condition,
                |value| optional(value.as_ref(), |condition| condition.java_to_string_utf16()),
            );
            add_if_changed(
                &mut fields,
                "component",
                &from.component,
                &to.component,
                |value| optional(value.as_ref(), |component| component.java_to_string_utf16()),
            );
            add_if_changed(
                &mut fields,
                "configurationActivity",
                &from.configuration_activity,
                &to.configuration_activity,
                |value| optional(value.as_ref(), |component| component.java_to_string_utf16()),
            );
            string!("id", id);
            scalar!("creationTime", creation_time);
            string!("enabler", enabler);
            add_if_changed(
                &mut fields,
                "zenPolicy",
                &from.policy,
                &to.policy,
                |value| optional(value.as_ref(), |policy| policy.java_to_string_utf16()),
            );
            scalar!("modified", modified);
            string!("pkg", package);
            sort_fields(&mut fields);
        }
        Self {
            existence,
            fields,
            active_to,
        }
    }

    fn has_diff(&self) -> bool {
        self.existence != Existence::Neither || !self.fields.is_empty()
    }

    fn java_to_string_utf16(&self) -> JavaString {
        let mut out = units("ZenRuleDiff{");
        if !self.has_diff() {
            out.extend(units("no changes"));
        }
        out.extend(units(self.existence.name()));
        for (index, field) in self.fields.iter().enumerate() {
            if index > 0 {
                out.extend(units(", "));
            }
            append_field(&mut out, field);
        }
        if let Some(active) = self.active_to {
            if !self.fields.is_empty() {
                out.extend(units(", "));
            }
            out.extend(units(if active { "(->active)" } else { "(->inactive)" }));
        }
        out.push(u16::from(b'}'));
        out
    }
}

/// Original ConfigDiff value observed by ZenLog.traceConfig, including null existence changes.
pub struct ConfigDiff {
    existence: Existence,
    fields: Vec<FieldDiff>,
    manual: Option<RuleDiff>,
    automatic: Vec<(JavaString, RuleDiff)>,
}

impl ConfigDiff {
    pub fn new(from: Option<&ZenModeConfig>, to: Option<&ZenModeConfig>) -> Self {
        let existence = Existence::between(from, to);
        let mut fields = Vec::new();
        let mut manual = None;
        let mut automatic = Vec::new();
        if let (Some(from), Some(to)) = (from, to) {
            macro_rules! scalar {
                ($name:literal, $member:ident) => {
                    add_if_changed(&mut fields, $name, &from.$member, &to.$member, |value| {
                        units(&value.to_string())
                    });
                };
            }
            scalar!("user", user);
            scalar!("allowAlarms", allow_alarms);
            scalar!("allowMedia", allow_media);
            scalar!("allowSystem", allow_system);
            scalar!("allowCalls", allow_calls);
            scalar!("allowReminders", allow_reminders);
            scalar!("allowEvents", allow_events);
            scalar!("allowRepeatCallers", allow_repeat_callers);
            scalar!("allowMessages", allow_messages);
            scalar!("allowConversations", allow_conversations);
            add_if_changed(
                &mut fields,
                "allowCallsFrom",
                &from.calls_from,
                &to.calls_from,
                |value| units(ZenModeConfig::source_to_string(*value)),
            );
            add_if_changed(
                &mut fields,
                "allowMessagesFrom",
                &from.messages_from,
                &to.messages_from,
                |value| units(ZenModeConfig::source_to_string(*value)),
            );
            add_if_changed(
                &mut fields,
                "allowConversationsFrom",
                &from.conversations_from,
                &to.conversations_from,
                |value| {
                    units(&crate::native_zen_policy::ZenPolicy::conversation_type_to_string(
                        *value,
                    ))
                },
            );
            scalar!("suppressedVisualEffects", suppressed_visual_effects);
            scalar!("areChannelsBypassingDnd", channels_bypass_dnd);
            sort_fields(&mut fields);

            // ArraySet union: add old ArrayMap keys, then new; sorted signed Java String hash.
            // ArrayMap storing the resulting RuleDiffs uses that same order, including stable
            // collision insertion. Rule values are read only when their key is visited.
            let mut keys: Vec<JavaString> = from
                .automatic_rules()
                .map(|(key, _)| key.to_vec())
                .collect();
            for (key, _) in to.automatic_rules() {
                if !keys.iter().any(|existing| existing.as_slice() == key) {
                    keys.push(key.to_vec());
                }
            }
            keys.sort_by_key(|key| java_hash(key));
            for key in keys {
                let old = from
                    .automatic_rules()
                    .find(|(candidate, _)| *candidate == key.as_slice())
                    .map(|(_, rule)| rule);
                let new = to
                    .automatic_rules()
                    .find(|(candidate, _)| *candidate == key.as_slice())
                    .map(|(_, rule)| rule);
                let diff = RuleDiff::from_refs(old.as_ref(), new.as_ref());
                if diff.has_diff() {
                    automatic.push((key, diff));
                }
            }

            // Original ConfigDiff constructs automatic RuleDiffs before its manual RuleDiff;
            // the printed order is separately fields, manual, then automatic.
            let manual_diff =
                RuleDiff::from_refs(from.manual_rule.as_ref(), to.manual_rule.as_ref());
            if manual_diff.has_diff() {
                manual = Some(manual_diff);
            }
        }
        Self {
            existence,
            fields,
            manual,
            automatic,
        }
    }

    pub fn has_diff(&self) -> bool {
        self.existence != Existence::Neither
            || !self.fields.is_empty()
            || self.manual.is_some()
            || !self.automatic.is_empty()
    }

    pub fn java_to_string_utf16(&self) -> JavaString {
        let mut out = units("Diff[");
        if !self.has_diff() {
            out.extend(units("no changes"));
        }
        out.extend(units(self.existence.name()));
        let mut first = true;
        for field in &self.fields {
            if !first {
                out.extend(units(",\n"));
            }
            first = false;
            append_field(&mut out, field);
        }
        if let Some(manual) = &self.manual {
            if !first {
                out.extend(units(",\n"));
            }
            first = false;
            out.extend(units("manualRule:"));
            out.extend(manual.java_to_string_utf16());
        }
        for (key, diff) in &self.automatic {
            if !first {
                out.extend(units(",\n"));
            }
            first = false;
            out.extend(units("automaticRule["));
            out.extend_from_slice(key);
            out.extend(units("]:"));
            out.extend(diff.java_to_string_utf16());
        }
        out.push(u16::from(b']'));
        out
    }
}
