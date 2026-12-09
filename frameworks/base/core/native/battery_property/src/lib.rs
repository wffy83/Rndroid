// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete android.os.BatteryProperty.java.
//!
//! Holding table: value / instance scalar / no references or external resource;
//! CREATOR / original class-static value / process lifetime. Parcel arguments
//! borrow the existing real Parcel only for each call. No Health state, service
//! cache, Binder identity or private serialization buffer is introduced.

use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::parcel::Parcel;

/// The original mutable out-parameter used by IBatteryPropertiesRegistrar.
#[derive(Debug)]
pub struct BatteryProperty {
    value_long: i64,
}
impl BatteryProperty {
    /// Original public constructor: the value is Long.MIN_VALUE until filled.
    pub fn new() -> Self {
        Self {
            value_long: i64::MIN,
        }
    }
    /// Original getLong(), with no query, unit conversion or sentinel substitution.
    pub fn get_long(&self) -> i64 {
        self.value_long
    }
    /// Original setLong(), replacing the same caller-owned out-parameter.
    pub fn set_long(&mut self, value: i64) {
        self.value_long = value;
    }
    /// Original private Parcel constructor, used by CREATOR. It reads directly
    /// rather than querying a Health service or creating a second wire envelope.
    fn from_parcel(parcel: &mut Parcel<'_>) -> Self {
        Self {
            value_long: parcel.read_long(),
        }
    }
    /// Original readFromParcel: one value-returning long read, then field assignment.
    /// In particular a short read assigns the native readLong result (zero).
    pub fn read_from_parcel(&mut self, parcel: &mut Parcel<'_>) {
        self.value_long = parcel.read_long();
    }
    /// Original writeToParcel: the long is the entire body. The flags are ignored.
    /// A write failure retains the same Parcel failure and its committed prefix.
    pub fn write_to_parcel(
        &self,
        parcel: &mut Parcel<'_>,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        parcel.write_long(self.value_long)
    }
    /// Original describeContents(): this value contains no Binder or file descriptor.
    pub fn describe_contents(&self) -> i32 {
        0
    }
}
impl Default for BatteryProperty {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> crate::native_parcel_owner::parcelable::Parcelable<Parcel<'a>> for BatteryProperty {
    type Error = CallbackFailure;
    fn describe_contents(&self) -> Result<i32, Self::Error> {
        Ok(BatteryProperty::describe_contents(self))
    }
    fn write_to_parcel(&self, destination: &mut Parcel<'a>, flags: i32) -> Result<(), Self::Error> {
        BatteryProperty::write_to_parcel(self, destination, flags)
    }
}

/// Original Parcelable.Creator<BatteryProperty>; callers cannot create another issuer.
pub struct Creator {
    _identity: u8,
}
/// The original process-lifetime CREATOR object.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Original creator invokes the private Parcel constructor on that same buffer.
    pub fn create_from_parcel(&self, parcel: &mut Parcel<'_>) -> BatteryProperty {
        BatteryProperty::from_parcel(parcel)
    }
    /// Original object array: null entries, allocation before any element constructor.
    pub fn new_array(&self, size: i32) -> Result<Vec<Option<BatteryProperty>>, CallbackFailure> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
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

impl<'a> crate::native_parcel_owner::parcelable::Creator<Parcel<'a>> for Creator {
    type Value = BatteryProperty;
    type Array = Vec<Option<BatteryProperty>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut Parcel<'a>) -> Result<Self::Value, Self::Error> {
        Ok(Creator::create_from_parcel(self, source))
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        Creator::new_array(self, size)
    }
}
