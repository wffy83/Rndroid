// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/SnoozeHelper.java
// Copyright (C) 2016 The Android Open Source Project

//! `SnoozeHelper` state reached by NMS construction and ordinary policy restoration.
//!
//! The same instance is retained by NMS across `readPolicyXml` and phase 550.  Its persisted
//! ArrayMaps are not a second notification registry; live NotificationRecords remain in the
//! matching NMS owner and will be wired to the original repost callback there.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::IntentFilter;
use crate::native_managed_services::UserProfiles;
use native_framework::native_xml::{
    serializer::{self, ResolvedSerializer},
    Element, Event, ResolvedReader,
};
use parking_lot::ReentrantMutex;
use std::io;
use std::sync::{Arc, Mutex, Weak};

const REPOST_ACTION: &str = "SnoozeHelper.EVALUATE";
const REPOST_SCHEME: &str = "repost";
const RECEIVER_EXPORTED_UNAUDITED: u32 = 0x2;
static DEBUG: once_cell::sync::Lazy<bool> = once_cell::sync::Lazy::new(||
    native_framework::native_log_output::is_loggable("SnoozeHelper", 3));

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn hash(value: &Option<Vec<u16>>) -> i32 {
    value.as_ref().map_or(0, |units| {
        units.iter().fold(0_i32, |hash, unit| {
            hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
        })
    })
}

// ArrayMap uses signed hash order and keeps insertion order within a hash collision.  A
// duplicate put replaces only the value; the existing key identity and position are retained.
fn put<T>(entries: &mut Vec<(Option<Vec<u16>>, T)>, key: Option<Vec<u16>>, value: T) {
    if let Some((_, old)) = entries.iter_mut().find(|(existing, _)| *existing == key) {
        *old = value;
        return;
    }
    let at = entries
        .iter()
        .position(|(existing, _)| hash(existing) > hash(&key))
        .unwrap_or(entries.len());
    entries.insert(at, (key, value));
}

struct State<R> {
    until: Vec<(Option<Vec<u16>>, i64)>,
    context: Vec<(Option<Vec<u16>>, Option<Vec<u16>>)>,
    live: Vec<(Vec<u16>, Arc<R>)>,
}
impl<R> Default for State<R> {
    fn default() -> Self {
        Self {
            until: Vec::new(),
            context: Vec::new(),
            live: Vec::new(),
        }
    }
}

/// `writeXml` can fail at the serializer or at the original nullable String attribute.
/// A null key/context is not silently omitted and must not be relabeled as file I/O.
#[derive(Debug)]
pub(in crate::notification_manager_service) enum SnoozeWriteError {
    Serialize(Box<dyn std::error::Error + Send + Sync>),
}
impl SnoozeWriteError {
    pub(in crate::notification_manager_service) fn is_io(&self) -> bool {
        match self {
            Self::Serialize(error) => serializer::is_io_error(error.as_ref()),
        }
    }
}
impl From<Box<dyn std::error::Error + Send + Sync>> for SnoozeWriteError {
    fn from(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        Self::Serialize(error)
    }
}

/// The original repost callback is supplied by the same NMS instance that owns the live
/// NotificationRecord.  No copied record state or independent notification table is created.
pub(in crate::notification_manager_service) trait Repost<R>: Send + Sync {
    fn repost_from_alarm(&self, key: Option<&[u16]>, user_id: i32) -> Result<(), CallbackFailure>;
    fn repost(&self, user_id: i32, record: Arc<R>, mute_on_return: bool)
        -> Result<(), CallbackFailure>;
}

/// Original helper retains Context, its cached AlarmManager, shared UserProfiles, receiver,
/// callback and the persisted maps.  `R` is NMS's concrete NotificationRecord when paired.
pub(in crate::notification_manager_service) struct SnoozeHelper<R: Send + Sync + 'static> {
    _context: NativeApplicationContext,
    alarm: Mutex<Option<Option<NativeContextAlarmManager>>>,
    _user_profiles: Arc<UserProfiles>,
    _callback: Arc<dyn Repost<R>>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    monitor: ReentrantMutex<()>,
    state: Mutex<State<R>>,
}

struct RepostReceiver<R: Send + Sync + 'static> {
    owner: Weak<SnoozeHelper<R>>,
}

impl<R: Send + Sync + 'static> NativeBroadcastReceiver for RepostReceiver<R> {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(REPOST_ACTION) {
            return Ok(());
        }
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let key = delivery.intent.extra_key.as_ref().map(|key| key.to_utf16_vec());
        owner._callback.repost_from_alarm(key.as_deref(), delivery.intent.extra_user_id.unwrap_or(0))
            .map_err(ReceiverCallbackError::Original)
    }
}

impl<R: Send + Sync + 'static> SnoozeHelper<R> {
    fn pending_intent(&self, key: Option<&[u16]>)
        -> Result<Option<native_framework::native_pending_intent_client::NativePendingIntent>, CallbackFailure> {
        let path = key.map(|key| native_framework::native_uri_encode::encode_utf16(key, false))
            .unwrap_or_else(|| "null".to_owned());
        let key = key.map(String::from_utf16).transpose().map_err(CallbackFailure::new)?;
        let intent = native_framework::native_intent::Intent {
            action: Some(REPOST_ACTION.to_owned()), package_name: Some("android".to_owned()),
            data_uri: Some(format!("repost:/{path}")), flags: 0x1000_0000, extra_key: key,
            ..Default::default()
        };
        native_framework::native_pending_intent_client::get_broadcast_notification_update_current(
            &self._context.for_application_attach(), 1, intent)
    }

    pub(in crate::notification_manager_service) fn schedule_repost_at_time(&self, key: Option<&[u16]>, time: i64)
        -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let pending = self.pending_intent(key)?;
        let alarm = lock(&self.alarm).as_ref().and_then(Clone::clone)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let pending = pending.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
            "cancel() called with a null PendingIntent".to_utf16_vec())))?;
        alarm.cancel_pending_intent(&pending)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        // The original optional Date.toString debug operand has not been Native-ized. Do not
        // substitute an epoch number or another locale/time-zone owner for that diagnostic.
        if *DEBUG {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "SnoozeHelper original Date.toString debug operand is not paired")));
        }
        alarm.set_exact_and_allow_while_idle_rtc_wakeup(time, &pending)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
    pub(in crate::notification_manager_service) fn time_for_unposted(&self, key: &[u16]) -> i64 {
        let _monitor = self.monitor.lock();
        let key = &key[..key.len().min(1000)];
        lock(&self.state).until.iter().find(|(stored, _)| stored.as_deref() == Some(key))
            .map_or(0, |(_, time)| *time)
    }
    pub(in crate::notification_manager_service) fn context_for_unposted(&self, key: &[u16]) -> Option<Vec<u16>> {
        let _monitor = self.monitor.lock();
        let key = &key[..key.len().min(1000)];
        lock(&self.state).context.iter().find(|(stored, _)| stored.as_deref() == Some(key))
            .and_then(|(_, context)| context.clone())
    }
    pub(in crate::notification_manager_service) fn is_snoozed(&self, key: &[u16]) -> bool {
        let _monitor = self.monitor.lock();
        lock(&self.state).live.iter().any(|(stored, _)| stored == key)
    }
    #[allow(dead_code)] // Preserve the original snoozed-record replacement under its monitor.
    pub(in crate::notification_manager_service) fn update_live(&self, key: &[u16], record: Arc<R>) {
        let _monitor = self.monitor.lock();
        if let Some((_, stored)) = lock(&self.state).live.iter_mut().find(|(stored, _)| stored == key) {
            *stored = record;
        }
    }

    /// Original constructor order: register `SnoozeHelper.EVALUATE` with the `repost` scheme
    /// on this Context's main Handler, then fetch the cached AlarmManager and store callback.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        activity_thread: &Arc<NativeSystemActivityThread>,
        user_profiles: Arc<UserProfiles>,
        callback: Arc<dyn Repost<R>>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let _ = *DEBUG; // Original class-static property read, not a per-alarm refresh.
        let helper = Arc::new(Self {
            _context: context.clone(),
            alarm: Mutex::new(None),
            _user_profiles: user_profiles,
            _callback: callback,
            receiver: Mutex::new(None),
            monitor: ReentrantMutex::new(()),
            state: Mutex::new(State::default()),
        });
        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(RepostReceiver {
            owner: Arc::downgrade(&helper),
        }));
        let receiver = activity_thread
            .broadcast_receiver_in_context(&context, &receiver_object, None)
            .map_err(CallbackFailure::new)?;
        let mut filter = IntentFilter::default();
        filter.add_action(REPOST_ACTION);
        filter.add_data_scheme(REPOST_SCHEME);
        receiver
            .register_filter(ReceiverRegistrationSpec {
                filter,
                package_name: context.package_name(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: context.user_id() as i32,
                flags: RECEIVER_EXPORTED_UNAUDITED,
            })
            .map_err(CallbackFailure::new)?;
        *lock(&helper.receiver) = Some(receiver);
        // The original constructor gets AlarmManager only after registration.  The nullable
        // result remains nullable rather than creating an Alarm authority in this helper.
        let alarm = context.alarm_manager().map_err(CallbackFailure::new)?;
        // Registration retains only a weak reference to this helper.  Store the nullable
        // Context-cached manager after that registration, as the Java constructor does.
        *lock(&helper.alarm) = Some(alarm);
        Ok(helper)
    }

    /// Consumes through the matching root end tag on NMS's one policy parser.  Malformed child
    /// attributes are logged and skipped one item at a time, preserving earlier map mutations.
    pub(in crate::notification_manager_service) fn read_policy_xml(
        &self,
        root: &Element,
        parser: &mut ResolvedReader,
        current_time_millis: i64,
    ) -> io::Result<()> {
        loop {
            match parser.next_event()? {
                Event::EndDocument => return Ok(()),
                Event::End { depth, .. } if depth <= root.depth => return Ok(()),
                Event::Start(item) if item.name == "notification" || item.name == "context" => {
                    let version = strict_i32(&item, "version", -1);
                    let version = match version {
                        Ok(value) => value,
                        Err(error) => return Err(error),
                    };
                    if version != 1 {
                        continue;
                    }
                    let result: io::Result<()> = (|| {
                        if item.name == "notification" {
                            let time = strict_i64(&item, "time", 0)?;
                            if time > current_time_millis {
                                let _monitor = self.monitor.lock();
                                put(&mut lock(&self.state).until, item.utf16("key"), time);
                            }
                        } else {
                            let _monitor = self.monitor.lock();
                            put(
                                &mut lock(&self.state).context,
                                item.utf16("key"),
                                item.utf16("id"),
                            );
                        }
                        Ok(())
                    })();
                    if let Err(error) = result {
                        native_framework::native_log_output::error(
                            native_framework::native_log_output::SYSTEM,
                            "SnoozeHelper",
                            &format!("Exception in reading snooze data from policy xml: {error}"),
                        );
                    }
                }
                _ => {}
            }
        }
    }

    /// Phase-550 traversal is on the same persisted ArrayMap, with no new map snapshot or
    /// sorting.  The actual alarm/PendingIntent producer must be supplied before nonempty
    /// future-time entries can run; empty current policy simply has no loop iteration.
    pub(in crate::notification_manager_service) fn schedule_reposts_for_persisted_notifications(
        &self,
        current_time_millis: i64,
        schedule: impl Fn(Option<&[u16]>, i64) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let mut index = 0;
        loop {
            let entry = lock(&self.state).until.get(index).cloned();
            let Some((key, time)) = entry else { break; };
            if time > current_time_millis {
                schedule(key.as_deref(), time)?;
            }
            index += 1;
        }
        Ok(())
    }

    /// Original `writeXml`: the time attribute is omitted for an expired entry, but that
    /// entry's `notification` tag, version and key are still emitted. Both maps retain their
    /// own ArrayMap iteration order under the same mLock across serializer calls.
    pub(in crate::notification_manager_service) fn write_policy_xml(
        &self,
        out: &mut ResolvedSerializer<'_>,
        now: impl FnOnce() -> i64,
    ) -> Result<(), SnoozeWriteError> {
        let _monitor = self.monitor.lock();
        let current_time_millis = now();
        out.start_tag("snoozed-notifications")?;
        let mut index = 0;
        loop {
            let entry = lock(&self.state).until.get(index).cloned();
            let Some((key, time)) = entry else { break; };
            out.start_tag("notification")?;
            if time >= current_time_millis {
                out.attribute_long("time", time)?;
            }
            out.attribute_int("version", 1)?;
            out.attribute_optional_utf16("key", key.as_deref())?;
            out.end_tag("notification")?;
            index += 1;
        }
        let mut index = 0;
        loop {
            let entry = lock(&self.state).context.get(index).cloned();
            let Some((key, context)) = entry else { break; };
            out.start_tag("context")?;
            out.attribute_optional_utf16("id", context.as_deref())?;
            out.attribute_int("version", 1)?;
            out.attribute_optional_utf16("key", key.as_deref())?;
            out.end_tag("context")?;
            index += 1;
        }
        out.end_tag("snoozed-notifications")?;
        Ok(())
    }

}

impl SnoozeHelper<Mutex<crate::notification_manager_service::notification_record::NotificationRecord>> {
    pub(in crate::notification_manager_service) fn repost_from_alarm(&self, key: Option<&[u16]>, _user_id: i32)
        -> Result<(), CallbackFailure> {
        let trimmed = key.map(|key| &key[..key.len().min(1000)]);
        let record = {
            let _monitor = self.monitor.lock();
            let mut state = lock(&self.state);
            state.until.retain(|(stored, _)| stored.as_deref() != trimmed);
            state.context.retain(|(stored, _)| stored.as_deref() != trimmed);
            key.and_then(|key| state.live.iter().position(|(stored, _)| stored == key))
                .map(|index| state.live.remove(index).1)
        };
        if let Some(record) = record {
            let canceled = lock(&record).is_canceled;
            if !canceled {
                let sbn = lock(&record).sbn.clone();
                let key = lock(&sbn).key().to_vec();
                let pending = self.pending_intent(Some(&key))?;
                let alarm = lock(&self.alarm).as_ref().and_then(Clone::clone)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let pending = pending.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
                    "cancel() called with a null PendingIntent".to_utf16_vec())))?;
                alarm.cancel_pending_intent(&pending)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                let mut log = crate::notification_manager_service::notification_record::NotificationRecord::item_log_maker(&record)?;
                log.set_category(831); log.set_type(1);
                native_framework::native_metrics_logger_client::MetricsLogger::action(&mut log)
                    .map_err(|error| unsafe { CallbackFailure::from_uncaught(
                        native_framework::native_metrics_logger_client::into_uncaught(error)) })?;
                let user = lock(&sbn).user_id;
                self._callback.repost(user, record, false)?;
            }
        }
        Ok(())
    }
    /// `cancelAllNotificationsInt` calls the two-argument SnoozeHelper.cancel after scanning
    /// posted/enqueued records. The live ArrayMap entries remain stored; only matching Record
    /// objects are marked canceled, and the Java method returns true even for an empty map.
    pub(in crate::notification_manager_service) fn cancel_all_for_package(&self, user_id: i32, package: &str) -> bool {
        let _monitor = self.monitor.lock();
        for (_, record) in &lock(&self.state).live {
            let mut record = lock(record);
            let matches = {
                let sbn = lock(&record.sbn);
                sbn.package_name == package && sbn.user_id == user_id
            };
            if matches { record.is_canceled = true; }
        }
        true
    }

    /// The CancelNotificationRunnable fallback scans only live snoozed records in ArrayMap
    /// order, marks the first matching Record canceled, and leaves it in the map until repost.
    /// Persisted time/context entries do not count as a cancelable live notification.
    pub(in crate::notification_manager_service) fn cancel(
        &self,
        user_id: i32,
        package: &str,
        tag: Option<&[u16]>,
        id: i32,
    ) -> bool {
        let _monitor = self.monitor.lock();
        for (_, record) in &lock(&self.state).live {
            let mut record = lock(record);
            let matches = {
                let sbn = lock(&record.sbn);
                sbn.package_name == package
                    && sbn.user_id == user_id
                    && sbn.tag.as_deref() == tag
                    && sbn.id == id
            };
            if matches {
                record.is_canceled = true;
                return true;
            }
        }
        false
    }
}

fn strict_i32(item: &Element, name: &str, default: i32) -> io::Result<i32> {
    match item
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
    {
        None => Ok(default),
        Some(attribute) => attribute.value.as_i32().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid integer attribute {name}"),
            )
        }),
    }
}

fn strict_i64(item: &Element, name: &str, default: i64) -> io::Result<i64> {
    match item
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
    {
        None => Ok(default),
        Some(attribute) => attribute.value.as_i64().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid long attribute {name}"),
            )
        }),
    }
}
