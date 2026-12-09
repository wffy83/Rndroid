// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZenModeConfig.toNotificationPolicy and its rule-policy overload.
use crate::native_zen_mode_config::config::ZenModeConfig;
use crate::native_notification_policy::{self as p, Policy};
use crate::native_zen_policy::{Audience, Category, Visual, ZenPolicy};

fn source(value: i32, fallback: i32) -> i32 {
    if (0..=2).contains(&value) { value } else { fallback }
}
fn conversation(value: i32, fallback: i32) -> i32 {
    if (1..=3).contains(&value) { value } else { fallback }
}
fn people(value: i32, fallback: i32) -> i32 {
    if (1..=3).contains(&value) { value - 1 } else { fallback }
}
fn allowed(state: i32, fallback: bool) -> bool {
    match state { 1 => true, 2 => false, _ => fallback }
}

impl ZenModeConfig {
    /// PreferencesHelper's policy update preserves unset visuals/state and invalid senders.
    /// A disabled conversation category sets NONE even when the incoming sender is unset.
    pub fn apply_notification_policy(&mut self, policy: Option<&Policy>) {
        let Some(policy) = policy else { return; };
        self.allow_alarms = policy.priority_categories & p::ALARMS != 0;
        self.allow_media = policy.priority_categories & p::MEDIA != 0;
        self.allow_system = policy.priority_categories & p::SYSTEM != 0;
        self.allow_events = policy.priority_categories & p::EVENTS != 0;
        self.allow_reminders = policy.priority_categories & p::REMINDERS != 0;
        self.allow_calls = policy.priority_categories & p::CALLS != 0;
        self.allow_messages = policy.priority_categories & p::MESSAGES != 0;
        self.allow_repeat_callers = policy.priority_categories & p::REPEAT_CALLERS != 0;
        self.calls_from = source(policy.priority_call_senders, self.calls_from);
        self.messages_from = source(policy.priority_message_senders, self.messages_from);
        if policy.suppressed_visual_effects != -1 {
            self.suppressed_visual_effects = policy.suppressed_visual_effects;
        }
        self.allow_conversations = policy.priority_categories & p::CONVERSATIONS != 0;
        self.conversations_from = if self.allow_conversations {
            conversation(policy.priority_conversation_senders, self.conversations_from)
        } else { 3 };
        if policy.state != -1 {
            self.channels_bypass_dnd = policy.state & p::CHANNELS_BYPASSING_DND != 0;
        }
    }

    /// The base policy retains the config's visual bits verbatim, including legacy bits.
    pub fn to_notification_policy(&self) -> Policy {
        let mut categories = 0;
        for (allow, bit) in [(self.allow_reminders, p::REMINDERS),
            (self.allow_events, p::EVENTS), (self.allow_messages, p::MESSAGES),
            (self.allow_calls, p::CALLS), (self.allow_repeat_callers, p::REPEAT_CALLERS),
            (self.allow_alarms, p::ALARMS), (self.allow_media, p::MEDIA),
            (self.allow_system, p::SYSTEM), (self.allow_conversations, p::CONVERSATIONS)] {
            if allow { categories |= bit; }
        }
        Policy { priority_categories: categories,
            priority_call_senders: source(self.calls_from, 1),
            priority_message_senders: source(self.messages_from, 1),
            priority_conversation_senders: conversation(self.conversations_from, 2),
            suppressed_visual_effects: self.suppressed_visual_effects,
            state: if self.channels_bypass_dnd { p::CHANNELS_BYPASSING_DND } else { 0 } }
    }

    /// Applies rule overrides against the base policy. Disabled categories keep the base
    /// sender value; visual legacy bits are recomputed, not copied from the base bit field.
    pub fn to_notification_policy_with(&self, zen: &ZenPolicy) -> Policy {
        let mut result = self.to_notification_policy();
        let base_categories = result.priority_categories;
        result.priority_categories = 0;
        for (category, bit) in [(Category::Reminders, p::REMINDERS),
            (Category::Events, p::EVENTS), (Category::Messages, p::MESSAGES),
            (Category::Conversations, p::CONVERSATIONS), (Category::Calls, p::CALLS),
            (Category::RepeatCallers, p::REPEAT_CALLERS), (Category::Alarms, p::ALARMS),
            (Category::Media, p::MEDIA), (Category::System, p::SYSTEM)] {
            if !allowed(zen.category(category), base_categories & bit != 0) { continue; }
            result.priority_categories |= bit;
            match category {
                Category::Calls => result.priority_call_senders =
                    people(zen.audience(Audience::Calls), result.priority_call_senders),
                Category::Messages => result.priority_message_senders =
                    people(zen.audience(Audience::Messages), result.priority_message_senders),
                Category::Conversations => result.priority_conversation_senders =
                    conversation(zen.audience(Audience::Conversations), result.priority_conversation_senders),
                _ => {}
            }
        }
        let base_visuals = result.suppressed_visual_effects;
        let mut visuals = 0;
        for (effect, bit) in [(Visual::FullScreenIntent, p::FULL_SCREEN_INTENT),
            (Visual::Lights, p::LIGHTS), (Visual::Peek, p::PEEK),
            (Visual::StatusBar, p::STATUS_BAR), (Visual::Badge, p::BADGE),
            (Visual::Ambient, p::AMBIENT), (Visual::NotificationList, p::NOTIFICATION_LIST)] {
            if !allowed(zen.visual(effect), base_visuals & bit == 0) { visuals |= bit; }
        }
        let off = p::FULL_SCREEN_INTENT | p::LIGHTS | p::AMBIENT;
        if visuals & off == off { visuals |= p::SCREEN_OFF; }
        if visuals & p::PEEK != 0 { visuals |= p::SCREEN_ON; }
        result.suppressed_visual_effects = visuals;
        result
    }
}
