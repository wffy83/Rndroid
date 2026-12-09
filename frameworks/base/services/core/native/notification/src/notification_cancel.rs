// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NMS cancellation routines under its one reentrant mNotificationLock. This module
//! is a child of service, not a separate owner or record store. Framework/LocalService ingress
//! posts the same WorkerHandler Runnable; no new thread or synchronous ingress mutation.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use super::*;
use crate::notification_manager_service::adjustment_ingress::AdjustmentRecords;
use crate::notification_manager_service::group_helper::{GroupHelperError, GroupNotification};
use crate::notification_manager_service::notification_record::RecordFilteringView;

fn missing(name: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, name))
}

fn original_null(name: &'static str) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER,
        Some(name),
    ))
}

impl NotificationManagerServiceProduction {

    fn list_record_locked(&self, posted: bool, index: usize) -> Arc<Mutex<NotificationRecord>> {
        if posted {
            self.notification_lists
                .posted_at_locked(index)
                .expect("mNotificationList index under mNotificationLock")
        } else {
            self.notification_lists.enqueued_at_locked(index)
        }
    }

    fn list_len_locked(&self, posted: bool) -> usize {
        if posted {
            self.notification_lists.posted_len_locked()
        } else {
            self.notification_lists.enqueued_len_locked()
        }
    }

    #[allow(clippy::too_many_arguments)] // Original cancelAllNotifications filter and effects.
    pub(super) fn cancel_package_by_list_locked(
        &self,
        posted: bool,
        package: &str,
        channel: Option<&[u16]>,
        user: i32,
        reason: i32,
        send_delete: bool,
        elapsed: i64,
    ) -> Result<(), CallbackFailure> {
        // Original null HashSet is allocated only for a matching group child. Its presence,
        // not whether children survive the first pass, controls updateLightsLocked.
        let mut children: Option<std::collections::HashSet<Vec<u16>>> = None;
        for index in (0..self.list_len_locked(posted)).rev() {
            let record = self.list_record_locked(posted, index);
            let deferred_key = {
                let r = lock(&record);
                let sbn = lock(&r.sbn);
                if user != -1 && sbn.user_id != -1 && user != sbn.user_id {
                    continue;
                }
                // Current channel deletion passes required/forbidden flags both zero.
                if sbn.package_name != package {
                    continue;
                }
                if channel.is_some() && lock(&r.channel).id.as_deref() != channel {
                    continue;
                }
                let fields = sbn.notification.snapshot();
                if fields.group_key.is_some() && fields.flags & 0x200 == 0 {
                    Some(sbn.key().to_vec())
                } else {
                    None
                }
            };
            if let Some(key) = deferred_key {
                children.get_or_insert_with(Default::default).insert(key);
                continue;
            }
            self.notification_lists.remove_at_locked(posted, index);
            lock(&record).notification_stats.set_dismissal_sentiment(0);
            self.cancel_record_locked(record, send_delete, reason, -1, -1, posted, None, elapsed)?;
        }
        if let Some(children) = children {
            for index in (0..self.list_len_locked(posted)).rev() {
                let record = self.list_record_locked(posted, index);
                let key = {
                    let r = lock(&record);
                    let key = lock(&r.sbn).key().to_vec();
                    key
                };
                if !children.contains(&key) {
                    continue;
                }
                self.notification_lists.remove_at_locked(posted, index);
                lock(&record).notification_stats.set_dismissal_sentiment(0);
                self.cancel_record_locked(record, send_delete, reason, -1, -1, posted, None, elapsed)?;
            }
            self.update_lights_locked()?;
        }
        Ok(())
    }

    pub(super) fn cancel_found_record_locked(
        &self,
        record: Arc<Mutex<NotificationRecord>>,
        request: &CancelNotification,
    ) -> Result<(), CallbackFailure> {
        // Click/bubble/listener-dismiss bookkeeping belongs to its actual future trigger.
        if request.reason == 1 || request.reason == 10 {
            return Err(missing(
                "CancelNotificationRunnable click/listener bubble bookkeeping",
            ));
        }
        let flags = {
            let r = lock(&record);
            let flags = lock(&r.sbn).notification.flags();
            flags
        };
        if flags & request.must_have_flags != request.must_have_flags
            || flags & request.must_not_have_flags != 0
        {
            return Ok(());
        }
        let was_posted = self
            .notification_lists
            .remove_from_notification_lists_locked(&record);
        self.cancel_record_locked(
            record.clone(),
            request.send_delete,
            request.reason,
            request.rank,
            request.count,
            was_posted,
            None,
            request.elapsed_time_ms,
        )?;
        self.cancel_group_children_locked(
            &record,
            request.calling_uid,
            request.calling_pid,
            request.send_delete,
            request.reason,
            request.must_not_have_flags,
            request.elapsed_time_ms,
        )?;
        self.update_lights_locked()?;
        // Test the retained original field at the same point as CancelNotificationRunnable;
        // a later assigned helper must not be silently treated as the constructor's null.
        if let Some(helper) = lock(&self.shortcut_helper).clone() {
            helper.maybe_listen_for_changes(&record, true)?;
        }
        Ok(())
    }

    // Original cancelNotificationLocked arguments remain independently sampled by callers.
    #[allow(clippy::too_many_arguments)]
    fn cancel_record_locked(
        &self,
        record: Arc<Mutex<NotificationRecord>>,
        send_delete: bool,
        reason: i32,
        rank: i32,
        count: i32,
        was_posted: bool,
        listener: Option<&str>,
        elapsed: i64,
    ) -> Result<(), CallbackFailure> {
        let key = {
            let r = lock(&record);
            let key = lock(&r.sbn).key().to_vec();
            key
        };
        let mut intent = Intent::with_action("NotificationManagerService.TIMEOUT");
        intent.set_data_uri(Some(format!(
            "timeout:/{}",
            native_framework::native_uri_encode::encode_utf16(&key, false)
        )));
        intent.add_flags(0x10000000);
        // Deliberately no setPackage/EXTRA_KEY: the original cancel query differs from the
        // schedule producer. NO_CREATE runs the real AMS lookup even when timeoutAfter is zero.
        let context = self.context.for_application_attach();
        if let Some(pi) =
            native_framework::native_pending_intent_client::get_broadcast_notification_timeout_no_create(
                &context, 1, intent,
            )?
        {
            self.alarm_manager
                .get()
                .and_then(Option::as_ref)
                .ok_or_else(|| original_null("AlarmManager is null"))?
                .cancel_pending_intent(&pi)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        let zen = self
            .zen_mode
            .get()
            .ok_or_else(|| Self::uninitialized_policy_owner("NMS ZenModeHelper"))?;
        let is_call = zen.is_call(&RecordFilteringView(&record))?;
        if is_call {
            return Err(missing(
                "ZenModeFiltering.REPEAT_CALLERS recordCall people/phone-number producer",
            ));
        }
        lock(&record).mark_cancel_dismissal_surface();
        if send_delete {
            return Err(missing("cancelNotificationLocked deleteIntent clearPendingIntentAllowBgActivityStarts/send"));
        }
        if was_posted {
            let icon_present = {
                let r = lock(&record);
                let present = lock(&r.sbn).notification.snapshot().small_icon.is_some();
                present
            };
            if icon_present {
                if reason != 18 {
                    lock(&record).is_canceled = true;
                }
                self.listeners
                    .get()
                    .ok_or_else(|| Self::uninitialized_policy_owner("NMS Listeners"))?
                    .notify_removed_locked(&record, reason, Some(record.clone()))?;
                let group = self
                    .group_helper
                    .get()
                    .ok_or_else(|| Self::uninitialized_policy_owner("NMS GroupHelper"))?
                    .clone();
                let removed = record.clone();
                self.listener_post_call(Box::new(move || {
                    let view = {
                        let r = lock(&removed);
                        let view = GroupNotification::from_sbn(&lock(&r.sbn));
                        view
                    };
                    group
                        .on_notification_removed(&view)
                        .map_err(|error| match error {
                            GroupHelperError::Callback(error) => error,
                            GroupHelperError::Log(error) => CallbackFailure::new(error),
                        })
                }))?;
            }
            if lock(&self.sound_notification_key).as_deref() == Some(key.as_slice()) {
                *lock(&self.sound_notification_key) = None;
                let _identity = BinderCallingIdentity::clear();
                return Err(missing(
                    "NMS clearSoundLocked retained AudioManager.getRingtonePlayer/stopAsync",
                ));
            }
            if lock(&self.vibrate_notification_key).as_deref() == Some(key.as_slice()) {
                *lock(&self.vibrate_notification_key) = None;
                let _identity = BinderCallingIdentity::clear();
                return Err(missing("NMS VibratorHelper.cancelVibration"));
            }
            lock(&self.lights).retain(|stored| *stored != key);
        }
        match reason {
            8 | 9 => {
                self.usage_stats
                    .get()
                    .ok_or_else(|| Self::uninitialized_policy_owner("NMS NotificationUsageStats"))?
                    .register_removed_by_app(&mut lock(&record));
                let (package, user) = {
                    let r = lock(&record);
                    let sbn = lock(&r.sbn);
                    (sbn.op_package_name.clone(), sbn.user_id)
                };
                // Captured init LocalService, not a second lookup or fabricated response map.
                let captured = self
                    .usage_stats_manager_internal
                    .get()
                    .and_then(Option::as_ref)
                    .ok_or_else(|| original_null("UsageStatsManagerInternal is null"))?;
                crate::native_usage_stats_service::UsageStatsLocalServiceLease::from_internal(captured)?
                    .report_notification_removed(&package, user, elapsed)?;
            }
            2 | 3 | 10 | 11 => return Err(missing("NMS registerDismissedByUser cancellation")),
            _ => {}
        }
        let (group, user, package) = {
            let r = lock(&record);
            let sbn = lock(&r.sbn);
            (
                sbn.group_key().to_vec(),
                sbn.user_id,
                sbn.package_name.clone(),
            )
        };
        self.notification_lists
            .remove_cancelled_summaries_locked(&group, &key, user, &package);
        if reason != 20 {
            let sbn = { lock(&record).sbn.clone() };
            self.archive
                .get()
                .ok_or_else(|| Self::uninitialized_policy_owner("NMS Archive"))?
                .record(&lock(&sbn), reason)
                .map_err(CallbackFailure::new)?;
        }
        let now = native_system_time::current_time_millis();
        let mut lm = NotificationRecord::item_log_maker(&record)?;
        lm.set_type(5).set_subtype(reason);
        if rank != -1 && count != -1 {
            use native_framework::native_metrics_logger_client::LogValue;
            lm.add_tagged_data(798, Some(LogValue::Int32(rank)))
                .add_tagged_data(1395, Some(LogValue::Int32(count)));
        }
        native_framework::native_metrics_logger_client::MetricsLogger::action(&mut lm).map_err(|error| unsafe {
            CallbackFailure::from_uncaught(native_framework::native_metrics_logger_client::into_uncaught(error))
        })?;
        let (lifespan, freshness, exposure, uid, package, instance, surface) = {
            let r = lock(&record);
            let sbn = lock(&r.sbn);
            (
                r.lifespan_ms(now),
                r.freshness_ms(now),
                r.exposure_ms(now),
                sbn.uid,
                sbn.package_name.clone(),
                sbn.instance_id(),
                r.notification_stats.dismissal_surface(),
            )
        };
        crate::native_server_notification_event_log::write_notification_canceled(
            &key, reason, lifespan, freshness, exposure, rank, count, listener,
        );
        if was_posted {
            self.notification_record_logger
                .log_notification_cancelled(uid, &package, instance, reason, surface)?;
        }
        Ok(())
    }

    // Keep the original caller, parent and cancellation inputs; do not reconstruct identity.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn cancel_group_children_locked(
        &self,
        parent: &Arc<Mutex<NotificationRecord>>,
        uid: i32,
        pid: i32,
        send_delete: bool,
        reason: i32,
        forbidden: i32,
        elapsed: i64,
    ) -> Result<(), CallbackFailure> {
        let (group, package, user, summary) = {
            let r = lock(parent);
            let sbn = lock(&r.sbn);
            let n = sbn.notification.snapshot();
            (
                sbn.group_key().to_vec(),
                sbn.package_name.clone(),
                sbn.user_id,
                n.group_key.is_some() && n.flags & 0x200 != 0,
            )
        };
        if !summary {
            return Ok(());
        }
        for posted in [true, false] {
            for index in (0..self.list_len_locked(posted)).rev() {
                let record = self.list_record_locked(posted, index);
                let (id, tag) = {
                    let r = lock(&record);
                    let sbn = lock(&r.sbn);
                    let n = sbn.notification.snapshot();
                    let is_group = sbn.override_group_key.is_some() || n.group_key.is_some();
                    let is_summary = n.group_key.is_some() && n.flags & 0x200 != 0;
                    if !is_group || is_summary || sbn.group_key() != group.as_slice() {
                        continue;
                    }
                    if reason == 8 && n.flags & (0x40 | 0x8000) != 0 {
                        continue;
                    }
                    if matches!(reason, 1 | 2 | 3) && n.flags & 0x1000 != 0 {
                        continue;
                    }
                    if n.flags & forbidden != 0 {
                        continue;
                    }
                    if reason == 2 && lock(&r.channel).important_conversation {
                        continue;
                    }
                    (sbn.id, sbn.tag.clone())
                };
                crate::native_server_notification_event_log::write_notification_cancel(
                    uid,
                    pid,
                    Some(&package),
                    id,
                    tag.as_deref(),
                    user,
                    0,
                    0,
                    12,
                    None,
                );
                self.notification_lists.remove_at_locked(posted, index);
                self.cancel_record_locked(record, send_delete, 12, -1, -1, posted, None, elapsed)?;
            }
        }
        Ok(())
    }

    pub(super) fn clear_autogroup_summary_locked(
        &self,
        user: i32,
        package: &str,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.notification_lock.lock();
        let Some(key) = self.notification_lists.take_autogroup_summary_locked(user, package) else { return Ok(()); };
        let record = self
            .notification_lists
            .first_posted_key_locked(&key)
            .or_else(|| self.notification_lists.first_enqueued_key_locked(&key));
        if let Some(record) = record {
            let (tag, id) = {
                let r = lock(&record);
                let sbn = lock(&r.sbn);
                (sbn.tag.clone(), sbn.id)
            };
            self.worker
                .get()
                .ok_or_else(|| Self::uninitialized_policy_owner("NMS WorkerHandler"))?
                .schedule_cancel(CancelNotification {
                    calling_uid: native_framework::native_process_uid::my_uid(),
                    calling_pid: std::process::id() as i32,
                    package: package.to_owned(),
                    tag,
                    id,
                    must_have_flags: 0,
                    must_not_have_flags: 0,
                    send_delete: false,
                    user_id: user,
                    reason: 16,
                    rank: -1,
                    count: -1,
                    elapsed_time_ms: elapsed_realtime_millis() as i64,
                    callback_identity: CallbackToken::new(),
                })?;
        }
        Ok(())
    }
}
