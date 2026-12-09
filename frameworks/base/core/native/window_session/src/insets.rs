// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IWindowSession.setInsets, API-34 transaction 8 (oneway).
//! Only Binder marshalling creates a new Region. A local call keeps the same
//! Region allocation and reads the nullable fields in the original WMS order.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, binder_impl::{BorrowedParcel, TransactionCode,
    FIRST_CALL_TRANSACTION, FLAG_ONEWAY}};
use native_binder_death::proxy;
use crate::native_graphics_region_client::Region;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};

pub(in crate::native_window_session_client) const SET_INSETS: TransactionCode = FIRST_CALL_TRANSACTION + 7;

/// The original nullable IN arguments, without normalizing null to empty.
pub struct SetInsetsRequest {
    /// Same original IWindow Binder.
    pub window: Option<SpIBinder>,
    /// Original raw ViewTreeObserver touchable-insets mode.
    pub touchable_insets: i32,
    /// Same four signed content-insets coordinates.
    pub content_insets: Option<Rect>,
    /// Same four signed visible-insets coordinates.
    pub visible_insets: Option<Rect>,
    /// Same Region on a local interface invocation.
    pub touchable_region: Option<Arc<Mutex<Region>>>,
}

fn status(error: native_handler_runtime::CallbackFailure) -> binder::Status {
    native_binder_failure_sdk::callback_failure_to_status(error)
}
fn write_rect(parcel: &mut BorrowedParcel<'_>, value: Option<Rect>) -> binder::Result<()> {
    proxy::write_int(parcel, i32::from(value.is_some()))?;
    if let Some(value) = value { value.write_to_parcel(parcel).map_err(status)?; }
    Ok(())
}
fn read_rect(parcel: &BorrowedParcel<'_>) -> Option<Rect> {
    if proxy::read_int(parcel) == 0 { None } else { Some(Rect::read_from_parcel(parcel)) }
}
pub(in crate::native_window_session_client) fn remote(binder: &SpIBinder, request: &SetInsetsRequest) -> binder::Result<()> {
    let sent = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), SET_INSETS, FLAG_ONEWAY, false,
        |mut parcel| {
            proxy::write_strong_binder(&mut parcel, request.window.as_ref())?;
            proxy::write_int(&mut parcel, request.touchable_insets)?;
            write_rect(&mut parcel, request.content_insets)?;
            write_rect(&mut parcel, request.visible_insets)?;
            proxy::write_int(&mut parcel, i32::from(request.touchable_region.is_some()))?;
            if let Some(region) = &request.touchable_region {
                region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .write_to_parcel(&mut parcel).map_err(status)?;
            }
            Ok(())
        })?;
    // Unversioned AIDL oneway: no exception reply or synthetic handled check.
    drop(sent);
    Ok(())
}
pub(in crate::native_window_session_client) fn dispatch(session: &dyn super::IWindowSession, data: &BorrowedParcel<'_>)
    -> binder::Result<()> {
    let window = proxy::read_strong_binder(data);
    let touchable_insets = proxy::read_int(data);
    let content_insets = read_rect(data);
    let visible_insets = read_rect(data);
    let touchable_region = if proxy::read_int(data) == 0 { None }
        else { Some(Arc::new(Mutex::new(Region::read_from_parcel(data).map_err(status)?))) };
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    session.set_insets(&SetInsetsRequest { window, touchable_insets,
        content_insets, visible_insets, touchable_region })
}
