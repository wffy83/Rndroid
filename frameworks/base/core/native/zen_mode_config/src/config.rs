// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ZenModeConfig's complete ordinary XML envelope, retaining owner-local rule ordering.
//! AtomicFile, migration to active Zen state and provider effects remain in ZenModeHelper/NMS.
#![allow(missing_docs)]
use crate::native_zen_mode_config::{rule::ZenRule, PolicyWriteError};
use crate::native_xml::{serializer::ResolvedSerializer, Event, PullReader, TypedElement};
use std::io;
use std::sync::{Arc, Mutex};

pub type RuleRef = Arc<Mutex<ZenRule>>;

fn rule_value(rule: &RuleRef) -> ZenRule {
    rule.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

#[derive(Debug)]
pub struct ZenModeConfig {
    pub allow_alarms: bool,
    pub allow_media: bool,
    pub allow_system: bool,
    pub allow_calls: bool,
    pub allow_repeat_callers: bool,
    pub allow_messages: bool,
    pub allow_reminders: bool,
    pub allow_events: bool,
    pub calls_from: i32,
    pub messages_from: i32,
    pub allow_conversations: bool,
    pub conversations_from: i32,
    pub user: i32,
    pub suppressed_visual_effects: i32,
    pub channels_bypass_dnd: bool,
    pub version: i32,
    pub manual_rule: Option<RuleRef>,
    // ArrayMap values are rule objects. XML upgrade may insert the *same* default-rule objects
    // into another config, so a copied ZenRule would silently break subsequent mutations.
    pub(super) automatic_rules: Vec<(Vec<u16>, RuleRef)>,
}

impl Clone for ZenModeConfig {
    fn clone(&self) -> Self {
        // ZenModeConfig.copy() makes new rule objects. The special XML upgrade below is the
        // sole path that intentionally retains the default config's existing rule references.
        Self {
            allow_alarms: self.allow_alarms,
            allow_media: self.allow_media,
            allow_system: self.allow_system,
            allow_calls: self.allow_calls,
            allow_repeat_callers: self.allow_repeat_callers,
            allow_messages: self.allow_messages,
            allow_reminders: self.allow_reminders,
            allow_events: self.allow_events,
            calls_from: self.calls_from,
            messages_from: self.messages_from,
            allow_conversations: self.allow_conversations,
            conversations_from: self.conversations_from,
            user: self.user,
            suppressed_visual_effects: self.suppressed_visual_effects,
            channels_bypass_dnd: self.channels_bypass_dnd,
            version: self.version,
            manual_rule: self.manual_rule.as_ref().map(|rule|
                Arc::new(Mutex::new(rule_value(rule)))),
            automatic_rules: self.automatic_rules.iter().map(|(key, rule)|
                (key.clone(), Arc::new(Mutex::new(rule_value(rule))))).collect(),
        }
    }
}

impl PartialEq for ZenModeConfig {
    fn eq(&self, other: &Self) -> bool {
        // ZenModeConfig.equals compares ArrayMap contents, not insertion order. Its XML
        // version is intentionally excluded; equality controls onConfigChanged callbacks.
        self.allow_alarms == other.allow_alarms && self.allow_media == other.allow_media
            && self.allow_system == other.allow_system && self.allow_calls == other.allow_calls
            && self.allow_repeat_callers == other.allow_repeat_callers
            && self.allow_messages == other.allow_messages
            && self.calls_from == other.calls_from && self.messages_from == other.messages_from
            && self.allow_reminders == other.allow_reminders && self.allow_events == other.allow_events
            && self.user == other.user && match (&self.manual_rule, &other.manual_rule) {
                (None, None) => true,
                (Some(left), Some(right)) => Arc::ptr_eq(left, right)
                    || rule_value(left) == rule_value(right),
                _ => false,
            }
            && self.suppressed_visual_effects == other.suppressed_visual_effects
            && self.channels_bypass_dnd == other.channels_bypass_dnd
            && self.allow_conversations == other.allow_conversations
            && self.conversations_from == other.conversations_from
            && self.automatic_rules.len() == other.automatic_rules.len()
            && self.automatic_rules.iter().all(|(key, rule)| other.automatic_rules.iter()
                .any(|(other_key, other_rule)| key == other_key
                    && (Arc::ptr_eq(rule, other_rule)
                        || rule_value(rule) == rule_value(other_rule))))
    }
}
impl Eq for ZenModeConfig {}

impl Default for ZenModeConfig {
    fn default() -> Self {
        Self { allow_alarms: true, allow_media: true, allow_system: false, allow_calls: true,
            allow_repeat_callers: true, allow_messages: true, allow_reminders: false,
            allow_events: false, calls_from: 2, messages_from: 2, allow_conversations: true,
            conversations_from: 2, user: 0, suppressed_visual_effects: 157,
            channels_bypass_dnd: false, version: 0, manual_rule: None, automatic_rules: Vec::new() }
    }
}

pub enum ConfigReadError {
    Input(io::Error),
    // The original readXml throws this unchecked IllegalStateException at END_DOCUMENT,
    // not an XmlPullParserException that NMS.loadPolicyFile catches as corrupt XML.
    UnexpectedEnd(binder::LocalException),
    // The io carrier owns a getter's original source; this is not an Input IOException.
    Value(io::Error),
}
impl std::fmt::Debug for ConfigReadError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(error) => output.debug_tuple("Input").field(error).finish(),
            Self::UnexpectedEnd(_) => output.write_str("UnexpectedEnd(IllegalStateException)"),
            Self::Value(message) => output.debug_tuple("Value").field(message).finish(),
        }
    }
}
impl std::fmt::Display for ConfigReadError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(error) => error.fmt(output),
            Self::UnexpectedEnd(_) => output.write_str("Failed to reach END_DOCUMENT"),
            Self::Value(error) => error.fmt(output),
        }
    }
}
impl std::error::Error for ConfigReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Input(error) | Self::Value(error) => Some(error), _ => None }
    }
}
impl ConfigReadError {
    /// Original unchecked Java exception, when the ZenModeConfig parser itself throws one.
    pub fn original_exception(&self) -> Option<&binder::LocalException> {
        match self { Self::UnexpectedEnd(original) => Some(original), _ => None }
    }
}
impl From<io::Error> for ConfigReadError {
    fn from(error: io::Error) -> Self { Self::Input(error) }
}

fn unexpected_end() -> ConfigReadError {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    use native_throwable_text_abi::Description;
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    static RUNTIME: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false,
        thread_death: false, runtime_exception: true, root_view: None, get_cause: None,
        unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..RUNTIME };
    let description = Description::utf8("java.lang.IllegalStateException",
        Some("Failed to reach END_DOCUMENT"));
    let readout = if description.code() == 0 { &RUNTIME } else { &INCOMPLETE };
    // The parser reaches END_DOCUMENT here, which is the original Java throw point.
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, native_stack_trace_capture()),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    ConfigReadError::UnexpectedEnd(original)
}

fn integer(element: &impl TypedElement, name: &str, default: i32) -> Result<i32, ConfigReadError> {
    element.integer(name, default).map_err(ConfigReadError::Value)
}
fn optional_bool(element: &impl TypedElement, name: &str) -> Result<Option<bool>, ConfigReadError> {
    element.optional_boolean(name).map_err(ConfigReadError::Value)
}
fn boolean(element: &impl TypedElement, name: &str, default: bool) -> Result<bool, ConfigReadError> {
    element.boolean(name, default).map_err(ConfigReadError::Value)
}
pub(in crate::native_zen_mode_config) fn key_hash(key: &[u16]) -> i32 {
    key.iter().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}

pub(in crate::native_zen_mode_config) fn boolean_hash(value: bool) -> i32 { if value { 1231 } else { 1237 } }

pub(in crate::native_zen_mode_config) fn objects_hash(terms: &[i32]) -> i32 {
    terms.iter().fold(1_i32, |hash, term| hash.wrapping_mul(31).wrapping_add(*term))
}

impl ZenModeConfig {
    /// Original config-to-policy projection. Config booleans have no UNSET state; invalid
    /// call/message sources select STARRED, while the conversation Builder keeps its range.
    pub fn to_zen_policy(&self) -> crate::native_zen_policy::ZenPolicy {
        use crate::native_zen_policy::{Audience, Category, Visual, ZenPolicy};
        use crate::native_notification_policy as p;
        let people = |source| match source { 0 => 1, 1 => 2, _ => 3 };
        let mut policy = ZenPolicy::default();
        policy.allow_audience(Audience::Calls,
            if self.allow_calls { people(self.calls_from) } else { 4 });
        policy.allow_category(Category::RepeatCallers, self.allow_repeat_callers);
        policy.allow_audience(Audience::Messages,
            if self.allow_messages { people(self.messages_from) } else { 4 });
        for (category, allow) in [(Category::Reminders, self.allow_reminders),
            (Category::Events, self.allow_events), (Category::Alarms, self.allow_alarms),
            (Category::Media, self.allow_media), (Category::System, self.allow_system)] {
            policy.allow_category(category, allow);
        }
        policy.allow_audience(Audience::Conversations,
            if self.allow_conversations { self.conversations_from } else { 3 });
        if self.suppressed_visual_effects == 0 {
            policy.show_all_visuals(true);
        } else {
            for (visual, bit) in [(Visual::FullScreenIntent, p::FULL_SCREEN_INTENT),
                (Visual::Lights, p::LIGHTS), (Visual::Peek, p::PEEK),
                (Visual::StatusBar, p::STATUS_BAR), (Visual::Badge, p::BADGE),
                (Visual::Ambient, p::AMBIENT), (Visual::NotificationList, p::NOTIFICATION_LIST)] {
                policy.show_visual(visual, self.suppressed_visual_effects & bit == 0);
            }
        }
        policy
    }

    /// Original `ZenModeConfig.toString()` with the ArrayMap's value order and exact Java
    /// UTF-16 units from nested rules. The XML version is intentionally not printed.
    pub fn java_to_string_utf16(&self) -> Vec<u16> {
        fn append(out: &mut Vec<u16>, text: &str) { out.extend(text.encode_utf16()); }
        fn boolean(out: &mut Vec<u16>, value: bool) {
            append(out, if value { "true" } else { "false" });
        }
        let mut out = Vec::new();
        append(&mut out, "ZenModeConfig[user=");
        append(&mut out, &self.user.to_string());
        for (name, value) in [
            (",allowAlarms=", self.allow_alarms), (",allowMedia=", self.allow_media),
            (",allowSystem=", self.allow_system),
            (",allowReminders=", self.allow_reminders),
            (",allowEvents=", self.allow_events), (",allowCalls=", self.allow_calls),
            (",allowRepeatCallers=", self.allow_repeat_callers),
            (",allowMessages=", self.allow_messages),
            (",allowConversations=", self.allow_conversations),
        ] {
            append(&mut out, name);
            boolean(&mut out, value);
        }
        append(&mut out, ",allowCallsFrom=");
        append(&mut out, Self::source_to_string(self.calls_from));
        append(&mut out, ",allowMessagesFrom=");
        append(&mut out, Self::source_to_string(self.messages_from));
        append(&mut out, ",allowConvFrom=");
        append(&mut out, &crate::native_zen_policy::ZenPolicy::conversation_type_to_string(
            self.conversations_from));
        append(&mut out, ",suppressedVisualEffects=");
        append(&mut out, &self.suppressed_visual_effects.to_string());
        append(&mut out, ",areChannelsBypassingDnd=");
        boolean(&mut out, self.channels_bypass_dnd);
        append(&mut out, ",\nautomaticRules=");
        if self.automatic_rules.is_empty() { append(&mut out, "{}"); }
        else {
            append(&mut out, "{\n");
            for (index, (_, shared)) in self.automatic_rules.iter().enumerate() {
                if index != 0 { append(&mut out, ",\n"); }
                out.extend(shared.lock().unwrap_or_else(|e| e.into_inner())
                    .java_to_string_utf16());
            }
            append(&mut out, "}");
        }
        append(&mut out, ",\nmanualRule=");
        if let Some(rule) = &self.manual_rule {
            out.extend(rule.lock().unwrap_or_else(|e| e.into_inner())
                .java_to_string_utf16());
        } else { append(&mut out, "null"); }
        append(&mut out, "]");
        out
    }

    /// Original `ZenModeConfig.sourceToString`, shared by config display and ConfigDiff.
    pub fn source_to_string(source: i32) -> &'static str {
        match source { 0 => "anyone", 1 => "contacts", 2 => "stars", _ => "UNKNOWN" }
    }
    /// Original `areAllZenBehaviorSoundsMuted(Policy)`, including the legacy conversation
    /// sender bit test and CHANNELS_BYPASSING_DND state. Used by Zen's AppOps restrictions.
    pub fn are_all_zen_behavior_sounds_muted(policy: &crate::native_notification_policy::Policy) -> bool {
        use crate::native_notification_policy::{ALARMS, CALLS, CONVERSATIONS, EVENTS, MEDIA, MESSAGES,
            REMINDERS, REPEAT_CALLERS, SYSTEM, CHANNELS_BYPASSING_DND};
        let categories = policy.priority_categories;
        categories & (ALARMS | MEDIA | REMINDERS | CALLS | MESSAGES | EVENTS
            | REPEAT_CALLERS | SYSTEM) == 0
            && policy.state & CHANNELS_BYPASSING_DND == 0
            && policy.priority_conversation_senders & CONVERSATIONS == 0
    }

    /// `ZenModeConfig.isValid`, including Settings.Global's four accepted Zen modes and
    /// `sameCondition`. Automatic rules additionally need a nonempty name and condition ID;
    /// this validation is evaluated before ZenModeHelper changes any active config state.
    pub fn is_valid(&self) -> bool {
        fn same_condition(rule: &ZenRule) -> bool {
            match (&rule.condition_id, &rule.condition) {
                (None, None) => true,
                (Some(id), Some(condition)) => id == condition.id(),
                (Some(_), None) => true,
                (None, Some(_)) => false,
            }
        }
        let invalid_manual = self.manual_rule.as_ref().map_or(false, |shared| {
            let rule = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            !(0..=3).contains(&rule.zen_mode) || !same_condition(&rule)
        });
        if invalid_manual {
            return false;
        }
        self.automatic_rules.iter().all(|(_, shared)| {
            let rule = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            rule.name.as_ref().map_or(false, |name| !name.is_empty())
                && (0..=3).contains(&rule.zen_mode)
                && rule.condition_id.is_some() && same_condition(&rule)
        })
    }

    /// Original `ZenModeConfig.hashCode()` / `Objects.hash` field order. `ArrayMap.hashCode`
    /// sums stored String-hash XOR ZenRule-hash entries regardless of its iteration order;
    /// version is deliberately not a term. This is the live Config ETAG value, not a file hash.
    pub fn java_hash_code(&self) -> i32 {
        let rules_hash = self.automatic_rules.iter().fold(0_i32, |hash, (key, rule)|
            hash.wrapping_add(key_hash(key) ^ rule.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()).java_hash_code()));
        objects_hash(&[boolean_hash(self.allow_alarms), boolean_hash(self.allow_media),
            boolean_hash(self.allow_system), boolean_hash(self.allow_calls),
            boolean_hash(self.allow_repeat_callers), boolean_hash(self.allow_messages),
            self.calls_from, self.messages_from, boolean_hash(self.allow_reminders),
            boolean_hash(self.allow_events), self.user, rules_hash,
            self.manual_rule.as_ref().map_or(0, |rule| rule.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()).java_hash_code()),
            self.suppressed_visual_effects, boolean_hash(self.channels_bypass_dnd),
            boolean_hash(self.allow_conversations), self.conversations_from])
    }

    /// Returns the same live rule objects held by this ArrayMap. Reading a copied rule here
    /// would hide mutations shared with mDefaultConfig after old-policy migration.
    pub fn automatic_rules(&self) -> impl Iterator<Item = (&[u16], RuleRef)> {
        self.automatic_rules.iter().map(|(key, rule)| (key.as_slice(), rule.clone()))
    }

    /// ArrayMap.remove keeps the surviving iteration order and returns the same rule object.
    pub fn remove_automatic_rule(&mut self, key: &[u16]) -> Option<RuleRef> {
        let index = self.automatic_rules.iter().position(|(id, _)| id.as_slice() == key)?;
        Some(self.automatic_rules.remove(index).1)
    }

    /// Retains each original rule object while a caller evaluates it. Callers must release the
    /// per-rule field guard before invoking providers or callbacks; the config monitor remains
    /// the owner of the surrounding Android sequence.
    pub fn automatic_rule_values_mut(&mut self) -> impl Iterator<Item = RuleRef> + '_ {
        self.automatic_rules.iter().map(|(_, rule)| rule.clone())
    }

    /// Preserves ArrayMap's observable iteration: signed String hash order, collision entries
    /// append at the end of their equal-hash group, replacement keeps its original position.
    /// This is owner-local value storage, not a new Java collection compatibility runtime.
    pub fn put_automatic_rule(&mut self, key: Vec<u16>, rule: ZenRule) -> Option<RuleRef> {
        self.put_automatic_rule_ref(key, Arc::new(Mutex::new(rule)))
    }

    fn put_automatic_rule_ref(&mut self, key: Vec<u16>, rule: RuleRef) -> Option<RuleRef> {
        if let Some((_, previous)) = self.automatic_rules.iter_mut().find(|(id, _)| *id == key) {
            return Some(std::mem::replace(previous, rule));
        }
        let hash = key_hash(&key);
        let position = self.automatic_rules.iter().position(|(id, _)| key_hash(id) > hash)
            .unwrap_or(self.automatic_rules.len());
        self.automatic_rules.insert(position, (key, rule));
        None
    }

    /// ZenModeHelper.readXml's old-policy reset inserts the default config's exact ZenRule
    /// objects, in default ArrayMap order. This operation intentionally differs from copy().
    pub fn reset_automatic_rules_to_default_objects(&mut self, defaults: &Self) {
        self.automatic_rules.clear();
        for (key, rule) in &defaults.automatic_rules {
            self.put_automatic_rule_ref(key.clone(), rule.clone());
        }
    }

    /// Caller supplies the current START_TAG. This consumes through the first matching zen
    /// END_TAG, just as AOSP does (not a new depth-restricted interpretation of unknown tags).
    pub fn read_xml<R: PullReader>(start: &R::Element, reader: &mut R)
        -> Result<Option<Self>, ConfigReadError> {
        if start.name() != "zen" { return Ok(None); }
        let mut config = Self { version: integer(start, "version", 8)?,
            user: integer(start, "user", 0)?, ..Self::default() };
        let mut migrated_visuals = false;
        loop {
            match reader.next_event()? {
                Event::End { name, .. } if name == "zen" => return Ok(Some(config)),
                Event::EndDocument => return Err(unexpected_end()),
                Event::Start(element) => match element.name() {
                    "allow" => {
                        config.allow_calls = boolean(&element, "calls", true)?;
                        config.allow_repeat_callers = boolean(&element, "repeatCallers", true)?;
                        config.allow_messages = boolean(&element, "messages", true)?;
                        config.allow_reminders = boolean(&element, "reminders", false)?;
                        config.allow_conversations = boolean(&element, "convos", true)?;
                        config.allow_events = boolean(&element, "events", false)?;
                        let from = integer(&element, "from", -1)?;
                        let calls = integer(&element, "callsFrom", -1)?;
                        let messages = integer(&element, "messagesFrom", -1)?;
                        config.conversations_from = integer(&element, "convosFrom", 2)?;
                        (config.calls_from, config.messages_from) = if (0..=2).contains(&calls)
                            && (0..=2).contains(&messages) { (calls, messages) }
                        else if (0..=2).contains(&from) {
                            crate::native_log_output::info(crate::native_log_output::SYSTEM, "ZenModeConfig",
                                &format!("Migrating existing shared 'from': {}",
                                    ["anyone", "contacts", "stars"][from as usize]));
                            (from, from)
                        } else { (2, 2) };
                        config.allow_alarms = boolean(&element, "alarms", true)?;
                        config.allow_media = boolean(&element, "media", true)?;
                        config.allow_system = boolean(&element, "system", false)?;
                        let off = optional_bool(&element, "visualScreenOff")?;
                        let on = optional_bool(&element, "visualScreenOn")?;
                        if off.is_some() || on.is_some() {
                            migrated_visuals = true;
                            config.suppressed_visual_effects = 0;
                        }
                        if off == Some(false) { config.suppressed_visual_effects |= 4 | 8 | 128; }
                        if on == Some(false) { config.suppressed_visual_effects |= 16; }
                        if migrated_visuals {
                            crate::native_log_output::debug(crate::native_log_output::SYSTEM, "ZenModeConfig",
                                &format!("Migrated visual effects to {}", config.suppressed_visual_effects));
                        }
                    }
                    "disallow" if !migrated_visuals => {
                        config.suppressed_visual_effects = integer(&element, "visualEffects", 157)?;
                    }
                    "manual" => config.manual_rule = ZenRule::read_xml(&element)
                        .map_err(ConfigReadError::Value)?.map(|rule| Arc::new(Mutex::new(rule))),
                    "automatic" => {
                        let id = element.read_utf16("ruleId").map_err(ConfigReadError::Value)?;
                        let rule = ZenRule::read_xml(&element).map_err(ConfigReadError::Value)?;
                        if let (Some(id), Some(mut rule)) = (id, rule) {
                            rule.id = Some(id.clone());
                            config.put_automatic_rule(id, rule);
                        }
                    }
                    "state" => config.channels_bypass_dnd = boolean(&element, "areChannelsBypassingDnd", false)?,
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Original writeXml field/tag order. The default output version is XML_VERSION=8, not
    /// the version read from disk. The caller owns the containing document and transaction.
    pub fn write_xml(&self, out: &mut ResolvedSerializer<'_>, version: Option<i32>)
        -> Result<(), PolicyWriteError> {
        out.start_tag("zen")?;
        out.attribute("version", &version.unwrap_or(8).to_string())?;
        out.attribute_int("user", self.user)?;
        out.start_tag("allow")?;
        for (name, value) in [("calls", self.allow_calls), ("repeatCallers", self.allow_repeat_callers),
            ("messages", self.allow_messages), ("reminders", self.allow_reminders), ("events", self.allow_events)] {
            out.attribute_boolean(name, value)?;
        }
        out.attribute_int("callsFrom", self.calls_from)?;
        out.attribute_int("messagesFrom", self.messages_from)?;
        for (name, value) in [("alarms", self.allow_alarms), ("media", self.allow_media),
            ("system", self.allow_system), ("convos", self.allow_conversations)] {
            out.attribute_boolean(name, value)?;
        }
        out.attribute_int("convosFrom", self.conversations_from)?;
        out.end_tag("allow")?;
        out.start_tag("disallow")?;
        out.attribute_int("visualEffects", self.suppressed_visual_effects)?;
        out.end_tag("disallow")?;
        if let Some(rule) = &self.manual_rule {
            out.start_tag("manual")?;
            rule_value(rule).write_xml(out)?;
            out.end_tag("manual")?;
        }
        for (id, rule) in &self.automatic_rules {
            out.start_tag("automatic")?;
            out.attribute_utf16("ruleId", id)?;
            // The config owner holds its Android monitor. Keep the additional Rust field lock
            // out of serializer I/O, which may report failures through another owner.
            rule_value(rule).write_xml(out)?;
            out.end_tag("automatic")?;
        }
        out.start_tag("state")?;
        out.attribute_boolean("areChannelsBypassingDnd", self.channels_bypass_dnd)?;
        out.end_tag("state")?;
        out.end_tag("zen")?;
        Ok(())
    }
}
