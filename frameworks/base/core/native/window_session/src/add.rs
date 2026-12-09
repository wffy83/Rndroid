// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IWindowSession add transactions. Local calls borrow the caller's actual
//! output objects; a proxy mutates them only while reading a successful AIDL reply.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, Parcel, TransactionCode};
use binder::{SpIBinder, StatusCode};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use crate::native_framework_input_channel::InputChannel;
use crate::native_insets_source_control::Array;
use crate::native_insets_state::InsetsState;
use crate::native_rect::Rect;
use crate::native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference};

pub(in crate::native_window_session_client) const ADD: TransactionCode = binder::binder_impl::FIRST_CALL_TRANSACTION;
pub(in crate::native_window_session_client) const ADD_AS_USER: TransactionCode = ADD + 1;
pub(in crate::native_window_session_client) const ADD_WITHOUT_INPUT: TransactionCode = ADD + 2;

/// Original add input arguments, retaining the same nullable window and LayoutParams.
pub struct AddWindowRequest {
    /// Same IWindow Binder identity; Stub.asInterface does not select another window.
    pub window: Option<SpIBinder>,
    /// Same LayoutParams on a direct local call; a proxy writes its original Parcelable.
    pub attributes: Option<WindowAttributesReference>,
    /// Root.getHostVisibility at the original call point.
    pub view_visibility: i32,
    /// Original layerStackId/displayId argument.
    pub display_id: i32,
    /// Original InsetsController.getRequestedVisibleTypes; not an inferred mask.
    pub requested_visible_types: i32,
}

/// Original mutable outputs. A local Session may mutate any of these before throwing;
/// those mutations are not rolled back or replaced by a flattened return value.
pub struct AddWindowOutputs<'a> {
    /// Null is the original no-input-channel local branch, not an uninitialized endpoint.
    pub input_channel: Option<&'a InputChannel>,
    /// Same InsetsState output instance, read in place by the proxy.
    pub insets_state: &'a mut InsetsState,
    /// Same InsetsSourceControl.Array wrapper, including its nullable array value.
    pub active_controls: &'a Array,
    /// Same mutable attached Rect output.
    pub attached_frame: &'a mut Rect,
    /// Original nullable float-array on a direct call. Java Proxy evaluates .length
    /// while writing arguments; null therefore throws before issuing the transaction.
    pub size_compat_scale: Option<&'a mut [f32]>,
}

/// Outputs of addToDisplayWithoutInputChannel. Its missing controls belong to the
/// same Session's original mDummyControls, never a client-created empty substitute.
pub struct AddWindowOutputsWithoutInput<'a> {
    /// Same caller-owned InsetsState.
    pub insets_state: &'a mut InsetsState,
    /// Same caller-owned attached Rect.
    pub attached_frame: &'a mut Rect,
    /// Same caller-owned nullable float-array.
    pub size_compat_scale: Option<&'a mut [f32]>,
}

fn status(failure: CallbackFailure) -> binder::Status {
    native_binder_failure_sdk::callback_failure_to_status(failure)
}
fn null_pointer(message: &str) -> binder::Status {
    status(native_throwable_sdk::null_pointer_message(Some(&message.to_utf16_vec())))
}
fn write_request(parcel: &mut BorrowedParcel<'_>, request: &AddWindowRequest,
    user_id: Option<i32>, without_input: bool, scale: Option<&[f32]>) -> binder::Result<()> {
    proxy::write_strong_binder(parcel, request.window.as_ref())?;
    proxy::write_int(parcel, i32::from(request.attributes.is_some()))?;
    if let Some(attributes) = &request.attributes {
        attributes.attributes().write_to_parcel(parcel, 0).map_err(status)?;
    }
    proxy::write_int(parcel, request.view_visibility)?;
    proxy::write_int(parcel, request.display_id)?;
    if let Some(user_id) = user_id { proxy::write_int(parcel, user_id)?; }
    if !without_input { proxy::write_int(parcel, request.requested_visible_types)?; }
    // generate_java_binder.cpp: OUT arrays write their caller's length after all IN
    // parameters. Do not precheck null before the preceding Parcelable side effects.
    let scale = scale.ok_or_else(|| null_pointer("Attempt to get length of null array"))?;
    proxy::write_int(parcel, scale.len() as i32)
}

fn read_rect(parcel: &BorrowedParcel<'_>, rectangle: &mut Rect) {
    rectangle.left = proxy::read_int(parcel);
    rectangle.top = proxy::read_int(parcel);
    rectangle.right = proxy::read_int(parcel);
    rectangle.bottom = proxy::read_int(parcel);
}
fn write_rect(parcel: &mut BorrowedParcel<'_>, rectangle: &Rect) -> binder::Result<()> {
    proxy::write_int(parcel, rectangle.left)?;
    proxy::write_int(parcel, rectangle.top)?;
    proxy::write_int(parcel, rectangle.right)?;
    proxy::write_int(parcel, rectangle.bottom)
}
fn read_scale(parcel: &BorrowedParcel<'_>, scale: Option<&mut [f32]>) -> binder::Result<()> {
    let count: i32 = parcel.read()?;
    let scale = scale.ok_or_else(|| null_pointer("Attempt to get length of null array"))?;
    if count != scale.len() as i32 {
        return Err(status(native_throwable_sdk::runtime_exception_message(Some(&
            "bad array lengths".to_utf16_vec()))));
    }
    for value in scale { *value = parcel.read()?; }
    Ok(())
}
fn write_scale(parcel: &mut BorrowedParcel<'_>, scale: Option<&[f32]>) -> binder::Result<()> {
    proxy::write_int(parcel, scale.map_or(-1, |scale| scale.len() as i32))?;
    if let Some(scale) = scale {
        for value in scale { proxy::write_float(parcel, *value)?; }
    }
    Ok(())
}

// Temporary, bounded diagnostics for the original three add methods. Never inspect
// request/exception payloads, infer a Throwable class from Status, or consume a lease.
fn diagnostic_status(side: &str, stage: &str, code: TransactionCode,
    metadata: Option<(i32, Option<i32>, Option<i32>)>, result: Option<i32>, error: &binder::Status) {
    crate::native_log_output::warning_record(crate::native_log_output::SYSTEM, "NativeWindowDiag",
        &format!("DIAG add IPC side={side} descriptor=android.view.IWindowSession code={code} stage={stage} display_user_type={metadata:?} wms_result={result:?} exception={:?} service={} transport={} local_lease={} payload=REDACTED",
            error.exception_code(), error.service_specific_error(), error.raw_transaction_error(),
            error.local_exception().is_some()));
}

fn metadata(request: &AddWindowRequest, user: Option<i32>) -> (i32, Option<i32>, Option<i32>) {
    (request.display_id, user, request.attributes.as_ref().map(|attributes|
        attributes.attributes().window_type.load(std::sync::atomic::Ordering::Relaxed)))
}

fn add_reply(reply: proxy::Reply, request_size: i32) -> binder::Result<Parcel> {
    if !reply.handled {
        return Err(proxy::transaction_failure(StatusCode::UNKNOWN_TRANSACTION as i32, request_size));
    }
    let reply = reply.parcel.ok_or(StatusCode::NOT_ENOUGH_DATA)?;
    if reply.get_data_size() < 4 {
        return Err(StatusCode::NOT_ENOUGH_DATA.into());
    }
    Ok(reply)
}

pub(in crate::native_window_session_client) fn remote_add(binder: &SpIBinder, request: &AddWindowRequest,
    user_id: Option<i32>, output: &mut AddWindowOutputs<'_>) -> binder::Result<i32> {
    let code = if user_id.is_some() { ADD_AS_USER } else { ADD };
    let mut stage = "writeRequestAndTransact";
    let mut wm_result = None;
    let result = (|| {
    let mut request_size = 0;
    let reply = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), code, 0, true,
        |mut parcel| {
            write_request(&mut parcel, request, user_id, false, output.size_compat_scale.as_deref())?;
            request_size = parcel.get_data_size();
            Ok(())
        })?;
    stage = "checkTransactionReply";
    let mut reply = add_reply(reply, request_size)?;
    let mut parcel = reply.borrowed();
    stage = "readExceptionHeader";
    crate::native_parcel_owner::read_original_sync_exception(&parcel)?;
    let result: i32 = parcel.read()?;
    wm_result = Some(result);
    stage = "readInputChannel";
    if proxy::read_int(&parcel) != 0 {
        let channel = output.input_channel.ok_or_else(|| null_pointer(
            "Attempt to invoke virtual method 'void android.view.InputChannel.readFromParcel(android.os.Parcel)' on a null object reference"))?;
        channel.read_into_from_parcel(&mut parcel).map_err(status)?;
    }
    stage = "readInsetsState";
    if proxy::read_int(&parcel) != 0 { output.insets_state.read_from_parcel(&parcel).map_err(status)?; }
    stage = "readActiveControls";
    if proxy::read_int(&parcel) != 0 { output.active_controls.read_from_parcel(&parcel).map_err(status)?; }
    stage = "readAttachedFrameAndScale";
    if proxy::read_int(&parcel) != 0 { read_rect(&parcel, output.attached_frame); }
    read_scale(&parcel, output.size_compat_scale.as_deref_mut())?;
    Ok(result)
    })();
    if let Err(error) = &result {
        diagnostic_status("proxy", stage, code, Some(metadata(request, user_id)), wm_result, error);
    }
    result
}

pub(in crate::native_window_session_client) fn remote_without_input(binder: &SpIBinder, request: &AddWindowRequest,
    output: &mut AddWindowOutputsWithoutInput<'_>) -> binder::Result<i32> {
    let mut stage = "writeRequestAndTransact";
    let mut wm_result = None;
    let result = (|| {
    let mut request_size = 0;
    let reply = proxy::transact_with_descriptor_typed(binder,
        &super::DESCRIPTOR.to_utf16_vec(), ADD_WITHOUT_INPUT, 0, true,
        |mut parcel| {
            write_request(&mut parcel, request, None, true, output.size_compat_scale.as_deref())?;
            request_size = parcel.get_data_size();
            Ok(())
        })?;
    stage = "checkTransactionReply";
    let mut reply = add_reply(reply, request_size)?;
    let parcel = reply.borrowed();
    stage = "readExceptionHeader";
    crate::native_parcel_owner::read_original_sync_exception(&parcel)?;
    let result: i32 = parcel.read()?;
    wm_result = Some(result);
    stage = "readInsetsState";
    if proxy::read_int(&parcel) != 0 { output.insets_state.read_from_parcel(&parcel).map_err(status)?; }
    stage = "readAttachedFrameAndScale";
    if proxy::read_int(&parcel) != 0 { read_rect(&parcel, output.attached_frame); }
    read_scale(&parcel, output.size_compat_scale.as_deref_mut())?;
    Ok(result)
    })();
    if let Err(error) = &result {
        diagnostic_status("proxy", stage, ADD_WITHOUT_INPUT, Some(metadata(request, None)), wm_result, error);
    }
    result
}

fn read_request(parcel: &BorrowedParcel<'_>, as_user: bool, without_input: bool)
    -> binder::Result<(AddWindowRequest, Option<i32>)> {
    let window = proxy::read_strong_binder(parcel);
    let attributes = if proxy::read_int(parcel) == 0 { None }
        else { Some(WindowAttributes::read_from_parcel(parcel).map_err(status)?) };
    let view_visibility = proxy::read_int(parcel);
    let display_id = proxy::read_int(parcel);
    let user_id = as_user.then(|| proxy::read_int(parcel));
    // withoutInput's defaultVisible value is chosen by the original Session,
    // not serialized by its client. This unused slot is not a policy substitute.
    let requested_visible_types = if without_input { 0 } else { proxy::read_int(parcel) };
    Ok((AddWindowRequest { window, attributes, view_visibility, display_id,
        requested_visible_types }, user_id))
}
fn allocate_scale(parcel: &BorrowedParcel<'_>) -> binder::Result<Option<Vec<f32>>> {
    let count = proxy::read_int(parcel);
    if count < 0 { return Ok(None); }
    let mut scale = Vec::new();
    scale.try_reserve_exact(count as usize)
        .map_err(|_| status(native_throwable_sdk::out_of_memory_failure()))?;
    scale.resize(count as usize, 0f32);
    Ok(Some(scale))
}

pub(in crate::native_window_session_client) fn dispatch(session: &dyn super::IWindowSession, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> binder::Result<()> {
    let mut stage = "readRequest";
    let mut request_metadata = None;
    let mut wm_result = None;
    let result = (|| {
    let without_input = code == ADD_WITHOUT_INPUT;
    let (request, user_id) = read_request(data, code == ADD_AS_USER, without_input)?;
    request_metadata = Some(metadata(&request, user_id));
    // Java Stub constructs the OUT objects, in AIDL declaration order, before
    // enforceNoDataAvail and the service call. Their partial failure lifetime is local.
    let channel = (!without_input).then(InputChannel::new_uninitialized);
    let mut state = InsetsState::new();
    let mut controls = (!without_input).then(Array::default);
    let mut frame = Rect::default();
    stage = "allocateOutputScale";
    let mut scale = allocate_scale(data)?;
    stage = "enforceNoDataAvail";
    crate::native_parcel_owner::enforce_no_data_avail(data).map_err(status)?;
    stage = "Session.addWindow";
    let result = if without_input {
        session.add_to_display_without_input_channel(&request, &mut AddWindowOutputsWithoutInput {
            insets_state: &mut state, attached_frame: &mut frame,
            size_compat_scale: scale.as_deref_mut(),
        })?
    } else {
        let mut output = AddWindowOutputs {
            input_channel: channel.as_ref(), insets_state: &mut state,
            active_controls: controls.as_mut().expect("constructed AIDL controls"),
            attached_frame: &mut frame, size_compat_scale: scale.as_deref_mut(),
        };
        match user_id {
            Some(user_id) => session.add_to_display_as_user(&request, user_id, &mut output)?,
            None => session.add_to_display(&request, &mut output)?,
        }
    };
    wm_result = Some(result);
    stage = "writeStatusAndResult";
    proxy::write_int(reply, 0)?;
    proxy::write_int(reply, result)?;
    stage = "writeInputChannel";
    if let Some(channel) = channel {
        proxy::write_int(reply, 1)?;
        channel.write_to_parcel(reply, true);
    }
    stage = "writeInsetsState";
    proxy::write_int(reply, 1)?;
    state.write_to_parcel(reply, 1).map_err(status)?;
    stage = "writeActiveControls";
    if let Some(controls) = controls {
        proxy::write_int(reply, 1)?;
        controls.write_to_parcel(reply).map_err(status)?;
    }
    stage = "writeAttachedFrameAndScale";
    proxy::write_int(reply, 1)?;
    write_rect(reply, &frame)?;
    write_scale(reply, scale.as_deref())
    })();
    if let Err(error) = &result {
        diagnostic_status("stub", stage, code, request_metadata, wm_result, error);
    }
    result
}
