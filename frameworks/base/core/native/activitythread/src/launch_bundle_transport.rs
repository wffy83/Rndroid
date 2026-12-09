// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Bundle/PersistableBundle's original Parcel bodies inside the existing ParcelableHolder.
//! This private ApplicationThread carrier preserves Binder/FD objects, not marshall() bytes
//! or a second Bundle map. Writers run before the Binder send and keep their owned failure.
use binder::{binder_impl::{BorrowedParcel, Parcel, ParcelableMetadata, Stability},
    Parcelable, ParcelableHolder, StatusCode};
use crate::native_bundle_object::BundleReference;
#[cfg(native_framework_libcore)]
use crate::native_persistable_bundle::PersistableBundle;
#[cfg(not(native_framework_libcore))]
use native_persistable_bundle_client::PersistableBundle;
use crate::native_intent::ParcelledIntent;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
    NativeProfilerInfo::NativeProfilerInfo;
use std::sync::Arc;

/// Owner writer failures remain different from native Parcel allocation/write failures.
#[derive(Debug)]
pub enum BundleTransportError {
    /// Full original Parcelable callback failure, with its actual cause/readout lease.
    Original(native_handler_runtime::CallbackFailure),
    /// Native Parcel transport failure, not a manufactured Android exception class.
    Parcel(StatusCode),
}
impl From<StatusCode> for BundleTransportError {
    fn from(error: StatusCode) -> Self { Self::Parcel(error) }
}
// Only the creator is invoked for these two private views. Serializers below build the
// Holder's retained Parcel directly, so no failure-carrying Bundle writer goes through
// Parcelable::write_to_parcel's StatusCode-only return or drops an original Throwable.
#[derive(Default)]
struct BundleRead(Option<BundleReference>);
impl std::fmt::Debug for BundleRead {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("BundleRead").field("present", &self.0.is_some()).finish()
    }
}
impl ParcelableMetadata for BundleRead {
    fn get_descriptor() -> &'static str { "android.os.Bundle" }
}
impl Parcelable for BundleRead {
    fn write_to_parcel(&self, _parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        Err(StatusCode::INVALID_OPERATION)
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        self.0 = BundleReference::read_nullable_status(parcel)?;
        Ok(())
    }
}
#[derive(Default)]
struct CoreBundleRead(Option<crate::native_bundle::Bundle>);
impl std::fmt::Debug for CoreBundleRead {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("CoreBundleRead").field("present", &self.0.is_some()).finish()
    }
}
impl ParcelableMetadata for CoreBundleRead {
    fn get_descriptor() -> &'static str { "android.os.Bundle" }
}
impl Parcelable for CoreBundleRead {
    fn write_to_parcel(&self, _parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        Err(StatusCode::INVALID_OPERATION)
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        self.0 = crate::native_bundle::Bundle::read_nullable(parcel)?;
        Ok(())
    }
}
#[derive(Default, Debug)]
struct PersistableRead(Option<PersistableBundle>);
impl ParcelableMetadata for PersistableRead {
    fn get_descriptor() -> &'static str { "android.os.PersistableBundle" }
}
impl Parcelable for PersistableRead {
    fn write_to_parcel(&self, _parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        Err(StatusCode::INVALID_OPERATION)
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        self.0 = PersistableBundle::read_nullable(parcel)?;
        Ok(())
    }
}

fn encoded_holder(descriptor: &str,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), BundleTransportError>)
    -> Result<ParcelableHolder, BundleTransportError> {
    let mut parcel = Parcel::new();
    parcel.write(&Stability::Local)?;
    let size_position = parcel.get_data_position();
    parcel.write(&0i32)?;
    let body_start = parcel.get_data_position();
    parcel.write(descriptor)?;
    write(&mut parcel.borrowed())?;
    let body_end = parcel.get_data_position();
    // Both positions came from this same live Parcel. Rewriting the Holder length does
    // not recreate the body or translate any Binder/FD object into a numeric substitute.
    unsafe { parcel.set_data_position(size_position)?; }
    parcel.write(&(body_end - body_start))?;
    unsafe { parcel.set_data_position(0)?; }
    let mut holder = ParcelableHolder::new(Stability::Local);
    holder.read_from_parcel(parcel.borrowed_ref())?;
    Ok(holder)
}

/// Same resident Bundle body's original writer, without an internal SDK C roundtrip.
pub fn resident_bundle_to_holder(value: &BundleReference)
    -> Result<ParcelableHolder, BundleTransportError> {
    encoded_holder(BundleRead::get_descriptor(), |parcel|
        BundleReference::write_nullable(parcel, Some(value))
            .map_err(BundleTransportError::Original))
}
/// The original platform Bundle CREATOR, keeping its lazy received Parcel.
/// The BaseBundle payload and actual mutable Bundle object each have one owner.
pub fn resident_bundle_from_holder(value: &ParcelableHolder)
    -> Result<Option<BundleReference>, StatusCode> {
    let value = value.get_parcelable::<CoreBundleRead>()?;
    Ok(value.and_then(|value| value.0.clone())
        .map(BundleReference::from_parcelled))
}
/// Create one lazy Bundle from its retained original Parcel; empty Holder means null.
pub fn bundle_from_holder(value: &ParcelableHolder) -> Result<Option<BundleReference>, StatusCode> {
    let value = value.get_parcelable::<BundleRead>()?;
    Ok(value.and_then(|value| value.0.clone()))
}
/// Original ActivityOptions.toBundle value, written by the same Bundle owner.
pub fn core_bundle_to_holder(value: &crate::native_bundle::Bundle)
    -> Result<ParcelableHolder, BundleTransportError> {
    encoded_holder(CoreBundleRead::get_descriptor(), |parcel|
        crate::native_bundle::Bundle::write_nullable(parcel, Some(value))
            .map_err(BundleTransportError::from))
}
/// Read the options Bundle before its original ActivityOptions constructor runs.
pub fn core_bundle_from_holder(value: &ParcelableHolder)
    -> Result<crate::native_bundle::Bundle, StatusCode> {
    value.get_parcelable::<CoreBundleRead>()?.and_then(|value| value.0.clone())
        .ok_or(StatusCode::BAD_VALUE)
}
/// Original nullable PersistableBundle body, with no scalar-map reconstruction.
pub fn persistable_to_holder(value: Option<&PersistableBundle>)
    -> Result<ParcelableHolder, BundleTransportError> {
    match value {
        None => Ok(ParcelableHolder::new(Stability::Local)),
        Some(value) => encoded_holder(PersistableRead::get_descriptor(), |parcel|
            PersistableBundle::write_nullable(parcel, Some(value))
                .map_err(BundleTransportError::from)),
    }
}
/// Create the original PersistableBundle through its allocating owner's existing reader.
pub fn persistable_from_holder(value: &ParcelableHolder)
    -> Result<Option<PersistableBundle>, StatusCode> {
    let value = value.get_parcelable::<PersistableRead>()?;
    Ok(value.and_then(|value| value.0.clone()))
}

#[derive(Default, Debug)]
struct IntentRead(ParcelledIntent);
impl ParcelableMetadata for IntentRead {
    fn get_descriptor() -> &'static str { "android.content.Intent" }
}
impl Parcelable for IntentRead {
    fn write_to_parcel(&self, _parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        Err(StatusCode::INVALID_OPERATION)
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        self.0.read_from_parcel(parcel)
    }
}
/// Write the full original Intent, not the old service resolution-only projection.
pub fn intent_to_holder(value: &ParcelledIntent)
    -> Result<ParcelableHolder, BundleTransportError> {
    encoded_holder(IntentRead::get_descriptor(), |parcel|
        value.write_to_parcel(parcel).map_err(BundleTransportError::from))
}
/// Retain the full newly-created Intent value with its original received local flags.
pub fn intent_from_holder(value: &ParcelableHolder) -> Result<ParcelledIntent, StatusCode> {
    value.get_parcelable::<IntentRead>()?.map(|value| value.0.clone())
        .ok_or(StatusCode::BAD_VALUE)
}

#[derive(Default, Debug)]
struct ProfilerRead(Option<Arc<NativeProfilerInfo>>);
impl ParcelableMetadata for ProfilerRead {
    fn get_descriptor() -> &'static str { "android.app.ProfilerInfo" }
}
impl Parcelable for ProfilerRead {
    fn write_to_parcel(&self, _parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        Err(StatusCode::INVALID_OPERATION)
    }
    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        // Move the already-owned descriptor from this original Parcel read into the one
        // retained value. Queuing clones the Arc, not the File, and does not dup its FD.
        self.0 = Some(Arc::new(parcel.read::<NativeProfilerInfo>()?));
        Ok(())
    }
}
/// Keep ProfilerInfo's nullable owned descriptor in the same retained Parcel object table.
pub fn profiler_to_holder(value: &NativeProfilerInfo)
    -> Result<ParcelableHolder, BundleTransportError> {
    encoded_holder(ProfilerRead::get_descriptor(), |parcel|
        parcel.write(value).map_err(BundleTransportError::from))
}
/// Transfer the read value's same strong root to the queued launch; no FD duplication.
pub fn profiler_from_holder(value: &ParcelableHolder)
    -> Result<Arc<NativeProfilerInfo>, StatusCode> {
    value.get_parcelable::<ProfilerRead>()?.and_then(|value| value.0.clone())
        .ok_or(StatusCode::BAD_VALUE)
}
