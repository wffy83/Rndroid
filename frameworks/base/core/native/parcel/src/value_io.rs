// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Parcelable.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original Parcel scalar/String calls used by Framework Parcelable owners.
//! This module owns no buffer, cursor, helper, handle table or codec. A caller
//! supplies its same real Parcel; the default Binder view borrows native storage.

#[cfg(not(native_framework_libcore))]
extern crate self as native_parcel_value_io;

/// Original Parcelable and Creator declarations, with no buffer/state or type resolver.
pub mod parcelable;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;

/// Original value-returning Parcel reads and fallible String read.
pub trait Read {
    /// Parcel.readInt, including its native short-read value and cursor.
    fn read_int(&mut self) -> i32;
    /// Parcel.readLong.
    fn read_long(&mut self) -> i64;
    /// Parcel.readFloat.
    fn read_float(&mut self) -> f32;
    /// Parcel.readString through the same instance's helper.
    fn read_string(&mut self) -> binder::Result<Option<Vec<u16>>>;
}
/// Original Parcel writes; a failure leaves the committed prefix in that Parcel.
pub trait Write {
    /// Parcel.writeInt.
    fn write_int(&mut self, value: i32) -> binder::Result<()>;
    /// Parcel.writeLong.
    fn write_long(&mut self, value: i64) -> binder::Result<()>;
    /// Parcel.writeFloat.
    fn write_float(&mut self, value: f32) -> binder::Result<()>;
    /// Parcel.writeString through the same instance's helper.
    fn write_string(&mut self, value: Option<&[u16]>) -> binder::Result<()>;
}
// Binder's incoming/outgoing Parcel has the original default helper. This is a
// borrowed view of that same native storage, not another Parcelable codec.
impl Read for &BorrowedParcel<'_> {
    fn read_int(&mut self) -> i32 {
        proxy::read_int(self)
    }
    fn read_long(&mut self) -> i64 {
        proxy::read_long(self)
    }
    fn read_float(&mut self) -> f32 {
        proxy::read_float(self)
    }
    fn read_string(&mut self) -> binder::Result<Option<Vec<u16>>> {
        proxy::read_string16_original(self)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
impl Write for BorrowedParcel<'_> {
    fn write_int(&mut self, value: i32) -> binder::Result<()> {
        proxy::write_int(self, value)
    }
    fn write_long(&mut self, value: i64) -> binder::Result<()> {
        proxy::write_long(self, value)
    }
    fn write_float(&mut self, value: f32) -> binder::Result<()> {
        proxy::write_float(self, value)
    }
    fn write_string(&mut self, value: Option<&[u16]>) -> binder::Result<()> {
        proxy::write_string16(self, value)
    }
}
