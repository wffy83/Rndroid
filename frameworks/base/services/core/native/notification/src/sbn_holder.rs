// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS's `StatusBarNotificationHolder` once-only value owner.
//!
//! The Assistant enqueue callback passes this Binder, not a duplicate SBN. `get()` returns the
//! exact TrimCache SBN object once and clears the field before returning it. Its Binder method
//! calls `take` at the original synchronous get transaction; constructing the holder does not
//! parcel or clone the SBN early.

use binder::{BinderFeatures, Interface, Strong};
use native_notification_value_aidl::aidl::android::app::nativenotification::{
    INativeStatusBarNotificationHolder::{
        BnNativeStatusBarNotificationHolder, INativeStatusBarNotificationHolder,
    },
    NativeStatusBarNotificationValue::NativeStatusBarNotificationValue,
};
use native_framework::native_status_bar_notification::StatusBarNotification;
use std::marker::PhantomData;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Arc;

/// One original Holder identity and one retained SBN reference. An atomic take avoids a Rust
/// data race without introducing a monitor, waiting, memoization, or a second successful get.
pub struct StatusBarNotificationHolder {
    value: AtomicPtr<StatusBarNotification>,
    retained: PhantomData<Arc<StatusBarNotification>>,
}

impl StatusBarNotificationHolder {
    /// Transfers the exact `TrimCache.ForListener` SBN reference into the Holder.
    pub fn new(value: Arc<StatusBarNotification>) -> Self {
        Self {
            value: AtomicPtr::new(Arc::into_raw(value).cast_mut()),
            retained: PhantomData,
        }
    }

    /// Original `get`: clear the field before returning the same object; later calls get null.
    pub fn take(&self) -> Option<Arc<StatusBarNotification>> {
        let value = self.value.swap(ptr::null_mut(), Ordering::AcqRel);
        if value.is_null() {
            None
        } else {
            Some(unsafe { Arc::from_raw(value) })
        }
    }

    /// Installs this exact one-shot object as the callback's Binder argument. Construction does
    /// not inspect, clone or marshal the SBN; the receiver's synchronous get does that later.
    pub fn into_binder(self) -> Strong<dyn INativeStatusBarNotificationHolder> {
        BnNativeStatusBarNotificationHolder::new_binder(self, BinderFeatures::default())
    }
}

impl Interface for StatusBarNotificationHolder {}
impl INativeStatusBarNotificationHolder for StatusBarNotificationHolder {
    fn r#get(&self) -> binder::Result<Option<NativeStatusBarNotificationValue>> {
        // Original get first clears mValue, then Binder serializes the returned object. A
        // conversion/transaction failure must not resurrect the same value for a second get.
        self.take()
            .map(|sbn| {
                sbn.to_native_value()
                    .map_err(|error| error.into_binder_status())
            })
            .transpose()
    }
}

impl Drop for StatusBarNotificationHolder {
    fn drop(&mut self) {
        let value = self.value.swap(ptr::null_mut(), Ordering::AcqRel);
        if !value.is_null() {
            drop(unsafe { Arc::from_raw(value) });
        }
    }
}
