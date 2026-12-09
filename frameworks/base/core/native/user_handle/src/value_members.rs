// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! Remaining original UserHandle scalar, List and Parcelable members.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_user_handle};
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{handle, initialize_statics, new, of, UserHandle};
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_value_io::{Read, Write};
use std::sync::{Arc, Mutex};

/// Original getUserHandleForUid; the result retains the actual of() cache object.
pub fn get_user_handle_for_uid(uid: i32) -> Result<Arc<UserHandle>, CallbackFailure> {
    of(native_user_handle::get_user_id(uid))
}
/// Original isIsolated performs its positive-UID check before Process.isIsolated.
pub fn is_isolated(uid: i32) -> bool {
    uid > 0 && native_process_uid::is_isolated_uid(uid)
}
/// Original getCallingUserId reads the current Binder caller, never process UID.
pub fn get_calling_user_id() -> i32 {
    native_user_handle::get_user_id(native_binder_process::calling_uid() as i32)
}
/// Original getCallingAppId uses the SAME Binder transaction identity.
pub fn get_calling_app_id() -> i32 {
    native_user_handle::get_app_id(native_binder_process::calling_uid() as i32)
}
/// Original myUserId reads Process.myUid, never Binder identity.
pub fn my_user_id() -> i32 {
    native_user_handle::get_user_id(native_process_uid::my_uid())
}

/// The actual ordered Native list returned by toUserHandles. Its mutable
/// elements retain the same cached/allocated handles. Java Object-valued
/// ArrayList/class-admission packaging is retired; no external Native consumer
/// needs that packaging or its list-object identity. Rust callers may mutate
/// this same Vec, and fromUserHandles still performs separate live size/get.
pub type UserHandleList = Mutex<Vec<Option<Arc<UserHandle>>>>;
/// Original reserve-before-of and source-order conversion, represented by Vec.
pub fn to_user_handles(user_ids: Option<&[i32]>) -> Result<Arc<UserHandleList>, CallbackFailure> {
    initialize_statics()?;
    let ids = user_ids.ok_or_else(|| {
        native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to get length of null array"
                .encode_utf16()
                .collect::<Vec<_>>(),
        ))
    })?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(ids.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for &id in ids {
        values.push(Some(of(id)?));
    }
    Ok(Arc::new(Mutex::new(values)))
}
/// Original fromUserHandles: size/new int[] once, then live get/getIdentifier
/// at each index. The Native trait carries actual typed handles; no Class
/// object, layout-prefix cast, or erased Java Object list is reconstructed.
pub fn from_user_handles(users: Option<&dyn UserHandles>) -> Result<Vec<i32>, CallbackFailure> {
    initialize_statics()?;
    let users = users.ok_or_else(|| {
        native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to invoke interface method 'int java.util.List.size()' on a null object reference"
            .encode_utf16().collect::<Vec<_>>()))
    })?;
    let size = users.size()?;
    if size < 0 {
        let message = native_core_oj::native_integer_sdk_owner::decimal_string(size)?;
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &message,
        )));
    }
    let mut ids = Vec::new();
    ids.try_reserve_exact(size as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    ids.resize(size as usize, 0);
    for index in 0..size {
        let value = users.get(index)?;
        let value=value.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'int android.os.UserHandle.getIdentifier()' on a null object reference"
                .encode_utf16().collect::<Vec<_>>())))?;
        ids[index as usize] = value.identifier;
    }
    Ok(ids)
}

/// The original List<UserHandle> two virtual calls, retaining the actual
/// typed element. This owns no List, slots, algorithm or monitor;
/// custom List owners supply their original size/get callbacks and failures.
pub trait UserHandles {
    /// Original List.size, including a failure from an actual overriding owner.
    fn size(&self) -> Result<i32, CallbackFailure>;
    /// Original live List.get, with its nullable original element loan.
    fn get(&self, index: i32) -> Result<Option<Arc<UserHandle>>, CallbackFailure>;
}
impl UserHandles for UserHandleList {
    fn size(&self) -> Result<i32, CallbackFailure> {
        Ok(self
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as i32)
    }
    fn get(&self, index: i32) -> Result<Option<Arc<UserHandle>>, CallbackFailure> {
        let values = self
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = values.get(index as usize).cloned().ok_or(values.len());
        drop(values);
        result.map_err(|length| {
            native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index: {index}, Size: {length}")
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))
        })
    }
}

/// Original parseUserArg: special String values, then only NFE is replaced by
/// IAE("Bad user number: " + arg). The first failure stays owned through catch.
pub fn parse_user_arg(arg: Option<&[u16]>) -> Result<i32, CallbackFailure> {
    initialize_statics()?;
    if arg == Some(&[97, 108, 108][..]) {
        return Ok(native_user_handle::USER_ALL);
    }
    if arg == Some(&[99, 117, 114, 114, 101, 110, 116][..]) || arg == Some(&[99, 117, 114][..]) {
        return Ok(native_user_handle::USER_CURRENT);
    }
    match native_core_oj::native_integer_sdk_owner::parse_int(arg) {
        Ok(value) => Ok(value),
        Err(cause)
            if native_throwable_sdk::has_catch_membership(
                &cause,
                native_throwable_sdk::CatchMembership::NumberFormat,
            ) =>
        {
            let mut message = Vec::new();
            let arg = arg.unwrap_or(&[110, 117, 108, 108]);
            message
                .try_reserve_exact(17usize.saturating_add(arg.len()))
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            message.extend("Bad user number: ".encode_utf16());
            message.extend_from_slice(arg);
            let original = native_throwable_sdk::illegal_argument_message(Some(&message));
            drop(cause);
            Err(original)
        }
        Err(original) => Err(original),
    }
}

impl UserHandle {
    /// Original UserHandle(Parcel) always creates a fresh handle, including
    /// USER_NULL. Initialization precedes the first read, as in the Java ctor.
    pub fn from_parcel(parcel: &mut impl Read) -> Result<Arc<Self>, CallbackFailure> {
        initialize_statics()?;
        Ok(handle(parcel.read_int()))
    }
    /// Original single-int body; flags are ignored and failures stay original.
    pub fn write_to_parcel(&self, parcel: &mut impl Write, _flags: i32) -> binder::Result<()> {
        parcel.write_int(self.identifier)
    }
}
/// Original nullable static writeToParcel, with USER_NULL as its single-int tag.
pub fn write_to_parcel(value: Option<&UserHandle>, parcel: &mut impl Write) -> binder::Result<()> {
    initialize_statics().map_err(native_binder_failure_sdk::callback_failure_to_status)?;
    match value {
        Some(value) => value.write_to_parcel(parcel, 0),
        None => parcel.write_int(native_user_handle::USER_NULL),
    }
}
/// Original static readFromParcel returns null or a fresh object, never of().
pub fn read_from_parcel(
    parcel: &mut impl Read,
) -> Result<Option<Arc<UserHandle>>, CallbackFailure> {
    initialize_statics()?;
    let id = parcel.read_int();
    if id == native_user_handle::USER_NULL {
        Ok(None)
    } else {
        new(id).map(Some)
    }
}
/// Immutable original anonymous Parcelable.Creator; no new handle/cache owner.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Original CREATOR intentionally uses of(), unlike the public Parcel ctor.
    pub fn create_from_parcel(
        &self,
        parcel: &mut impl Read,
    ) -> Result<Arc<UserHandle>, CallbackFailure> {
        initialize_statics()?;
        of(parcel.read_int())
    }
    /// Original nullable reference array and negative-size/OOME ordering.
    pub fn new_array(&self, size: i32) -> Result<Vec<Option<Arc<UserHandle>>>, CallbackFailure> {
        initialize_statics()?;
        if size < 0 {
            let message = native_core_oj::native_integer_sdk_owner::decimal_string(size)?;
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &message,
            )));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(size as usize, || None);
        Ok(values)
    }
}
