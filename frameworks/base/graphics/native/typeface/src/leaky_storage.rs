// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Typeface.java
// Copyright (C) 2006 The Android Open Source Project

//! Original LeakyTypefaceStorage: process-class sLock, permanent sStorage and
//! Typeface.equals-keyed sTypefaceMap. No native pointer is serialized.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Typeface;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

struct Fields {
    storage: Vec<Option<Arc<Typeface>>>,
    // Original Typeface equality is mStyle + native_instance; all actual
    // Typeface constructors have that same class. Null is a distinct map key.
    map: Vec<(Option<(i32, usize)>, i32)>,
}
static STORAGE: Mutex<Fields> = Mutex::new(Fields { storage: Vec::new(), map: Vec::new() });

/// Original writeTypefaceToParcel, on the same platform Parcel.
/// # Safety
/// Non-null Typeface reference is from its original live allocating owner and
/// retained throughout this synchronous call. Parcel is its same live borrow.
pub unsafe fn write(typeface: Option<&Reference>, parcel: Option<&mut BorrowedParcel<'_>>)
    -> Result<(), CallbackFailure> {
    let parcel = parcel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    // Original PID prefix is committed BEFORE sLock/key lookup or any growth.
    proxy::write_int(parcel, std::process::id() as i32)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let mut fields = STORAGE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let face = super::from_reference(typeface.map_or(std::ptr::null(), |value| value))?;
    let key = face.as_ref().map(|face| (face.style, face.native.0.as_ptr() as usize));
    let id = if let Some((_, id)) = fields.map.iter().find(|(candidate, _)| *candidate == key) {
        *id
    } else {
        let id = i32::try_from(fields.storage.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        fields.storage.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        fields.storage.push(face);
        // Original ArrayList.add prefix survives a following ArrayMap.put OOM.
        // A retry can add a second storage entry if the key was never published.
        fields.map.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        fields.map.push((key, id));
        id
    };
    // This write occurs INSIDE original sLock, after real permanent publication.
    proxy::write_int(parcel, id).map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// Original readTypefaceFromParcel: consume BOTH ints before cross-PID null;
/// same PID reads its real original ArrayList entry and preserves checkIndex IOB.
pub fn read(parcel: Option<&BorrowedParcel<'_>>)
    -> Result<Option<Arc<Typeface>>, CallbackFailure> {
    let parcel = parcel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let pid = proxy::read_int(parcel);
    let id = proxy::read_int(parcel);
    if pid != std::process::id() as i32 { return Ok(None); }
    let fields = STORAGE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if id < 0 || id as usize >= fields.storage.len() {
        let length = fields.storage.len();
        drop(fields);
        return Err(native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {id} out of bounds for length {length}").to_utf16_vec())));
    }
    Ok(fields.storage[id as usize].clone())
}
