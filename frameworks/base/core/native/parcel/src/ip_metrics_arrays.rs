// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Parcel.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Parcel array reads reached by the Netd Stub, with fallible managed-array storage.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;

/// Original createStringArray allocation before its ordered nullable String reads.
pub fn create_string16_array_original(parcel:&BorrowedParcel<'_>)
    ->Result<Option<Vec<Option<Vec<u16>>>>,CallbackFailure>{
    let count=proxy::read_int(parcel);if count<0{return Ok(None);}
    let mut values=Vec::new();values.try_reserve_exact(count as usize)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count{values.push(proxy::read_string16_original(parcel)?);}Ok(Some(values))
}
