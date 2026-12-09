// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Message.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Message's opaque object boundary. Queue/Binder consumers never cast its state.
#![allow(missing_docs)]
use native_bundle_object_abi::ParcelableReference;
use std::ffi::c_void;

/// The actual object's original toString implementation. It borrows the retained Parcelable
/// reference supplied by that same class owner and emits UTF-16 synchronously; a nonnull result
/// transfers its original CallbackFailure. A null String result emits nothing; a nonnull
/// (including empty) String calls emit. This is not a class/formatter registry.
pub type ObjectToString = unsafe extern "C" fn(
    ParcelableReference, *mut c_void,
    unsafe extern "C" fn(*mut c_void, *const u16, usize),
) -> *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Scalars {
    pub what: i32,
    pub arg1: i32,
    pub arg2: i32,
    pub sending_uid: i32,
    pub work_source_uid: i32,
    pub flags: i32,
    pub when: i64,
}

extern "C" {
    pub fn native_message_obtain() -> *const c_void;
    // Public Message handles root their target Handler; queue/pool references are internal.
    pub fn native_message_retain(message: *const c_void, outward: bool);
    pub fn native_message_release(message: *const c_void, outward: bool);
    pub fn native_message_scalars(message: *const c_void) -> Scalars;
    pub fn native_message_set_what(message: *const c_void, value: i32);
    pub fn native_message_set_arg1(message: *const c_void, value: i32);
    pub fn native_message_set_arg2(message: *const c_void, value: i32);
    pub fn native_message_set_sending_uid(message: *const c_void, value: i32);
    pub fn native_message_set_asynchronous(message: *const c_void, value: bool);
    // data/target inputs are borrowed; returned handles own a reference from their owner.
    pub fn native_message_data(message: *const c_void, create: bool) -> *const c_void;
    pub fn native_message_set_data(message: *const c_void, data: *const c_void);
    pub fn native_message_object(message: *const c_void, output: *mut ParcelableReference) -> *mut c_void;
    pub fn native_message_set_object(message: *const c_void, value: *const ParcelableReference,
        to_string: Option<ObjectToString>, identity: u64);
    pub fn native_message_object_identity(message: *const c_void) -> u64;
    pub fn native_message_check_in_use(message: *const c_void) -> *mut c_void;
    pub fn native_message_target(message: *const c_void) -> *const c_void;
    // Adopts one Handler handle, including when replacing an existing target.
    pub fn native_message_set_target(message: *const c_void, target: *const c_void);
    pub fn native_message_reply_to(message: *const c_void) -> *mut c_void;
    pub fn native_message_set_reply_to(message: *const c_void, binder: *mut c_void);
    // Public recycle's original in-use check; null success or an owned CallbackFailure.
    pub fn native_message_recycle(message: *const c_void) -> *mut c_void;
    pub fn native_message_update_check_recycle(target_sdk: i32);
    // Internal Handler/MessageQueue operations, not public Message methods. prepare adopts
    // a full original Handler reference; mark follows the in-use/quit checks under queue lock.
    pub fn native_message_prepare_enqueue(
        message: *const c_void,
        target: *const c_void,
        work_source_uid: i32,
        asynchronous: bool,
    );
    pub fn native_message_mark_enqueued(message: *const c_void, when: u64);
    // Clears the SAME Message and returns it to the original pool; transfers old field refs
    // for final release outside the queue's extra Rust mutex, never a second Message copy.
    pub fn native_message_recycle_from_queue(message: *const c_void) -> *mut c_void;
    pub fn native_message_release_retired(fields: *mut c_void);
}
