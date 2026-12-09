// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NMS enqueue and post lifecycle for the admitted PRE_BOOT notification.
//! The three public ingresses share the same Record, Worker, posted/enqueued collections and
//! explicit tracker finally. No Binder publication/readiness gate precedes actual processing.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::notification_manager_service::notification_enqueue as ingress;
use crate::notification_manager_service::notification_post_tracker::PostNotificationTracker;
use crate::notification_manager_service::notification_record::resource_failure;
use native_framework::native_notification::{NotificationFields, NotificationLease};
use native_framework::native_status_bar_notification::{NotificationGrouping, StatusBarNotification};
use native_framework::native_activity_manager_internal_client::ServiceNotificationPolicy;

fn status(error: binder::Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(error)
}
fn missing(what: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, what))
}
fn null(what: &'static str) -> CallbackFailure {
    status(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(what)))
}
fn call_style(fields: &NotificationFields) -> Result<bool, CallbackFailure> {
    if !fields.style_complete { return Err(missing("Notification.isStyle producer is unpaired")); }
    Ok(fields.extra_template.as_deref().map_or(false, |value|
        value.iter().copied().eq("android.app.Notification$CallStyle".encode_utf16())))
}
fn media(fields: &NotificationFields) -> bool { fields.media_style || fields.has_media_session }

fn group_failure(error: crate::notification_manager_service::group_helper::GroupHelperError) -> CallbackFailure {
    match error {
        crate::notification_manager_service::group_helper::GroupHelperError::Callback(error) => error,
        crate::notification_manager_service::group_helper::GroupHelperError::Log(error) => CallbackFailure::new(error),
    }
}

/// Class inspection borrows the actual original leaf while holding its one returned lease;
/// neither binder exception codes nor Display text are used to invent class membership.
fn original_is_class(error: &CallbackFailure, class: &str) -> bool {
    let Some(original) = error.uncaught() else { return false; };
    struct Lease(*mut std::ffi::c_void, unsafe extern "C" fn(*mut std::ffi::c_void));
    impl Drop for Lease { fn drop(&mut self) { unsafe { (self.1)(self.0) }; } }
    let _lease = Lease(original.error.payload, original.error.destroy.expect("original class lease"));
    unsafe { original.readout.root().and_then(|view| view.description.as_ref())
        .and_then(|description| description.class_name()) == Some(class) }
}

impl NotificationManagerServiceProduction {
    pub(super) fn set_auto_group(&self, key: &[u16], grouped: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.notification_lock.lock();
        let Some(record) = self.notification_lists.posted_by_key_locked(key) else {
            if !grouped {
                let mut message = "Failed to remove autogroup ".to_utf16_vec();
                message.extend_from_slice(key);
                native_framework::native_log_println::println_buffer(
                    native_framework::native_log_output::SYSTEM, 5, &"NotificationService".to_utf16_vec(), &message);
            }
            return Ok(());
        };
        let mut record = lock(&record);
        if lock(&record.sbn).override_group_key.is_some() == grouped {
            return Ok(());
        }
        record.queue_auto_group_adjustment(grouped.then(|| "ranker_group".to_utf16_vec()));
        drop(record);
        crate::native_server_notification_event_log::write_notification_group_change(key, grouped);
        self.ranking_handler.request_sort()
    }

    pub(super) fn add_auto_group_summary(&self, user: i32, package: &str,
        triggering_key: &[u16], flags: i32) -> Result<(), CallbackFailure> {
        let Some(record) = self.create_auto_group_summary(user, package, triggering_key, flags)? else {
            return Ok(());
        };
        let foreground = self.activity_manager.get().ok_or_else(|| null("ActivityManager"))?
            .get_package_importance(package).map_err(status)? == 100;
        self.enqueue_auto_group_summary(user, record, foreground)
    }

    fn create_auto_group_summary(&self, user: i32, package: &str, triggering_key: &[u16], flags: i32)
        -> Result<Option<Arc<Mutex<NotificationRecord>>>, CallbackFailure> {
        let importance_fixed = self.permission_helper.get().ok_or_else(|| null("PermissionHelper"))?
            .is_permission_fixed(package, user).map_err(status)?;
        let _monitor = self.notification_lock.lock();
        let Some(triggering) = self.notification_lists.posted_by_key_locked(triggering_key) else {
            return Ok(None);
        };
        let (source, channel, importance_locked) = {
            let triggering = lock(&triggering);
            (triggering.sbn.clone(), triggering.channel.clone(), triggering.is_app_importance_locked())
        };
        let (child, op_package, user, uid, pid) = {
            let source = lock(&source);
            (source.notification.snapshot(), source.op_package_name.clone(), source.user_id,
                source.uid, source.initial_pid)
        };
        if self.notification_lists.has_autogroup_summary_locked(user, package) {
            return Ok(None);
        }
        let channel_id = lock(&channel).id.clone().ok_or_else(|| null("NotificationChannel ID"))?;
        let channel_name = String::from_utf16(&channel_id).map_err(CallbackFailure::new)?;
        let group = "ranker_group".to_utf16_vec();
        let summary = crate::native_activity_manager_runtime::pre_boot_notification::notification_builder(
            &self.context, &channel_name)?.color(child.color).build();
        summary.with_fields_mut(|fields| {
            fields.legacy_icon = child.small_icon.as_ref().map_or(0, |icon| icon.resource_id);
            fields.small_icon = child.small_icon;
            fields.group_key = Some(group.clone());
            fields.group_alert_behavior = 2; // GROUP_ALERT_CHILDREN
            fields.flags |= flags | 0x200; // FLAG_GROUP_SUMMARY
            fields.builder_application_info_present = true;
            fields.builder_application_info = child.builder_application_info;
        });
        #[cfg(native_services_image)]
        if let Some(intent) = self.launch_activities.launch_intent_for_package(
            package, self.context.registration_user_id())? {
            let creator_uid = summary.with_fields(|fields| {
                fields.builder_application_info.as_ref().map(|info| info.uid)
            }).ok_or_else(|| null("Auto-group summary ApplicationInfo"))?;
            let activity_manager = self.activity_manager_internal.get().and_then(Option::as_ref)
                .ok_or_else(|| null("ActivityManagerInternal"))?;
            let content_intent = activity_manager.immutable_pending_activity_as_app(
                package, u32::try_from(creator_uid).map_err(CallbackFailure::new)?,
                self.context.attribution_tag(), intent).map_err(status)?;
            summary.with_fields_mut(|fields| fields.content_intent = content_intent);
        }
        let mut sbn = StatusBarNotification::new(package.to_owned(), op_package, i32::MAX,
            Some(group.clone()), uid, pid, summary.lease(), user,
            NotificationGrouping { group: Some(group.clone()), sort_key: None,
                channel_id: Some(channel_id.to_vec()) },
            wall_time_millis());
        sbn.set_override_group_key(Some(group));
        let key = sbn.key().to_vec();
        let mut record = NotificationRecord::new(&self.context, sbn, channel)?;
        record.set_importance_fixed(importance_fixed);
        record.set_app_importance_locked(importance_locked);
        let record = Arc::new(Mutex::new(record));
        self.notification_lists.put_autogroup_summary_locked(user, package.to_owned(), key);
        let eligible = self.check_disqualifying_progress(
            &record, &summary.with_fields(Clone::clone), uid, user, package)?;
        Ok(eligible.then_some(record))
    }

    pub(super) fn update_auto_group_summary(&self, user: i32, package: &str, flags: i32)
        -> Result<(), CallbackFailure> {
        let foreground = self.activity_manager.get().ok_or_else(|| null("ActivityManager"))?
            .get_package_importance(package).map_err(status)? == 100;
        let _monitor = self.notification_lock.lock();
        let Some(record) = self.notification_lists.posted_autogroup_summary_locked(user, package) else {
            return Ok(());
        };
        let source = lock(&record).sbn.clone();
        let notification = lock(&source).notification.clone();
        if notification.flags() == flags {
            return Ok(());
        }
        notification.set_flags(flags);
        self.enqueue_auto_group_summary(user, record, foreground)
    }

    fn enqueue_auto_group_summary(&self, user: i32, record: Arc<Mutex<NotificationRecord>>,
        foreground: bool) -> Result<(), CallbackFailure> {
        let tracker = self.post_tracker_factory.get()
            .ok_or_else(|| null("PostNotificationTrackerFactory"))?.new_tracker(None);
        self.worker.get().ok_or_else(|| null("WorkerHandler"))?.schedule_enqueue(EnqueueNotification {
            user_id: user, record, _retained_is_app_foreground: foreground, tracker,
        })
    }

    pub(super) fn post_record_on_worker(&self, request: PostNotification)
        -> Result<bool, CallbackFailure> {
        // These two queries precede mNotificationLock even when the enqueued key is absent.
        let banned = !self.permission_helper.get().ok_or_else(|| null("PermissionHelper"))?
            .has_permission(request.uid).map_err(status)?;
        let in_call = self.is_call_notification(&request.package, request.uid)?;
        let _monitor = self.notification_lock.lock();
        let result = self.post_progress_locked(&request, banned, in_call);
        // The Java finally removes only the first matching enqueued Record on all outcomes.
        self.notification_lists.remove_first_enqueued_key_locked(&request.key);
        result
    }

    fn post_progress_locked(&self, request: &PostNotification, banned: bool, in_call: bool)
        -> Result<bool, CallbackFailure> {
        let Some(record) = self.notification_lists.first_enqueued_key_locked(&request.key) else {
            let mut message: Vec<u16> = "Cannot find enqueued record for key: ".to_utf16_vec();
            message.extend(&request.key);
            native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM, 4,
                &"NotificationService".to_utf16_vec(), &message);
            return Ok(false);
        };
        let source = lock(&record).sbn.clone();
        let notification = lock(&source).notification.clone();
        let fields = notification.snapshot();
        let call = in_call && call_style(&fields)?;
        if !(media(&fields) || call) && (banned || self.is_record_blocked(&record)?) {
            self.usage_stats.get().ok_or_else(|| null("NotificationUsageStats"))?
                .register_blocked(&request.package);
            if *NMS_DEBUG { native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "NotificationService",
                &format!("Suppressing notification from package {}", request.package)); }
            return Ok(false);
        }
        let (package, uid, user, operation) = {
            let source = lock(&source);
            (source.package_name.clone(), source.uid, source.user_id, source.op_package_name.clone())
        };
        let suspended = self.is_package_paused_or_suspended(&package, uid)?;
        lock(&record).hidden = suspended;
        let usage = self.usage_stats.get().ok_or_else(|| null("NotificationUsageStats"))?;
        if suspended { usage.register_suspended_by_admin(&package); }
        let mut old = self.notification_lists.posted_by_key_locked(&request.key);
        let previous_instance = old.as_ref().and_then(|old| {
            let source = lock(old).sbn.clone();
            let instance = lock(&source).instance_id(); instance
        });
        let instance = match previous_instance {
            Some(instance) => instance,
            None => self._retained_notification_instance_ids.new_instance_id().map_err(CallbackFailure::new)?,
        };
        lock(&source).set_instance_id(Some(instance));
        let replaced = self.notification_lists.store_posted_list_locked(record.clone());
        let captured = self.usage_stats_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| null("UsageStatsManagerInternal"))?;
        let app_usage = crate::native_usage_stats_service::UsageStatsLocalServiceLease::from_internal(captured)?;
        match replaced {
            None => {
                usage.register_posted_by_app(&mut lock(&record))?;
                app_usage.report_notification_posted(&operation, user, request.tracker.start_time_ms())?;
                let interruptive = self.is_visually_interruptive(None, &record)?;
                NotificationRecord::set_interruptive(&record, interruptive)?;
                lock(&record).text_changed = interruptive;
            }
            Some(replaced) => {
                old = Some(replaced);
                let previous = old.as_ref().expect("replaced NotificationList Record");
                if Arc::ptr_eq(previous, &record) {
                    usage.register_updated_by_app(&mut lock(&record), None)?;
                } else {
                    usage.register_updated_by_app(&mut lock(&record), Some(&lock(previous).usage_stats))?;
                }
                app_usage.report_notification_updated(&operation, user, request.tracker.start_time_ms())?;
                let previous_notification = { let source = lock(previous).sbn.clone();
                    let notification = lock(&source).notification.clone(); notification };
                notification.or_flags(previous_notification.flags() & 0x40);
                lock(&record).is_update = true;
                let interruptive = self.is_visually_interruptive(old.as_ref(), &record)?;
                lock(&record).text_changed = interruptive;
            }
        }
        self.notification_lists.put_by_key_locked(request.key.clone(), record.clone());
        if notification.flags() & 0x40 != 0 { notification.or_flags(0x20); }
        let ranking = self.ranking_helper.get().ok_or_else(|| null("RankingHelper"))?;
        ranking.extract_signals(&record)?;
        self.notification_lists.with_posted_records_locked(|records| ranking.sort(records))?;
        let position = self.notification_lists.posted_position_locked(&record);
        let alerting = if !lock(&record).hidden { self.buzz_beep_blink_progress(&record)? } else { 0 };
        let posted = if notification.small_icon().is_some() {
            let group_key = lock(&source).group_key().to_vec();
            let group_instance = self.notification_lists.group_summary_locked(&group_key).and_then(|group| {
                let source = lock(&group).sbn.clone(); let instance = lock(&source).instance_id(); instance
            });
            let report = self.notification_record_logger.prepare_to_log_notification_posted(
                Some(&record), old.as_ref(), position, alerting, group_instance)?;
            let calls = self.listeners.get().ok_or_else(|| null("NotificationListeners"))?
                .prepare_notify_posted_locked(&record, old.as_ref(), true)?;
            let owner = self.self_weak.get().and_then(Weak::upgrade)
                .ok_or_else(|| missing("NMS owner released before listener Runnable construction"))?;
            let tracker = request.tracker.clone();
            self.listener_post_call(Box::new(move || {
                for call in calls { call()?; }
                let duration = tracker.finish()?;
                if let Some(mut report) = report {
                    report.post_duration_millis = duration;
                    owner.notification_record_logger.log_notification_posted(report);
                }
                Ok(())
            }))?;
            let changed = match old.as_ref() {
                None => true,
                Some(old) => {
                    let previous = lock(old).sbn.clone();
                    let old_notification = lock(&previous).notification.clone();
                    StatusBarNotification::group(&previous) != StatusBarNotification::group(&source)
                        || old_notification.flags() != notification.flags()
                }
            };
            if changed && lock(&record).criticality() >= 2 {
                let owner = self.self_weak.get().and_then(Weak::upgrade)
                    .ok_or_else(|| missing("NMS owner released before group Runnable construction"))?;
                self.listener_post_call(Box::new(move || {
                    let _monitor = owner.notification_lock.lock();
                    let view = crate::notification_manager_service::group_helper::GroupNotification::from_sbn(&lock(&source));
                    let (user, package) = { let source = lock(&source); (source.user_id, source.package_name.clone()) };
                    let summary = owner.notification_lists.has_autogroup_summary_locked(user, &package);
                    owner.group_helper.get().ok_or_else(|| null("GroupHelper"))?
                        .on_notification_posted(&view, summary).map_err(group_failure)
                }))?;
            }
            true
        } else {
            let mut message: Vec<u16> = "Not posting notification without small icon: ".to_utf16_vec();
            message.extend(notification.description().map_err(CallbackFailure::new)?);
            native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM, 6,
                &"NotificationService".to_utf16_vec(), &message);
            if old.as_ref().map_or(false, |old| !lock(old).is_canceled) {
                self.listeners.get().ok_or_else(|| null("NotificationListeners"))?
                    .notify_removed_locked(&record, 4, Some(record.clone()))?;
                let group = self.group_helper.get().ok_or_else(|| null("GroupHelper"))?.clone();
                self.listener_post_call(Box::new(move || {
                    let view = crate::notification_manager_service::group_helper::GroupNotification::from_sbn(&lock(&source));
                    group.on_notification_removed(&view).map_err(group_failure)
                }))?;
            }
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "NotificationService",
                &format!("WARNING: In a future release this will crash the app: {package}"));
            false
        };
        if let Some(helper) = lock(&self.shortcut_helper).clone() {
            helper.maybe_listen_for_changes(&record, false)?;
        }
        self.maybe_record_interruption_locked(&record)?;
        if crate::native_zen_mode_filtering::FilteringRecord::is_conversation(&*lock(&record))? {
            return Err(missing("NMS actual MessagingStyle sent-message Preferences writer is unpaired"));
        }
        if notification.flags() & 0x40 != 0 {
            return Err(missing("AMI actual foreground-service notification shown update is unpaired"));
        }
        Ok(posted)
    }

    fn recover_builder(&self, base: native_framework::native_application_abi::NotificationBuilderContext,
        notification: &NotificationLease)
        -> Result<native_framework::native_notification_builder_recovery::RecoveredBuilder, CallbackFailure> {
        let fields = notification.snapshot();
        if fields.builder_application_info_present && fields.builder_application_info.is_none() {
            return Err(missing("Notification EXTRA_BUILDER_APPLICATION_INFO payload is unpaired"));
        }
        let selected = match fields.builder_application_info.as_ref() {
            None => base,
            Some(info) => {
                let result = native_framework::native_notification_builder_recovery::with_resource_info_view(info, |view| unsafe {
                    native_framework::native_context_impl::create_notification_builder_context_from_builder(&base, view, 4) });
                match result {
                    Ok(Some(selected)) => selected,
                    Ok(None) => {
                        self.log_missing_builder_application(info);
                        base
                    }
                    Err(error) if original_is_class(&error, "android.content.pm.PackageManager$NameNotFoundException") => {
                        self.log_missing_builder_application(info);
                        base
                    }
                    Err(error) => return Err(error),
                }
            }
        };
        native_framework::native_notification_builder_recovery::RecoveredBuilder::adopt(selected, notification.clone())
    }

    fn log_missing_builder_application(&self, info: &native_framework::native_notification::BuilderApplicationInfo) {
        // ApplicationInfo.toString uses object identity, not a JavaVM rendering dependency.
        // Here the retained Native embedded value is the object whose failed lookup is logged.
        native_framework::native_log_output::error(native_framework::native_log_output::MAIN, "Notification", &format!(
            "ApplicationInfo ApplicationInfo{{{:x} {}}} not found", info as *const _ as usize as u32,
            info.package_name));
    }

    fn is_visually_interruptive(&self, old: Option<&Arc<Mutex<NotificationRecord>>>,
        record: &Arc<Mutex<NotificationRecord>>) -> Result<bool, CallbackFailure> {
        let source = lock(record).sbn.clone();
        let notification = lock(&source).notification.clone();
        if lock(&source).is_group() && notification.is_group_summary() { return Ok(false); }
        let Some(old) = old else { return Ok(true); };
        let previous = lock(old).sbn.clone();
        let old_notification = lock(&previous).notification.clone();
        if !old_notification.snapshot().extras_usage_complete || !notification.snapshot().extras_usage_complete {
            return Err(missing("Notification visually interruptive extras Bundle projection is unpaired"));
        }
        if notification.flags() & 0x40 != 0 { return Ok(false); }
        let string_value = |text: Option<Vec<u16>>| text.unwrap_or_else(|| "null".to_utf16_vec());
        if string_value(old_notification.snapshot().content_title) != string_value(notification.snapshot().content_title) { return Ok(true); }
        if string_value(old_notification.snapshot().content_text) != string_value(notification.snapshot().content_text) { return Ok(true); }
        let complete = |fields: &NotificationFields| fields.progress_present && fields.progress_max_present
            && fields.progress_max != 0 && fields.progress == fields.progress_max;
        // Subsequent getters deliberately re-read live Notifications rather than consuming the
        // title/text snapshots above after an original comparison has already short-circuited.
        if complete(&old_notification.snapshot()) != complete(&notification.snapshot()) { return Ok(true); }
        let icon_different = |first: Option<native_framework::native_notification::ResourceIcon>,
            second: Option<native_framework::native_notification::ResourceIcon>| match (first, second) {
                (None, None) => false,
                (Some(first), Some(second)) => first.package != second.package || first.resource_id != second.resource_id,
                _ => true,
            };
        if icon_different(old_notification.small_icon(), notification.small_icon()) { return Ok(true); }
        if icon_different(old_notification.snapshot().large_icon, notification.snapshot().large_icon) { return Ok(true); }
        if lock(record).can_bubble() { return Ok(false); }
        let old_actions = old_notification.snapshot().action_count;
        let new_actions = notification.snapshot().action_count;
        if old_actions != new_actions { return Ok(true); }
        if old_actions.map_or(false, |count| count != 0) {
            return Err(missing("Notification.areActionsVisiblyDifferent actual Action payload is unpaired"));
        }
        let result = (|| {
            let old_builder = self.recover_builder(native_framework::native_context_impl::base_notification_builder_context(&self.context)?, &old_notification)?;
            let new_builder = self.recover_builder(native_framework::native_context_impl::base_notification_builder_context(&self.context)?, &notification)?;
            if old_builder.styles_differ(&new_builder)? { return Ok(true); }
            old_builder.remote_views_differ(&new_builder)
        })();
        match result {
            Ok(changed) => Ok(changed),
            Err(error) => {
                let Some(original) = error.uncaught() else { return Err(error); };
                let exception = original.readout.operations.runtime_exception
                    || original_is_class(&error, "android.content.pm.PackageManager$NameNotFoundException");
                if !exception || original.readout.operations.java_error || original.thread_death {
                    unsafe { original.error.destroy.expect("builder Exception lease")(original.error.payload) };
                    return Err(error);
                }
                let logged = unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 5,
                    &"NotificationService".to_utf16_vec(),
                    &"error recovering builder".to_utf16_vec(), original.readout) };
                unsafe { original.error.destroy.expect("builder Exception lease")(original.error.payload) };
                logged.map_err(|failure| CallbackFailure::new(native_framework::native_log_wtf::LogPrintFailure::from(failure)))?;
                Ok(false)
            }
        }
    }

    fn maybe_record_interruption_locked(&self, record: &Arc<Mutex<NotificationRecord>>)
        -> Result<(), CallbackFailure> {
        if !lock(record).interruptive || lock(record).recorded_interruption { return Ok(()); }
        let source = lock(record).sbn.clone();
        let package = lock(&source).package_name.clone();
        let channel = lock(record).channel.clone();
        let channel_id = lock(&channel).id.clone();
        let usage_channel = channel_id.as_ref().map(|value| String::from_utf16(value)
            .map_err(|_| missing("UsageStats notification channel UTF-16 String projection is unpaired"))).transpose()?;
        let user = lock(&source).user_id;
        let captured = self.app_usage_stats.get().and_then(Option::as_ref)
            .ok_or_else(|| null("UsageStatsManagerInternal"))?;
        crate::native_usage_stats_service::UsageStatsLocalServiceLease::from_internal(captured)?
            .report_interruptive_notification(&package, usage_channel.as_deref(), if user == -1 { 0 } else { user })?;
        native_framework::native_trace_client::trace_begin(1 << 19, Some("notifHistoryAddItem"));
        let result = (|| {
            let notification = lock(&source).notification.clone();
            if notification.small_icon().is_none() { return Ok(()); }
            let mut historical = native_framework::native_notification_history::HistoricalNotificationBuilder::new();
            historical.set_package(Some(Arc::from(lock(&source).package_name.as_str())));
            historical.set_uid(lock(&source).uid);
            historical.set_user_id(if lock(&source).user_id == -1 { 0 } else { lock(&source).user_id });
            historical.set_channel_id(lock(&channel).id.clone().map(Arc::from));
            let name = lock(&channel).name.clone().ok_or_else(|| crate::notification_manager_service::notification_record::runtime_exception(
                binder::ExceptionCode::NULL_POINTER, "java.lang.NullPointerException", "NotificationChannel.getName()"))?;
            historical.set_channel_name(Some(Arc::from(name)));
            historical.set_posted_time_ms(wall_time_millis());
            let title = match notification.snapshot().content_title {
                Some(title) => title,
                None => match notification.snapshot().content_title_big {
                    Some(title) => title,
                    None => self.context.context_resources().map_err(resource_failure)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .string(ids::NOTIFICATION_HISTORY_TITLE_PLACEHOLDER).map_err(resource_failure)?.to_utf16_vec(),
                },
            };
            historical.set_title(Some(Arc::from(title)));
            let app_context = StatusBarNotification::get_package_context(&source,
                |package, user| {
                    let pm = self.context.package_manager().map_err(status)?
                        .ok_or_else(|| null("PackageManager"))?;
                    let info = pm.full_application_info_as_user(package, 8192, user).map_err(status)?
                        .ok_or_else(|| native_framework::native_context_impl::package_name_not_found(package))?;
                    let info = ingress::builder_info_from_package(&info).map_err(CallbackFailure::new)?;
                    native_framework::native_notification_builder_recovery::with_resource_info_view(&info, |view| unsafe {
                        native_framework::native_context_impl::create_notification_builder_context(&self.context, view, 4) })?
                        .ok_or_else(|| native_framework::native_context_impl::package_name_not_found(package))
                },
                |error| original_is_class(error, "android.content.pm.PackageManager$NameNotFoundException"),
                || native_framework::native_context_impl::base_notification_builder_context(&self.context))?;
            let builder = self.recover_builder(app_context, &notification)?;
            historical.set_text(builder.history_text().map(Arc::from));
            historical.set_icon(notification.small_icon().map(Arc::new));
            self.history_manager.get().ok_or_else(|| null("NotificationHistoryManager"))?
                .add_notification(historical.build())
        })();
        native_framework::native_trace_client::trace_end(1 << 19);
        result?;
        lock(record).recorded_interruption = true;
        Ok(())
    }

    fn is_package_paused_or_suspended(&self, package: &str, uid: i32)
        -> Result<bool, CallbackFailure> {
        let internal = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or_else(|| null("PackageManagerInternal"))?;
        let restrictions = crate::native_package_service::PackageManagerLocalServiceLease::from_internal(&internal)
            .distracting_package_restrictions(package,
                native_framework::native_user_handle::get_user_id(binder::ThreadState::get_calling_uid() as i32))
            .map_err(status)?;
        let suspended = {
            let _identity = BinderCallingIdentity::clear();
            let result = self.package_client.get().and_then(Option::as_ref)
                .ok_or_else(|| null("IPackageManager"))?
                .is_package_suspended_for_user(package, native_framework::native_user_handle::get_user_id(uid));
            match result {
                Ok(value) => value,
                Err(error) if error.exception_code() == binder::ExceptionCode::ILLEGAL_ARGUMENT => false,
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                    return Err(crate::notification_manager_service::notification_record::runtime_exception(binder::ExceptionCode::SECURITY,
                        "java.lang.SecurityException", "Could not talk to package manager service"));
                }
                Err(error) => return Err(status(error)),
            }
        };
        Ok(restrictions & 1 != 0 || suspended)
    }

    fn is_notification_for_current_user(&self, record: &Arc<Mutex<NotificationRecord>>)
        -> Result<bool, CallbackFailure> {
        let current = {
            let _identity = BinderCallingIdentity::clear();
            native_framework::native_activity_manager_framework_client::current_user_id().map_err(status)?
        };
        let source = lock(record).sbn.clone();
        let user = lock(&source).user_id;
        Ok(user == -1 || user == current || self.user_profiles.is_current_profile(user))
    }

    fn buzz_beep_blink_progress(&self, record: &Arc<Mutex<NotificationRecord>>)
        -> Result<i32, CallbackFailure> {
        let automotive = self.is_automotive.load(Ordering::Relaxed);
        if automotive && !self.notification_effects_enabled_for_automotive.load(Ordering::Relaxed) {
            return Ok(0);
        }
        let source = lock(record).sbn.clone();
        let key = lock(&source).key().to_vec();
        let (importance, updated, intercepted, effects, light) = {
            let record = lock(record);
            (record.importance, record.is_update, record.intercepted(),
                record.suppressed_visual_effects(), record.light)
        };
        let above = if automotive { importance > 3 } else { importance >= 3 };
        let was_sound = lock(&self.sound_notification_key).as_deref() == Some(key.as_slice());
        let was_vibrate = lock(&self.vibrate_notification_key).as_deref() == Some(key.as_slice());
        if !updated && importance > 1 && !(intercepted && effects & 32 != 0)
            && self.is_notification_for_current_user(record)? {
            let enabled = self.accessibility_manager.get().and_then(Option::as_ref)
                .ok_or_else(|| null("AccessibilityManager"))?.is_enabled().map_err(status)?;
            if enabled {
                return Err(missing("NMS enabled AccessibilityEvent/Keyguard path is outside admitted Keyguard scope"));
            }
        }
        if above && self.is_notification_for_current_user(record)?
            && self.system_ready.load(Ordering::Relaxed) && lock(&self.audio_manager).is_some() {
            return Err(missing("NMS actual above-threshold AudioManager/ringtone/vibration alert path is unpaired"));
        }
        if was_sound {
            *lock(&self.sound_notification_key) = None;
            let _identity = BinderCallingIdentity::clear();
            return Err(missing("NMS clearSoundLocked retained AudioManager.getRingtonePlayer/stopAsync"));
        }
        if was_vibrate {
            *lock(&self.vibrate_notification_key) = None;
            let _identity = BinderCallingIdentity::clear();
            return Err(missing("NMS VibratorHelper.cancelVibration"));
        }
        let removed = {
            let mut lights = lock(&self.lights);
            if let Some(index) = lights.iter().position(|stored| *stored == key) {
                lights.remove(index); true
            } else { false }
        };
        if self.has_light.load(Ordering::Relaxed) && self.notification_pulse_enabled.load(Ordering::Relaxed)
            && light.is_some() && above && effects & 8 == 0 {
            let notification = lock(&source).notification.clone();
            if !(updated && notification.flags() & 8 != 0) {
                // Group suppression and call-state reads must precede current-user selection.
                let suppressed = lock(&source).is_group()
                    && notification.suppresses_alerting_due_to_grouping();
                if !suppressed && !self.is_in_call_for_alerting()?
                    && self.is_notification_for_current_user(record)? {
                    lock(&self.lights).push(key);
                    self.update_lights_locked()?;
                    return Err(missing("NMS actual LED/attention alert metric producer is unpaired"));
                }
            }
        }
        if removed { self.update_lights_locked()?; }
        lock(record).set_audibly_alerted(false);
        Ok(0)
    }

    fn is_in_call_for_alerting(&self) -> Result<bool, CallbackFailure> {
        if self.in_call_state_off_hook.load(Ordering::Relaxed) { return Ok(true); }
        if lock(&self.audio_manager).is_none() {
            return Err(crate::notification_manager_service::notification_record::runtime_exception(binder::ExceptionCode::NULL_POINTER,
                "java.lang.NullPointerException", "AudioManager.getMode on null mAudioManager"));
        }
        Err(missing("NMS actual AudioManager.getMode call/communication query is unpaired"))
    }

    pub(super) fn enqueue_record_on_worker(&self, request: EnqueueNotification)
        -> Result<bool, CallbackFailure> {
        let _monitor = self.notification_lock.lock();
        let record = request.record;
        let source = lock(&record).sbn.clone();
        let key = lock(&source).key().to_vec();
        let snooze = self.snooze.get().ok_or_else(|| null("SnoozeHelper"))?;
        let until = snooze.time_for_unposted(&key);
        let now = wall_time_millis();
        if until > now { return Err(missing("NMS restored snooze-duration Runnable is unpaired")); }
        if snooze.context_for_unposted(&key).is_some() {
            return Err(missing("NMS restored snooze-context Runnable is unpaired"));
        }
        self.notification_lists.add_enqueued_locked(record.clone());
        let notification = lock(&source).notification.clone();
        if notification.timeout_after() > 0 {
            return Err(missing("NMS actual timeout PendingIntent UPDATE_CURRENT/alarm producer is unpaired"));
        }
        let old = self.notification_lists.posted_by_key_locked(&key);
        if let Some(old) = old.as_ref().filter(|old| !Arc::ptr_eq(old, &record)) {
            lock(&record).copy_ranking_information(&lock(old));
        }
        // Original updateNotificationBubbleFlags returns before any mutation on null metadata.
        if notification.snapshot().bubble_metadata_present {
            return Err(missing("NMS actual BubbleMetadata flags/foreground processing is unpaired"));
        }
        // isAppForeground was computed by the original AM query before posting the Runnable;
        // no second importance query is introduced when metadata is absent.
        self.handle_grouped_progress_locked(&record, old.as_ref())?;
        let fields = notification.snapshot();
        if fields.group_key.is_some() && !notification.is_group_summary() {
            return Err(missing("SnoozeHelper actual grouped child repostGroupSummary is unpaired"));
        }
        let (uid, pid, package, id, tag) = {
            let source = lock(&source); (source.uid, source.initial_pid, source.package_name.clone(),
                source.id, source.tag.clone())
        };
        if package != "com.android.providers.downloads" || native_framework::native_log_output::is_loggable("DownloadManager", 2) {
            let description = notification.description().map_err(CallbackFailure::new)?;
            crate::native_server_notification_event_log::write_notification_enqueue(uid, pid, &package,
                id, tag.as_deref(), request.user_id, &description, if old.is_some() { 1 } else { 0 });
        }
        let assistants = self.assistants.get().ok_or_else(|| null("NotificationAssistants"))?;
        let delay = if assistants.is_enabled() { assistants.notify_enqueued_locked(&record)?; 200 } else { 0 };
        self.worker.get().ok_or_else(|| null("WorkerHandler"))?.schedule_post(PostNotification {
            key, package, uid, tracker: request.tracker }, delay)?;
        Ok(true)
    }

    fn handle_grouped_progress_locked(&self, record: &Arc<Mutex<NotificationRecord>>,
        old: Option<&Arc<Mutex<NotificationRecord>>>) -> Result<(), CallbackFailure> {
        let source = lock(record).sbn.clone();
        let notification = lock(&source).notification.clone();
        if notification.is_group_summary() && !lock(&source).is_app_group() {
            notification.set_flags(notification.flags() & !0x200);
        }
        let group = lock(&source).group_key().to_vec();
        let summary = notification.is_group_summary();
        let mut old_group = None;
        let old_summary = match old {
            None => false,
            Some(old) => {
                let source = lock(old).sbn.clone();
                old_group = Some(lock(&source).group_key().to_vec());
                let notification = lock(&source).notification.clone();
                notification.is_group_summary()
            }
        };
        if old_summary {
            let removed = self.notification_lists.take_group_summary_locked(old_group.as_deref().unwrap());
            if !removed.as_ref().zip(old).map_or(false, |(removed, old)| Arc::ptr_eq(removed, old)) {
                let mut warning: Vec<u16> = "Removed summary didn't match old notification: old=".to_utf16_vec();
                let previous_source = lock(old.unwrap()).sbn.clone();
                warning.extend(lock(&previous_source).key());
                warning.extend(", removed=".encode_utf16());
                if let Some(removed) = removed {
                    let source = lock(&removed).sbn.clone(); warning.extend(lock(&source).key());
                } else { warning.extend("<null>".encode_utf16()); }
                native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM, 5,
                    &"NotificationService".to_utf16_vec(), &warning);
            }
        }
        if summary { self.notification_lists.put_group_summary_locked(group.clone(), record.clone()); }
        if old_summary && (!summary || old_group.as_deref() != Some(group.as_slice())) {
            let (uid, pid) = { let source = lock(&source); (source.uid, source.initial_pid) };
            self.cancel_group_children_locked(old.unwrap(), uid, pid, false, 8, 0x8040,
                elapsed_realtime_millis() as i64)?;
        }
        Ok(())
    }

    fn is_call_notification(&self, package: &str, uid: i32) -> Result<bool, CallbackFailure> {
        let _identity = BinderCallingIdentity::clear();
        let packages = self.package_manager.get().and_then(Option::as_ref)
            .ok_or_else(|| null("PackageManagerClient"))?;
        if !packages.has_system_feature(Some("android.software.telecom"), 0).map_err(status)? {
            return Ok(false);
        }
        let Some(manager) = self.telecom_manager.get().and_then(Option::as_ref) else { return Ok(false); };
        let result = (|| {
            if manager.is_in_managed_call()? { return Ok(true); }
            manager.is_in_self_managed_call(package, native_framework::native_user_handle::get_user_id(uid))
        })();
        match result {
            Err(error) if original_is_class(&error, "java.lang.IllegalStateException") => Ok(false),
            result => result,
        }
    }
    // Original enqueueNotificationInternal arity, shared by Binder/local/InternalService.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enqueue_notification_internal(&self, package: &str, op_package: &str,
        calling_uid: i32, calling_pid: i32, tag: Option<&[u16]>, id: i32,
        notification: &NotificationLease, incoming_user: i32) -> Result<(), CallbackFailure> {
        let tracker = self.acquire_tracker_for_post()?;
        let result = self.prepare_enqueue(package, op_package, calling_uid, calling_pid,
            tag, id, notification, incoming_user, tracker.clone(), false);
        if !matches!(result, Ok(true)) { tracker.cancel()?; }
        result.map(|_| ())
    }

    #[allow(clippy::too_many_arguments)] // Original Snooze callback's same enqueue operands.
    pub(super) fn enqueue_notification_internal_snooze(&self, package: &str, op_package: &str,
        calling_uid: i32, calling_pid: i32, tag: Option<&[u16]>, id: i32,
        notification: &NotificationLease, incoming_user: i32, mute_on_return: bool) -> Result<(), CallbackFailure> {
        let tracker = self.acquire_tracker_for_post()?;
        let result = self.prepare_enqueue(package, op_package, calling_uid, calling_pid,
            tag, id, notification, incoming_user, tracker.clone(), mute_on_return);
        if !matches!(result, Ok(true)) { tracker.cancel()?; }
        result.map(|_| ())
    }

    fn acquire_tracker_for_post(&self) -> Result<Arc<PostNotificationTracker>, CallbackFailure> {
        let resolver = self.flag_resolver.get().ok_or_else(|| null("FlagResolver"))?;
        if resolver.wake_lock_for_posting_notification_enabled().map_err(CallbackFailure::new)? {
            let enabled = {
                let _identity = BinderCallingIdentity::clear();
                self.device_config.get().ok_or_else(|| null("DeviceConfig"))?
                    .get_boolean("systemui", "notify_wakelock", false).map_err(status)?
            };
            if enabled {
                return Err(missing("PowerManager posting WorkSource/WakeLock.acquire(30000) is unpaired"));
            }
        }
        // The factory is the original retained constructor argument, not another authority.
        let factory = self.post_tracker_factory.get()
            .ok_or_else(|| null("PostNotificationTrackerFactory"))?;
        Ok(factory.new_tracker(None))
    }

    #[allow(clippy::too_many_arguments)] // Original enqueueNotificationInternal producer inputs.
    fn prepare_enqueue(&self, package: &str, op_package: &str, calling_uid: i32,
        calling_pid: i32, tag: Option<&[u16]>, id: i32, notification: &NotificationLease,
        incoming_user: i32, tracker: Arc<PostNotificationTracker>, mute_on_return: bool) -> Result<bool, CallbackFailure> {
        let user = ingress::incoming_user_for_notification(calling_pid, calling_uid,
            incoming_user, "enqueueNotification", package)?;
        let pm = self.package_manager.get().and_then(Option::as_ref)
            .ok_or_else(|| null("PackageManager"))?;
        let preferences = self.preferences.get().ok_or_else(|| null("PreferencesHelper"))?;
        let uid = ingress::resolve_notification_uid(pm,
            self.package_manager_internal.get().and_then(Option::as_ref), preferences,
            op_package, package, calling_uid, user)?;
        if uid == -1 {
            return Err(status(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some(&format!("Caller {op_package}:{calling_uid} trying to post for invalid pkg {package} in user {incoming_user}")))));
        }
        ingress::check_restricted_categories(&self.context,
            self.package_client.get().and_then(Option::as_ref).ok_or_else(|| null("PackageManagerClient"))?,
            &notification.snapshot())?;
        let tag_string = tag.map(String::from_utf16).transpose().map_err(CallbackFailure::new)?;
        let policy = self.activity_manager_internal.get().and_then(Option::as_ref)
            .ok_or_else(|| null("ActivityManagerInternal"))?
            .apply_foreground_service_notification(notification, tag_string.as_deref(), id, package, user)?;
        let jobs = crate::native_job_store::JobSchedulerInternal::get();
        let strip_uij = !jobs.as_ref().map_or(false, |jobs|
            jobs.is_notification_associated_with_any_user_initiated_jobs(id, user, package));
        if let Err(error) = self.fix_notification_for_enqueue(pm, package, user, uid,
            notification, policy, strip_uij) {
            if !catch_fix_exception(notification, error)? { return Ok(false); }
        }
        if policy == ServiceNotificationPolicy::UpdateOnly {
            let _monitor = self.notification_lock.lock();
            if self.notification_lists.find_notification_locked(package, tag, id, user).is_none() {
                return Err(missing("AMI reportForegroundServiceUpdate(false) is unpaired"));
            }
        }
        let usage = self.usage_stats.get().ok_or_else(|| null("NotificationUsageStats"))?;
        usage.register_enqueued_by_app(package);
        let fields = notification.snapshot();
        let sbn = StatusBarNotification::new(package.to_owned(), op_package.to_owned(), id,
            tag.map(<[u16]>::to_vec), uid, calling_pid, notification.clone(), user,
            NotificationGrouping { group: fields.group_key.clone(), sort_key: fields.sort_key.clone(),
                channel_id: notification.channel_id().map(|value| value.to_utf16_vec()) },
            wall_time_millis());
        let channel_id = notification.channel_id();
        if self.is_television.load(Ordering::Relaxed) {
            return Err(missing("Notification.TvExtender channel-ID producer is unpaired"));
        }
        if fields.shortcut_id.is_some() {
            return Err(missing("Preferences conversation-channel shortcut lookup is unpaired"));
        }
        let channel = preferences.get_notification_channel(package, uid, channel_id.as_deref(), false)
            .map_err(CallbackFailure::from_boxed)?;
        let permission = self.permission_helper.get().ok_or_else(|| null("PermissionHelper"))?;
        let Some(channel) = channel else {
            let mut message: Vec<u16> = format!("No Channel found for pkg={package}, channelId={}, id={id}, tag={}, opPkg={op_package}, callingUid={calling_uid}, userId={user}, incomingUserId={incoming_user}, notificationUid={uid}, notification=",
                channel_id.as_deref().unwrap_or("null"), tag_string.as_deref().unwrap_or("null"))
                .to_utf16_vec();
            message.extend(notification.description().map_err(CallbackFailure::new)?);
            native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM, 6,
                &"NotificationService".to_utf16_vec(), &message);
            if permission.has_permission(uid).map_err(status)? {
                let _identity = BinderCallingIdentity::clear();
                let enabled = self.settings.get().ok_or_else(|| null("Settings"))?
                    .global("show_notification_channel_warnings", 0)? != 0;
                if enabled { return Err(missing("NMS original channel-warning Toast is unpaired")); }
            }
            return Ok(false);
        };
        let mut record = NotificationRecord::new(&self.context, sbn, channel)?;
        record.set_app_importance_locked(permission.is_permission_user_set(package, user).map_err(status)?);
        record.post_silently = mute_on_return;
        record.flag_bubble_removed = false;
        record.package_allowed_as_conversation = self.msg_packages_allowed_as_conversations.get()
            .ok_or_else(|| null("message-conversation packages"))?.iter().any(|value| value == package);
        record.set_importance_fixed(permission.is_permission_fixed(package, user).map_err(status)?);
        if notification.flags() & (0x40 | 0x8000) != 0 {
            return Err(missing("NMS actual FGS/UIJ channel importance update is unpaired"));
        }
        // The original nullable helper is queried even with a null shortcut ID. Its accepted
        // phase-500 writer remains beyond the deferred Keyguard branch; a present helper still
        // reaches the explicit producer boundary instead of inheriting an assumed null.
        if let Some(helper) = lock(&self.shortcut_helper).clone() {
            record.set_shortcut_info(helper.valid_shortcut(fields.shortcut_id.as_deref(),
                Some(package), user)?);
        }
        if fields.shortcut_id.is_some() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "NotificationService",
                "notification added an invalid shortcut");
        }
        record.has_sent_valid_message = preferences.has_sent_valid_msg(package, uid)
            .map_err(CallbackFailure::from_boxed)?;
        record.app_demoted_from_conversation = preferences.has_user_demoted_invalid_msg_app(package, uid)
            .map_err(CallbackFailure::from_boxed)?;
        let record = Arc::new(Mutex::new(record));
        if !self.check_disqualifying_progress(&record, &fields, uid, user, package)? { return Ok(false); }
        let intents = notification.snapshot().all_pending_intents;
        if intents.as_ref().map_or(false, |values| !values.is_empty()) {
            return Err(missing("NMS actual PendingIntent allowlist-duration/bg-starts producer is unpaired"));
        }
        let foreground = {
            let _identity = BinderCallingIdentity::clear();
            self.activity_manager.get().ok_or_else(|| null("ActivityManager"))?
                .get_package_importance(package).map_err(status)? == 100
        };
        self.worker.get().ok_or_else(|| null("WorkerHandler"))?.schedule_enqueue(EnqueueNotification {
            user_id: user, record, _retained_is_app_foreground: foreground, tracker })?;
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)] // Original fixNotification has independent inputs.
    fn fix_notification_for_enqueue(&self, pm: &NativeContextPackageManager, package: &str,
        user: i32, uid: i32, notification: &NotificationLease,
        policy: ServiceNotificationPolicy, strip_uij: bool) -> Result<(), CallbackFailure> {
        let info = ingress::add_fields_from_context_at_fix_notification(pm, package, user, notification)
            .map_err(|error| match error {
                ingress::FixNotificationAppInfoError::Query(error) => status(error),
                ingress::FixNotificationAppInfoError::NameNotFound => native_framework::native_context_impl::package_name_not_found(package),
                error => CallbackFailure::new(error),
            })?;
        let mut flags = notification.flags();
        if policy == ServiceNotificationPolicy::NotForegroundService { flags &= !0x40; }
        if strip_uij { flags &= !0x8000; }
        if flags & (0x40 | 0x8000) != 0 { flags &= !0x10; }
        notification.set_flags(flags);
        let resolver = self.flag_resolver.get().ok_or_else(|| null("FlagResolver"))?;
        if resolver.ongoing_dismissal_enabled().map_err(CallbackFailure::new)? {
            let nondismissible = if notification.flags() & 2 != 0 {
                let fields = notification.snapshot();
                if media(&fields) { true } else {
                    let dpm = self.device_policy_internal.get().and_then(Option::as_ref);
                    let enterprise = match dpm {
                        Some(dpm) => dpm.is_active_profile_owner(info.uid)?
                            || dpm.is_active_device_owner(info.uid)?,
                        None => false,
                    } || (self.system_exempt_from_dismissal.load(Ordering::Relaxed)
                        && self.app_ops.get().and_then(Option::as_ref)
                            .ok_or_else(|| null("AppOpsManager"))?
                            .unsafe_check_op_no_throw(125, info.uid, &info.packageName)
                            .map_err(|error| status(error.into_status()))? == 0);
                    enterprise || call_style(&fields)? || self.default_search_selector_package.get()
                        .map_or(false, |value| value == &info.packageName)
                }
            } else { false };
            notification.set_flags(if nondismissible { notification.flags() | 0x2000 }
                else { notification.flags() & !0x2000 });
        }
        ingress::fix_colorize_and_setup_permission(&self.context, uid, notification)?;
        notification.set_flags(notification.flags() & !0x4000);
        let fields = notification.snapshot();
        if fields.full_screen_intent.is_some() {
            return Err(missing("NMS actual full-screen-intent permission/flag correction is unpaired"));
        }
        if fields.action_count.map_or(false, |count| count != 0) {
            return Err(missing("NMS actual action payload/null-action correction is unpaired"));
        }
        if call_style(&fields)? { return Err(missing("Notification.CallStyle original actions/recoverBuilder is unpaired")); }
        if fields.media_style { return Err(missing("NMS actual MediaStyle remote-device extras correction is unpaired")); }
        ingress::fix_substitute_app_name_permission(&self.context, uid, notification)?;
        if !fields.remote_views_complete || fields.content_view_present || fields.big_content_view_present
            || fields.heads_up_content_view_present || fields.public_version_present {
            return Err(missing("NMS actual RemoteViews memory/payload correction is unpaired"));
        }
        Ok(())
    }

    fn check_disqualifying_progress(&self, record: &Arc<Mutex<NotificationRecord>>,
        fields: &NotificationFields, uid: i32, _user: i32, package: &str) -> Result<bool, CallbackFailure> {
        let system = uid % 100_000 == 1000 || uid % 100_000 == 1001 || package == "android";
        let listener = self.listeners.get().ok_or_else(|| null("NotificationListeners"))?
            .is_listener_package(package);
        if !system && !listener { return Err(missing("NMS non-system instant-app/rate/count query is unpaired")); }
        if fields.bubble_metadata_present || fields.action_count.map_or(false, |count| count != 0) {
            return Err(missing("NMS actual bubble/action PendingIntent mutable query is unpaired"));
        }
        let source = lock(record).sbn.clone();
        let key = lock(&source).key().to_vec();
        if call_style(fields)? && fields.flags & (0x40 | 0x8000 | 0x4000) == 0
            && fields.full_screen_intent.is_none() {
            return Err(status(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("CallStyle notifications must be for a foreground service or user initated job or use a fullScreenIntent."))));
        }
        let snooze = self.snooze.get().ok_or_else(|| null("SnoozeHelper"))?;
        if snooze.is_snoozed(&key) {
            return Err(missing("NMS actual snoozed enqueue metric/update/save lifecycle is unpaired"));
        }
        let mut blocked = !self.permission_helper.get().ok_or_else(|| null("PermissionHelper"))?
            .has_permission(uid).map_err(status)?;
        { let _monitor = self.notification_lock.lock(); blocked |= self.is_record_blocked(record)?; }
        if blocked && !(media(fields) || (call_style(fields)? && self.is_call_notification(package, uid)?)) {
            self.usage_stats.get().ok_or_else(|| null("NotificationUsageStats"))?.register_blocked(package);
            return Ok(false);
        }
        Ok(true)
    }

    fn is_record_blocked(&self, record: &Arc<Mutex<NotificationRecord>>) -> Result<bool, CallbackFailure> {
        let source = lock(record).sbn.clone();
        let package = lock(&source).package_name.clone();
        let uid = lock(&source).uid;
        let channel = lock(record).channel.clone();
        let group = lock(&channel).group.clone();
        let group_blocked = self.preferences.get().ok_or_else(|| null("PreferencesHelper"))?
            .is_group_blocked(&package, uid, group.as_deref()).map_err(CallbackFailure::from_boxed)?;
        Ok(group_blocked || lock(record).importance == 0)
    }
}

fn catch_fix_exception(notification: &NotificationLease, error: CallbackFailure)
    -> Result<bool, CallbackFailure> {
    let Some(original) = error.uncaught() else { return Err(error); };
    struct Lease(*mut std::ffi::c_void, unsafe extern "C" fn(*mut std::ffi::c_void));
    impl Drop for Lease { fn drop(&mut self) { unsafe { (self.1)(self.0) }; } }
    let _lease = Lease(original.error.payload, original.error.destroy.expect("fix Exception release"));
    let checked_name_not_found = original_is_class(&error, "android.content.pm.PackageManager$NameNotFoundException");
    if !(original.readout.operations.runtime_exception || checked_name_not_found) || original.readout.operations.java_error
        || original.thread_death { return Err(error); }
    if notification.flags() & 0x40 != 0 {
        return Err(missing("NMS original Invalid FGS notification caused SecurityException is unpaired"));
    }
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
        &"NotificationService".to_utf16_vec(),
        &"Cannot fix notification".to_utf16_vec(), original.readout) }
        .map_err(|failure| CallbackFailure::new(native_framework::native_log_wtf::LogPrintFailure::from(failure)))?;
    Ok(false)
}
