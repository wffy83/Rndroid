// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationChannelGroup's fields used by PreferencesHelper's ordinary policy persistence.
//! Registration and package/group authority remain in PreferencesHelper. This does not expose
//! the channel-list/clone/Parcel APIs: their shared mutable lists are not replaced by value copies.

use crate::native_notification_channel::{trimmed, trimmed_units, ChannelText};
use crate::native_xml::Element;
use std::io;

pub struct NotificationChannelGroup {
    pub id: Option<ChannelText>,
    pub name: Option<ChannelText>,
    pub description: Option<ChannelText>,
    pub blocked: bool,
    pub user_locked_fields: i32,
}

impl NotificationChannelGroup {
    pub fn new(id: Option<&str>, name: Option<&str>) -> Self {
        Self::from_utf16(trimmed(id), trimmed(name))
    }

    pub fn from_utf16(id: Option<ChannelText>, name: Option<ChannelText>) -> Self {
        Self {
            id: trimmed_units(id),
            name: trimmed_units(name),
            description: None,
            blocked: false,
            user_locked_fields: 0,
        }
    }

    pub fn set_description_utf16(&mut self, description: Option<ChannelText>) {
        self.description = trimmed_units(description);
    }

    pub fn lock_fields(&mut self, fields: i32) {
        self.user_locked_fields |= fields;
    }
    pub fn unlock_fields(&mut self, fields: i32) {
        self.user_locked_fields &= !fields;
    }

    /// AOSP populateFromXml reads only description and blocked. In particular, although the
    /// writer emits "locked", this method does not restore it or clear an existing lock mask.
    /// The outer PreferencesHelper still owns constructor id/name and its original map key.
    pub fn populate_from_xml(&mut self, element: &Element) {
        self.set_description_utf16(element.utf16("desc"));
        self.blocked = element.boolean("blocked", false);
    }

    pub fn write_policy_xml(
        &self,
        out: &mut crate::native_xml::serializer::ResolvedSerializer<'_>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        out.start_tag("channelGroup")?;
        let id = self.id.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "NotificationChannelGroup id is null",
            )
        })?;
        out.attribute_utf16("id", id)?;
        if let Some(name) = &self.name {
            out.attribute_utf16("name", name)?;
        }
        if let Some(description) = &self.description {
            out.attribute_utf16("desc", description)?;
        }
        out.attribute_boolean("blocked", self.blocked)?;
        out.attribute_int("locked", self.user_locked_fields)?;
        out.end_tag("channelGroup")
    }
}
