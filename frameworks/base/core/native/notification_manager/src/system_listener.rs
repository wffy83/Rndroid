// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationManager.java
// Copyright (C) 2007 The Android Open Source Project

//! NotificationManager's system listener register, unregister and active snapshot methods.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use super::{Cap, NotificationInterface, NotificationService, DESCRIPTOR};
use binder::{binder_impl::{BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION},
    SpIBinder, Status};
use native_binder_death::proxy;
use native_binder_failure_sdk::{self as failure, status_to_callback_failure};
use native_handler_runtime::CallbackFailure;
use crate::native_intent::{component_reference::ComponentReference, Utf16ComponentName};
use native_notification_value_aidl::aidl::android::app::nativenotification::
    NativeStatusBarNotificationValue::NativeStatusBarNotificationValue;
use crate::native_parceled_list_slice::{ParceledListSlice, ParcelableElement};
use crate::native_status_bar_notification::StatusBarNotification;
use std::sync::{Arc, Mutex, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(super) const REGISTER: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const UNREGISTER: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const ACTIVE: TransactionCode = FIRST_CALL_TRANSACTION + 10;

/// The original reply's retained SBN, including mutable full rows until their Parcel write.
pub struct ActiveNotification(ActiveValue);

enum ActiveValue {
    Live(Arc<Mutex<StatusBarNotification>>),
    Unmarshaled(Arc<StatusBarNotification>),
}

impl ActiveNotification {
    /// Retains the SBN selected under the notification lock until the reply is written.
    pub fn new(sbn: Arc<Mutex<StatusBarNotification>>) -> Self { Self(ActiveValue::Live(sbn)) }

    /// The creator-issued SBN returned to the original remote ListenerService API.
    pub fn received_notification(&self) -> Result<Arc<StatusBarNotification>> {
        match &self.0 {
            ActiveValue::Unmarshaled(sbn) => Ok(sbn.clone()),
            ActiveValue::Live(_) => Err(native_throwable_sdk::illegal_state_message(Some(
                &"Expected a remote active notification to be unmarshaled".encode_utf16().collect::<Vec<_>>()))),
        }
    }
}

impl ParcelableElement for ActiveNotification {
    fn class_name() -> &'static str { "android.service.notification.StatusBarNotification" }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<()> {
        let value = match &self.0 {
            ActiveValue::Live(sbn) => sbn.lock().unwrap_or_else(PoisonError::into_inner).to_native_value(),
            ActiveValue::Unmarshaled(sbn) => sbn.to_native_value(),
        }.map_err(|error| status_to_callback_failure(error.into_binder_status()))?;
        parcel.write(&value).map_err(|error| status_to_callback_failure(Status::from(error)))
    }

    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>> {
        let value: NativeStatusBarNotificationValue = parcel.read()
            .map_err(|error| status_to_callback_failure(Status::from(error)))?;
        let sbn = StatusBarNotification::from_native_value(&value)
            .map_err(|error| status_to_callback_failure(error.into_binder_status()))?;
        Ok(Some(Self(ActiveValue::Unmarshaled(Arc::new(sbn)))))
    }
}

pub(super) fn endpoint(code: TransactionCode) -> Option<(&'static str, &'static str)> {
    match code {
        REGISTER => Some(("registerListener", "AIDL::java::INotificationManager::registerListener::server")),
        UNREGISTER => Some(("unregisterListener", "AIDL::java::INotificationManager::unregisterListener::server")),
        ACTIVE => Some(("getActiveNotificationsFromListener",
            "AIDL::java::INotificationManager::getActiveNotificationsFromListener::server")),
        _ => None,
    }
}

pub(super) fn dispatch(service: &dyn NotificationService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<()> {
    let listener = proxy::read_strong_binder(data);
    match code {
        REGISTER => {
            let component = if proxy::read_int(data) != 0 {
                Some(ComponentReference::read_from_parcel(data)?.as_utf16_component()?)
            } else { None };
            let user = proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            service.register_listener(listener, component, user)?;
        }
        UNREGISTER => {
            let user = proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            service.unregister_listener(listener.as_ref(), user)?;
        }
        ACTIVE => {
            let count = proxy::read_int(data);
            let keys = if count < 0 { None } else {
                let mut keys = Vec::new();
                keys.try_reserve_exact(count as usize)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                for _ in 0..count { keys.push(proxy::read_string16_original(data)?); }
                Some(keys)
            };
            let trim = proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            let rows = service.active_notifications(listener.as_ref(), keys.as_deref(), trim)?;
            proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
            failure::write_int(reply, 1)?;
            return ParceledListSlice::new(rows).write_to_parcel(reply, 1);
        }
        _ => unreachable!("system listener endpoint selection"),
    }
    proxy::write_no_exception(reply).map_err(status_to_callback_failure)
}

fn transact<T>(
    binder: &SpIBinder,
    code: TransactionCode,
    listener: &SpIBinder,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<()>,
    read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T>,
) -> Result<T> {
    let descriptor: Vec<u16> = DESCRIPTOR.encode_utf16().collect();
    let reply = failure::transact_with_descriptor(binder, &descriptor, code, 0, true, |mut data| {
        failure::write_strong_binder(&mut data, Some(listener))?;
        write(&mut data)
    }).map_err(|error| error.failure)?;
    let reply = reply.parcel.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.borrowed_ref();
    failure::read_exception(reply).map_err(|error| error.failure)?;
    read(reply)
}

impl NotificationInterface {
    /// Register the same system listener wrapper against the original notification service.
    pub fn register_listener(&self, listener: SpIBinder, component: Utf16ComponentName,
        user: i32) -> Result<()> {
        match &self.0 {
            Cap::Local(local) => local.service.register_listener(Some(listener), Some(component), user),
            Cap::Remote(remote) => transact(&remote.as_binder(), REGISTER, &listener, |data| {
                failure::write_int(data, 1)?;
                ComponentReference::from_utf16_component(Arc::new(component)).write_to_parcel(data)?;
                failure::write_int(data, user)
            }, |_| Ok(())),
        }
    }

    /// Remove the same wrapper/user pair.
    pub fn unregister_listener(&self, listener: &SpIBinder, user: i32) -> Result<()> {
        match &self.0 {
            Cap::Local(local) => local.service.unregister_listener(Some(listener), user),
            Cap::Remote(remote) => transact(&remote.as_binder(), UNREGISTER, listener,
                |data| failure::write_int(data, user), |_| Ok(())),
        }
    }

    /// Read authorized active notifications, preserving optional key order and the list retriever.
    pub fn active_notifications(&self, token: &SpIBinder, keys: Option<&[Option<Vec<u16>>]>,
        trim: i32) -> Result<Option<Vec<Arc<ActiveNotification>>>> {
        match &self.0 {
            Cap::Local(local) => local.service.active_notifications(Some(token), keys, trim).map(Some),
            Cap::Remote(remote) => transact(&remote.as_binder(), ACTIVE, token, |data| {
                proxy::write_string16_array(data, keys)?;
                failure::write_int(data, trim)
            }, |reply| {
                if proxy::read_int(reply) == 0 { return Ok(None) }
                crate::native_parceled_list_slice::read_list_from_parcel(reply).map(Some)
            }),
        }
    }
}
