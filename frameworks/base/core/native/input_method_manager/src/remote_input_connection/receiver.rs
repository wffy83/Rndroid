// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original fallback IRemoteInputConnection Binder allocation. Its member
//! points inward; this escaping node roots the same connection AND whole IMM.
//! addClient stores it and does not perform an edit or binding callback.
use crate::native_input_method_manager::{InputMethodManager, remote_input_connection::RemoteInputConnection};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, StatusCode};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_input_binding::remote_edit::{self, COMMIT_TEXT, DELETE_SURROUNDING_TEXT, FINISH_COMPOSING_TEXT};
use std::sync::{Arc, Once};

pub(super) struct ConnectionBinder {
    _connection: Arc<RemoteInputConnection>,
    _manager: Arc<InputMethodManager>,
}
pub(super) fn new_binder(connection: Arc<RemoteInputConnection>,
    manager: Arc<InputMethodManager>) -> Binder<ConnectionBinder> {
    Binder::new(ConnectionBinder { _connection: connection, _manager: manager })
}
impl Interface for ConnectionBinder {}
impl Remotable for ConnectionBinder {
    fn get_descriptor() -> &'static str { remote_edit::DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        // The original libbinder_rs macro is crate-private. Preserve its mature
        // Once publication protocol, as do the existing Tracker/ACC receivers.
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            // Safety: Once guards the sole write of this immortal Binder class.
            let class = InterfaceClass::new::<Binder<Self>>();
            configure(class);
            CLASS = Some(class);
        });
        // Safety: completed Once publishes the sole write to every reader.
        // This is not an unsafe Send/Sync claim about AIBinder_Class pointers.
        unsafe { CLASS.expect("IRemoteInputConnection Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(endpoint)?;
        // InputConnectionCommandHeader is the original hand-written Parcelable,
        // not a generated size-prefixed record: presence, then one session int.
        let session = match remote_edit::read_session(data) {
            Ok(session) => session,
            Err(status) => {
                dispatch.recover_parcel_decode_failure(status, reply)?;
                dispatch.finish(data, reply);
                return Ok(());
            },
        };
        let result = (|| {
            use crate::native_input_binding::remote_text;
            if remote_text::method_name(code).is_some() {
                let query = remote_text::read_query(code, data)?;
                let target = crate::native_input_method_interface::android_future::ResultTarget::read(data)?;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                return self._connection.dispatch_query(session, query, target, &self._manager);
            }
            let edit = remote_edit::read_edit(code, data)?;
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            self._connection.dispatch_edit(session, edit, endpoint.method_name, &self._manager)
        })();
        if let Err(failure) = result {
            let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
            let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
            match dispatch.report_original_oneway_exception(&original, checked_remote) {
                Some(true) => { dispatch.finish(data, reply); return Ok(()); },
                Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
                None => {},
            }
            return recover_failure(&mut dispatch, failure, data, reply);
        }
        dispatch.finish(data, reply);
        Ok(())
    }

    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // RemoteInputConnectionImpl has no Binder.dump override. Use the
        // mature original Binder default rather than invent a dump manager.
        Interface::dump(self, file, args)
    }
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    use crate::native_input_binding::remote_text;
    let method_name = remote_edit::method_name(code).or_else(|| remote_text::method_name(code))?;
    let trace_name = match code {
        COMMIT_TEXT => "AIDL::java::IRemoteInputConnection::commitText::server",
        remote_edit::SET_COMPOSING_TEXT => "AIDL::java::IRemoteInputConnection::setComposingText::server",
        remote_edit::SET_SELECTION => "AIDL::java::IRemoteInputConnection::setSelection::server",
        remote_edit::SET_COMPOSING_REGION => "AIDL::java::IRemoteInputConnection::setComposingRegion::server",
        remote_edit::PERFORM_EDITOR_ACTION => "AIDL::java::IRemoteInputConnection::performEditorAction::server",
        remote_text::TEXT_BEFORE_CURSOR => "AIDL::java::IRemoteInputConnection::getTextBeforeCursor::server",
        remote_text::TEXT_AFTER_CURSOR => "AIDL::java::IRemoteInputConnection::getTextAfterCursor::server",
        remote_text::SELECTED_TEXT => "AIDL::java::IRemoteInputConnection::getSelectedText::server",
        remote_text::CURSOR_CAPS_MODE => "AIDL::java::IRemoteInputConnection::getCursorCapsMode::server",
        remote_text::EXTRACTED_TEXT => "AIDL::java::IRemoteInputConnection::getExtractedText::server",
        remote_text::SURROUNDING_TEXT => "AIDL::java::IRemoteInputConnection::getSurroundingText::server",
        remote_edit::BEGIN_BATCH_EDIT => "AIDL::java::IRemoteInputConnection::beginBatchEdit::server",
        remote_edit::END_BATCH_EDIT => "AIDL::java::IRemoteInputConnection::endBatchEdit::server",
        remote_edit::SEND_KEY_EVENT => "AIDL::java::IRemoteInputConnection::sendKeyEvent::server",
        DELETE_SURROUNDING_TEXT => "AIDL::java::IRemoteInputConnection::deleteSurroundingText::server",
        remote_edit::DELETE_SURROUNDING_TEXT_IN_CODE_POINTS =>
            "AIDL::java::IRemoteInputConnection::deleteSurroundingTextInCodePoints::server",
        FINISH_COMPOSING_TEXT => "AIDL::java::IRemoteInputConnection::finishComposingText::server",
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "android.view.inputmethod.RemoteInputConnectionImpl",
        method_name,
        transaction_code: code as i32,
        trace_name: Some(trace_name),
    })
}
fn configure(class: InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
            native_framework_binder_dispatch_client::preopen(endpoint, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
    let result = unsafe { crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(
            dispatch.platform_session(), failure)
    } };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
#[cfg(not(target_os = "android"))]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply)?;
    dispatch.finish(data, reply);
    Ok(())
}
