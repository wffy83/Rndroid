// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Parcel.java
// Copyright (C) 2006 The Android Open Source Project

//! Original style leaf Parcel operations on the SAME borrowed platform Parcel.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;

pub(super) fn source<'a, 'b>(source: Option<&'a BorrowedParcel<'b>>)
    -> Result<&'a BorrowedParcel<'b>, CallbackFailure> {
    source.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
pub(super) fn destination<'a, 'b>(destination: Option<&'a mut BorrowedParcel<'b>>)
    -> Result<&'a mut BorrowedParcel<'b>, CallbackFailure> {
    destination.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
pub(super) fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
pub(super) fn write_float(parcel: &mut BorrowedParcel<'_>, value: f32) -> Result<(), CallbackFailure> {
    proxy::write_float(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
pub(super) fn write_string(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>)
    -> Result<(), CallbackFailure> {
    proxy::write_string16(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
pub(super) fn read_string(parcel: &BorrowedParcel<'_>) -> Result<Option<Vec<u16>>, CallbackFailure> {
    proxy::read_string16_original(parcel)
}
