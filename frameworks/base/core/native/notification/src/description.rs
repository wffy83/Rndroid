// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Notification.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Notification.toString at the notification_enqueue EventLog call.
//!
//! Each original field read visits the same Notification lease independently. This does not
//! marshal PendingIntents, format a Rust debug value, or take a full Notification snapshot.
//! The reached Builder has no LocusId producer; adding that producer also requires its actual
//! privacy-safe LocusId description here, rather than silently omitting a newly present value.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{NotificationLease, NotificationView};

/// A present description field requires its original value rather than a guessed string.
#[derive(Debug)]
pub enum NotificationDescriptionError {
    /// Native lacks contentView's actual nullable value or its package/layout projection.
    ContentViewUnavailable,
    /// Native has a publicVersion marker but not its same original Notification value.
    PublicVersionUnavailable,
}

impl std::fmt::Display for NotificationDescriptionError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::ContentViewUnavailable => "Notification.toString contentView value is unpaired",
            Self::PublicVersionUnavailable => "Notification.toString publicVersion value is unpaired",
        })
    }
}

impl std::error::Error for NotificationDescriptionError {}

pub(super) fn read<T, F: FnOnce(&NotificationView) -> T>(notification: &NotificationLease, field: F) -> T {
    notification.read_view(field)
}

fn text(output: &mut Vec<u16>, value: &str) {
    output.extend(value.encode_utf16());
}

fn nullable_units(output: &mut Vec<u16>, value: Option<Vec<u16>>) {
    match value {
        Some(value) => output.extend(value),
        None => text(output, "null"),
    }
}

impl NotificationLease {
    /// Original unstyled Notification.toString, preserving field order and UTF-16 strings.
    /// A present unpaired RemoteViews/publicVersion fails at its own original read point.
    pub fn description(&self) -> Result<Vec<u16>, NotificationDescriptionError> {
        let mut output = Vec::new();
        text(&mut output, "Notification(channel=");
        nullable_units(&mut output, self.channel_id().map(|value|
            value.to_utf16_vec()));
        text(&mut output, " shortcut=");
        nullable_units(&mut output, read(self, |view| unsafe { view.shortcut_id.owned() }));
        text(&mut output, " contentView=");
        let content_view = read(self, |view|
            (view.remote_views_complete, view.content_view_present));
        if !content_view.0 || content_view.1 {
            return Err(NotificationDescriptionError::ContentViewUnavailable);
        }
        text(&mut output, "null vibrate=");
        if read(self, |view| view.defaults) & 2 != 0 {
            text(&mut output, "default");
        } else if read(self, |view| view.vibrate_present) {
            let pattern = read(self, |view| unsafe {
                if view.vibrate_len == 0 { Vec::new() }
                else { std::slice::from_raw_parts(view.vibrate, view.vibrate_len).to_vec() }
            });
            text(&mut output, "[");
            for (index, value) in pattern.iter().enumerate() {
                if index != 0 { text(&mut output, ","); }
                text(&mut output, &value.to_string());
            }
            text(&mut output, "]");
        } else {
            text(&mut output, "null");
        }
        text(&mut output, " sound=");
        if read(self, |view| view.defaults) & 1 != 0 {
            text(&mut output, "default");
        } else {
            nullable_units(&mut output, read(self, |view| unsafe { view.sound.owned() }));
        }
        if read(self, |view| view.ticker.present) {
            text(&mut output, " tick");
        }
        text(&mut output, " defaults=0x");
        text(&mut output, &format!("{:x}", read(self, |view| view.defaults) as u32));
        text(&mut output, " flags=0x");
        text(&mut output, &format!("{:x}", read(self, |view| view.flags) as u32));
        text(&mut output, &format!(" color=0x{:08x}", read(self, |view| view.color) as u32));
        if let Some(category) = read(self, |view| unsafe { view.category.owned() }) {
            text(&mut output, " category=");
            text(&mut output, &category);
        }
        if let Some(group) = read(self, |view| unsafe { view.group_key.owned() }) {
            text(&mut output, " groupKey=");
            output.extend(group);
        }
        if let Some(sort) = read(self, |view| unsafe { view.sort_key.owned() }) {
            text(&mut output, " sortKey=");
            output.extend(sort);
        }
        if read(self, |view| view.action_count_present) {
            text(&mut output, " actions=");
            text(&mut output, &read(self, |view| view.action_count).to_string());
        }
        text(&mut output, " vis=");
        match read(self, |view| view.visibility) {
            0 => text(&mut output, "PRIVATE"),
            1 => text(&mut output, "PUBLIC"),
            -1 => text(&mut output, "SECRET"),
            other => text(&mut output, &format!("UNKNOWN({other})")),
        }
        if read(self, |view| view.public_version_present) {
            return Err(NotificationDescriptionError::PublicVersionUnavailable);
        }
        text(&mut output, ")");
        Ok(output)
    }
}
