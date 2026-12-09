// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS's original posted/enqueued collections under the single mNotificationLock.
//!
//! These are fields of the one NMS authority, not a service, process registry or snapshot cache.
//! `mNotificationList` and `mNotificationsByKey` intentionally both retain the *same* Record
//! references. The inner Rust mutex protects short field accesses only; it is never held over
//! Binder, Handler, listener, ranking or Record callbacks. Callers still hold mNotificationLock.

use crate::notification_manager_service::adjustment_ingress::AdjustmentRecords;
use crate::notification_manager_service::notification_record::NotificationRecord;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub(in crate::notification_manager_service) trait RankingSort: Send + Sync {
    fn request_sort(&self) -> Result<(), CallbackFailure>;
}

#[derive(Default)]
struct Lists {
    notification_list: Vec<Arc<Mutex<NotificationRecord>>>,
    notifications_by_key: Vec<(Vec<u16>, Arc<Mutex<NotificationRecord>>)>,
    enqueued_notifications: Vec<Arc<Mutex<NotificationRecord>>>,
    summary_by_group_key: Vec<(Vec<u16>, Arc<Mutex<NotificationRecord>>)>,
    autobundled_summaries: Vec<(i32, Vec<(String, Vec<u16>)>)>,
}

pub(in crate::notification_manager_service) struct NotificationLists {
    lists: Mutex<Lists>,
    ranking: Arc<dyn RankingSort>,
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl NotificationLists {
    pub(in crate::notification_manager_service) fn add_enqueued_locked(&self, record: Arc<Mutex<NotificationRecord>>) {
        lock(&self.lists).enqueued_notifications.push(record);
    }

    /// PostNotificationRunnable's finally removes only the first matching key, even on error.
    pub(in crate::notification_manager_service) fn remove_first_enqueued_key_locked(&self, key: &[u16]) {
        let mut lists = lock(&self.lists);
        if let Some(index) = lists.enqueued_notifications.iter().position(|record| {
            let source = lock(record).sbn.clone();
            let matches = lock(&source).key() == key;
            matches
        }) { lists.enqueued_notifications.remove(index); }
    }

    /// The original posted ArrayList append/replacement precedes mNotificationsByKey.put and
    /// UsageStats calls. The returned old Record is the actual replaced list entry.
    pub(in crate::notification_manager_service) fn store_posted_list_locked(&self, record: Arc<Mutex<NotificationRecord>>)
        -> Option<Arc<Mutex<NotificationRecord>>> {
        let source = lock(&record).sbn.clone();
        let key = lock(&source).key().to_vec();
        let mut lists = lock(&self.lists);
        if let Some(index) = lists.notification_list.iter().position(|candidate| {
            let source = lock(candidate).sbn.clone();
            let matches = lock(&source).key() == key;
            matches
        }) { Some(std::mem::replace(&mut lists.notification_list[index], record)) }
        else { lists.notification_list.push(record); None }
    }

    pub(in crate::notification_manager_service) fn put_by_key_locked(&self, key: Vec<u16>, record: Arc<Mutex<NotificationRecord>>) {
        let mut lists = lock(&self.lists);
        if let Some((_, old)) = lists.notifications_by_key.iter_mut().find(|(stored, _)| *stored == key) {
            *old = record;
        } else {
            let hash = |key: &[u16]| key.iter().fold(0_i32, |value, unit| value.wrapping_mul(31).wrapping_add(i32::from(*unit)));
            let at = lists.notifications_by_key.iter().position(|(stored, _)| hash(stored) > hash(&key))
                .unwrap_or(lists.notifications_by_key.len());
            lists.notifications_by_key.insert(at, (key, record));
        }
    }

    pub(in crate::notification_manager_service) fn posted_position_locked(&self, record: &Arc<Mutex<NotificationRecord>>) -> i32 {
        lock(&self.lists).notification_list.iter().position(|candidate| Arc::ptr_eq(candidate, record))
            .map_or(-1, |index| index as i32)
    }

    pub(in crate::notification_manager_service) fn group_summary_locked(&self, key: &[u16]) -> Option<Arc<Mutex<NotificationRecord>>> {
        lock(&self.lists).summary_by_group_key.iter().find(|(group, _)| group == key).map(|(_, value)| value.clone())
    }

    pub(in crate::notification_manager_service) fn take_group_summary_locked(&self, key: &[u16]) -> Option<Arc<Mutex<NotificationRecord>>> {
        let mut lists = lock(&self.lists);
        let index = lists.summary_by_group_key.iter().position(|(stored, _)| stored == key)?;
        Some(lists.summary_by_group_key.remove(index).1)
    }
    pub(in crate::notification_manager_service) fn put_group_summary_locked(&self, key: Vec<u16>, record: Arc<Mutex<NotificationRecord>>) {
        let mut lists = lock(&self.lists);
        if let Some((_, value)) = lists.summary_by_group_key.iter_mut().find(|(stored, _)| *stored == key) {
            *value = record;
        } else {
            let hash = |value: &[u16]| value.iter().fold(0_i32,
                |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)));
            let index = lists.summary_by_group_key.iter().position(|(stored, _)| hash(stored) > hash(&key))
                .unwrap_or(lists.summary_by_group_key.len());
            lists.summary_by_group_key.insert(index, (key, record));
        }
    }
    pub(in crate::notification_manager_service) fn has_autogroup_summary_locked(&self, user: i32, package: &str) -> bool {
        lock(&self.lists).autobundled_summaries.iter().find(|(id, _)| *id == user)
            .map_or(false, |(_, packages)| packages.iter().any(|(name, _)| name == package))
    }

    pub(in crate::notification_manager_service) fn put_autogroup_summary_locked(
        &self, user: i32, package: String, key: Vec<u16>) {
        let mut lists = lock(&self.lists);
        if let Some((_, packages)) = lists.autobundled_summaries.iter_mut().find(|(id, _)| *id == user) {
            packages.push((package, key));
        } else {
            lists.autobundled_summaries.push((user, vec![(package, key)]));
        }
    }

    pub(in crate::notification_manager_service) fn posted_autogroup_summary_locked(
        &self, user: i32, package: &str) -> Option<Arc<Mutex<NotificationRecord>>> {
        let lists = lock(&self.lists);
        let (_, packages) = lists.autobundled_summaries.iter().find(|(id, _)| *id == user)?;
        let (_, key) = packages.iter().find(|(name, _)| name == package)?;
        lists.notifications_by_key.iter().find(|(stored, _)| stored == key)
            .map(|(_, record)| record.clone())
    }

    /// Original remove(i) + mNotificationsByKey.remove(key), not removeFrom...: cancel-all
    /// visits posted and enqueued separately and must retain duplicate Record callbacks.
    pub(in crate::notification_manager_service) fn remove_at_locked(&self, posted: bool, index: usize)
        -> Arc<Mutex<NotificationRecord>> {
        let mut lists = lock(&self.lists);
        let record = if posted { lists.notification_list.remove(index) }
            else { lists.enqueued_notifications.remove(index) };
        let key = { let r = lock(&record); let key = lock(&r.sbn).key().to_vec(); key };
        lists.notifications_by_key.retain(|(stored, _)| *stored != key);
        record
    }

    pub(in crate::notification_manager_service) fn remove_cancelled_summaries_locked(&self, group: &[u16], key: &[u16],
        user: i32, package: &str) {
        let mut lists = lock(&self.lists);
        if let Some(index) = lists.summary_by_group_key.iter().position(|(stored, record)| {
            if stored != group { return false; }
            let record = lock(record);
            let matches = lock(&record.sbn).key() == key;
            matches
        }) { lists.summary_by_group_key.remove(index); }
        if let Some((_, summaries)) = lists.autobundled_summaries.iter_mut().find(|(id, _)| *id == user) {
            summaries.retain(|(pkg, stored)| pkg != package || stored != key);
        }
    }

    /// clearAutogroupSummaryLocked removes the package entry before looking up its Record.
    /// No map/Record existence is assumed from the callback's name.
    pub(in crate::notification_manager_service) fn take_autogroup_summary_locked(&self, user: i32, package: &str)
        -> Option<Vec<u16>> {
        let mut lists = lock(&self.lists);
        let (_, summaries) = lists.autobundled_summaries.iter_mut().find(|(id, _)| *id == user)?;
        let index = summaries.iter().position(|(pkg, _)| pkg == package)?;
        Some(summaries.remove(index).1)
    }

    pub(in crate::notification_manager_service) fn new(ranking: Arc<dyn RankingSort>) -> Self {
        Self {
            lists: Mutex::new(Lists::default()),
            ranking,
        }
    }

    /// `PostNotificationRunnable` scans mEnqueuedNotifications from index zero and uses the
    /// first matching key; it does not consult mNotificationsByKey for an unposted record.
    pub(in crate::notification_manager_service) fn first_enqueued_key_locked(
        &self,
        key: &[u16],
    ) -> Option<Arc<Mutex<NotificationRecord>>> {
        lock(&self.lists)
            .enqueued_notifications
            .iter()
            .find(|candidate| {
                let record = lock(candidate);
                let matches = lock(&record.sbn).key() == key;
                matches
            })
            .cloned()
    }

    pub(in crate::notification_manager_service) fn first_posted_key_locked(&self, key: &[u16])
        -> Option<Arc<Mutex<NotificationRecord>>> {
        lock(&self.lists).notification_list.iter().find(|candidate| {
            let record = lock(candidate);
            let matches = lock(&record.sbn).key() == key;
            matches
        }).cloned()
    }

    /// The NMS main list order, not ArrayMap/hash or a recomputed sort order. The caller
    /// remains under mNotificationLock while it applies visibility/ranking decisions.
    pub(in crate::notification_manager_service) fn posted_at_locked(&self, index: usize) -> Option<Arc<Mutex<NotificationRecord>>> {
        lock(&self.lists).notification_list.get(index).cloned()
    }

    pub(in crate::notification_manager_service) fn posted_len_locked(&self) -> usize {
        lock(&self.lists).notification_list.len()
    }

    /// RankingHelper.sort mutates the original mNotificationList order in place while the
    /// caller holds mNotificationLock. Its comparator reads only the supplied Records and its
    /// own state; it never calls back into NotificationLists, so this Rust storage guard cannot
    /// self-reenter. Taking the Vec out would expose a false empty list to synchronous NMS work.
    pub(in crate::notification_manager_service) fn with_posted_records_locked<R>(
        &self,
        sort: impl FnOnce(&mut [Arc<Mutex<NotificationRecord>>]) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let mut lists = lock(&self.lists);
        sort(&mut lists.notification_list)
    }

    /// `findNotificationLocked` scans posted records first, then enqueued records, with
    /// USER_ALL wildcard matching on either the requested or record user. This is also the
    /// original `isNotificationShownInternal` UPDATE_ONLY lookup, not just the key map.
    pub(in crate::notification_manager_service) fn find_notification_locked(
        &self,
        package: &str,
        tag: Option<&[u16]>,
        id: i32,
        user: i32,
    ) -> Option<Arc<Mutex<NotificationRecord>>> {
        const USER_ALL: i32 = -1;
        let lists = lock(&self.lists);
        lists
            .notification_list
            .iter()
            .chain(&lists.enqueued_notifications)
            .find(|candidate| {
                let record = lock(candidate);
                let sbn = lock(&record.sbn);
                (user == USER_ALL || sbn.user_id == USER_ALL || sbn.user_id == user)
                    && sbn.id == id
                    && sbn.tag.as_deref() == tag
                    && sbn.package_name == package
            })
            .cloned()
    }

    /// `removeFromNotificationListsLocked` removes the first posted record with this key and
    /// every queued record with the same key. A queued update may be a *different* Record from
    /// the posted one, so removal is by key and reports whether a posted record was removed.
    pub(in crate::notification_manager_service) fn remove_from_notification_lists_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
    ) -> bool {
        let key = {
            let record = lock(record);
            let key = lock(&record.sbn).key().to_vec();
            key
        };
        let mut lists = lock(&self.lists);
        let posted = lists.notification_list.iter().position(|candidate| {
            let candidate = lock(candidate);
            let matches = lock(&candidate.sbn).key() == key.as_slice();
            matches
        });
        let was_posted = if let Some(index) = posted {
            lists.notification_list.remove(index);
            if let Some(index) = lists
                .notifications_by_key
                .iter()
                .position(|(stored, _)| stored == &key)
            {
                lists.notifications_by_key.remove(index);
            }
            true
        } else {
            false
        };
        lists.enqueued_notifications.retain(|candidate| {
            let candidate = lock(candidate);
            let keep = lock(&candidate.sbn).key() != key.as_slice();
            keep
        });
        was_posted
    }
}

impl AdjustmentRecords for NotificationLists {
    fn enqueued_len_locked(&self) -> usize {
        lock(&self.lists).enqueued_notifications.len()
    }
    fn enqueued_at_locked(&self, index: usize) -> Arc<Mutex<NotificationRecord>> {
        lock(&self.lists).enqueued_notifications[index].clone()
    }
    fn posted_by_key_locked(&self, key: &[u16]) -> Option<Arc<Mutex<NotificationRecord>>> {
        lock(&self.lists)
            .notifications_by_key
            .iter()
            .find(|(stored, _)| stored.as_slice() == key)
            .map(|(_, record)| record.clone())
    }
    fn request_sort(&self) -> Result<(), CallbackFailure> {
        self.ranking.request_sort()
    }
}
