// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationManager.java
// Copyright (C) 2007 The Android Open Source Project

//! NotificationManager.Policy's six-field value, not ZenPolicy or notification service state.
//! Construction preserves raw bit fields and sender values, as the AOSP full constructor does.
#![allow(missing_docs)]
use std::fmt;

#[derive(Clone, Debug)]
pub struct Policy {
    pub priority_categories: i32,
    pub priority_call_senders: i32,
    pub priority_message_senders: i32,
    pub suppressed_visual_effects: i32,
    pub state: i32,
    pub priority_conversation_senders: i32,
}

// Original NotificationManager.Policy bits, independent of ZenPolicy's category indices.
pub const REMINDERS: i32 = 1;
pub const EVENTS: i32 = 1 << 1;
pub const MESSAGES: i32 = 1 << 2;
pub const CALLS: i32 = 1 << 3;
pub const REPEAT_CALLERS: i32 = 1 << 4;
pub const ALARMS: i32 = 1 << 5;
pub const MEDIA: i32 = 1 << 6;
pub const SYSTEM: i32 = 1 << 7;
pub const CONVERSATIONS: i32 = 1 << 8;
pub const SCREEN_OFF: i32 = 1;
pub const SCREEN_ON: i32 = 1 << 1;
pub const FULL_SCREEN_INTENT: i32 = 1 << 2;
pub const LIGHTS: i32 = 1 << 3;
pub const PEEK: i32 = 1 << 4;
pub const STATUS_BAR: i32 = 1 << 5;
pub const BADGE: i32 = 1 << 6;
pub const AMBIENT: i32 = 1 << 7;
pub const NOTIFICATION_LIST: i32 = 1 << 8;
pub const CHANNELS_BYPASSING_DND: i32 = 1;

// The order is the original ALL_PRIORITY_CATEGORIES / ALL_SUPPRESSED_EFFECTS array order,
// not bit order. Keeping it here in the Policy value owner also covers unknown residual bits.
const CATEGORY_NAMES: [(i32, &str); 9] = [
    (ALARMS, "PRIORITY_CATEGORY_ALARMS"),
    (MEDIA, "PRIORITY_CATEGORY_MEDIA"),
    (SYSTEM, "PRIORITY_CATEGORY_SYSTEM"),
    (REMINDERS, "PRIORITY_CATEGORY_REMINDERS"),
    (EVENTS, "PRIORITY_CATEGORY_EVENTS"),
    (MESSAGES, "PRIORITY_CATEGORY_MESSAGES"),
    (CALLS, "PRIORITY_CATEGORY_CALLS"),
    (REPEAT_CALLERS, "PRIORITY_CATEGORY_REPEAT_CALLERS"),
    (CONVERSATIONS, "PRIORITY_CATEGORY_CONVERSATIONS"),
];
const EFFECT_NAMES: [(i32, &str); 9] = [
    (SCREEN_OFF, "SUPPRESSED_EFFECT_SCREEN_OFF"),
    (SCREEN_ON, "SUPPRESSED_EFFECT_SCREEN_ON"),
    (FULL_SCREEN_INTENT, "SUPPRESSED_EFFECT_FULL_SCREEN_INTENT"),
    (LIGHTS, "SUPPRESSED_EFFECT_LIGHTS"),
    (PEEK, "SUPPRESSED_EFFECT_PEEK"),
    (STATUS_BAR, "SUPPRESSED_EFFECT_STATUS_BAR"),
    (BADGE, "SUPPRESSED_EFFECT_BADGE"),
    (AMBIENT, "SUPPRESSED_EFFECT_AMBIENT"),
    (NOTIFICATION_LIST, "SUPPRESSED_EFFECT_NOTIFICATION_LIST"),
];

fn write_mask(
    out: &mut fmt::Formatter<'_>,
    mut value: i32,
    names: &[(i32, &str)],
    unknown_prefix: &str,
) -> fmt::Result {
    let mut first = true;
    for &(bit, name) in names {
        if value & bit != 0 {
            if !first {
                out.write_str(",")?;
            }
            out.write_str(name)?;
            first = false;
        }
        value &= !bit;
    }
    if value != 0 {
        if !first {
            out.write_str(",")?;
        }
        write!(out, "{unknown_prefix}{value}")?;
    }
    Ok(())
}

fn write_priority_senders(out: &mut fmt::Formatter<'_>, value: i32) -> fmt::Result {
    match value {
        0 => out.write_str("PRIORITY_SENDERS_ANY"),
        1 => out.write_str("PRIORITY_SENDERS_CONTACTS"),
        2 => out.write_str("PRIORITY_SENDERS_STARRED"),
        _ => write!(out, "PRIORITY_SENDERS_UNKNOWN_{value}"),
    }
}

fn write_conversation_senders(out: &mut fmt::Formatter<'_>, value: i32) -> fmt::Result {
    match value {
        1 => out.write_str("anyone"),
        2 => out.write_str("important"),
        3 => out.write_str("none"),
        -1 => out.write_str("unset"),
        _ => write!(out, "invalidConversationType{{{value}}}"),
    }
}

impl fmt::Display for Policy {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("NotificationManager.Policy[priorityCategories=")?;
        write_mask(
            out,
            self.priority_categories,
            &CATEGORY_NAMES,
            "PRIORITY_CATEGORY_UNKNOWN_",
        )?;
        out.write_str(",priorityCallSenders=")?;
        write_priority_senders(out, self.priority_call_senders)?;
        out.write_str(",priorityMessageSenders=")?;
        write_priority_senders(out, self.priority_message_senders)?;
        out.write_str(",priorityConvSenders=")?;
        write_conversation_senders(out, self.priority_conversation_senders)?;
        out.write_str(",suppressedVisualEffects=")?;
        // Java suppressedEffectsToString returns empty for <= 0, including its -1 UNSET value.
        if self.suppressed_visual_effects > 0 {
            write_mask(
                out,
                self.suppressed_visual_effects,
                &EFFECT_NAMES,
                "UNKNOWN_",
            )?;
        }
        out.write_str(",areChannelsBypassingDnd=")?;
        if self.state == -1 {
            out.write_str("unset")?;
        } else if self.state & CHANNELS_BYPASSING_DND != 0 {
            out.write_str("true")?;
        } else {
            out.write_str("false")?;
        }
        out.write_str("]")
    }
}

impl Policy {
    /// Original `Objects.hash` six-field order used by ZenModeHelper's ringer-change gate.
    /// This is the live Java value hash, not a serializer or source-file checksum.
    pub fn java_hash_code(&self) -> i32 {
        [
            self.priority_categories,
            self.priority_call_senders,
            self.priority_message_senders,
            self.suppressed_visual_effects,
            self.state,
            self.priority_conversation_senders,
        ]
        .into_iter()
        .fold(1_i32, |hash, value| {
            hash.wrapping_mul(31).wrapping_add(value)
        })
    }
}

impl PartialEq for Policy {
    fn eq(&self, other: &Self) -> bool {
        // The original equality expands legacy visual aliases before ignoring their bits.
        // Do not derive raw-field equality: this controls consolidated-policy callbacks.
        fn visuals(mut value: i32) -> i32 {
            if value & SCREEN_ON != 0 {
                value |= PEEK;
            }
            if value & SCREEN_OFF != 0 {
                value |= FULL_SCREEN_INTENT | LIGHTS | AMBIENT;
            }
            value & !(SCREEN_ON | SCREEN_OFF)
        }
        self.priority_categories == other.priority_categories
            && self.priority_call_senders == other.priority_call_senders
            && self.priority_message_senders == other.priority_message_senders
            && visuals(self.suppressed_visual_effects) == visuals(other.suppressed_visual_effects)
            && self.state == other.state
            && self.priority_conversation_senders == other.priority_conversation_senders
    }
}
impl Eq for Policy {}
