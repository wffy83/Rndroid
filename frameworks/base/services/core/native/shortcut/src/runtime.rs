// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shortcut placement on API-34 android.bg plus owner lifecycle dispatch.

use crate::native_shortcut_state::authority::ShortcutAuthority;
use crate::native_shortcut_state::model::{PackageEventKind, ShortcutError};
use native_handler_runtime::{Handler, MessageOptions, TypedHandler};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

#[cfg(not(target_os = "android"))]
const MSG_SAVE_DIRTY: i32 = 1;
const MSG_SAVE_PACKAGE: i32 = 3;
const MSG_SAVE_LAUNCHER: i32 = 4;
const MSG_SHORTCUT_CALLBACK: i32 = 5;
const MSG_UID_STATE: i32 = 6;
const MSG_ROLE_CHANGED: i32 = 7;
const MSG_PACKAGE_EVENT: i32 = 8;
const MSG_LOCALE_CHANGED: i32 = 9;

#[derive(Clone, Debug)]
pub(in crate::native_shortcut_state) enum RuntimeEvent {
    #[cfg(not(target_os = "android"))]
    SaveDirty,
    #[cfg(not(target_os = "android"))]
    SavePackage(u32, String),
    SaveLauncher(u32, u32, String),
    DispatchShortcutChange(u32, String),
    UidStateChanged(u32, i32),
    RoleChanged(u32),
    PackageEvent(PackageEventKind, u32, String, bool),
    LocaleChanged,
}

/// The Shortcut owner keeps its distinct Handler identity on the shared `android.bg` queue.
pub struct ShortcutRuntime {
    shortcut: TypedHandler<RuntimeEvent>,
}

impl ShortcutRuntime {
    pub(in crate::native_shortcut_state) fn attach(
        authority: &Arc<ShortcutAuthority>,
        background_handler: Handler,
    ) -> Result<Self, ShortcutError> {
        // ShortcutService owns a distinct Handler identity, but not a distinct thread.  The host
        // supplies BackgroundThread's real shared queue; creating the Handler here mirrors
        // `new Handler(BackgroundThread.get().getLooper())` without starting or discovering a
        // replacement execution context.
        // The original constructor has already assigned its ONE distinct Handler after
        // publishing LocalService. Bind legacy operations to that same identity, not another.
        let shortcut_handler = background_handler;
        let authority = Arc::downgrade(authority);
        let shortcut = shortcut_handler.typed(Arc::new(move |event| {
            if let Some(authority) = Weak::upgrade(&authority) {
                authority.dispatch_runtime(event);
            }
        }));
        Ok(Self { shortcut })
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn schedule_dirty_save(&self, delay_millis: u64) -> Result<(), ShortcutError> {
        self.shortcut.handler().remove_messages(MSG_SAVE_DIRTY);
        self.send_delayed(RuntimeEvent::SaveDirty, MSG_SAVE_DIRTY, 0, delay_millis)
    }

    #[cfg(not(target_os = "android"))]
    pub(in crate::native_shortcut_state) fn schedule_package_save(
        &self,
        user_id: u32,
        package_name: &str,
        delay_millis: u64,
    ) -> Result<(), ShortcutError> {
        self.replace_delayed(
            RuntimeEvent::SavePackage(user_id, package_name.to_owned()),
            MSG_SAVE_PACKAGE,
            key(&(MSG_SAVE_PACKAGE, user_id, package_name)),
            delay_millis,
        )
    }

    pub(in crate::native_shortcut_state) fn schedule_launcher_save(
        &self,
        owner_user_id: u32,
        launcher_user_id: u32,
        package_name: &str,
        delay_millis: u64,
    ) -> Result<(), ShortcutError> {
        self.replace_delayed(
            RuntimeEvent::SaveLauncher(owner_user_id, launcher_user_id, package_name.to_owned()),
            MSG_SAVE_LAUNCHER,
            key(&(
                MSG_SAVE_LAUNCHER,
                owner_user_id,
                launcher_user_id,
                package_name,
            )),
            delay_millis,
        )
    }

    pub(in crate::native_shortcut_state) fn schedule_shortcut_callback(
        &self,
        user_id: u32,
        package_name: &str,
        delay_millis: u64,
    ) -> Result<(), ShortcutError> {
        self.replace_delayed(
            RuntimeEvent::DispatchShortcutChange(user_id, package_name.to_owned()),
            MSG_SHORTCUT_CALLBACK,
            key(&(MSG_SHORTCUT_CALLBACK, user_id, package_name)),
            delay_millis,
        )
    }

    pub fn post_uid_state(&self, uid: u32, process_state: i32) -> Result<(), ShortcutError> {
        self.send(
            RuntimeEvent::UidStateChanged(uid, process_state),
            MSG_UID_STATE,
            key(&(MSG_UID_STATE, uid)),
        )
    }

    pub fn post_role_changed(&self, user_id: u32) -> Result<(), ShortcutError> {
        self.send(
            RuntimeEvent::RoleChanged(user_id),
            MSG_ROLE_CHANGED,
            key(&(MSG_ROLE_CHANGED, user_id)),
        )
    }

    pub fn post_package_event(
        &self,
        kind: PackageEventKind,
        user_id: u32,
        package_name: &str,
        replacing: bool,
    ) -> Result<(), ShortcutError> {
        self.send(
            RuntimeEvent::PackageEvent(kind, user_id, package_name.to_owned(), replacing),
            MSG_PACKAGE_EVENT,
            key(&(MSG_PACKAGE_EVENT, user_id, package_name)),
        )
    }

    pub fn post_locale_changed(&self) -> Result<(), ShortcutError> {
        self.send(RuntimeEvent::LocaleChanged, MSG_LOCALE_CHANGED, 0)
    }

    pub(in crate::native_shortcut_state) fn cancel_pending(&self) {
        let _ = self.shortcut.handler().remove_callbacks_and_messages(None);
    }

    pub(in crate::native_shortcut_state) fn cancel_user_items(
        &self,
        user_id: u32,
        package_names: &[String],
        launchers: &[(u32, String)],
    ) {
        for package_name in package_names {
            let _ = self.shortcut.handler().remove_equal_messages(
                MSG_SAVE_PACKAGE,
                Some(key(&(MSG_SAVE_PACKAGE, user_id, package_name))),
            );
            let _ = self.shortcut.handler().remove_equal_messages(
                MSG_SHORTCUT_CALLBACK,
                Some(key(&(MSG_SHORTCUT_CALLBACK, user_id, package_name))),
            );
        }
        for (launcher_user_id, package_name) in launchers {
            let _ = self.shortcut.handler().remove_equal_messages(
                MSG_SAVE_LAUNCHER,
                Some(key(&(
                    MSG_SAVE_LAUNCHER,
                    user_id,
                    launcher_user_id,
                    package_name,
                ))),
            );
        }
    }

    fn replace_delayed(
        &self,
        event: RuntimeEvent,
        what: i32,
        equality_key: u64,
        delay_millis: u64,
    ) -> Result<(), ShortcutError> {
        let _ = self
            .shortcut
            .handler()
            .remove_equal_messages(what, Some(equality_key));
        self.send_delayed(event, what, equality_key, delay_millis)
    }

    fn send(&self, event: RuntimeEvent, what: i32, equality_key: u64) -> Result<(), ShortcutError> {
        self.shortcut
            .send(
                event,
                MessageOptions {
                    what,
                    object_equality_key: Some(equality_key),
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| ShortcutError::Dependency(error.to_string()))
    }

    fn send_delayed(
        &self,
        event: RuntimeEvent,
        what: i32,
        equality_key: u64,
        delay_millis: u64,
    ) -> Result<(), ShortcutError> {
        self.shortcut
            .send_delayed(
                event,
                delay_millis,
                MessageOptions {
                    what,
                    object_equality_key: Some(equality_key),
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| ShortcutError::Dependency(error.to_string()))
    }
}

fn key(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}
