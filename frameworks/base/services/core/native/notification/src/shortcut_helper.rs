// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ShortcutHelper.java
// Copyright (C) 2020 The Android Open Source Project

//! The original ShortcutHelper reference and the reached non-bubble notification path.
use crate::notification_manager_service::notification_record::NotificationRecord;
use native_framework::native_context_impl::{NativeContextLauncherApps, NativeContextUserManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_notification_listener_client::DeferredShortcutInfo;
use std::sync::{Arc, Mutex, Weak};

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}
pub(in crate::notification_manager_service) struct ShortcutHelper {
    _launcher_apps: NativeContextLauncherApps,
    _listener: Weak<crate::notification_manager_service::service::NotificationManagerServiceProduction>,
    _shortcut_service: Option<native_framework::native_local_services::LocalService>,
    users: Option<NativeContextUserManager>,
    active_shortcut_bubbles: Mutex<Vec<(String, Vec<(String, Vec<u16>)>)>>,
}
impl ShortcutHelper {
    pub(in crate::notification_manager_service) fn new(launcher_apps: NativeContextLauncherApps,
        listener: Weak<crate::notification_manager_service::service::NotificationManagerServiceProduction>,
        shortcut_service: Option<native_framework::native_local_services::LocalService>,
        users: Option<NativeContextUserManager>) -> Self {
        Self { _launcher_apps: launcher_apps, _listener: listener, _shortcut_service: shortcut_service,
            users, active_shortcut_bubbles: Mutex::new(Vec::new()) }
    }
    pub(in crate::notification_manager_service) fn valid_shortcut(&self, id: Option<&[u16]>, package: Option<&str>, user: i32)
        -> Result<DeferredShortcutInfo, CallbackFailure> {
        let users = self.users.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !users.is_user_unlocked(user).map_err(
            native_framework::native_binder_death::failure::status_to_callback_failure)? {
            return Ok(DeferredShortcutInfo::Null);
        }
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        if id.is_none() || package.is_none() { return Ok(DeferredShortcutInfo::Null); }
        // Nonempty ShortcutInfo/Person payload is outside the reached PRE_BOOT notification.
        // A present ID is not projected as a null result or acknowledged as a valid shortcut.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ShortcutHelper nonempty LauncherApps shortcut payload remains unpaired")))
    }
    pub(in crate::notification_manager_service) fn maybe_listen_for_changes(&self, record: &Arc<Mutex<NotificationRecord>>,
        _removed: bool) -> Result<(), CallbackFailure> {
        let source = lock(record).sbn.clone();
        let (package, notification, key) = { let source = lock(&source);
            (source.package_name.clone(), source.notification.clone(), source.key().to_vec()) };
        if notification.snapshot().bubble_metadata_present {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ShortcutHelper BubbleMetadata shortcut callback remains unpaired")));
        }
        // Original null BubbleMetadata removes entries by the same Record key, not by a
        // guessed shortcut ID; the original empty constructor map has no callback to unregister.
        let mut active = lock(&self.active_shortcut_bubbles);
        if let Some(index) = active.iter().position(|(name, _)| name == &package) {
            active[index].1.retain(|(_, entry_key)| entry_key != &key);
            if active[index].1.is_empty() { active.remove(index); }
        }
        Ok(())
    }
}
