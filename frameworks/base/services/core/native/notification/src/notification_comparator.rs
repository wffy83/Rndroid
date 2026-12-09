// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/NotificationComparator.java
// Copyright (C) 2014 The Android Open Source Project

//! The original `NotificationComparator` object owned by NMS's one RankingHelper.
//! Receiver registration and the Framework messaging utility are constructor effects even
//! when the live notification list is too short to invoke `compare`.

use crate::notification_manager_service::notification_record::NotificationRecord;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_context_sdk::ReceivedIntent;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::IntentFilter;
use native_framework::native_notification::NotificationFields;
use native_framework::native_notification_messaging_util::NotificationMessagingUtil;
use native_framework::SystemUiFlagResolver;
use std::cmp::Ordering;
use std::sync::{Arc, Mutex};

const ACTION_DEFAULT_DIALER_CHANGED: &str = "android.telecom.action.DEFAULT_DIALER_CHANGED";
const EXTRA_DEFAULT_DIALER: &str = "android.telecom.extra.CHANGE_DEFAULT_DIALER_PACKAGE_NAME";
const RECEIVER_CLASS: &str = "com.android.server.notification.NotificationComparator$1";
const IMPORTANCE_LOW: i32 = 2;
const IMPORTANCE_DEFAULT: i32 = 3;
const IMPORTANCE_HIGH: i32 = 4;
const FLAG_CAN_COLORIZE: i32 = 0x800;
const FLAG_FGS_OR_UIJ: i32 = 0x40 | 0x8000;

struct PhoneAppReceiver {
    // The comparator's nullable mDefaultPhoneApp is updated by this exact receiver object.
    // A null value remains a cache miss for the later TelecomManager query.
    default_phone_app: Arc<Mutex<Option<Vec<u16>>>>,
}

impl NativeBroadcastReceiver for PhoneAppReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() == Some(ACTION_DEFAULT_DIALER_CHANGED) {
            let intent = delivery
                .received_state
                .as_ref()
                .map(ReceivedIntent::from_received_state)
                .ok_or_else(|| {
                    ReceiverCallbackError::Original(
                        native_framework::native_throwable_sdk::null_pointer_failure(),
                    )
                })?;
            let package = intent
                .string_extra(EXTRA_DEFAULT_DIALER)
                .map_err(ReceiverCallbackError::Original)?;
            *self
                .default_phone_app
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = package;
        }
        Ok(())
    }
}

/// A distinct Comparator instance; none of these fields belongs to ZenModeFiltering's
/// independent NotificationMessagingUtil or to a process-wide notification cache.
pub(in crate::notification_manager_service) struct NotificationComparator {
    context: NativeApplicationContext,
    _receiver_object: NativeBroadcastReceiverObject,
    _registered_receiver: NativeRegisteredReceiver,
    messaging: Arc<NotificationMessagingUtil>,
    default_phone_app: Arc<Mutex<Option<Vec<u16>>>>,
    sort_by_interruptiveness: bool,
}

impl NotificationComparator {
    /// Original constructor order: register the Context receiver; create a second Framework
    /// MessagingUtil (and its own observer); then sample the shared SystemUI flag once.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread,
        settings: &NativeSettingsIntClient,
    ) -> Result<Self, CallbackFailure> {
        let default_phone_app = Arc::new(Mutex::new(None));
        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(PhoneAppReceiver {
            default_phone_app: Arc::clone(&default_phone_app),
        }));
        let registered_receiver = activity_thread
            .broadcast_receiver_in_context(&context, &receiver_object, None)
            .map_err(|error| error.into_callback_failure())?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_DEFAULT_DIALER_CHANGED);
        let receiver_id =
            receiver_id_for_object(RECEIVER_CLASS, receiver_object.identity_hash_code());
        let _sticky = registered_receiver
            .register_filter(ReceiverRegistrationSpec {
                filter,
                package_name: context.package_name(),
                feature_id: context.attribution_tag().map(str::to_owned),
                receiver_id: Some(receiver_id),
                required_permission: None,
                user_id: context.registration_user_id(),
                // ContextImpl.registerReceiver(receiver, filter) enters the overload whose
                // registerReceiverInternal flags argument is exactly zero.
                flags: 0,
            })
            .map_err(|error| error.into_callback_failure())?;
        let messaging =
            NotificationMessagingUtil::new(context.clone(), settings.notification_messaging())
                .map_err(|error| error.into_callback_failure())?;
        let resolver = SystemUiFlagResolver::get().map_err(CallbackFailure::new)?;
        let sort_by_interruptiveness = !resolver
            .no_sort_by_interruptiveness_enabled()
            .map_err(CallbackFailure::new)?;
        Ok(Self {
            context,
            _receiver_object: receiver_object,
            _registered_receiver: registered_receiver,
            messaging,
            default_phone_app,
            sort_by_interruptiveness,
        })
    }

    /// Original precedence from importance bucket through the timestamp tiebreaker.
    pub(in crate::notification_manager_service) fn compare(
        &self,
        left: &NotificationRecord,
        right: &NotificationRecord,
    ) -> Result<i32, CallbackFailure> {
        let left_high = left.importance >= IMPORTANCE_DEFAULT;
        let right_high = right.importance >= IMPORTANCE_DEFAULT;
        if left_high != right_high {
            return Ok(right_high.cmp(&left_high) as i32);
        }
        if left.ranking_score() != right.ranking_score() {
            return Ok(compare_float(right.ranking_score(), left.ranking_score()) as i32);
        }

        let left_sbn = left
            .sbn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let right_sbn = right
            .sbn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let left_notification = left_sbn.notification.snapshot();
        let right_notification = right_sbn.notification.snapshot();
        let left_colorized = important_colorized(left.importance, &left_notification);
        let right_colorized = important_colorized(right.importance, &right_notification);
        if left_colorized != right_colorized {
            return Ok(right_colorized.cmp(&left_colorized) as i32);
        }
        let left_ongoing =
            self.important_ongoing(left.importance, &left_sbn.package_name, &left_notification)?;
        let right_ongoing = self.important_ongoing(
            right.importance,
            &right_sbn.package_name,
            &right_notification,
        )?;
        if left_ongoing != right_ongoing {
            return Ok(right_ongoing.cmp(&left_ongoing) as i32);
        }
        let important_messaging = |sbn, importance| {
            self.messaging
                .is_important_messaging(sbn, importance)
                .map_err(|error| error.into_callback_failure())
        };
        let left_messaging = important_messaging(&left_sbn, left.importance)?;
        let right_messaging = important_messaging(&right_sbn, right.importance)?;
        if left_messaging != right_messaging {
            return Ok(right_messaging.cmp(&left_messaging) as i32);
        }

        let left_people = left.importance >= IMPORTANCE_LOW && left.contact_affinity() > 0.0;
        let right_people = right.importance >= IMPORTANCE_LOW && right.contact_affinity() > 0.0;
        let affinity = compare_float(right.contact_affinity(), left.contact_affinity());
        let people_order = right_people.cmp(&left_people);
        if people_order != Ordering::Equal {
            return Ok(people_order as i32);
        }
        if left_people && affinity != Ordering::Equal {
            return Ok(affinity as i32);
        }
        let system_max = |importance, package: &str| {
            importance >= IMPORTANCE_HIGH && matches!(package, "android" | "com.android.systemui")
        };
        let left_system = system_max(left.importance, &left_sbn.package_name);
        let right_system = system_max(right.importance, &right_sbn.package_name);
        Ok(right_system
            .cmp(&left_system)
            .then_with(|| right.importance.cmp(&left.importance))
            .then(affinity)
            .then_with(|| right.package_priority().cmp(&left.package_priority()))
            .then_with(|| right_notification.priority.cmp(&left_notification.priority))
            .then_with(|| {
                if self.sort_by_interruptiveness {
                    right.interruptive.cmp(&left.interruptive)
                } else {
                    Ordering::Equal
                }
            })
            .then_with(|| right.ranking_time_ms.cmp(&left.ranking_time_ms)) as i32)
    }

    fn important_ongoing(
        &self,
        importance: i32,
        package: &str,
        notification: &NotificationFields,
    ) -> Result<bool, CallbackFailure> {
        if importance < IMPORTANCE_LOW {
            return Ok(false);
        }
        if notification
            .extra_template
            .as_deref()
            .is_some_and(|template| {
                template
                    .iter()
                    .copied()
                    .eq("android.app.Notification$CallStyle".encode_utf16())
            })
        {
            return Ok(true);
        }
        if notification.flags & FLAG_FGS_OR_UIJ == 0 {
            return Ok(false);
        }
        if notification.category.as_deref() == Some("call") && self.is_default_phone_app(package)? {
            return Ok(true);
        }
        Ok(notification.media_style && notification.has_media_session)
    }

    fn is_default_phone_app(&self, package: &str) -> Result<bool, CallbackFailure> {
        let cached = self
            .default_phone_app
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(cached) = cached {
            return Ok(package.encode_utf16().eq(cached));
        }
        let Some(manager) = self
            .context
            .telecom_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
        else {
            return Ok(false);
        };
        let dialer = manager.dialer_package(false)?;
        let matched = dialer
            .as_ref()
            .is_some_and(|dialer| package.encode_utf16().eq(dialer.iter().copied()));
        *self
            .default_phone_app
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = dialer;
        Ok(matched)
    }
}

fn important_colorized(importance: i32, notification: &NotificationFields) -> bool {
    importance >= IMPORTANCE_LOW
        && notification.colorized.unwrap_or(false)
        && notification.flags & (FLAG_CAN_COLORIZE | FLAG_FGS_OR_UIJ) != 0
}

fn compare_float(left: f32, right: f32) -> Ordering {
    // Float.compare canonicalizes NaN payloads and distinguishes signed zero.
    let canonical = |value: f32| if value.is_nan() { f32::NAN } else { value };
    canonical(left).total_cmp(&canonical(right))
}
