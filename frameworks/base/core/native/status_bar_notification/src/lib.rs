// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/notification/StatusBarNotification.java
// Copyright (C) 2008 The Android Open Source Project

//! `android.service.notification.StatusBarNotification` value on the reached NMS enqueue path.
//! The Notification lease is the very object passed through the same-process Manager Stub;
//! this owner does not copy it or maintain a second notification registry.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_notification::{Notification, NotificationLease, NotificationValueError};
pub(crate) mod log_tag;
mod post_getters;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeStatusBarNotificationValue::NativeStatusBarNotificationValue;
/// Grouping inputs read from the original Notification at SBN construction. They remain
/// separate from SBN's override group key, which is null at the original NMS call site.
#[derive(Clone, Debug)]
pub struct NotificationGrouping {
    /// Nullable Notification.getGroup, as original UTF-16 units.
    pub group: Option<Vec<u16>>,
    /// Nullable Notification.getSortKey; its presence also makes this an app group.
    pub sort_key: Option<Vec<u16>>,
    /// Nullable Notification.getChannelId used only for the `c:` group fallback.
    pub channel_id: Option<Vec<u16>>,
}

/// Original SBN value retained by one NotificationRecord and listener deliveries.
#[derive(Debug)]
pub struct StatusBarNotification {
    /// Posting package name; already checked by NMS before construction.
    pub package_name: String,
    /// Operation package name supplied to the original enqueue entry.
    pub op_package_name: String,
    /// Original notification identifier.
    pub id: i32,
    /// Nullable tag; null becomes the literal `null` only in the derived key.
    pub tag: Option<Vec<u16>>,
    /// Resolved notification UID, distinct from Binder calling UID.
    pub uid: i32,
    /// Original Binder calling PID at enqueue.
    pub initial_pid: i32,
    /// The same mutable Notification object; clones only retain its opaque lease.
    pub notification: NotificationLease,
    /// UserHandle identifier after `ActivityManager.handleIncomingUser`.
    pub user_id: i32,
    /// System.currentTimeMillis at SBN construction, not Builder.creationTime.
    pub post_time_millis: i64,
    /// Nullable override group key assigned later by NMS grouping.
    pub override_group_key: Option<Vec<u16>>,
    /// Original mutable InstanceId object, assigned by NMS after record construction. The
    /// value is already clipped by InstanceIdSequence to [0, 1 << 20].
    instance_id: Option<i32>,
    // Original mContext cache. This is a retained Context lease, never an APP/platform
    // ContextImpl Rust object or another package/resources authority.
    package_context: Option<PackageContext>,
    grouping: NotificationGrouping,
    key: Vec<u16>,
    group_key: Vec<u16>,
}

struct PackageContext(native_application_abi::NotificationBuilderContext);
impl std::fmt::Debug for PackageContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("StatusBarNotification.mContext").finish_non_exhaustive()
    }
}

fn append_text(to: &mut Vec<u16>, value: &str) {
    to.extend(value.encode_utf16());
}
fn append_number(to: &mut Vec<u16>, value: i32) {
    append_text(to, &value.to_string());
}
fn append_separator(to: &mut Vec<u16>) {
    to.push(u16::from(b'|'));
}

impl StatusBarNotification {
    /// Snapshot this exact SBN clone only when the NMS Holder's synchronous get transfers it.
    /// The nested Notification owner performs its original first-marshal PendingIntent side
    /// effect at this point, not at Holder construction or NMS enqueue.
    pub fn to_native_value(
        &self,
    ) -> Result<NativeStatusBarNotificationValue, NotificationValueError> {
        Ok(NativeStatusBarNotificationValue {
            packageName: self.package_name.clone(),
            opPackageName: self.op_package_name.clone(),
            id: self.id,
            tag: self.tag.clone(),
            uid: self.uid,
            initialPid: self.initial_pid,
            notification: self.notification.to_native_value()?,
            userId: self.user_id,
            postTimeMillis: self.post_time_millis,
            overrideGroupKey: self.override_group_key.clone(),
            group: self.grouping.group.clone(),
            sortKey: self.grouping.sort_key.clone(),
            groupingChannelId: self.grouping.channel_id.clone(),
            hasInstanceId: self.instance_id.is_some(),
            instanceId: self.instance_id.unwrap_or(0),
        })
    }

    /// Rebuild the APP-side SBN from its Native typed value. The original constructor derives
    /// key/groupKey afresh; it does not trust a second transported copy of those strings.
    pub fn from_native_value(
        value: &NativeStatusBarNotificationValue,
    ) -> Result<Self, NotificationValueError> {
        let notification = Notification::from_native_value(&value.notification)?;
        let mut result = Self::new(
            value.packageName.clone(),
            value.opPackageName.clone(),
            value.id,
            value.tag.clone(),
            value.uid,
            value.initialPid,
            notification.lease(),
            value.userId,
            NotificationGrouping {
                group: value.group.clone(),
                sort_key: value.sortKey.clone(),
                channel_id: value.groupingChannelId.clone(),
            },
            value.postTimeMillis,
        );
        result.set_override_group_key(value.overrideGroupKey.clone());
        result.set_instance_id(value.hasInstanceId.then_some(value.instanceId));
        Ok(result)
    }
    /// NMS's `new StatusBarNotification(pkg,opPkg,id,tag,uid,pid,notification,user,null,now)`.
    /// The caller supplies grouping fields from that same Notification; absent is not inferred
    /// from a missing Native projection or from the channel name.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        package_name: String,
        op_package_name: String,
        id: i32,
        tag: Option<Vec<u16>>,
        uid: i32,
        initial_pid: i32,
        notification: NotificationLease,
        user_id: i32,
        grouping: NotificationGrouping,
        post_time_millis: i64,
    ) -> Self {
        let mut value = Self {
            package_name,
            op_package_name,
            id,
            tag,
            uid,
            initial_pid,
            notification,
            user_id,
            post_time_millis,
            override_group_key: None,
            instance_id: None,
            package_context: None,
            grouping,
            key: Vec::new(),
            group_key: Vec::new(),
        };
        value.refresh_keys();
        value
    }

    /// `getKey()` retains UTF-16 including any split surrogate in the nullable tag.
    pub fn key(&self) -> &[u16] {
        &self.key
    }
    /// `getGroupKey()` is cached and changes with setOverrideGroupKey.
    pub fn group_key(&self) -> &[u16] {
        &self.group_key
    }
    /// `isAppGroup`: group or sortKey presence, independent of overrideGroupKey.
    pub fn is_app_group(&self) -> bool {
        self.grouping.group.is_some() || self.grouping.sort_key.is_some()
    }

    /// Original isGroup includes the current override in addition to the app's grouping.
    pub fn is_group(&self) -> bool {
        self.override_group_key.is_some() || self.is_app_group()
    }
    /// Original mutator recomputes both cached keys on the same SBN instance.
    pub fn set_override_group_key(&mut self, value: Option<Vec<u16>>) {
        self.override_group_key = value;
        self.refresh_keys();
    }

    /// NMS assigns its real InstanceIdSequence result after creating a new NotificationRecord;
    /// an update retains the previous SBN's InstanceId. Neither branch samples an ID here.
    pub fn set_instance_id(&mut self, value: Option<i32>) {
        self.instance_id = value;
    }
    /// The exact nullable InstanceId value copied by cloneShallow and written to the Parcel.
    pub fn instance_id(&self) -> Option<i32> {
        self.instance_id
    }

    /// Original cloneShallow after Notification.clone()/cloneInto(light). The caller supplies
    /// that *distinct* Notification object; copying the lease of `self.notification` would
    /// preserve the wrong alias and is intentionally not offered as `Clone` on this type.
    pub fn clone_shallow_with_notification(&self, notification: NotificationLease) -> Self {
        let mut copy = Self::new(
            self.package_name.clone(),
            self.op_package_name.clone(),
            self.id,
            self.tag.clone(),
            self.uid,
            self.initial_pid,
            notification,
            self.user_id,
            self.grouping.clone(),
            self.post_time_millis,
        );
        copy.set_override_group_key(self.override_group_key.clone());
        copy.set_instance_id(self.instance_id);
        copy
    }

    /// ExtServices NotificationEntry constructs a fresh SBN after Builder.recoverBuilder has
    /// adopted and lightened the incoming Notification object. This is not SBN.cloneLight:
    /// initialPid and score reset to zero, overrideGroupKey/InstanceId reset to null, while the
    /// new SBN keeps the same rebuilt Notification object and original postTime/user/identity.
    pub fn notification_entry_light(&self) -> Self {
        Self::new(
            self.package_name.clone(),
            self.op_package_name.clone(),
            self.id,
            self.tag.clone(),
            self.uid,
            0,
            self.notification.clone(),
            self.user_id,
            self.grouping.clone(),
            self.post_time_millis,
        )
    }

    /// `StatusBarNotification.clone`: distinct Notification clone, same immutable PendingIntent
    /// Binder and InstanceId values, with recomputed SBN keys.
    pub fn clone_full(&self) -> Self {
        self.clone_shallow_with_notification(self.notification.clone_value(true))
    }

    /// `StatusBarNotification.cloneLight`: Notification.cloneInto(false) followed by the same
    /// SBN shallow constructor/InstanceId assignment. This does not alias the source object.
    pub fn clone_light(&self) -> Self {
        self.clone_shallow_with_notification(self.notification.clone_value(false))
    }

    fn refresh_keys(&mut self) {
        let mut key = Vec::new();
        append_number(&mut key, self.user_id);
        append_separator(&mut key);
        append_text(&mut key, &self.package_name);
        append_separator(&mut key);
        append_number(&mut key, self.id);
        append_separator(&mut key);
        match &self.tag {
            Some(tag) => key.extend_from_slice(tag),
            None => append_text(&mut key, "null"),
        }
        append_separator(&mut key);
        append_number(&mut key, self.uid);
        if let Some(override_key) = self.override_group_key.as_ref() {
            // Notification.isGroupSummary requires both an app group key and the summary bit.
            if self.grouping.group.is_some() && self.notification.flags() & 0x0000_0200 != 0 {
                append_separator(&mut key);
                key.extend_from_slice(override_key);
            }
        }
        self.key = key;
        let mut group_key = Vec::new();
        if let Some(override_key) = self.override_group_key.as_ref() {
            append_number(&mut group_key, self.user_id);
            append_separator(&mut group_key);
            append_text(&mut group_key, &self.package_name);
            append_separator(&mut group_key);
            append_text(&mut group_key, "g:");
            group_key.extend_from_slice(override_key);
        } else if !self.is_app_group() {
            group_key = self.key.clone();
        } else {
            append_number(&mut group_key, self.user_id);
            append_separator(&mut group_key);
            append_text(&mut group_key, &self.package_name);
            append_separator(&mut group_key);
            if let Some(group) = &self.grouping.group {
                append_text(&mut group_key, "g:");
                group_key.extend_from_slice(group);
            } else {
                append_text(&mut group_key, "c:");
                match &self.grouping.channel_id {
                    Some(channel) => group_key.extend_from_slice(channel),
                    None => append_text(&mut group_key, "null"),
                }
            }
        }
        self.group_key = group_key;
    }
}


use binder::binder_impl::BorrowedParcel;
use native_context_sdk_abi::StatusRef;
use crate::native_notification_sdk::{BorrowedBytes, BorrowedUnits, NotificationReference};
use crate::native_status_bar_notification_sdk::{SbnReference, SbnResult};
use std::{ffi::c_void, sync::Arc};

/// Retains the original immutable, unmarshaled SBN for an SDK callback.
pub fn sdk_reference(sbn: Arc<StatusBarNotification>) -> SbnReference {
    SbnReference {
        data: Arc::into_raw(sbn).cast(),
        retain: native_sbn_sdk_retain, release: native_sbn_sdk_release,
        key: native_sbn_sdk_get_key, package_name: native_sbn_sdk_get_package_name,
        op_package_name: native_sbn_sdk_get_op_pkg, id: native_sbn_sdk_get_id,
        tag: native_sbn_sdk_get_tag, uid: native_sbn_sdk_get_uid,
        user_id: native_sbn_sdk_get_user_id, post_time: native_sbn_sdk_get_post_time,
        notification: native_sbn_sdk_get_notification,
    }
}
unsafe fn sdk_constructor_result(result: binder::Result<StatusBarNotification>,
    receive: SbnResult, output: *mut c_void) {
    match result {
        Ok(value) => receive(output, &sdk_reference(Arc::new(value)), StatusRef::OK),
        Err(error) => receive(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}

/// Original public Parcel constructor at the typed Native wire boundary.
///
/// # Safety
/// Parcel and synchronous result/output remain live; success transfers one original SBN.
/// Only the Native AParcel layout, not Rust AIDL or container layout, is read across C.
// API: C:android.service.notification.StatusBarNotification#<init>(android.os.Parcel)
#[no_mangle]
pub unsafe extern "C" fn native_sbn_sdk_from_parcel(parcel: *mut c_void, receive: SbnResult,
    output: *mut c_void) {
    let result = BorrowedParcel::from_raw(parcel.cast())
        .ok_or_else(|| native_binder_failure_sdk::callback_failure_to_status(
            native_context_sdk::null_pointer_failure()))
        .and_then(|parcel| {
            let value: NativeStatusBarNotificationValue = parcel.read()?;
            StatusBarNotification::from_native_value(&value)
                .map_err(NotificationValueError::into_binder_status)
        });
    sdk_constructor_result(result, receive, output);
}

/// Reached deprecated public constructor, retaining its exact supplied Notification.
/// A null opPkg has no current typed-wire consumer/model and remains an explicit P2 failure;
/// this finite path projection is not complete API coverage.
///
/// # Safety
/// Nullable text backings, borrowed Notification table and synchronous result remain live.
/// Success transfers one fresh SBN; failure transfers no reference.
// API: C:android.service.notification.StatusBarNotification#<init>(String,String,int,String,int,int,int,android.app.Notification,android.os.UserHandle,long)
#[no_mangle]
pub unsafe extern "C" fn native_sbn_sdk_new(package: BorrowedBytes, operation_package: BorrowedBytes,
    id: i32, tag: BorrowedUnits, uid: i32, initial_pid: i32, _score: i32,
    notification: *const NotificationReference, user_id: i32, post_time: i64,
    receive: SbnResult, output: *mut c_void) {
    // Preserve the original null-pkg check before the null-Notification check. The separate
    // unpaired nullable opPkg branch is reached only after both original checks succeeded.
    let result = if !package.present || notification.is_null() {
        Err(native_binder_failure_sdk::callback_failure_to_status(
            native_context_sdk::null_pointer_failure()))
    } else if !operation_package.present {
        Err(native_binder_failure_sdk::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "StatusBarNotification null opPkg has no paired Native typed-value consumer"))))
    } else {
        let package = package.owned().expect("non-null package checked");
        let reference = &*notification;
        (reference.retain)(reference.data);
        let notification = NotificationLease::from_owned_reference(*reference);
        let grouping = notification.read_view(|view| NotificationGrouping {
            group: view.group_key.owned(), sort_key: view.sort_key.owned(),
            channel_id: view.channel_id.owned().map(|text| text.to_utf16_vec()),
        });
        Ok(StatusBarNotification::new(package, operation_package.owned().expect("nonnull opPkg branch"),
            id, tag.owned(), uid, initial_pid, notification, user_id, grouping, post_time))
    };
    sdk_constructor_result(result, receive, output);
}

/// Retains the original constructed SBN object, never an APP-side field copy.
///
/// # Safety
/// Data is the live original SBN reference returned by a constructor.
// API: C:android.service.notification.StatusBarNotification#<init>(android.os.Parcel)
unsafe extern "C" fn native_sbn_sdk_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<StatusBarNotification>());
}
/// Releases one original SBN constructor reference.
///
/// # Safety
/// Data owns one retained original SBN reference.
// API: C:android.service.notification.StatusBarNotification#<init>(android.os.Parcel)
unsafe extern "C" fn native_sbn_sdk_release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<StatusBarNotification>()));
}

/// Original StatusBarNotification.getKey(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getKey()
unsafe extern "C" fn native_sbn_sdk_get_key(data: *const c_void) -> BorrowedUnits {
    BorrowedUnits::from(Some((*data.cast::<StatusBarNotification>()).key()))
}

/// Original StatusBarNotification.getPackageName(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getPackageName()
unsafe extern "C" fn native_sbn_sdk_get_package_name(data: *const c_void) -> BorrowedBytes {
    BorrowedBytes::from(Some(&(*data.cast::<StatusBarNotification>()).package_name))
}

/// Original StatusBarNotification.getOpPkg(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getOpPkg()
unsafe extern "C" fn native_sbn_sdk_get_op_pkg(data: *const c_void) -> BorrowedBytes {
    BorrowedBytes::from(Some(&(*data.cast::<StatusBarNotification>()).op_package_name))
}

/// Original StatusBarNotification.getId(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getId()
unsafe extern "C" fn native_sbn_sdk_get_id(data: *const c_void) -> i32 {
    (*data.cast::<StatusBarNotification>()).id
}

/// Original StatusBarNotification.getTag(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getTag()
unsafe extern "C" fn native_sbn_sdk_get_tag(data: *const c_void) -> BorrowedUnits {
    BorrowedUnits::from((*data.cast::<StatusBarNotification>()).tag.as_deref())
}

/// Original StatusBarNotification.getUid(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getUid()
unsafe extern "C" fn native_sbn_sdk_get_uid(data: *const c_void) -> i32 {
    (*data.cast::<StatusBarNotification>()).uid
}

/// Original StatusBarNotification.getUserId(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getUserId()
unsafe extern "C" fn native_sbn_sdk_get_user_id(data: *const c_void) -> i32 {
    (*data.cast::<StatusBarNotification>()).user_id
}

/// Original StatusBarNotification.getPostTime(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getPostTime()
unsafe extern "C" fn native_sbn_sdk_get_post_time(data: *const c_void) -> i64 {
    (*data.cast::<StatusBarNotification>()).post_time_millis
}

/// Original StatusBarNotification.getNotification(); its object remains owned by Framework.
///
/// # Safety
/// Data is borrowed from a live original SBN reference; returned views borrow that reference.
// API: M:android.service.notification.StatusBarNotification#getNotification()
unsafe extern "C" fn native_sbn_sdk_get_notification(data: *const c_void) -> NotificationReference {
    (*data.cast::<StatusBarNotification>()).notification.sdk_reference()
}
