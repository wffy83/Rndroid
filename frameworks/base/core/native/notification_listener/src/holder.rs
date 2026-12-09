// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Delayed proxy for NMS's one-shot SBN Holder. Merely receiving the Binder argument does not
//! associate an NDK class or query its remote descriptor; original Stub.asInterface is lazy.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::FIRST_CALL_TRANSACTION;
use binder::{SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeStatusBarNotificationValue::NativeStatusBarNotificationValue;
use crate::native_status_bar_notification_sdk::StatusBarNotification;

const DESCRIPTOR: &str = "android.app.nativenotification.INativeStatusBarNotificationHolder";

/// The exact Binder object received in the oneway callback; a new wrapper does not own another
/// Holder state. NMS owns the single successful get() and clears it before marshalling.
pub struct NotificationHolderClient(SpIBinder);

impl NotificationHolderClient {
    /// Retain the callback argument without a descriptor probe or get transaction.
    pub fn new(binder: SpIBinder) -> Self {
        Self(binder)
    }

    /// Original synchronous Holder.get at the callback's first statement. Null is a legitimate
    /// second-get result; only the caller's original RemoteException catch may swallow failure.
    pub fn get(&self) -> binder::Result<Option<StatusBarNotification>> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor_typed(
            &self.0,
            &descriptor,
            FIRST_CALL_TRANSACTION,
            0,
            true,
            |_| Ok(()),
        )?;
        if !reply.handled {
            return Err(Status::from(StatusCode::UNKNOWN_TRANSACTION));
        }
        let reply = reply
            .parcel
            .ok_or_else(|| Status::from(StatusCode::FAILED_TRANSACTION))?;
        let parcel = reply.borrowed_ref();
        proxy::read_exception(parcel)?;
        let value: Option<NativeStatusBarNotificationValue> = parcel.read()?;
        value
            .as_ref()
            .map(StatusBarNotification::from_native_value)
            .transpose()
    }
}
