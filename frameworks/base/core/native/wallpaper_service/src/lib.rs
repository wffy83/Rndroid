// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/service/wallpaper/WallpaperService.java
// Copyright (C) 2009 The Android Open Source Project

//! Original android.service.wallpaper Binder contracts and WallpaperService owner.
//! Its workers/engines belong to this Framework class, not WallpaperManagerService.
//! Selected default Image transactions retain the original ordinals and exceptions.
pub mod service;
pub mod engine;
pub mod connection;
pub mod wrappers;
mod sdk_owner;
mod engine_object;
mod engine_subclass;
mod engine_window;
mod engine_input;
mod engine_surface;
pub use wrappers::WallpaperService;
pub use engine_object::Engine;
pub use engine_subclass::adopt_engine_subclass;
pub use engine_window::WallpaperCommand;
pub use sdk_owner::is_engine_reference_issued;
impl WallpaperService {
    /// Retains only the allocating Framework constructor's own capability.
    /// # Safety
    /// The reference remains live and borrowed until this synchronous retain returns.
    pub unsafe fn from_borrowed_reference(reference: &native_application_abi::Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        sdk_owner::from_borrowed_reference(reference)
    }
}
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::Transaction;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// The same original mutable Rect argument across a true local AIDL invocation.
/// Remote CREATOR reads allocate a new Rect, exactly at readTypedObject.
pub type Rectangle = Arc<Mutex<crate::native_rect::Rect>>;
/// Original checked RemoteException fact, supplied by the true failure producer.
pub struct CallFailure {
    /// Same owned failure, including local unchecked Throwable or diagnostic.
    pub original: CallbackFailure,
    /// Original checked RemoteException membership; not inferred from status/text.
    pub remote_exception: bool,
}
impl CallFailure {
    /// Direct calls retain actual producer membership and the same failure lease.
    pub fn local(original: CallbackFailure) -> Self {
        let remote_exception = native_binder_death::is_remote_callback_failure(&original);
        Self { original, remote_exception }
    }
}
impl From<native_binder_failure_sdk::BinderTransactionFailure> for CallFailure {
    fn from(error: native_binder_failure_sdk::BinderTransactionFailure) -> Self {
        Self { original: error.failure, remote_exception: error.remote_exception }
    }
}
pub(crate) fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    native_binder_death::proxy::write_int(parcel, value)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}
pub(crate) fn write_rect(parcel: &mut BorrowedParcel<'_>, rectangle: Option<&Rectangle>)
    -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(rectangle.is_some()))?;
    if let Some(rectangle) = rectangle {
        let value = *rectangle.lock().unwrap();
        value.write_to_parcel(parcel)?;
    }
    Ok(())
}
pub(crate) fn read_rect(parcel: &BorrowedParcel<'_>) -> Option<Rectangle> {
    (native_binder_death::proxy::read_int(parcel) != 0)
        .then(|| Arc::new(Mutex::new(crate::native_rect::Rect::read_from_parcel(parcel))))
}
pub(crate) fn write_bundle(parcel: &mut BorrowedParcel<'_>,
    bundle: Option<&native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure> {
    // Generated AIDL uses writeTypedObject(Bundle), not Parcel.writeBundle's
    // -1 nullable-length envelope. Nonnull body retains the same Bundle owner.
    write_int(parcel, i32::from(bundle.is_some()))?;
    if let Some(bundle) = bundle {
        native_bundle_object_client::Bundle::write_nullable_typed(parcel, Some(bundle))?;
    }
    Ok(())
}
pub(crate) fn read_bundle(parcel: &BorrowedParcel<'_>)
    -> Result<Option<native_bundle_object_client::Bundle>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { return Ok(None); }
    // Shared BaseBundle CREATOR body preserves actual length/magic/overflow
    // Throwables. No raw Status or APP classifier substitutes that constructor.
    let owner = crate::native_bundle_object::BundleReference::new();
    owner.read_from_parcel(parcel)?;
    Ok(Some(unsafe { native_bundle_object_client::Bundle::from_borrowed(owner.as_owner_reference()) }))
}
pub(crate) fn write_colors(parcel: &mut BorrowedParcel<'_>,
    colors: Option<&Arc<crate::native_wallpaper_colors::WallpaperColors>>) -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(colors.is_some()))?;
    if let Some(colors) = colors { colors.write_to_parcel(parcel)?; }
    Ok(())
}
pub(crate) fn read_colors(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { Ok(None) }
    else { crate::native_wallpaper_colors::WallpaperColors::read_from_parcel(parcel).map(Some) }
}
pub(crate) fn recover(dispatch: &mut Transaction, original: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    match unsafe { native_binder_failure_sdk::recover_callback_failure(
        dispatch.platform_session(), original, reply) } {
        Ok(Ok(())) => { dispatch.finish(data, reply); Ok(()) },
        Ok(Err(status)) => Err(status),
        Err(original) => std::panic::panic_any(original),
    }
}
