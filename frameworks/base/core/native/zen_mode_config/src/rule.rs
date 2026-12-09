// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZenModeConfig's ordinary rule persistence; rule evaluation remains in ZenModeHelper.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

use crate::native_intent::Utf16ComponentName;
use crate::native_notification_condition::Condition;
use crate::native_uri::StringUri;
use crate::native_xml::{serializer::ResolvedSerializer, TypedElement};
use crate::native_zen_policy::ZenPolicy;
use std::io;
use crate::native_zen_mode_config::{read_condition_xml, read_policy_xml, write_condition_xml, write_policy_xml, PolicyWriteError};
use crate::native_zen_mode_config::config::{boolean_hash, key_hash, objects_hash};

#[derive(Clone, Debug, Default)]
pub struct ZenRule {
    pub enabled: bool,
    pub snoozing: bool,
    pub name: Option<Vec<u16>>,
    pub zen_mode: i32,
    pub condition_id: Option<StringUri>,
    pub condition: Option<Condition>,
    pub component: Option<Utf16ComponentName>,
    pub configuration_activity: Option<Utf16ComponentName>,
    pub id: Option<Vec<u16>>,
    pub creation_time: i64,
    pub enabler: Option<Vec<u16>>,
    pub policy: Option<ZenPolicy>,
    pub modified: bool,
    pub package: Option<Vec<u16>>,
}

impl PartialEq for ZenRule {
    fn eq(&self, other: &Self) -> bool {
        // AOSP ZenRule.equals excludes creationTime, even though it is persisted.
        self.enabled == other.enabled && self.snoozing == other.snoozing
            && self.name == other.name && self.zen_mode == other.zen_mode
            && self.condition_id == other.condition_id && self.condition == other.condition
            && self.component == other.component
            && self.configuration_activity == other.configuration_activity
            && self.id == other.id && self.enabler == other.enabler
            && self.policy == other.policy && self.package == other.package
            && self.modified == other.modified
    }
}
impl Eq for ZenRule {}

impl ZenRule {
    /// Original `ZenRule.toString()` in Java UTF-16, including nullable string fields and
    /// embedded Condition, ComponentName and ZenPolicy values at their original owner.
    pub fn java_to_string_utf16(&self) -> Vec<u16> {
        fn append(out: &mut Vec<u16>, text: &str) { out.extend(text.encode_utf16()); }
        fn nullable(out: &mut Vec<u16>, text: Option<&[u16]>) {
            if let Some(text) = text { out.extend_from_slice(text); }
            else { append(out, "null"); }
        }
        let mut out = Vec::new();
        append(&mut out, "ZenRule[id=");
        nullable(&mut out, self.id.as_deref());
        append(&mut out, ",state=");
        append(&mut out, match self.condition.as_ref().map(Condition::state).unwrap_or(0) {
            0 => "STATE_FALSE", 1 => "STATE_TRUE", 2 => "STATE_UNKNOWN", 3 => "STATE_ERROR",
            _ => unreachable!("Condition constructor validates state"),
        });
        append(&mut out, ",enabled=");
        append(&mut out, if self.enabled { "TRUE" } else { "FALSE" });
        append(&mut out, ",snoozing=");
        append(&mut out, if self.snoozing { "true" } else { "false" });
        append(&mut out, ",name=");
        nullable(&mut out, self.name.as_deref());
        append(&mut out, ",zenMode=");
        append(&mut out, match self.zen_mode {
            1 => "ZEN_MODE_IMPORTANT_INTERRUPTIONS", 3 => "ZEN_MODE_ALARMS",
            2 => "ZEN_MODE_NO_INTERRUPTIONS", _ => "ZEN_MODE_OFF",
        });
        append(&mut out, ",conditionId=");
        nullable(&mut out, self.condition_id.as_ref().map(StringUri::as_utf16));
        append(&mut out, ",pkg=");
        nullable(&mut out, self.package.as_deref());
        append(&mut out, ",component=");
        if let Some(value) = &self.component { out.extend(value.java_to_string_utf16()); }
        else { append(&mut out, "null"); }
        append(&mut out, ",configActivity=");
        if let Some(value) = &self.configuration_activity {
            out.extend(value.java_to_string_utf16());
        } else { append(&mut out, "null"); }
        append(&mut out, ",creationTime=");
        append(&mut out, &self.creation_time.to_string());
        append(&mut out, ",enabler=");
        nullable(&mut out, self.enabler.as_deref());
        append(&mut out, ",zenPolicy=");
        if let Some(value) = &self.policy { out.extend(value.java_to_string_utf16()); }
        else { append(&mut out, "null"); }
        append(&mut out, ",modified=");
        append(&mut out, if self.modified { "true" } else { "false" });
        append(&mut out, ",condition=");
        if let Some(value) = &self.condition { out.extend(value.java_to_string_utf16()); }
        else { append(&mut out, "null"); }
        append(&mut out, "]");
        out
    }
    /// Original `ZenRule.hashCode()` terms, excluding creationTime just as AOSP does. The
    /// ComponentName term is the sum of its two String hashes; nullable values contribute zero.
    pub fn java_hash_code(&self) -> i32 {
        let component_hash = |component: &Utf16ComponentName| key_hash(component.package_utf16())
            .wrapping_add(key_hash(component.class_utf16()));
        objects_hash(&[boolean_hash(self.enabled), boolean_hash(self.snoozing),
            self.name.as_deref().map_or(0, key_hash), self.zen_mode,
            self.condition_id.as_ref().map_or(0, |id| key_hash(id.as_utf16())),
            self.condition.as_ref().map_or(0, Condition::java_hash_code),
            self.component.as_ref().map_or(0, component_hash),
            self.configuration_activity.as_ref().map_or(0, component_hash),
            self.package.as_deref().map_or(0, key_hash),
            self.id.as_deref().map_or(0, key_hash),
            self.enabler.as_deref().map_or(0, key_hash),
            self.policy.as_ref().map_or(0, ZenPolicy::java_hash_code),
            boolean_hash(self.modified)])
    }

    /// Original getPkg fallback, including an empty explicitly stored package.
    pub fn package(&self) -> Option<&[u16]> {
        self.package.as_deref().filter(|package| !package.is_empty())
            .or_else(|| self.component.as_ref().map(|component| component.package_utf16()))
            .or_else(|| self.configuration_activity.as_ref().map(|component| component.package_utf16()))
    }

    /// Only connected true/unknown conditions activate enabled, non-snoozed automatic rules.
    pub fn is_automatic_active(&self) -> bool {
        self.enabled && !self.snoozing && self.package().is_some()
            && self.condition.as_ref().map_or(false, |condition| matches!(condition.state(), 1 | 2))
    }

    /// readRuleXml does not restore snoozing or assign ruleId: the containing config owns id.
    /// URI decoder infrastructure errors propagate, rather than silently dropping a rule.
    pub fn read_xml(element: &impl TypedElement) -> io::Result<Option<Self>> {
        let enabled = element.boolean("enabled", true)?;
        let name = element.read_utf16("name")?;
        let zen = element.read_utf16("zen")?;
        let zen_mode = zen.as_deref().and_then(native_decimal_parse::i32_from_utf16)
            .filter(|value| (0..=3).contains(value));
        let Some(zen_mode) = zen_mode else {
            crate::native_log_output::warning(crate::native_log_output::SYSTEM, "ZenModeConfig",
                &format!("Bad zen mode in rule xml:{}", zen.as_deref()
                    .map(String::from_utf16_lossy).unwrap_or_else(|| "null".to_owned())));
            return Ok(None);
        };
        let component = |name| element.read_utf16(name)
            .map(|value| value.and_then(|value| Utf16ComponentName::unflatten_utf16(&value)));
        let mut rule = Self {
            enabled, name, zen_mode,
            condition_id: element.read_utf16("conditionId")?.map(StringUri::parse_utf16),
            component: component("component")?,
            configuration_activity: component("configActivity")?,
            package: element.read_utf16("pkg")?,
            ..Self::default()
        };
        if rule.package.is_none() {
            rule.package = rule.component.as_ref().map(|component| component.package_utf16().to_vec());
        }
        // safeLong reads the String getter (including its namespace/error semantics), not
        // TypedXml's long default overload.
        rule.creation_time = element.read_utf16("creationTime")?.as_deref()
            .and_then(native_decimal_parse::i64_from_utf16).unwrap_or(0);
        rule.enabler = element.read_utf16("enabler")?;
        rule.condition = read_condition_xml(element)?;
        if rule.zen_mode != 1 && Condition::is_valid_id(rule.condition_id.as_ref(),
            &[0x61, 0x6e, 0x64, 0x72, 0x6f, 0x69, 0x64])
            .map_err(|message| io::Error::new(io::ErrorKind::Other, message))? {
            crate::native_log_output::info(crate::native_log_output::SYSTEM, "ZenModeConfig",
                &format!("Updating zenMode of automatic rule {}", rule.name.as_ref()
                    .map(|name| String::from_utf16_lossy(name)).unwrap_or_else(|| "null".to_owned())));
            rule.zen_mode = 1;
        }
        rule.modified = element.boolean("modified", false)?;
        rule.policy = read_policy_xml(element)?;
        Ok(Some(rule))
    }

    /// writeRuleXml emits fields into the current manual/automatic tag. It deliberately omits
    /// snoozing and id; the latter is written by the automatic-rule map traversal.
    pub fn write_xml(&self, out: &mut ResolvedSerializer<'_>)
        -> Result<(), PolicyWriteError> {
        out.attribute_boolean("enabled", self.enabled)?;
        if let Some(name) = &self.name { out.attribute_utf16("name", name)?; }
        out.attribute_int("zen", self.zen_mode)?;
        if let Some(package) = &self.package { out.attribute_utf16("pkg", package)?; }
        if let Some(component) = &self.component {
            out.attribute_utf16("component", &component.flatten_utf16())?;
        }
        if let Some(component) = &self.configuration_activity {
            out.attribute_utf16("configActivity", &component.flatten_utf16())?;
        }
        if let Some(id) = &self.condition_id { out.attribute_utf16("conditionId", id.as_utf16())?; }
        out.attribute_long("creationTime", self.creation_time)?;
        if let Some(enabler) = &self.enabler { out.attribute_utf16("enabler", enabler)?; }
        if let Some(condition) = &self.condition { write_condition_xml(condition, out)?; }
        if let Some(policy) = &self.policy { write_policy_xml(policy, out)?; }
        out.attribute_boolean("modified", self.modified)?;
        Ok(())
    }
}
