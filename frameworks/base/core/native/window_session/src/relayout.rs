// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original synchronous IWindowSession.relayout (AIDL transaction 5).
//! The six mutable OUT objects keep their actual local identities and partial
//! writes. Remote replies read the original exception before any OUT presence.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::SpIBinder;
use native_binder_death::proxy;
use crate::native_bundle_object::BundleReference;
use crate::native_client_window_frames::ClientWindowFrames;
use crate::native_configuration::MergedConfiguration;
use crate::native_insets_source_control::Array;
use crate::native_insets_state::InsetsState;
use crate::native_surface_control_client::SurfaceControl;
use crate::native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference};
use super::window::WindowClient;

pub(in crate::native_window_session_client) const RELAYOUT: TransactionCode = FIRST_CALL_TRANSACTION + 4;
pub(in crate::native_window_session_client) const RELAYOUT_ASYNC: TransactionCode = FIRST_CALL_TRANSACTION + 5;

/// Original relayout IN parameters, including nullable LayoutParams and both
/// distinct sequence numbers. No add-window flag or visibility is substituted.
pub struct RelayoutWindowRequest {
    /// Same nullable original IWindow object, preserving incoming proxy identity.
    pub window: Option<WindowClient>,
    /// Same LayoutParams for a local call; null means retain the server's values.
    pub attributes: Option<WindowAttributesReference>,
    /// Original caller-computed pixel width, not LayoutParams.width.
    pub requested_width: i32,
    /// Original caller-computed pixel height.
    pub requested_height: i32,
    /// Current Root host visibility.
    pub view_visibility: i32,
    /// Original relayout request flags, independent of AIDL Parcelable flags.
    pub flags: i32,
    /// Original per-Root relayout sequence.
    pub seq: i32,
    /// Last sync sequence that the caller actually applied.
    pub last_sync_seq_id: i32,
}

/// The original mutable output objects, not a flattened successful result.
pub struct RelayoutWindowOutputs<'a> {
    /// Same ClientWindowFrames and its three retained rectangles.
    pub frames: &'a mut ClientWindowFrames,
    /// Same MergedConfiguration and its three final Configuration objects.
    pub merged_configuration: &'a MergedConfiguration,
    /// Same SurfaceControl wrapper, including native ownership assignment.
    pub surface_control: &'a SurfaceControl,
    /// Same caller's InsetsState, read in place.
    pub insets_state: &'a mut InsetsState,
    /// Same Array wrapper and nullable mutable controls array.
    pub active_controls: &'a Array,
    /// Same original Bundle object. The WMS putInt and Root getInt remain
    /// Bundle operations; a synchronization scalar does not replace this object.
    pub bundle: &'a BundleReference,
}

fn status(failure: native_handler_runtime::CallbackFailure) -> binder::Status {
    native_binder_failure_sdk::callback_failure_to_status(failure)
}
fn write_request(parcel: &mut BorrowedParcel<'_>, request: &RelayoutWindowRequest)
    -> binder::Result<()> {
    let window = request.window.as_ref().map(WindowClient::as_binder);
    proxy::write_strong_binder(parcel, window.as_ref())?;
    proxy::write_int(parcel, i32::from(request.attributes.is_some()))?;
    if let Some(attributes) = &request.attributes {
        attributes.attributes().write_to_parcel(parcel, 0).map_err(status)?;
    }
    proxy::write_int(parcel, request.requested_width)?;
    proxy::write_int(parcel, request.requested_height)?;
    proxy::write_int(parcel, request.view_visibility)?;
    proxy::write_int(parcel, request.flags)?;
    proxy::write_int(parcel, request.seq)?;
    proxy::write_int(parcel, request.last_sync_seq_id)
}
fn read_request(parcel: &BorrowedParcel<'_>) -> binder::Result<RelayoutWindowRequest> {
    let window = proxy::read_strong_binder(parcel)
        .map(WindowClient::from_binder).transpose()?;
    let attributes = if proxy::read_int(parcel) == 0 { None } else {
        Some(WindowAttributes::read_from_parcel(parcel).map_err(status)?)
    };
    Ok(RelayoutWindowRequest { window, attributes,
        requested_width: proxy::read_int(parcel), requested_height: proxy::read_int(parcel),
        view_visibility: proxy::read_int(parcel), flags: proxy::read_int(parcel),
        seq: proxy::read_int(parcel), last_sync_seq_id: proxy::read_int(parcel) })
}

pub(in crate::native_window_session_client) fn remote_relayout(binder: &SpIBinder, request: &RelayoutWindowRequest,
    output: &mut RelayoutWindowOutputs<'_>) -> binder::Result<i32> {
    let reply = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), RELAYOUT, 0, true,
        |mut parcel| write_request(&mut parcel, request))?;
    let mut reply = reply.parcel.expect("synchronous Session.relayout reply");
    let parcel = reply.borrowed();
    crate::native_parcel_owner::read_original_sync_exception(&parcel)?;
    let result = proxy::read_int(&parcel);
    if proxy::read_int(&parcel) != 0 { output.frames.read_from_parcel(&parcel); }
    if proxy::read_int(&parcel) != 0 {
        output.merged_configuration.read_from_parcel(&parcel).map_err(status)?;
    }
    if proxy::read_int(&parcel) != 0 {
        output.surface_control.read_from_parcel(Some(&parcel)).map_err(status)?;
    }
    if proxy::read_int(&parcel) != 0 { output.insets_state.read_from_parcel(&parcel).map_err(status)?; }
    if proxy::read_int(&parcel) != 0 { output.active_controls.read_from_parcel(&parcel).map_err(status)?; }
    if proxy::read_int(&parcel) != 0 { output.bundle.read_from_parcel(&parcel).map_err(status)?; }
    Ok(result)
}

pub(in crate::native_window_session_client) fn remote_relayout_async(binder: &SpIBinder, request: &RelayoutWindowRequest)
    -> binder::Result<()> {
    let result = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), RELAYOUT_ASYNC,
        binder::binder_impl::FLAG_ONEWAY, false,
        |mut parcel| write_request(&mut parcel, request))?;
    drop(result);
    Ok(())
}

pub(in crate::native_window_session_client) fn dispatch_async(session: &dyn super::IWindowSession,
    data: &BorrowedParcel<'_>) -> binder::Result<()> {
    let request = read_request(data)?;
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    session.relayout_async(&request)
}

pub(in crate::native_window_session_client) fn dispatch(session: &dyn super::IWindowSession,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> binder::Result<()> {
    let request = read_request(data)?;
    // Java Stub constructs every OUT in declaration order before enforcing
    // remaining bytes or entering Session. None is borrowed from add outputs.
    let mut frames = ClientWindowFrames::default();
    let merged = MergedConfiguration::empty();
    let surface_control = SurfaceControl::new_uninitialized();
    let mut state = InsetsState::new();
    let controls = Array::default();
    let bundle = BundleReference::new();
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    let result = session.relayout(&request, &mut RelayoutWindowOutputs {
        frames: &mut frames, merged_configuration: &merged, surface_control: &surface_control,
        insets_state: &mut state, active_controls: &controls, bundle: &bundle })?;
    proxy::write_int(reply, 0)?;
    proxy::write_int(reply, result)?;
    proxy::write_int(reply, 1)?;
    frames.write_to_parcel(reply)?;
    proxy::write_int(reply, 1)?;
    merged.write_to_parcel(reply, 1).map_err(status)?;
    proxy::write_int(reply, 1)?;
    // Return-value release is the SurfaceControl's normal-only Parcelable
    // action. It is absent on a direct local call, just as in original AIDL.
    surface_control.write_to_parcel(reply, 1).map_err(status)?;
    proxy::write_int(reply, 1)?;
    state.write_to_parcel(reply, 1).map_err(status)?;
    proxy::write_int(reply, 1)?;
    controls.write_to_parcel(reply).map_err(status)?;
    proxy::write_int(reply, 1)?;
    bundle.write_to_parcel(reply, 1).map_err(status)
}
