// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationManager.java
// Copyright (C) 2007 The Android Open Source Project

//! NotificationManager's constructor, not NotificationManagerService or notification policy.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use native_application_abi::Reference;
use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::SpIBinder;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

/// Stable callback table shared with the originating Framework client image.
pub mod local_abi;
use local_abi::LocalServiceReference;

// NotificationManager.sService is a per-process static of this original Framework class.
// Absence is not cached: Java getService tries ServiceManager again while sService is null.
static SERVICE: Mutex<ServiceSlot> = Mutex::new(ServiceSlot {
    cached_binder: None, local_interface: None,
});
// One original NotificationManager class service slot: the cached Binder and its optional
// same-process Stub interface are paired here, never independent notification authorities.
struct ServiceSlot {
    cached_binder: Option<SpIBinder>,
    local_interface: Option<LocalService>,
}
extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
}

struct LocalService {
    binder_identity: usize,
    _binder: SpIBinder,
    callback: LocalServiceReference,
}
impl Drop for LocalService {
    fn drop(&mut self) { unsafe { (self.callback.release)(self.callback.data) }; }
}

struct BorrowedLocal(LocalServiceReference);
impl Drop for BorrowedLocal {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
}
fn matching_local(binder: *mut AIBinder) -> Option<BorrowedLocal> {
    let guard = SERVICE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let service = guard.local_interface.as_ref()
        .filter(|service| service.binder_identity == binder as usize)?;
    unsafe { (service.callback.retain)(service.callback.data) };
    Some(BorrowedLocal(service.callback))
}

/// Installs the local interface only for the same Binder NMS publishes through ServiceManager.
/// The callback reference is retained here; the registering NMS holds its own weak-owner lease.
/// # Safety
/// `binder` is one live local NMS Binder; `callback` is a valid immutable callback table.
#[no_mangle]
pub unsafe extern "C" fn native_notification_manager_register_local_service(
    binder: *mut AIBinder, callback: *const LocalServiceReference,
) -> bool {
    if binder.is_null() || callback.is_null() { return false; }
    AIBinder_incStrong(binder);
    let Some(binder_owner) = new_spibinder(binder) else {
        AIBinder_decStrong(binder);
        return false;
    };
    let callback = *callback;
    (callback.retain)(callback.data);
    let previous = {
        let mut guard = SERVICE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.local_interface.replace(LocalService {
            binder_identity: binder as usize, _binder: binder_owner, callback,
        })
    };
    drop(previous);
    true
}

/// Removes only the matching registration. A cached dead Binder remains cached as in Java.
/// # Safety
/// `binder` and `data` are the registration's original identities, not dereferenced pointers.
#[no_mangle]
pub unsafe extern "C" fn native_notification_manager_unregister_local_service(
    binder: *mut AIBinder, data: *const c_void,
) {
    let removed = {
        let mut guard = SERVICE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.local_interface.as_ref().map_or(false, |entry|
            entry.binder_identity == binder as usize && entry.callback.data == data) {
            guard.local_interface.take()
        } else { None }
    };
    drop(removed);
}

/// Return false only when this Binder is not the local NMS; a true return carries the
/// original synchronous callback result (null success or one owned failure lease).
/// # Safety
/// Borrowed strings and `notification` remain valid through the synchronous callback.
#[no_mangle]
#[allow(clippy::too_many_arguments)] // Original enqueue Binder/C ABI parameters.
pub unsafe extern "C" fn native_notification_manager_try_local_enqueue(
    binder: *mut AIBinder, package: *const u8, package_len: usize,
    op_package: *const u8, op_package_len: usize, has_tag: bool,
    tag: *const u8, tag_len: usize, id: i32, notification: *const c_void, user: i32,
    failure: *mut *mut c_void,
) -> bool {
    let Some(local) = matching_local(binder) else { return false; };
    if !failure.is_null() {
        *failure = (local.0.enqueue)(local.0.data, package, package_len, op_package,
            op_package_len, has_tag, tag, tag_len, id, notification, user);
    }
    true
}

/// # Safety
/// Borrowed strings remain valid through the synchronous local NMS callback.
#[no_mangle]
#[allow(clippy::too_many_arguments)] // Original cancel Binder/C ABI parameters.
pub unsafe extern "C" fn native_notification_manager_try_local_cancel(
    binder: *mut AIBinder, package: *const u8, package_len: usize,
    op_package: *const u8, op_package_len: usize, has_tag: bool,
    tag: *const u8, tag_len: usize, id: i32, user: i32, failure: *mut *mut c_void,
) -> bool {
    let Some(local) = matching_local(binder) else { return false; };
    if !failure.is_null() {
        *failure = (local.0.cancel)(local.0.data, package, package_len, op_package,
            op_package_len, has_tag, tag, tag_len, id, user);
    }
    true
}

/// # Safety
/// `channels` points to an array of `native_notification_channel::LocalChannelView` values,
/// not Rust NotificationChannel objects; the originating owner retains all borrowed arrays
/// until the synchronous callback returns.
#[no_mangle]
pub unsafe extern "C" fn native_notification_manager_try_local_create_channels(
    binder: *mut AIBinder, package: *const u8, package_len: usize,
    channels: *const c_void, channel_count: usize, failure: *mut *mut c_void,
) -> bool {
    let Some(local) = matching_local(binder) else { return false; };
    if !failure.is_null() {
        *failure = (local.0.create_channels)(local.0.data, package, package_len,
            channels, channel_count);
    }
    true
}

/// # Safety
/// Borrowed strings remain valid through the synchronous local NMS callback.
#[no_mangle]
pub unsafe extern "C" fn native_notification_manager_try_local_delete_channel(
    binder: *mut AIBinder, package: *const u8, package_len: usize,
    channel: *const u8, channel_len: usize, failure: *mut *mut c_void,
) -> bool {
    let Some(local) = matching_local(binder) else { return false; };
    if !failure.is_null() {
        *failure = (local.0.delete_channel)(local.0.data, package, package_len,
            channel, channel_len);
    }
    true
}

struct NotificationManager {
    _context: Reference,
}
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NotificationManager>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NotificationManager>()));
}

/// Original constructor only assigns mContext. Its Handler parameter is unused; do not
/// allocate/retain one. getService and its static Binder cache are NOT reached by construction.
/// # Safety
/// context is the live original ContextThemeWrapper reference; callbacks retain their owner.
#[no_mangle]
pub unsafe extern "C" fn native_notification_manager_new(context: *const Reference) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(NotificationManager {
        _context: (*context).clone(),
    })).cast(), retain, release ) }
}

/// `NotificationManager.getService`: one owned Binder reference or null. Non-remote lookup
/// failures retain their original producer-owned error lease; this function never invents an
/// empty service, moves Binder authority into the Framework, or caches a null result.
/// # Safety
/// `failure` is an optional writable pointer to one owned CallbackFailure handle.
#[no_mangle]
pub unsafe extern "C" fn native_notification_manager_get_service(
    failure: *mut *mut c_void,
) -> *mut AIBinder {
    if !failure.is_null() { *failure = std::ptr::null_mut(); }
    let cached = SERVICE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
        .cached_binder.clone();
    let service = match cached {
        Some(value) => Some(value),
        None => match native_framework_service_manager::get_service("notification") {
            Ok(Some(value)) => {
                let mut stored = SERVICE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                Some(stored.cached_binder.get_or_insert(value).clone())
            }
            Ok(None) => None,
            Err(error) => {
                if !failure.is_null() {
                    *failure = native_handler_runtime::CallbackFailure::new(error)
                        .into_owned_handle();
                }
                return std::ptr::null_mut();
            }
        },
    };
    service.map_or(std::ptr::null_mut(), |mut service| {
        let raw = service.as_native_mut();
        AIBinder_incStrong(raw);
        raw
    })
}
