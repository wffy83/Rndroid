// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 wallpaper Binder wire reached by FallbackHome.
//!
//! This uses the original Java AIDL descriptor and transaction numbers. It is not a new
//! wallpaper authority or a replacement service protocol. The color object is read in full
//! even though FallbackHome subsequently observes only `getColorHints()`.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, Parcel, FIRST_CALL_TRANSACTION};
use binder::{SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
use native_binder_failure_sdk as failure;
use crate::native_bundle_object::BundleReference;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_file_descriptor::ParcelFileDescriptor;
use crate::native_rect::Rect;
use std::sync::Arc;

const DESCRIPTOR: &str = "android.app.IWallpaperManager";
const SET_WALLPAPER_FILE: u32 = FIRST_CALL_TRANSACTION;
const GET_COLORS: u32 = FIRST_CALL_TRANSACTION + 21;
const GET_FILE_WITH_FEATURE: u32 = FIRST_CALL_TRANSACTION + 4;
const GET_WALLPAPER_ID: u32 = FIRST_CALL_TRANSACTION + 5;
const IS_SUPPORTED: u32 = FIRST_CALL_TRANSACTION + 17;
const IS_STATIC: u32 = FIRST_CALL_TRANSACTION + 32;
const CLEAR: u32 = FIRST_CALL_TRANSACTION + 9;
const GET_INFO_WITH_FLAGS: u32 = FIRST_CALL_TRANSACTION + 7;
const LOCKSCREEN_LIVE_ENABLED: u32 = FIRST_CALL_TRANSACTION + 33;
const REGISTER_COLORS: u32 = FIRST_CALL_TRANSACTION + 24;
const UNREGISTER_COLORS: u32 = FIRST_CALL_TRANSACTION + 25;
const SET_DIMENSION_HINTS:u32=FIRST_CALL_TRANSACTION+11;
const GET_WIDTH_HINT:u32=FIRST_CALL_TRANSACTION+12;
const GET_HEIGHT_HINT:u32=FIRST_CALL_TRANSACTION+13;

/// Original display-specific getWidthHint; no current display substitution.
pub fn width_hint(service:&SpIBinder,display:i32)->binder::Result<i32>{dimension_hint(service,display,GET_WIDTH_HINT)}
/// Original display-specific getHeightHint.
pub fn height_hint(service:&SpIBinder,display:i32)->binder::Result<i32>{dimension_hint(service,display,GET_HEIGHT_HINT)}
fn dimension_hint(service:&SpIBinder,display:i32,code:u32)->binder::Result<i32>{
    let reply=proxy::transact_with_descriptor_typed(service,&DESCRIPTOR.to_utf16_vec(),
        code,0,true,|mut data|proxy::write_int(&mut data,display))?;
    let reply=parcel_result(reply)?;proxy::read_exception(reply.borrowed_ref())?;
    Ok(proxy::read_int(reply.borrowed_ref()))
}
/// Original synchronous setDimensionHints, preserving package/display ordering.
pub fn set_dimension_hints(service:&SpIBinder,width:i32,height:i32,package:Option<&str>,display:i32)
    ->binder::Result<()>{
    let reply=proxy::transact_with_descriptor_typed(service,&DESCRIPTOR.to_utf16_vec(),
        SET_DIMENSION_HINTS,0,true,|mut data|{
            proxy::write_int(&mut data,width)?;proxy::write_int(&mut data,height)?;
            proxy::write_string16(&mut data,package.map(|package|package.to_utf16_vec()).as_deref())?;
            proxy::write_int(&mut data,display)
        })?;
    let reply=parcel_result(reply)?;proxy::read_exception(reply.borrowed_ref())
}

/// The original shared WallpaperColors object. A remote Parcelable CREATOR
/// constructs it; a true local callback keeps this same immutable allocation.
pub type WallpaperColors = std::sync::Arc<crate::native_wallpaper_colors::WallpaperColors>;

fn parcel_result(reply: proxy::Reply) -> binder::Result<Parcel> {
    // The unversioned Java AIDL proxy has no default implementation. It calls
    // readException on the returned Parcel even when transact reports false;
    // `handled` is not an extra preflight exception at this callsite.
    reply
        .parcel
        .ok_or_else(|| Status::from(StatusCode::FAILED_TRANSACTION))
}

/// Inputs to IWallpaperManager.setWallpaper in API 34.
pub struct WallpaperWriteRequest<'a> {
    /// Optional resource name, retaining its original UTF-16 units.
    pub name: Option<&'a [u16]>,
    /// Context operation package used by the service's policy checks.
    pub calling_package: Option<&'a str>,
    /// Optional display crop relative to the source image.
    pub crop_hint: Option<Rect>,
    /// Whether this image is eligible for backup.
    pub allow_backup: bool,
    /// The original wallpaper destination flags.
    pub which: i32,
    /// Existing IWallpaperManagerCallback for completion after persistence.
    pub completion: Option<&'a SpIBinder>,
    /// User resolved by the original service under the caller's identity.
    pub user: i32,
}

/// Opens the original service-owned image destination and reads the OUT Bundle.
/// The caller writes and closes the returned descriptor to start image processing.
pub fn set_wallpaper_file(service: &SpIBinder, request: WallpaperWriteRequest<'_>,
    extras: &BundleReference) -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
    let mut result = failure::transact_with_descriptor(service, &DESCRIPTOR.to_utf16_vec(),
        SET_WALLPAPER_FILE, 0, true, |mut parcel| {
            failure::write_string(&mut parcel, request.name)?;
            let package = request.calling_package.map(|package| package.to_utf16_vec());
            failure::write_string(&mut parcel, package.as_deref())?;
            failure::write_int(&mut parcel, i32::from(request.crop_hint.is_some()))?;
            if let Some(crop) = request.crop_hint {
                crop.write_to_parcel(&mut parcel)?;
            }
            failure::write_int(&mut parcel, i32::from(request.allow_backup))?;
            failure::write_int(&mut parcel, request.which)?;
            failure::write_strong_binder(&mut parcel, request.completion)?;
            failure::write_int(&mut parcel, request.user)
        }).map_err(|error| error.failure)?;
    let parcel = result.parcel.as_mut().ok_or_else(||
        failure::status_to_callback_failure(StatusCode::FAILED_TRANSACTION.into()))?;
    failure::read_exception(parcel.borrowed_ref()).map_err(|error| error.failure)?;
    let descriptor = if proxy::read_int(parcel.borrowed_ref()) == 0 {
        None
    } else {
        Some(ParcelFileDescriptor::read_from_parcel(parcel.borrowed())?)
    };
    if proxy::read_int(parcel.borrowed_ref()) != 0 {
        extras.read_from_parcel(parcel.borrowed_ref())?;
    }
    Ok(descriptor)
}

/// Same original synchronous file query, including mutation of the caller's
/// actual OUT Bundle after the descriptor CREATOR, not a returned dimensions DTO.
#[allow(clippy::too_many_arguments)] // Original IWallpaperManager.getWallpaperWithFeature contract.
pub fn get_wallpaper_file(service: &SpIBinder, package: Option<&str>, feature: Option<&str>,
    callback: Option<&SpIBinder>, which: i32, out: &crate::native_bundle_object::BundleReference,
    user: i32, cropped: bool)
    -> binder::Result<Option<std::sync::Arc<crate::native_parcel_file_descriptor::ParcelFileDescriptor>>> {
    let result = proxy::transact_with_descriptor_typed(service,
        &DESCRIPTOR.to_utf16_vec(), GET_FILE_WITH_FEATURE,
        0, true, |mut data| {
            proxy::write_string16(&mut data, package.map(|text| text.to_utf16_vec()).as_deref())?;
            proxy::write_string16(&mut data, feature.map(|text| text.to_utf16_vec()).as_deref())?;
            data.write(&callback.cloned()).map_err(Status::from)?;
            proxy::write_int(&mut data, which)?;
            proxy::write_int(&mut data, user)?;
            proxy::write_int(&mut data, i32::from(cropped))
        })?;
    let mut parcel = parcel_result(result)?;
    proxy::read_exception(parcel.borrowed_ref())?;
    let descriptor = if proxy::read_int(parcel.borrowed_ref()) == 0 { None }
        else { Some(crate::native_parcel_file_descriptor::ParcelFileDescriptor::read_from_parcel(parcel.borrowed())
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?) };
    if proxy::read_int(parcel.borrowed_ref()) != 0 {
        out.read_from_parcel(parcel.borrowed_ref())
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
    }
    Ok(descriptor)
}

/// Reads the ID of the exact stored wallpaper category for the original user.
pub fn wallpaper_id(service: &SpIBinder, which: i32, user: i32) -> binder::Result<i32> {
    let result = proxy::transact_with_descriptor_typed(service, &DESCRIPTOR.to_utf16_vec(),
        GET_WALLPAPER_ID, 0, true, |mut parcel| {
            proxy::write_int(&mut parcel, which)?;
            proxy::write_int(&mut parcel, user)
        })?;
    let result = parcel_result(result)?;
    let parcel = result.borrowed_ref();
    proxy::read_exception(parcel)?;
    Ok(proxy::read_int(parcel))
}

/// Original support gate before Globals' cache/monitor accesses.
pub fn is_wallpaper_supported(service: &SpIBinder, package: Option<&str>) -> binder::Result<bool> {
    let reply = proxy::transact_with_descriptor_typed(service,
        &DESCRIPTOR.to_utf16_vec(), IS_SUPPORTED, 0, true, |mut data|
            proxy::write_string16(&mut data, package.map(|text| text.to_utf16_vec()).as_deref()))?;
    let parcel = parcel_result(reply)?;
    proxy::read_exception(parcel.borrowed_ref())?;
    Ok(proxy::read_int(parcel.borrowed_ref()) != 0)
}

/// The service compares the current user's component, not a client cache bit.
pub fn is_static_wallpaper(service: &SpIBinder, which: i32) -> binder::Result<bool> {
    let reply = proxy::transact_with_descriptor_typed(service,
        &DESCRIPTOR.to_utf16_vec(), IS_STATIC, 0, true, |mut data|
            proxy::write_int(&mut data, which))?;
    let parcel = parcel_result(reply)?;
    proxy::read_exception(parcel.borrowed_ref())?;
    Ok(proxy::read_int(parcel.borrowed_ref()) != 0)
}

/// Original clearWallpaper package/which/user and synchronous exception reply.
pub fn clear_wallpaper(service: &SpIBinder, package: Option<&str>, which: i32, user: i32)
    -> binder::Result<()> {
    let reply = proxy::transact_with_descriptor_typed(service,
        &DESCRIPTOR.to_utf16_vec(), CLEAR, 0, true, |mut data| {
            proxy::write_string16(&mut data, package.map(|text| text.to_utf16_vec()).as_deref())?;
            proxy::write_int(&mut data, which)?;
            proxy::write_int(&mut data, user)
        })?;
    let parcel = parcel_result(reply)?;
    proxy::read_exception(parcel.borrowed_ref())
}

/// Original nullable WallpaperInfo query consumed by Image's reportShown
/// String.valueOf. The selected Image authority's real constructor has null
/// mInfo. A nonnull arbitrary live-Wallpaper Parcelable is NOT silently read
/// as null or represented by a fabricated class/string.
pub fn wallpaper_info_text(service: &SpIBinder, which: i32, user: i32)
    -> binder::Result<Option<Vec<u16>>> {
    let reply = proxy::transact_with_descriptor_typed(service,
        &DESCRIPTOR.to_utf16_vec(), GET_INFO_WITH_FLAGS,
        0, true, |mut parcel| {
            proxy::write_int(&mut parcel, which)?;
            proxy::write_int(&mut parcel, user)
        })?;
    let reply = parcel_result(reply)?;
    let parcel = reply.borrowed_ref();
    proxy::read_exception(parcel)?;
    if proxy::read_int(parcel) == 0 { Ok(None) }
    else { Err(native_binder_failure_sdk::callback_failure_to_status(
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            "WallpaperInfo nonnull CREATOR/toString is outside the selected Image connection")))) }
}

/// Original service-side constructor snapshot, not another property read in
/// the calling APP or a locally selected default policy.
pub fn is_lockscreen_live_wallpaper_enabled(service: &SpIBinder) -> binder::Result<bool> {
    let reply = proxy::transact_with_descriptor_typed(service,
        &DESCRIPTOR.to_utf16_vec(), LOCKSCREEN_LIVE_ENABLED,
        0, true, |_| Ok(()))?;
    let reply = parcel_result(reply)?;
    proxy::read_exception(reply.borrowed_ref())?;
    Ok(proxy::read_int(reply.borrowed_ref()) != 0)
}

/// Reads `Parcel.readTypedObject(WallpaperColors.CREATOR)` including its presence word.
/// `readInt` is the original Framework primitive, including its short-read behavior.
pub fn read_nullable_colors(parcel: &BorrowedParcel<'_>)
    -> Result<Option<WallpaperColors>, native_handler_runtime::CallbackFailure> {
    if proxy::read_int(parcel) == 0 {
        return Ok(None);
    }
    crate::native_wallpaper_colors::WallpaperColors::read_from_parcel(parcel).map(Some)
}

/// Original synchronous `getWallpaperColors(FLAG_SYSTEM,user,display)` transaction.
pub fn get_wallpaper_colors(
    service: &SpIBinder,
    which: i32,
    user: i32,
    display: i32,
) -> binder::Result<Option<WallpaperColors>> {
    let descriptor = DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor_typed(
        service,
        &descriptor,
        GET_COLORS,
        0,
        true,
        |mut parcel| {
            proxy::write_int(&mut parcel, which)?;
            proxy::write_int(&mut parcel, user)?;
            proxy::write_int(&mut parcel, display)
        },
    )?;
    let reply = parcel_result(reply)?;
    let parcel = reply.borrowed_ref();
    proxy::read_exception(parcel)?;
    read_nullable_colors(parcel).map_err(native_binder_failure_sdk::callback_failure_to_status)
}

fn color_callback_transaction(
    service: &SpIBinder,
    callback: &SpIBinder,
    user: i32,
    display: i32,
    code: u32,
) -> binder::Result<()> {
    let descriptor = DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor_typed(
        service,
        &descriptor,
        code,
        0,
        true,
        |mut parcel| {
            parcel.write(callback).map_err(Status::from)?;
            proxy::write_int(&mut parcel, user)?;
            proxy::write_int(&mut parcel, display)
        },
    )?;
    let reply = parcel_result(reply)?;
    proxy::read_exception(reply.borrowed_ref())
}

/// Original synchronous registration, retaining the exact callback Binder identity.
pub fn register_colors_callback(
    service: &SpIBinder,
    callback: &SpIBinder,
    user: i32,
    display: i32,
) -> binder::Result<()> {
    color_callback_transaction(service, callback, user, display, REGISTER_COLORS)
}

/// Original synchronous unregistration of the same callback Binder.
pub fn unregister_colors_callback(
    service: &SpIBinder,
    callback: &SpIBinder,
    user: i32,
    display: i32,
) -> binder::Result<()> {
    color_callback_transaction(service, callback, user, display, UNREGISTER_COLORS)
}
