// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SBN log-tag getters consumed by the posted/update report comparison.
//!
//! The core value does not gain a MetricsLogger dependency. Both core getters and the existing
//! same-owner log-maker implementation use SBN's stateless log_tag rules. No cached grouping
//! snapshot replaces Notification.getGroup or the current override group.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{log_tag, StatusBarNotification};
use crate::native_notification::NotificationLease;
use std::sync::{Arc, Mutex};

fn read<T>(sbn: &Arc<Mutex<StatusBarNotification>>,
    getter: impl FnOnce(&StatusBarNotification) -> T) -> T {
    getter(&sbn.lock().unwrap_or_else(|error| error.into_inner()))
}

fn notification(sbn: &Arc<Mutex<StatusBarNotification>>) -> NotificationLease {
    read(sbn, |sbn| sbn.notification.clone())
}

impl StatusBarNotification {
    /// Original getPackageContext cache, with its actual PM/resource creation and checked
    /// NameNotFound classification supplied by those owners. Each Native field borrow is
    /// released before an external lookup; clone/new SBN wrappers start with a null cache.
    pub fn get_package_context<E>(sbn: &Arc<Mutex<Self>>,
        lookup: impl FnOnce(&str, i32) -> Result<native_application_abi::NotificationBuilderContext, E>,
        is_name_not_found: impl FnOnce(&E) -> bool,
        fallback: impl FnOnce() -> Result<native_application_abi::NotificationBuilderContext, E>)
        -> Result<native_application_abi::NotificationBuilderContext, E> {
        if let Some(context) = read(sbn, |sbn| sbn.package_context.as_ref().map(|context| context.0.clone())) {
            return Ok(context);
        }
        let package = read(sbn, |sbn| sbn.package_name.clone());
        let user = read(sbn, |sbn| if sbn.user_id == -1 { 0 } else { sbn.user_id });
        match lookup(&package, user) {
            Ok(context) => {
                let old = sbn.lock().unwrap_or_else(|error| error.into_inner()).package_context
                    .replace(super::PackageContext(context));
                drop(old);
            }
            Err(error) if is_name_not_found(&error) => {
                let old = sbn.lock().unwrap_or_else(|error| error.into_inner()).package_context.take();
                drop(old);
            }
            Err(error) => return Err(error),
        }
        // This second read deliberately permits original synchronous lookup reentry.
        if let Some(context) = read(sbn, |sbn| sbn.package_context.as_ref().map(|context| context.0.clone())) {
            return Ok(context);
        }
        let context = fallback()?;
        let old = sbn.lock().unwrap_or_else(|error| error.into_inner()).package_context
            .replace(super::PackageContext(context.clone()));
        drop(old);
        Ok(context)
    }
    /// Original getChannelIdLogTag null-check and second live channel read, then shortenTag.
    /// No Native SBN storage lock remains held while the Notification owner reads its fields.
    pub fn channel_id_log_tag(sbn: &Arc<Mutex<Self>>) -> Option<Vec<u16>> {
        notification(sbn).channel_id()?;
        log_tag::shorten_tag(notification(sbn).channel_id()
            .map(|value| value.to_utf16_vec()))
    }

    /// Original getGroupLogTag, with the live override taking precedence over the app group.
    pub fn group_log_tag(sbn: &Arc<Mutex<Self>>) -> Option<Vec<u16>> {
        log_tag::shorten_tag(Self::group(sbn))
    }

    /// Original getGroup's full value, used by the posted atom before its SmallHash mapping.
    pub fn group(sbn: &Arc<Mutex<Self>>) -> Option<Vec<u16>> {
        let (override_group, source) = read(sbn, |sbn| {
            (sbn.override_group_key.clone(), sbn.override_group_key.is_none()
                .then(|| sbn.notification.clone()))
        });
        override_group.or_else(|| source.expect("getGroup Notification").group())
    }
}
