// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/GroupHelper.java
// Copyright (C) 2016 The Android Open Source Project

//! `com.android.server.notification.GroupHelper` on the NMS post/remove path.
//! The helper owns only its original ungrouped-child map; the SBN and Notification stay in
//! their existing owners. NMS takes one call-argument view while holding its SBN lock and
//! releases that lock before entry here, since callbacks can synchronously revisit the SBN.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_status_bar_notification::StatusBarNotification;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};

const BASE_FLAGS: i32 = 0x400 | 0x200 | 0x100; // AUTOGROUP_SUMMARY | GROUP_SUMMARY | LOCAL_ONLY
const ALL_CHILDREN_FLAG: i32 = 0x10; // AUTO_CANCEL
const ANY_CHILDREN_FLAGS: i32 = 0x2 | 0x20; // ONGOING_EVENT | NO_CLEAR

/// Values the original GroupHelper reads from one SBN during this call, not a retained copy
/// of the SBN or Notification authority. The caller drops its SBN lock before callbacks run.
pub(in crate::notification_manager_service) struct GroupNotification {
    key: Vec<u16>,
    package_name: String,
    user_id: i32,
    override_group_key_present: bool,
    app_group: bool,
    flags: i32,
}

impl GroupNotification {
    pub(in crate::notification_manager_service) fn from_sbn(sbn: &StatusBarNotification) -> Self {
        Self {
            user_id: sbn.user_id,
            package_name: sbn.package_name.clone(),
            key: sbn.key().to_vec(),
            override_group_key_present: sbn.override_group_key.is_some(),
            app_group: sbn.is_app_group(),
            flags: sbn.notification.flags(),
        }
    }
}

/// NMS's five original synchronous callbacks. Their actual state changes, posts and failures
/// belong to the NMS consumer; GroupHelper never substitutes a successful no-op callback.
pub(in crate::notification_manager_service) trait GroupCallback: Send + Sync {
    fn add_auto_group(&self, key: &[u16]) -> Result<(), CallbackFailure>;
    fn remove_auto_group(&self, key: &[u16]) -> Result<(), CallbackFailure>;
    fn add_auto_group_summary(
        &self,
        user_id: i32,
        package_name: &str,
        triggering_key: &[u16],
        flags: i32,
    ) -> Result<(), CallbackFailure>;
    fn remove_auto_group_summary(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<(), CallbackFailure>;
    fn update_auto_group_summary(
        &self,
        user_id: i32,
        package_name: &str,
        flags: i32,
    ) -> Result<(), CallbackFailure>;
}

/// An original callback or Slog failure which cannot be swallowed by `catch (Exception)`.
pub(in crate::notification_manager_service) enum GroupHelperError {
    Callback(CallbackFailure),
    Log(native_framework::native_log_wtf::LogPrintFailure),
}

impl std::fmt::Display for GroupHelperError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Callback(error) => error.fmt(output),
            Self::Log(error) => error.fmt(output),
        }
    }
}

impl std::fmt::Debug for GroupHelperError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}

impl std::error::Error for GroupHelperError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Callback(error) => Some(error),
            Self::Log(error) => Some(error),
        }
    }
}

// ArrayMap binary-searches signed Java String.hashCode and appends a new colliding key after
// existing equal-hash keys. keySet() then iterates this order, not lexical or insertion order.
struct Child {
    key: Vec<u16>,
    flags: i32,
}

struct PackageChildren {
    key: String,
    children: Vec<Child>,
}

fn summary_flags(children: &[Child]) -> i32 {
    let all_children = !children.is_empty()
        && children
            .iter()
            .all(|child| child.flags & ALL_CHILDREN_FLAG != 0);
    let any_flags = children
        .iter()
        .fold(0, |flags, child| flags | (child.flags & ANY_CHILDREN_FLAGS));
    BASE_FLAGS | if all_children { ALL_CHILDREN_FLAG } else { 0 } | any_flags
}

/// One NMS GroupHelper instance and its original monitor-guarded ungrouped-child map.
pub(in crate::notification_manager_service) struct GroupHelper {
    // Original constructor-owned state/lifetime; its unconnected future reader is withdrawn.
    _retained_auto_group_at_count: i32,
    callback: Arc<dyn GroupCallback>,
    ungrouped: Mutex<Vec<PackageChildren>>,
}

impl GroupHelper {
    #[allow(clippy::result_large_err)]
    pub(in crate::notification_manager_service) fn on_notification_posted(&self, notification: &GroupNotification,
        autogroup_summary_exists: bool) -> Result<(), GroupHelperError> {
        let result = if notification.app_group {
            self.maybe_ungroup(notification, false)
        } else {
            self.maybe_group(notification, autogroup_summary_exists)
        };
        self.catch_and_log(result, "Failure processing new notification")
    }

    fn maybe_group(&self, notification: &GroupNotification, summary_exists: bool)
        -> Result<(), CallbackFailure> {
        let (flags, children_to_group) = {
            let mut packages = self.ungrouped.lock().unwrap_or_else(PoisonError::into_inner);
            let key = format!("{}|{}", notification.user_id, notification.package_name);
            let hash = |value: &[u16]| value.iter().fold(0_i32,
                |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)));
            let index = match packages.iter().position(|package| package.key == key) {
                Some(index) => index,
                None => {
                    let key_hash = hash(&key.to_utf16_vec());
                    let index = packages.iter().position(|package|
                        hash(&package.key.to_utf16_vec()) > key_hash)
                        .unwrap_or(packages.len());
                    packages.insert(index, PackageChildren { key, children: Vec::new() });
                    index
                }
            };
            let children = &mut packages[index].children;
            if let Some(child) = children.iter_mut().find(|child| child.key == notification.key) {
                child.flags = notification.flags;
            } else {
                let key_hash = hash(&notification.key);
                let index = children.iter().position(|child| hash(&child.key) > key_hash)
                    .unwrap_or(children.len());
                children.insert(index, Child { key: notification.key.clone(), flags: notification.flags });
            }
            if children.len() as i32 >= self._retained_auto_group_at_count || summary_exists {
                (summary_flags(children), children.iter().map(|child| child.key.clone()).collect::<Vec<_>>())
            } else { (0, Vec::new()) }
        };
        if !children_to_group.is_empty() {
            if summary_exists {
                self.callback.update_auto_group_summary(notification.user_id,
                    &notification.package_name, flags)?;
            } else {
                self.callback.add_auto_group_summary(notification.user_id,
                    &notification.package_name, &notification.key, flags)?;
            }
            for key in children_to_group { self.callback.add_auto_group(&key)?; }
        }
        Ok(())
    }
    pub(in crate::notification_manager_service) fn new(_retained_auto_group_at_count: i32, callback: Arc<dyn GroupCallback>) -> Self {
        Self {
            _retained_auto_group_at_count,
            callback,
            ungrouped: Mutex::new(Vec::new()),
        }
    }

    #[allow(clippy::result_large_err)]
    pub(in crate::notification_manager_service) fn on_notification_removed(
        &self,
        notification: &GroupNotification,
    ) -> Result<(), GroupHelperError> {
        self.catch_and_log(
            self.maybe_ungroup(notification, true),
            "Error processing canceled notification",
        )
    }

    fn maybe_ungroup(
        &self,
        notification: &GroupNotification,
        notification_gone: bool,
    ) -> Result<(), CallbackFailure> {
        let (remove_summary, update_summary_flags, summary_flags, remove_overlay) = {
            let mut ungrouped = self
                .ungrouped
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let package_key = format!("{}|{}", notification.user_id, notification.package_name);
            let Some(package) = ungrouped.iter_mut().find(|p| p.key == package_key) else {
                return Ok(());
            };
            let children = &mut package.children;
            if children.is_empty() {
                return Ok(());
            }
            let Some(index) = children
                .iter()
                .position(|child| child.key.as_slice() == notification.key.as_slice())
            else {
                return Ok(());
            };
            let old_flags = children.remove(index).flags;
            let update_summary_flags = old_flags & ANY_CHILDREN_FLAGS != 0;
            (
                children.is_empty(),
                update_summary_flags,
                if update_summary_flags {
                    summary_flags(children)
                } else {
                    0
                },
                !notification_gone && notification.override_group_key_present,
            )
        };

        if remove_summary {
            self.callback
                .remove_auto_group_summary(notification.user_id, &notification.package_name)?;
        } else if update_summary_flags {
            self.callback.update_auto_group_summary(
                notification.user_id,
                &notification.package_name,
                summary_flags,
            )?;
        }
        if remove_overlay {
            self.callback.remove_auto_group(&notification.key)?;
        }
        Ok(())
    }

    #[allow(clippy::result_large_err)]
    fn catch_and_log(
        &self,
        result: Result<(), CallbackFailure>,
        message: &str,
    ) -> Result<(), GroupHelperError> {
        match result {
            Ok(()) => Ok(()),
            Err(error) => log_caught_exception(error, message),
        }
    }
}

// `UncaughtFailure` is an independently retained original producer lease. Keep it alive
// through Slog's synchronous Throwable print, including when that print itself fails.
struct OriginalFailureLease {
    payload: *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
}

impl Drop for OriginalFailureLease {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.payload) };
    }
}

#[allow(clippy::result_large_err)]
fn log_caught_exception(error: CallbackFailure, message: &str) -> Result<(), GroupHelperError> {
    let Some(original) = error.uncaught() else {
        return Err(GroupHelperError::Callback(error));
    };
    let release = original
        .error
        .destroy
        .expect("original exception lease release");
    let _lease = OriginalFailureLease {
        payload: original.error.payload,
        destroy: release,
    };
    let readout = original.readout;
    // These callbacks have no checked throws. The producer must prove RuntimeException
    // membership; Error, ThreadDeath and opaque failures cannot enter catch(Exception).
    if readout.context.is_null()
        || !readout.operations.runtime_exception
        || readout.operations.java_error
        || readout.operations.thread_death
        || original.thread_death
    {
        return Err(GroupHelperError::Callback(error));
    }
    unsafe {
        native_framework::native_log_output::write_exception_utf16(
            native_framework::native_log_output::SYSTEM,
            6,
            &"GroupHelper".to_utf16_vec(),
            &message.to_utf16_vec(),
            readout,
        )
    }
    .map_err(|failure| GroupHelperError::Log(failure.into()))?;
    Ok(())
}
