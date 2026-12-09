// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZenModeConfig-owned ordinary config, rule, Condition and policy XML representation.
//! ZenModeHelper/NMS retain file transactions, active policy, providers and runtime effects.

use crate::native_zen_policy::{Audience, Category, Visual, ZenPolicy};
use crate::native_xml::TypedElement;
use std::io;
use crate::native_notification_condition::Condition;
use crate::native_uri::StringUri;
use crate::native_xml::serializer::ResolvedSerializer;

pub mod rule;
pub mod config;
pub mod condition_ids;
mod notification_policy;
mod parcel;

const BOOLEAN_CATEGORIES: [(&str, Category); 6] = [
    ("repeatCallers", Category::RepeatCallers), ("alarms", Category::Alarms),
    ("media", Category::Media), ("system", Category::System),
    ("reminders", Category::Reminders), ("events", Category::Events),
];
const VISUALS: [(&str, Visual); 7] = [
    ("showFullScreenIntent", Visual::FullScreenIntent), ("showLights", Visual::Lights),
    ("shoePeek", Visual::Peek), ("showStatusBarIcons", Visual::StatusBar),
    ("showBadges", Visual::Badge), ("showAmbient", Visual::Ambient),
    ("showNotificationList", Visual::NotificationList),
];

fn integer(element: &impl TypedElement, name: &str) -> io::Result<i32> {
    element.integer(name, 0)
}

/// The rule's Condition is optional. Missing id skips construction; invalid constructor fields
/// are logged and discarded as in readConditionXml, without discarding the containing rule.
pub fn read_condition_xml(element: &impl TypedElement) -> io::Result<Option<Condition>> {
    let Some(id) = element.read_utf16("id")? else { return Ok(None); };
    let integer = |name: &str| element.integer(name, -1);
    Ok(match Condition::new(Some(StringUri::parse_utf16(id)), element.read_utf16("summary")?,
        element.read_utf16("line1")?, element.read_utf16("line2")?, integer("icon")?, integer("state")?,
        integer("flags")?) {
        Ok(condition) => Some(condition),
        Err(error) => {
            crate::native_log_output::warning(crate::native_log_output::SYSTEM, "ZenModeConfig",
                &format!("Unable to read condition xml: {error}"));
            None
        }
    })
}

/// Non-I/O invalid value failures must not enter NMS's IOException rollback catch.
#[derive(Debug)]
pub enum PolicyWriteError {
    /// Serializer or output stream failure.
    Io(io::Error),
    /// A required serializer string is null (not an empty string or ABX TYPE_NULL value).
    NullString(&'static str),
    /// The selected ABX/text serializer's non-I/O failure stays distinct from IOException.
    Serialize(Box<dyn std::error::Error + Send + Sync>),
}
impl std::fmt::Display for PolicyWriteError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(out),
            Self::NullString(name) => write!(out, "null required Zen XML string: {name}"),
            Self::Serialize(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for PolicyWriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Io(error) => Some(error), Self::Serialize(error) => Some(error.as_ref()),
            Self::NullString(_) => None }
    }
}
impl From<io::Error> for PolicyWriteError {
    fn from(error: io::Error) -> Self { Self::Io(error) }
}
impl From<Box<dyn std::error::Error + Send + Sync>> for PolicyWriteError {
    fn from(error: Box<dyn std::error::Error + Send + Sync>) -> Self { Self::Serialize(error) }
}

/// Original writeConditionXml order, including a possible null-line failure after preceding
/// attributes have already been written. A null line is legal in Condition but not writeUTF.
pub fn write_condition_xml(condition: &Condition,
    out: &mut ResolvedSerializer<'_>) -> Result<(), PolicyWriteError> {
    out.attribute_utf16("id", condition.id().as_utf16())?;
    out.attribute_utf16("summary", condition.summary())?;
    for (name, value) in [("line1", condition.line1()), ("line2", condition.line2())] {
        out.attribute_optional_utf16(name, value).map_err(|error| {
            if matches!(error.downcast_ref::<crate::android_binary_xml::StringAttributeError>(),
                Some(crate::android_binary_xml::StringAttributeError::Null)) {
                PolicyWriteError::NullString(name)
            } else { PolicyWriteError::Serialize(error) }
        })?;
    }
    out.attribute_int("icon", condition.icon())?;
    out.attribute_int("state", condition.state())?;
    out.attribute_int("flags", condition.flags())?;
    Ok(())
}

/// readZenPolicyXml: nonzero input marks a policy present even if the audience Builder rejects
/// it. State inputs other than UNSET/ALLOW become DISALLOW. No nested zen_policy tag is used.
pub fn read_policy_xml(element: &impl TypedElement) -> io::Result<Option<ZenPolicy>> {
    let mut policy = ZenPolicy::default();
    let mut present = false;
    for (name, audience) in [("callsFrom", Audience::Calls), ("messagesFrom", Audience::Messages),
        ("convosFrom", Audience::Conversations)] {
        let value = integer(element, name)?;
        if value != 0 { present = true; policy.allow_audience(audience, value); }
    }
    for (name, category) in BOOLEAN_CATEGORIES {
        let value = integer(element, name)?;
        if value != 0 { present = true; policy.allow_category(category, value == 1); }
    }
    for (name, visual) in VISUALS {
        let value = integer(element, name)?;
        if value != 0 { present = true; policy.show_visual(visual, value == 1); }
    }
    Ok(present.then_some(policy))
}

/// writeZenPolicyXml: original attribute order and omission of UNSET values. The containing
/// rule owns its tag, id, Condition and remaining attributes.
pub fn write_policy_xml(policy: &ZenPolicy, out: &mut ResolvedSerializer<'_>)
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fn state(out: &mut ResolvedSerializer<'_>, name: &str, value: i32)
        -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if value != 0 { out.attribute_int(name, value)?; }
        Ok(())
    }
    state(out, "callsFrom", policy.audience(Audience::Calls))?;
    state(out, "messagesFrom", policy.audience(Audience::Messages))?;
    state(out, "repeatCallers", policy.category(Category::RepeatCallers))?;
    state(out, "convosFrom", policy.audience(Audience::Conversations))?;
    for (name, category) in BOOLEAN_CATEGORIES.into_iter().skip(1) {
        state(out, name, policy.category(category))?;
    }
    for (name, visual) in VISUALS { state(out, name, policy.visual(visual))?; }
    Ok(())
}
