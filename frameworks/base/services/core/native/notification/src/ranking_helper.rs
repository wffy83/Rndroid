// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/RankingHelper.java
// Copyright (c) 2014, The Android Open Source Project

//! The one NMS `RankingHelper`: original extractor order, the preliminary comparator, and
//! in-place ranking of the *same* posted `NotificationRecord` references. The outer caller
//! holds mNotificationLock; this module never owns a second posted-notification table.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::notification_manager_service::notification_comparator::NotificationComparator;
use crate::notification_manager_service::notification_record::NotificationRecord;
use crate::notification_manager_service::notification_signal_extractors::SignalExtractor;
use crate::notification_manager_service::notification_usage_stats::NotificationUsageStats;
use crate::notification_manager_service::preferences_helper::PreferencesHelper;
use crate::native_zen_mode_helper::ZenModeHelper;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::CallbackFailure;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn unsupported(what: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, what))
}

pub(in crate::notification_manager_service) struct RankingHelper {
    preliminary: NotificationComparator,
    // Original extractor slots retain the same initialized owner references used by post.
    _retained_extractors: Vec<Option<SignalExtractor>>,
    _retained_preferences: Arc<PreferencesHelper>,
    _retained_zen: Arc<ZenModeHelper>,
    _retained_usage: Arc<NotificationUsageStats>,
    // ArrayMap<String, NotificationRecord> is held only during `sort`; the values alias the
    // posted list's Arc and are cleared after assigning every global sort key.
    proxy_by_group_tmp: Mutex<BTreeMap<Vec<u16>, Arc<Mutex<NotificationRecord>>>>,
}

impl RankingHelper {
    pub(in crate::notification_manager_service) fn set_shortcut_helper(&self, helper: &Arc<crate::notification_manager_service::shortcut_helper::ShortcutHelper>) {
        for extractor in self._retained_extractors.iter().flatten() {
            extractor.set_shortcut_helper(helper);
        }
    }
    /// Original extractSignals catches actual Throwable separately for each configured slot.
    /// A Native capability gap without an original Throwable remains explicit, never becomes
    /// a successful extractor/default visibility result.
    pub(in crate::notification_manager_service) fn extract_signals(&self, record: &Arc<Mutex<NotificationRecord>>)
        -> Result<(), CallbackFailure> {
        for extractor in &self._retained_extractors {
            let Some(extractor) = extractor else { continue; };
            if let Err(error) = extractor.process(record, &self._retained_preferences,
                &self._retained_zen) {
                let Some(original) = error.uncaught() else { return Err(error); };
                struct Lease(*mut std::ffi::c_void, unsafe extern "C" fn(*mut std::ffi::c_void));
                impl Drop for Lease { fn drop(&mut self) { unsafe { (self.1)(self.0) }; } }
                let _lease = Lease(original.error.payload,
                    original.error.destroy.expect("original extractor Throwable release"));
                if original.readout.context.is_null() { return Err(error); }
                unsafe {
                    native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 5,
                        &"RankingHelper".to_utf16_vec(),
                        &"NotificationSignalExtractor failed.".to_utf16_vec(),
                        original.readout)
                }.map_err(|failure| CallbackFailure::new(
                    native_framework::native_log_wtf::LogPrintFailure::from(failure)))?;
            }
        }
        Ok(())
    }
    /// NMS has already fetched `config_notificationSignalExtractors` from its Context Resources,
    /// catching only NotFound. Constructor order is comparator (receiver, second messaging
    /// observer, SysUI flag) and then eleven extractor initialize/config/zen callbacks.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread,
        settings: &NativeSettingsIntClient,
        _retained_preferences: Arc<PreferencesHelper>,
        _retained_zen: Arc<ZenModeHelper>,
        _retained_usage: Arc<NotificationUsageStats>,
        extractor_names: &[Option<String>],
    ) -> Result<Self, CallbackFailure> {
        let preliminary = NotificationComparator::new(context.clone(), activity_thread, settings)?;
        let mut _retained_extractors = Vec::with_capacity(extractor_names.len());
        for name in extractor_names {
            let name = name.as_deref().ok_or_else(|| {
                unsupported("null config_notificationSignalExtractors class name")
            })?;
            _retained_extractors.push(SignalExtractor::initialize(
                name,
                &context,
                settings,
                &_retained_preferences,
                &_retained_zen,
                &_retained_usage,
            )?);
        }
        Ok(Self {
            preliminary,
            _retained_extractors,
            _retained_preferences,
            _retained_zen,
            _retained_usage,
            proxy_by_group_tmp: Mutex::new(BTreeMap::new()),
        })
    }

    /// Stable preliminary ranking on the original posted ArrayList, followed by the
    /// original group sort-key assignment.
    pub(in crate::notification_manager_service) fn sort(
        &self,
        records: &mut [Arc<Mutex<NotificationRecord>>],
    ) -> Result<(), CallbackFailure> {
        for record in records.iter().rev() {
            lock(record).set_global_sort_key(None);
        }
        for i in 1..records.len() {
            let mut j = i;
            while j > 0 {
                let before = lock(&records[j - 1]);
                let after = lock(&records[j]);
                let order = self.preliminary.compare(&before, &after)?;
                drop(after);
                drop(before);
                if order <= 0 {
                    break;
                }
                records.swap(j - 1, j);
                j -= 1;
            }
        }

        let mut proxies = lock(&self.proxy_by_group_tmp);
        for (index, record) in records.iter().enumerate() {
            let group_key = {
                let mut record = lock(record);
                record.set_authoritative_rank(index as i32);
                record.group_key()
            };
            proxies
                .entry(group_key)
                .or_insert_with(|| Arc::clone(record));
        }
        for record in records.iter() {
            let (group_key, sort_key, criticality, intrusive, importance, summary, rank) = {
                let record = lock(record);
                (
                    record.group_key(),
                    record.sort_key(),
                    record.criticality(),
                    record.is_recently_intrusive(),
                    record.importance,
                    record.is_group_summary(),
                    record.authoritative_rank(),
                )
            };
            let proxy = proxies.get(&group_key).ok_or_else(|| {
                unsupported("RankingHelper group proxy vanished during same-lock sort")
            })?;
            let group_rank = lock(proxy).authoritative_rank();
            let mut key = format!(
                "crtcl=0x{criticality:04x}:intrsv={}:grnk=0x{group_rank:04x}:gsmry={}:",
                if intrusive && importance > 1 {
                    '0'
                } else {
                    '1'
                },
                if summary { '0' } else { '1' },
            )
            .to_utf16_vec();
            match sort_key {
                None => key.extend("nsk".encode_utf16()),
                Some(units) if units.is_empty() => key.extend("esk".encode_utf16()),
                Some(units) => {
                    key.extend("gsk=".encode_utf16());
                    key.extend(units);
                }
            }
            key.extend(format!(":rnk=0x{rank:04x}").encode_utf16());
            lock(record).set_global_sort_key(Some(key));
        }
        proxies.clear();
        drop(proxies);

        // Java String.compareTo compares UTF-16 code units; Rust Vec<u16>::cmp has the same
        // order. A missing key is the original GlobalSortKeyComparator wtf branch, which the
        // derivation above cannot produce for the reached non-null records.
        records.sort_by(|left, right| {
            let left = lock(left);
            let right = lock(right);
            left.global_sort_key().cmp(&right.global_sort_key())
        });
        Ok(())
    }
}
