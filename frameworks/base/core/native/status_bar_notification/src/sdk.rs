// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/notification/StatusBarNotification.java
// Copyright (C) 2008 The Android Open Source Project

//! Pure Android StatusBarNotification SDK facade; its object, keys and Context stay Framework-owned.

#[cfg(not(native_framework_libcore))]
extern crate self as native_status_bar_notification_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_notification_sdk;

use binder::{binder_impl::Parcel, unstable_api::AsNative};
use native_context_sdk_abi::StatusRef;
use crate::native_notification_sdk::{BorrowedBytes, BorrowedUnits, NotificationLease, NotificationReference};
use native_notification_value_aidl::aidl::android::app::nativenotification::
    NativeStatusBarNotificationValue::NativeStatusBarNotificationValue;
use std::ffi::c_void;

/// Stable original SBN operation table. Its data is opaque outside the producing Framework.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SbnReference {
    /// One owned reference to the original SBN object.
    pub data: *const c_void,
    /// Producer-only retain of that same original object.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Producer-only release of this reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original getKey, borrowed while this reference remains live.
    pub key: unsafe extern "C" fn(*const c_void) -> BorrowedUnits,
    /// Original getPackageName.
    pub package_name: unsafe extern "C" fn(*const c_void) -> BorrowedBytes,
    /// Original getOpPkg.
    pub op_package_name: unsafe extern "C" fn(*const c_void) -> BorrowedBytes,
    /// Original getId.
    pub id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original nullable getTag.
    pub tag: unsafe extern "C" fn(*const c_void) -> BorrowedUnits,
    /// Original getUid.
    pub uid: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original getUserId; the UserHandle's identifier is unchanged.
    pub user_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original getPostTime.
    pub post_time: unsafe extern "C" fn(*const c_void) -> i64,
    /// Original getNotification, transferring one reference to the same mutable Notification.
    pub notification: unsafe extern "C" fn(*const c_void) -> NotificationReference,
}

/// Synchronous constructor result; success transfers exactly one SBN reference.
/// Status borrows the producer only through this call and retains its original local exception.
pub type SbnResult = unsafe extern "C" fn(*mut c_void, *const SbnReference, StatusRef);

/// Opaque original Framework SBN; no key/group-key algorithm, Context cache or value owner is copied.
pub struct StatusBarNotification(SbnReference);
unsafe impl Send for StatusBarNotification {}
unsafe impl Sync for StatusBarNotification {}
impl StatusBarNotification {
    /// Borrows the existing descriptor for one synchronous public API callback.
    pub fn as_reference(&self) -> &SbnReference { &self.0 }
    /// Retains the same SBN received by a callback; no wrapper/value is reconstructed.
    /// # Safety
    /// The descriptor and original producer remain live through this retain.
    pub unsafe fn retain_borrowed(reference: &SbnReference) -> Self {
        (reference.retain)(reference.data); Self(*reference)
    }
    /// Materializes the original typed callback value through the public Parcel constructor.
    /// Only native Parcel/value transport crosses C; no Rust AIDL layout is passed to Framework.
    pub fn from_native_value(value: &NativeStatusBarNotificationValue) -> binder::Result<Self> {
        let mut parcel = Parcel::new();
        parcel.write(value)?;
        unsafe { parcel.set_data_position(0)?; }
        let mut result: Option<binder::Result<SbnReference>> = None;
        unsafe { native_sbn_sdk_from_parcel(parcel.as_native_mut().cast(), receive_sbn,
            (&mut result as *mut Option<binder::Result<SbnReference>>).cast()); }
        result.expect("synchronous SBN Parcel constructor").map(Self)
    }
    /// Original getKey, including all UTF-16 code units in its cached key.
    pub fn key(&self) -> Vec<u16> { unsafe { (self.0.key)(self.0.data).owned() }.expect("SBN getKey") }
    /// Original nonnull getPackageName.
    pub fn package_name(&self) -> String {
        unsafe { (self.0.package_name)(self.0.data).owned() }.expect("SBN getPackageName")
    }
    /// Original getOpPkg.
    pub fn op_package_name(&self) -> String {
        unsafe { (self.0.op_package_name)(self.0.data).owned() }.expect("SBN getOpPkg")
    }
    /// Original getId.
    pub fn id(&self) -> i32 { unsafe { (self.0.id)(self.0.data) } }
    /// Original nullable getTag.
    pub fn tag(&self) -> Option<Vec<u16>> { unsafe { (self.0.tag)(self.0.data).owned() } }
    /// Original getUid.
    pub fn uid(&self) -> i32 { unsafe { (self.0.uid)(self.0.data) } }
    /// Original getUserId.
    pub fn user_id(&self) -> i32 { unsafe { (self.0.user_id)(self.0.data) } }
    /// Original getPostTime.
    pub fn post_time_millis(&self) -> i64 { unsafe { (self.0.post_time)(self.0.data) } }
    /// Original getNotification; the returned reference shares its exact mutable object.
    pub fn notification(&self) -> NotificationLease {
        unsafe { NotificationLease::from_owned_reference((self.0.notification)(self.0.data)) }
    }
    /// ExtServices's public deprecated SBN constructor call after its in-place Notification
    /// build/lighten. This creates only the fresh SBN wrapper, with original pid/score zero.
    pub fn notification_entry_light(&self) -> binder::Result<Self> {
        let package = self.package_name();
        let operation_package = self.op_package_name();
        let id = self.id();
        let tag = self.tag();
        let uid = self.uid();
        let notification = self.notification();
        let user = self.user_id();
        let post_time = self.post_time_millis();
        let mut result: Option<binder::Result<SbnReference>> = None;
        unsafe { native_sbn_sdk_new(BorrowedBytes::from(Some(&package)),
            BorrowedBytes::from(Some(&operation_package)), id, BorrowedUnits::from(tag.as_deref()),
            uid, 0, 0, notification.as_reference(), user, post_time, receive_sbn,
            (&mut result as *mut Option<binder::Result<SbnReference>>).cast()); }
        result.expect("synchronous SBN deprecated constructor").map(Self)
    }
}
impl Clone for StatusBarNotification {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) }
}
impl Drop for StatusBarNotification {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
}

// API: C:android.service.notification.StatusBarNotification#<init>(android.os.Parcel)
unsafe extern "C" fn receive_sbn(output: *mut c_void, reference: *const SbnReference, status: StatusRef) {
    *output.cast::<Option<binder::Result<SbnReference>>>() =
        Some(status.copy_result().map(|()| *reference.as_ref().expect("successful SBN constructor")));
}
extern "C" {
    fn native_sbn_sdk_from_parcel(parcel: *mut c_void, receive: SbnResult, output: *mut c_void);
    fn native_sbn_sdk_new(package: BorrowedBytes, operation_package: BorrowedBytes, id: i32,
        tag: BorrowedUnits, uid: i32, initial_pid: i32, score: i32,
        notification: *const NotificationReference, user_id: i32, post_time: i64,
        receive: SbnResult, output: *mut c_void);
}
