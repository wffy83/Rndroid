// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS Binder `applyEnqueuedAdjustmentFromAssistant` on the original notification lists.
//!
//! The caller is the published NMS Stub, not NotificationManagerInternal. The supplied list
//! accessors operate on the *one* NMS mEnqueuedNotifications/mNotificationsByKey while the same
//! mNotificationLock is held; this module creates neither a registry nor a second record table.

use crate::notification_manager_service::notification_assistants::NotificationAssistants;
use crate::notification_manager_service::notification_record::{AssistantAdjustment, NotificationRecord};
use binder::SpIBinder;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex};

/// Exact access to NMS's retained lists. Indexing preserves ArrayList order and the original
/// fixed `N = mEnqueuedNotifications.size()` loop instead of scanning a copied map or store.
pub(in crate::notification_manager_service) trait AdjustmentRecords {
    fn enqueued_len_locked(&self) -> usize;
    fn enqueued_at_locked(&self, index: usize) -> Arc<Mutex<NotificationRecord>>;
    fn posted_by_key_locked(&self, key: &[u16]) -> Option<Arc<Mutex<NotificationRecord>>>;
    /// The original RankingHandler.requestSort, called *after* releasing mNotificationLock.
    fn request_sort(&self) -> Result<(), CallbackFailure>;
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `NotificationManagerService.applyEnqueuedAdjustmentFromAssistant` for the actual Assistant
/// Binder transaction. The same Adjustment Arc is offered to each matching enqueued Record.
/// `isSameUser` is evaluated only after key/user equality, as in the Java short-circuit chain.
pub(in crate::notification_manager_service) fn apply_enqueued_adjustment_from_assistant(
    notification_lock: &ReentrantMutex<()>,
    assistants: &NotificationAssistants,
    records: &dyn AdjustmentRecords,
    token: &SpIBinder,
    adjustment: Arc<AssistantAdjustment>,
) -> Result<(), CallbackFailure> {
    let _identity = BinderCallingIdentity::clear();
    let monitor = notification_lock.lock();
    assistants.check_service_token_locked(token)?;
    let mut found_enqueued = false;
    let count = records.enqueued_len_locked();
    for index in 0..count {
        let record = records.enqueued_at_locked(index);
        let key_and_user_match = {
            let record = lock(&record);
            let sbn = lock(&record.sbn);
            adjustment.key.as_slice() == sbn.key() && adjustment.user_id == sbn.user_id
        };
        if key_and_user_match && assistants.is_same_user(token, adjustment.user_id) {
            lock(&record).apply_empty_assistant_adjustment(adjustment.clone())?;
            found_enqueued = true;
        }
    }
    if found_enqueued {
        return Ok(());
    }

    // Original fallback calls applyAdjustmentFromAssistant while the outer monitor is still
    // held. Its inner mNotificationLock is reentrant, then it schedules Ranking sort outside
    // that inner block but before the outer block is released. Empty signals still schedule.
    assistants.check_service_token_locked(token)?;
    let mut needs_sort = false;
    if let Some(record) = records.posted_by_key_locked(&adjustment.key) {
        let user = {
            let record_guard = lock(&record);
            let user = lock(&record_guard.sbn).user_id;
            user
        };
        if assistants.is_same_user(token, user) {
            lock(&record).queue_empty_assistant_adjustment(adjustment)?;
            needs_sort = true;
        }
    }
    // The inner applyAdjustmentsFromAssistant synchronized block has ended, but the caller's
    // outer applyEnqueuedAdjustmentFromAssistant monitor is still held during requestSort.
    if needs_sort {
        records.request_sort()?;
    }
    drop(monitor);
    Ok(())
}
