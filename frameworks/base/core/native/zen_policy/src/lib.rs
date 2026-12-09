// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/notification/ZenPolicy.java
// Copyright (C) 2018 The Android Open Source Project

//! ZenPolicy's ordinary value/Builder state, consumed by ZenModeConfig and ZenModeHelper.
//! Fixed arrays replace boxed lists, not policy behavior. No process state or authority lives here.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Category { Reminders, Events, Messages, Calls, RepeatCallers, Alarms, Media, System, Conversations }
#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Visual { FullScreenIntent, Lights, Peek, StatusBar, Badge, Ambient, NotificationList }
#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Audience { Calls, Messages, Conversations }

impl Audience {
    fn category(self) -> Category {
        match self { Self::Calls => Category::Calls, Self::Messages => Category::Messages,
            Self::Conversations => Category::Conversations }
    }
    fn none(self) -> i32 { match self { Self::Conversations => 3, _ => 4 } }
}

/// Ordinary Builder-created policy. Raw/corrupt Java Parcel list shapes are not an input API.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ZenPolicy {
    categories: [i32; 9],
    visuals: [i32; 7],
    audiences: [i32; 3],
}

impl ZenPolicy {
    /// Original Parcel value for the fixed priority and visual-effect lists.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), binder::StatusCode> {
        for list in [&self.categories[..], &self.visuals[..]] {
            parcel.write(&(list.len() as i32))?;
            for value in list {
                parcel.write(&1_i32)?; // Parcel.VAL_INTEGER
                parcel.write(value)?;
            }
        }
        for value in &self.audiences { parcel.write(value)?; }
        Ok(())
    }

    /// Original ZenPolicy CREATOR for policies issued by the typed Builder.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Self, binder::StatusCode> {
        let mut policy = Self::default();
        for list in [&mut policy.categories[..], &mut policy.visuals[..]] {
            let count: i32 = parcel.read()?;
            if count < list.len() as i32 {
                return Err(binder::StatusCode::BAD_VALUE);
            }
            for index in 0..count {
                if parcel.read::<i32>()? != 1 {
                    return Err(binder::StatusCode::BAD_TYPE);
                }
                let value = parcel.read()?;
                // Android 14 discards entries beyond the known category count.
                if let Some(slot) = list.get_mut(index as usize) { *slot = value; }
            }
        }
        for value in &mut policy.audiences { *value = parcel.read()?; }
        Ok(policy)
    }

    /// Original statsd DNDPolicyProto, using the shared ProtoOutputStream encoder.
    pub fn to_proto(&self) -> Result<Vec<u8>, crate::native_proto_output::Error> {
        let mut output = crate::native_proto_output::Output::new()?;
        let categories = [Category::Calls, Category::RepeatCallers, Category::Messages,
            Category::Conversations, Category::Reminders, Category::Events, Category::Alarms,
            Category::Media, Category::System];
        for (index, category) in categories.into_iter().enumerate() {
            output.int32(index as u32 + 1, self.category(category))?;
        }
        let visuals = [Visual::FullScreenIntent, Visual::Lights, Visual::Peek, Visual::StatusBar,
            Visual::Badge, Visual::Ambient, Visual::NotificationList];
        for (index, visual) in visuals.into_iter().enumerate() {
            output.int32(index as u32 + 10, self.visual(visual))?;
        }
        for (index, audience) in [Audience::Calls, Audience::Messages, Audience::Conversations]
            .into_iter().enumerate() {
            output.int32(index as u32 + 17, self.audience(audience))?;
        }
        output.bytes()
    }
    /// Original `ZenPolicy.toString()` over the fixed Builder arrays. UTF-16 is retained for
    /// the same append contract used by ZenRule and ZenLog, though these fields are ASCII.
    pub fn java_to_string_utf16(&self) -> Vec<u16> {
        const CATEGORIES: [&str; 9] = ["reminders", "events", "messages", "calls",
            "repeatCallers", "alarms", "media", "system", "convs"];
        const VISUALS: [&str; 7] = ["fullScreenIntent", "lights", "peek", "statusBar",
            "badge", "ambient", "notificationList"];
        fn state(value: i32) -> String {
            match value { 0 => "unset".to_owned(), 1 => "allow".to_owned(),
                2 => "disallow".to_owned(), _ => format!("invalidState{{{value}}}") }
        }
        fn people(value: i32) -> String {
            match value { 0 => "unset".to_owned(), 1 => "anyone".to_owned(),
                2 => "contacts".to_owned(), 3 => "starred_contacts".to_owned(),
                4 => "none".to_owned(), _ => format!("invalidPeopleType{{{value}}}") }
        }
        let mut text = String::from("ZenPolicy{priorityCategories=[");
        for (index, value) in self.categories.iter().copied().enumerate() {
            if value != 0 {
                text.push_str(CATEGORIES[index]);
                text.push('=');
                text.push_str(&state(value));
                text.push(' ');
            }
        }
        text.push_str("], visualEffects=[");
        for (index, value) in self.visuals.iter().copied().enumerate() {
            if value != 0 {
                text.push_str(VISUALS[index]);
                text.push('=');
                text.push_str(&state(value));
                text.push(' ');
            }
        }
        text.push_str("], priorityCallsSenders=");
        text.push_str(&people(self.audiences[Audience::Calls as usize]));
        text.push_str(", priorityMessagesSenders=");
        text.push_str(&people(self.audiences[Audience::Messages as usize]));
        text.push_str(", priorityConversationSenders=");
        text.push_str(&Self::conversation_type_to_string(
            self.audiences[Audience::Conversations as usize]));
        text.push('}');
        text.to_utf16_vec()
    }

    /// Original `ZenPolicy.conversationTypeToString` shared by config and rule logging.
    pub fn conversation_type_to_string(value: i32) -> String {
        match value { 0 => "unset".to_owned(), 1 => "anyone".to_owned(),
            2 => "important".to_owned(), 3 => "none".to_owned(),
            _ => format!("invalidConversationType{{{value}}}"), }
    }
    /// `ZenPolicy.hashCode`: Java `ArrayList<Integer>` hashes the category and visual lists
    /// from 1, then `Objects.hash` combines those two list hashes with the three audiences.
    /// The arrays are the same fixed-length lists created by the original Builder.
    pub fn java_hash_code(&self) -> i32 {
        let list_hash = |values: &[i32]| values.iter().fold(1_i32, |hash, value|
            hash.wrapping_mul(31).wrapping_add(*value));
        [list_hash(&self.categories), list_hash(&self.visuals),
            self.audiences[Audience::Calls as usize],
            self.audiences[Audience::Messages as usize],
            self.audiences[Audience::Conversations as usize]]
            .into_iter().fold(1_i32, |hash, term|
                hash.wrapping_mul(31).wrapping_add(term))
    }

    pub fn category(&self, category: Category) -> i32 { self.categories[category as usize] }
    pub fn visual(&self, visual: Visual) -> i32 { self.visuals[visual as usize] }
    pub fn audience(&self, audience: Audience) -> i32 { self.audiences[audience as usize] }

    /// Builder copy/build boundaries are Native value clones, never shared mutable lists.
    pub fn builder(policy: Option<&Self>) -> Self { policy.cloned().unwrap_or_default() }

    pub fn unset_category(&mut self, category: Category) {
        self.categories[category as usize] = 0;
        for audience in [Audience::Calls, Audience::Messages, Audience::Conversations] {
            if audience.category() as usize == category as usize {
                self.audiences[audience as usize] = 0;
            }
        }
    }

    /// Original allowCategory handles only boolean categories, not Calls/Messages/Conversations.
    pub fn allow_category(&mut self, category: Category, allow: bool) {
        if matches!(category, Category::Calls | Category::Messages | Category::Conversations) {
            return;
        }
        self.categories[category as usize] = if allow { 1 } else { 2 };
    }

    /// allowCalls/allowMessages/allowConversations: unset clears both fields; invalid input is
    /// ignored without changing an existing value. The sender range differs for conversations.
    pub fn allow_audience(&mut self, audience: Audience, value: i32) {
        if value == 0 { self.unset_category(audience.category()); return; }
        if !(1..=audience.none()).contains(&value) { return; }
        self.categories[audience.category() as usize] = if value == audience.none() { 2 } else { 1 };
        self.audiences[audience as usize] = value;
    }

    pub fn show_visual(&mut self, visual: Visual, show: bool) {
        self.visuals[visual as usize] = if show { 1 } else { 2 };
    }
    pub fn unset_visual(&mut self, visual: Visual) { self.visuals[visual as usize] = 0; }
    pub fn allow_all_sounds(&mut self, allow: bool) {
        self.categories.fill(if allow { 1 } else { 2 });
        self.audiences = if allow { [1, 1, 1] } else { [4, 4, 3] };
    }
    pub fn show_all_visuals(&mut self, show: bool) { self.visuals.fill(if show { 1 } else { 2 }); }
    pub fn should_hide_all_visuals(&self) -> bool { self.visuals.iter().all(|state| *state == 2) }
    pub fn should_show_all_visuals(&self) -> bool { self.visuals.iter().all(|state| *state == 1) }

    /// ZenPolicy.apply: existing DISALLOW wins; UNSET input does not change state. Audience
    /// maxima are applied only inside an accepted category update, not as an independent merge.
    pub fn apply(&mut self, policy: Option<&Self>) {
        let Some(policy) = policy else { return; };
        for category in 0..self.categories.len() {
            if self.categories[category] == 2 || policy.categories[category] == 0 { continue; }
            self.categories[category] = policy.categories[category];
            for audience in [Audience::Calls, Audience::Messages, Audience::Conversations] {
                if audience.category() as usize == category {
                    let index = audience as usize;
                    self.audiences[index] = self.audiences[index].max(policy.audiences[index]);
                }
            }
        }
        for visual in 0..self.visuals.len() {
            if self.visuals[visual] != 2 && policy.visuals[visual] != 0 {
                self.visuals[visual] = policy.visuals[visual];
            }
        }
    }
}
