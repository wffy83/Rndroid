// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationHistory.java
// Copyright (C) 2019 The Android Open Source Project

//! Reached `NotificationHistory.HistoricalNotification` construction for NMS history insertion.
//!
//! This is only the Framework value, not a history database, manager, or persistence owner.
//! NMS evaluates its Package/Context/Builder reads before constructing this argument even when
//! NotificationHistoryManager subsequently finds history disabled. The retained immutable
//! strings and reached resource Icon are released with the value at that original return.

use crate::native_notification::ResourceIcon;
use std::sync::Arc;

/// Historical notification passed to the original NotificationHistoryManager owner.
pub struct HistoricalNotification {
    _retained_package: Option<Arc<str>>,
    _retained_channel_name: Option<Arc<[u16]>>,
    _retained_channel_id: Option<Arc<[u16]>>,
    _retained_uid: i32,
    user_id: i32,
    _retained_posted_time_ms: i64,
    _retained_title: Option<Arc<[u16]>>,
    _retained_text: Option<Arc<[u16]>>,
    _retained_icon: Option<Arc<ResourceIcon>>,
    // The reached NMS Builder never calls setConversationId; its original field stays null.
    _retained_conversation_id: Option<Arc<[u16]>>,
}

impl HistoricalNotification {
    /// Original getUserId used before selecting the history database or disabled-user branch.
    pub fn user_id(&self) -> i32 {
        self.user_id
    }
}

/// Original Builder's reached setters; nullable values are assigned without validation.
#[derive(Default)]
pub struct HistoricalNotificationBuilder {
    package: Option<Arc<str>>,
    channel_name: Option<Arc<[u16]>>,
    channel_id: Option<Arc<[u16]>>,
    uid: i32,
    user_id: i32,
    posted_time_ms: i64,
    title: Option<Arc<[u16]>>,
    text: Option<Arc<[u16]>>,
    icon: Option<Arc<ResourceIcon>>,
}

impl HistoricalNotificationBuilder {
    /// Creates the original null-reference/zero-scalar Builder defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Original setPackage; no conversion of null into an empty package.
    pub fn set_package(&mut self, package: Option<Arc<str>>) -> &mut Self {
        self.package = package;
        self
    }

    /// Original setChannelName, retaining the already evaluated immutable String.
    pub fn set_channel_name(&mut self, name: Option<Arc<[u16]>>) -> &mut Self {
        self.channel_name = name;
        self
    }

    /// Original setChannelId, including null and exact UTF-16 units.
    pub fn set_channel_id(&mut self, id: Option<Arc<[u16]>>) -> &mut Self {
        self.channel_id = id;
        self
    }

    /// Original setUid; user normalization belongs to the NMS caller, not this value.
    pub fn set_uid(&mut self, uid: i32) -> &mut Self {
        self.uid = uid;
        self
    }

    /// Original setUserId, retaining the normalized identifier supplied by NMS.
    pub fn set_user_id(&mut self, user_id: i32) -> &mut Self {
        self.user_id = user_id;
        self
    }

    /// Original setPostedTimeMs; it does not sample a replacement clock.
    pub fn set_posted_time_ms(&mut self, posted_time_ms: i64) -> &mut Self {
        self.posted_time_ms = posted_time_ms;
        self
    }

    /// Original setTitle; resource fallback and CharSequence conversion precede this setter.
    pub fn set_title(&mut self, title: Option<Arc<[u16]>>) -> &mut Self {
        self.title = title;
        self
    }

    /// Original setText; recoverBuilder and its errors belong to the original caller.
    pub fn set_text(&mut self, text: Option<Arc<[u16]>>) -> &mut Self {
        self.text = text;
        self
    }

    /// Original setIcon, retaining the caller's same reached immutable resource-Icon lease.
    pub fn set_icon(&mut self, icon: Option<Arc<ResourceIcon>>) -> &mut Self {
        self.icon = icon;
        self
    }

    /// Original build copies reference fields and scalars, without executing a query or IPC.
    /// A reused Builder can still change its fields without mutating the built notification.
    pub fn build(&self) -> HistoricalNotification {
        HistoricalNotification {
            _retained_package: self.package.clone(),
            _retained_channel_name: self.channel_name.clone(),
            _retained_channel_id: self.channel_id.clone(),
            _retained_uid: self.uid,
            user_id: self.user_id,
            _retained_posted_time_ms: self.posted_time_ms,
            _retained_title: self.title.clone(),
            _retained_text: self.text.clone(),
            _retained_icon: self.icon.clone(),
            _retained_conversation_id: None,
        }
    }
}
