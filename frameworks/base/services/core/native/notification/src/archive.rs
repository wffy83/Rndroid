// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS's nested `Archive`, retained by the same service that owns posted records.
//! The enabled-user table and light-copy buffer remain separate, as in the Java class.

use native_framework::native_status_bar_notification::StatusBarNotification;
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

pub(in crate::notification_manager_service) struct Archive {
    buffer_size: i32,
    enabled: Mutex<Vec<(i32, bool)>>,
    buffer: Mutex<VecDeque<(StatusBarNotification, i32)>>,
}

impl Archive {
    pub(in crate::notification_manager_service) fn new(buffer_size: i32) -> Self {
        Self {
            buffer_size,
            enabled: Mutex::new(Vec::new()),
            buffer: Mutex::new(VecDeque::new()),
        }
    }

    /// `SparseArray.put` precedes the independent buffer monitor. Disabling a user removes
    /// every matching normalized-user entry from newest to oldest; the retained order of all
    /// other entries is unchanged.
    pub(in crate::notification_manager_service) fn update_history_enabled(&self, user_id: i32, enabled: bool) {
        {
            let mut users = self.enabled.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, current)) = users.iter_mut().find(|(id, _)| *id == user_id) {
                *current = enabled;
            } else {
                let at = users.iter().position(|(id, _)| *id > user_id)
                    .unwrap_or(users.len());
                users.insert(at, (user_id, enabled));
            }
        }
        if !enabled {
            let mut buffer = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
            for index in (0..buffer.len()).rev() {
                if normalized_user_id(buffer[index].0.user_id) == user_id {
                    buffer.remove(index);
                }
            }
        }
    }

    /// Original Archive.removeChannelNotifications: remove matching light copies from the
    /// newest end while holding only mBufferLock. The enabled-user table is not consulted.
    pub(in crate::notification_manager_service) fn remove_channel_notifications(&self, package: &str, user_id: i32,
        channel_id: &str) {
        let mut buffer = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        for index in (0..buffer.len()).rev() {
            let sbn = &buffer[index].0;
            if normalized_user_id(sbn.user_id) == user_id
                && sbn.package_name == package
                && sbn.notification.snapshot().channel_id.as_deref() == Some(channel_id) {
                buffer.remove(index);
            }
        }
    }

    /// `Archive.record` only retains a light copy for an enabled normalized user. A zero
    /// configured size makes the original removeFirst throw NoSuchElementException; this
    /// currently unconsumed branch stays an explicit Native diagnostic until that Throwable
    /// producer is paired rather than silently dropping or retaining the record.
    pub(in crate::notification_manager_service) fn record(&self, sbn: &StatusBarNotification, reason: i32)
        -> Result<(), std::io::Error> {
        let user_id = normalized_user_id(sbn.user_id);
        let enabled = self.enabled.lock().unwrap_or_else(PoisonError::into_inner)
            .iter().find(|(id, _)| *id == user_id).map_or(false, |(_, value)| *value);
        if !enabled { return Ok(()); }
        let mut buffer = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        if buffer.len() == self.buffer_size as usize {
            buffer.pop_front().ok_or_else(|| std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Archive.removeFirst NoSuchElementException producer not paired"))?;
        }
        buffer.push_back((sbn.clone_light(), reason));
        Ok(())
    }
}

fn normalized_user_id(user_id: i32) -> i32 {
    if user_id == -1 { 0 } else { user_id }
}
