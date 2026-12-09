// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original three selected IWindowSession wallpaper oneway transactions.
//! Local calls keep the same Session and Bundle; only a proxy serializes.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, TransactionCode}};
use native_bundle_object_client::Bundle;
use native_binder_death::proxy;
pub(in crate::native_window_session_client) const SET_SHOULD_ZOOM: TransactionCode = FIRST_CALL_TRANSACTION + 19;
pub(in crate::native_window_session_client) const SET_POSITION: TransactionCode = FIRST_CALL_TRANSACTION + 17;
pub(in crate::native_window_session_client) const SET_ZOOM: TransactionCode = FIRST_CALL_TRANSACTION + 18;
pub(in crate::native_window_session_client) const OFFSETS_COMPLETE: TransactionCode = FIRST_CALL_TRANSACTION + 20;
pub(in crate::native_window_session_client) const COMMAND_COMPLETE: TransactionCode = FIRST_CALL_TRANSACTION + 23;

pub(in crate::native_window_session_client) fn remote_zoom(binder:&SpIBinder,window:Option<&SpIBinder>,zoom:f32)->binder::Result<()>{
    let reply=proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(),SET_ZOOM,FLAG_ONEWAY,false,|mut request|{
            proxy::write_strong_binder(&mut request,window)?;proxy::write_float(&mut request,zoom)
        })?;
    drop(reply);Ok(())
}

pub(in crate::native_window_session_client) fn remote_position(binder: &SpIBinder, window: Option<&SpIBinder>,
    x: f32, y: f32, x_step: f32, y_step: f32) -> binder::Result<()> {
    let reply = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), SET_POSITION, FLAG_ONEWAY, false,
        |mut request| {
            proxy::write_strong_binder(&mut request, window)?;
            proxy::write_float(&mut request, x)?; proxy::write_float(&mut request, y)?;
            proxy::write_float(&mut request, x_step)?; proxy::write_float(&mut request, y_step)
        })?;
    drop(reply); Ok(())
}

pub(in crate::native_window_session_client) fn remote(binder: &SpIBinder, code: TransactionCode, window: Option<&SpIBinder>, zoom: bool,
    result: Option<&Bundle>) -> binder::Result<()> {
    let reply = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false, |mut request| {
            proxy::write_strong_binder(&mut request, window)?;
            if code == SET_SHOULD_ZOOM { proxy::write_int(&mut request, i32::from(zoom))?; }
            if code == COMMAND_COMPLETE { write_bundle(&mut request, result)?; }
            Ok(())
        })?;
    // Original unversioned Java oneway ignores handled and has no reply body.
    drop(reply); Ok(())
}
pub(in crate::native_window_session_client) fn dispatch(session: &dyn super::IWindowSession, code: TransactionCode, data: &BorrowedParcel<'_>)
    -> binder::Result<()> {
    let window = proxy::read_strong_binder(data);
    match code {
        SET_ZOOM=>{let zoom=proxy::read_float(data);enforce(data)?;session.set_wallpaper_zoom_out(window,zoom)}
        SET_POSITION => {
            let x=proxy::read_float(data); let y=proxy::read_float(data);
            let x_step=proxy::read_float(data); let y_step=proxy::read_float(data);
            enforce(data)?; session.set_wallpaper_position(window, x, y, x_step, y_step)
        }
        SET_SHOULD_ZOOM => {
            let zoom = proxy::read_int(data) != 0;
            enforce(data)?; session.set_should_zoom_out_wallpaper(window, zoom)
        }
        OFFSETS_COMPLETE => { enforce(data)?; session.wallpaper_offsets_complete(window) }
        COMMAND_COMPLETE => {
            let result = read_bundle(data)?;
            enforce(data)?; session.wallpaper_command_complete(window, result)
        }
        _ => unreachable!("selected wallpaper transaction"),
    }
}
fn enforce(data: &BorrowedParcel<'_>) -> binder::Result<()> {
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(native_binder_failure_sdk::callback_failure_to_status)
}
pub(in crate::native_window_session_client) fn write_bundle(parcel: &mut BorrowedParcel<'_>, bundle: Option<&Bundle>) -> binder::Result<()> {
    proxy::write_int(parcel, i32::from(bundle.is_some()))?;
    if let Some(bundle) = bundle { Bundle::write_nullable_typed(parcel, Some(bundle))
        .map_err(native_binder_failure_sdk::callback_failure_to_status)?; }
    Ok(())
}
pub(in crate::native_window_session_client) fn read_bundle(parcel: &BorrowedParcel<'_>) -> binder::Result<Option<Bundle>> {
    if proxy::read_int(parcel) == 0 { return Ok(None); }
    let owner = crate::native_bundle_object::BundleReference::new();
    owner.read_from_parcel(parcel).map_err(native_binder_failure_sdk::callback_failure_to_status)?;
    Ok(Some(unsafe { Bundle::from_borrowed(owner.as_owner_reference()) }))
}

pub(in crate::native_window_session_client) const COMMAND: TransactionCode = FIRST_CALL_TRANSACTION + 22;
pub(in crate::native_window_session_client) fn remote_command(binder:&SpIBinder,window:Option<&SpIBinder>,request:&super::WallpaperCommandRequest)
    ->binder::Result<Option<Bundle>>{
    let reply=proxy::transact_with_descriptor_typed(binder,&super::DESCRIPTOR.to_utf16_vec(),
        COMMAND,0,true,|mut data|{
            proxy::write_strong_binder(&mut data,window)?;proxy::write_string16(&mut data,request.action.as_deref())?;
            proxy::write_int(&mut data,request.x)?;proxy::write_int(&mut data,request.y)?;proxy::write_int(&mut data,request.z)?;
            write_bundle(&mut data,request.extras.as_ref())?;proxy::write_int(&mut data,i32::from(request.sync))
        })?.parcel.expect("synchronous original IWindowSession wallpaper-command reply");
    crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())?;
    read_bundle(reply.borrowed_ref())
}
pub(in crate::native_window_session_client) fn dispatch_command(session:&dyn super::IWindowSession,data:&BorrowedParcel<'_>,reply:&mut BorrowedParcel<'_>)
    ->binder::Result<()>{
    let window=proxy::read_strong_binder(data);let action=proxy::read_string16(data);
    let x=proxy::read_int(data);let y=proxy::read_int(data);let z=proxy::read_int(data);
    let extras=read_bundle(data)?;let sync=proxy::read_int(data)!=0;enforce(data)?;
    let result=session.send_wallpaper_command(window,super::WallpaperCommandRequest{action,x,y,z,extras,sync})?;
    proxy::write_int(reply,0)?;write_bundle(reply,result.as_ref())
}
