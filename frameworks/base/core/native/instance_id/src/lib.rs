// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.internal.logging.InstanceId Parcelable value.
//! The same clipped immutable identifier crosses the existing session Binder protocol;
//! this value contains no log sequence, registry or alternate session owner.
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;

/// Original immutable InstanceId object.
#[derive(Debug, Eq, PartialEq, Hash)]
pub struct InstanceId(i32);
impl InstanceId {
    /// Original constructor/CREATOR clips the incoming value, including Parcel reads.
    pub fn new(id: i32) -> Self { Self(id.clamp(0, 1 << 20)) }
    /// Original getId.
    pub fn id(&self) -> i32 { self.0 }
    /// Original CREATOR, invoked only after the typed-object presence marker.
    pub fn read(parcel: &BorrowedParcel<'_>) -> Self {
        Self::new(native_binder_death::proxy::read_int(parcel))
    }
    /// Original writeToParcel, retaining the shared Parcel write-failure contract.
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        native_binder_death::proxy::write_int(parcel, self.0)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
