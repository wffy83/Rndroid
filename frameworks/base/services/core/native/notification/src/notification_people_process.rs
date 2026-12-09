// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ValidateNotificationPeople's reached user0/no-people process branch.
//!
//! This is a child of the original extractor owner, not a Contacts lookup substitute. It
//! first obtains/caches the actual per-user Context. Empty people are then established from
//! the Record's actual override and Notification extra values; no contact query is needed.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ValidateNotificationPeople;
use crate::notification_manager_service::notification_record::NotificationRecord;
use native_framework::native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

const TAG: &str = "ValidateNoPeople";
// Original static-final field order: VERBOSE is sampled before DEBUG, once per process.
static LOG_FLAGS: Lazy<(bool, bool)> = Lazy::new(|| (
    native_framework::native_log_output::is_loggable(TAG, 2), native_framework::native_log_output::is_loggable(TAG, 3)));

pub(super) fn initialize_logging() {
    if LOG_FLAGS.1 {
        native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM, TAG,
            "Initializing  ValidateNotificationPeople.");
    }
}

pub(super) fn log_cache_eviction(previous_count: i32) {
    if (LOG_FLAGS.1 || previous_count % 100 == 0) && LOG_FLAGS.0 {
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
            &format!("mEvictionCount: {previous_count}"));
    }
}

fn verbose_info(message: &str) {
    if LOG_FLAGS.0 {
        native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG, message);
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

impl ValidateNotificationPeople {
    pub(in crate::notification_manager_service) fn process(&self, record: &Arc<Mutex<NotificationRecord>>)
        -> Result<(), CallbackFailure> {
        if !self._retained_enabled {
            verbose_info("disabled");
            return Ok(());
        }
        let sbn = lock(record).sbn.clone();
        let user = lock(&sbn).user_id;
        if user == -1 {
            verbose_info("skipping global notification");
            return Ok(());
        }

        // Original getContextAsUser precedes the Notification/people early-empty branch.
        let cached = lock(&self._retained_user_contexts).get(&user).cloned();
        let context = match cached {
            Some(context) => Some(context),
            None => {
                // This literal android/flags0 branch is the original source call. Context
                // owns its real LoadedApk/resources/cache construction, not this extractor.
                let context = self._retained_base_context
                    .create_package_context_as_user("android", 0, user)?;
                if let Some(context) = &context {
                    lock(&self._retained_user_contexts).insert(user, context.clone());
                }
                context
            }
        };
        let Some(context) = context else {
            verbose_info("skipping notification that lacks a context");
            return Ok(());
        };

        // ArraySet(Collection) accepts the original null override. A nonempty override or
        // present unpaired extra requires its real filtering/lookup producer at this point.
        // Neither is replaced by a permanently empty cache or a fake no-contact query.
        let notification = lock(&sbn).notification.clone();
        let nonempty_override = lock(record).people_override()
            .map_or(false, |people| !people.is_empty());
        if nonempty_override {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ValidateNotificationPeople nonempty override lookup is unpaired")));
        }
        notification.require_absent_people_extras().map_err(CallbackFailure::new)?;
        if LOG_FLAGS.0 {
            let mut message: Vec<u16> = "Validating: ".to_utf16_vec();
            message.extend(lock(&sbn).key());
            message.extend(format!(" for {}", context.user_id()).encode_utf16());
            // Original Slog.i is one println_native record, not the long-message/Throwable
            // formatter. Its full UTF-16 key must not pass through lossy String conversion.
            native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM, 4,
                &TAG.to_utf16_vec(), &message);
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
                "final affinity: 0.0");
        }

        // Original validation returns no reconsideration and no phone numbers for this
        // genuinely empty ArraySet. It still writes affinity and the cached-lookup counters.
        let mut record = lock(record);
        record.set_contact_affinity(0.0);
        self.usage_stats.register_people_affinity(&record, false, false, true);
        Ok(())
    }
}
