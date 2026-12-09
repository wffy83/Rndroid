// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same-version Native listener callback client used by the original ManagedServices owner.
//! The owner-specific AIDL value replaces the Java Parcelable shape, while the bound Binder
//! instance, oneway callback ordering and Framework BinderProxy transaction boundary remain.
//! This custom proxy deliberately does not associateClass/query a remote descriptor at bind:
//! original Stub.asInterface waits until the actual callback transaction.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{FromIBinder, Interface, SpIBinder, StatusCode, Strong};
use native_binder_death::proxy;
use native_notification_channel_sdk::NotificationChannel;
use native_notification_value_aidl::aidl::android::app::nativenotification::{
    NativeNotificationStatsValue::NativeNotificationStatsValue,
};

mod holder;
mod ranking_update;
mod ranking_v2;
pub use holder::NotificationHolderClient;
pub use ranking_update::{NativeNotificationRankingUpdate, RankingValueError};
pub use ranking_v2::{
    DeferredShortcutInfo, DeferredTypedList, NativeCharSequence, NativeRankingFields,
    NativeSnoozeCriterion,
};
mod service;
pub use service::{ListenerServiceCallbacks, NotificationListenerServiceEndpoint};
/// Public API producer over this original Framework Listener owner and its state.
pub mod assistant_sdk_owner;

const DESCRIPTOR: &str = "android.app.nativenotification.INativeNotificationListener";

/// The original listener callback authority over a same-version Native typed wire. Methods
/// retain the original Holder and Channel references until their outgoing Parcel write.
pub trait INotificationListener: Interface {
    /// Original one-way onListenerConnected(NotificationRankingUpdate).
    fn on_listener_connected(&self, update: &NativeNotificationRankingUpdate)
        -> binder::Result<()>;
    /// Original one-way onNotificationPosted with a synchronous one-shot Holder on the APP side.
    fn on_notification_posted(
        &self,
        holder: &SpIBinder,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()>;
    /// Original one-way onNotificationRemoved, including the live stats snapshot and reason.
    fn on_notification_removed(
        &self,
        holder: &SpIBinder,
        update: &NativeNotificationRankingUpdate,
        stats: Option<&NativeNotificationStatsValue>,
        reason: i32,
    ) -> binder::Result<()>;
    /// Original one-way ranking-only update.
    fn on_notification_ranking_update(
        &self,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()>;
    /// Assistant's original one-way enqueue callback. The Channel is serialized from the
    /// same Preferences/record Arc at this write position, never from a copy made at bind.
    fn on_notification_enqueued_with_channel(
        &self,
        holder: &SpIBinder,
        channel: &NotificationChannel,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()>;
    /// Original one-way channel modification. Nullable package/UserHandle/Channel are kept
    /// distinct; a present Channel is read from the retained Preferences Arc only at write.
    fn on_notification_channel_modification(
        &self,
        package: Option<&str>,
        user: Option<i32>,
        channel: Option<&NotificationChannel>,
        modification: i32,
    ) -> binder::Result<()>;
}

struct RemoteListener(SpIBinder);

impl Interface for RemoteListener {
    fn as_binder(&self) -> SpIBinder {
        self.0.clone()
    }
}

impl INotificationListener for RemoteListener {
    fn on_listener_connected(
        &self,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                let value = update
                    .to_native_value()
                    .map_err(RankingValueError::into_binder_status)?;
                parcel.write(&value).map_err(binder::Status::from)
            },
        )?;
        // The original oneway generated proxy does not wait for a reply or reinterpret a
        // transact(false) as a successful callback acknowledgement.
        Ok(())
    }

    fn on_notification_posted(
        &self,
        holder: &SpIBinder,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION + 1,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                parcel.write(holder).map_err(binder::Status::from)?;
                let value = update
                    .to_native_value()
                    .map_err(RankingValueError::into_binder_status)?;
                parcel.write(&value).map_err(binder::Status::from)
            },
        )?;
        Ok(())
    }

    fn on_notification_removed(
        &self,
        holder: &SpIBinder,
        update: &NativeNotificationRankingUpdate,
        stats: Option<&NativeNotificationStatsValue>,
        reason: i32,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION + 2,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                parcel.write(holder).map_err(binder::Status::from)?;
                let value = update
                    .to_native_value()
                    .map_err(RankingValueError::into_binder_status)?;
                parcel.write(&value).map_err(binder::Status::from)?;
                // Nullable Parcelable is serialized synchronously from the caller's
                // NotificationStats snapshot; ownership stays with the NMS record.
                parcel.write(&stats).map_err(binder::Status::from)?;
                parcel.write(&reason).map_err(binder::Status::from)
            },
        )?;
        Ok(())
    }

    fn on_notification_ranking_update(
        &self,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION + 3,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                let value = update
                    .to_native_value()
                    .map_err(RankingValueError::into_binder_status)?;
                parcel.write(&value).map_err(binder::Status::from)
            },
        )?;
        Ok(())
    }

    fn on_notification_enqueued_with_channel(
        &self,
        holder: &SpIBinder,
        channel: &NotificationChannel,
        update: &NativeNotificationRankingUpdate,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION + 4,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                parcel.write(holder).map_err(binder::Status::from)?;
                let channel = channel.to_native_value()?;
                parcel.write(&channel).map_err(binder::Status::from)?;
                let value = update
                    .to_native_value()
                    .map_err(RankingValueError::into_binder_status)?;
                parcel.write(&value).map_err(binder::Status::from)
            },
        )?;
        Ok(())
    }

    fn on_notification_channel_modification(
        &self,
        package: Option<&str>,
        user: Option<i32>,
        channel: Option<&NotificationChannel>,
        modification: i32,
    ) -> binder::Result<()> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let _ = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION + 5,
            FLAG_ONEWAY,
            false,
            |mut parcel| {
                parcel.write(&package).map_err(binder::Status::from)?;
                parcel.write(&user.is_some()).map_err(binder::Status::from)?;
                parcel.write(&user.unwrap_or_default()).map_err(binder::Status::from)?;
                let channel = channel.map(NotificationChannel::to_native_value).transpose()?;
                parcel.write(&channel).map_err(binder::Status::from)?;
                parcel.write(&modification).map_err(binder::Status::from)
            },
        )?;
        Ok(())
    }
}

impl FromIBinder for dyn INotificationListener {
    fn try_from(binder: SpIBinder) -> Result<Strong<Self>, StatusCode> {
        // Stub.asInterface constructs a proxy without an eager descriptor transaction. The
        // bound APP endpoint is retained as-is; actual callback transactions carry DESCRIPTOR.
        Ok(Strong::new(Box::new(RemoteListener(binder))))
    }
}
