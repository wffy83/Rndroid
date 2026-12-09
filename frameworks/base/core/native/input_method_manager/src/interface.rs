// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethodManager transactions reached by initial IMM/KLM construction.
//! The IMMS authority stays in services.jar; this class only transports the original wire.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_subtype::InputMethodSubtype;
use crate::native_input_method_info::InputMethodInfo;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use std::sync::Arc;

/// Original IInputMethodManager Binder interface token, shared by its proxy and stub.
pub const DESCRIPTOR: &str = "com.android.internal.view.IInputMethodManager";
const ADD_CLIENT: TransactionCode = FIRST_CALL_TRANSACTION;
const SHOW_SOFT_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const HIDE_SOFT_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const START_INPUT_OR_WINDOW_GAINED_FOCUS: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const INPUT_METHOD_LIST: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const ENABLED_INPUT_METHOD_LIST: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const CURRENT_SUBTYPE: TransactionCode = FIRST_CALL_TRANSACTION + 12;
const ADDITIONAL_SUBTYPES: TransactionCode = FIRST_CALL_TRANSACTION + 13;
const ENABLED_SUBTYPES: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const REPORT_PERCEPTIBLE: TransactionCode = FIRST_CALL_TRANSACTION + 17;
const REMOVE_IME_SURFACE_FROM_WINDOW: TransactionCode = FIRST_CALL_TRANSACTION + 19;
const REMOVE_IME_SURFACE: TransactionCode = FIRST_CALL_TRANSACTION + 18;
const START_PROTO_DUMP: TransactionCode = FIRST_CALL_TRANSACTION + 20;
const IS_IME_TRACE_ENABLED: TransactionCode = FIRST_CALL_TRANSACTION + 21;
const GET_IME_TRACKER_SERVICE: TransactionCode = FIRST_CALL_TRANSACTION + 30;

/// Original nullable interface parameters and typed-list reply, without a business facade.
pub trait IInputMethodManager: Interface {
    /// Original synchronous client request to show the soft keyboard.
    fn show_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32, tool_type: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure>;
    /// Original hide request. Outer receiver Option is the Parcelable marker;
    /// its inner Option preserves a present ResultReceiver with a null Binder.
    fn hide_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure>;
    /// Original getInputMethodList and its nullable typed-list transport.
    fn input_method_list(&self, user: i32, direct_boot: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure>;
    /// Original getEnabledInputMethodList.
    fn enabled_input_method_list(&self, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure>;
    /// Original nullable current subtype getter.
    fn current_input_method_subtype(&self, user: i32)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure>;
    /// Original nullable String/typed-array additional-subtype setter.
    fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        subtypes: Option<&[Option<Arc<InputMethodSubtype>>]>, user: i32)
        -> Result<(), CallbackFailure>;
    /// Original tx9 parameters, including mutable same EditorInfo/local aliases.
    fn start_input_or_window_gained_focus(&self, request: StartInputRequest)
        -> Result<Option<Arc<crate::native_input_bind_result::InputBindResult>>, CallbackFailure>;
    /// Original singleton ImeTrackerService query; nullable generated Binder result.
    fn get_ime_tracker_service(&self)
        -> Result<Option<Strong<dyn crate::native_ime_tracker_interface::IImeTracker>>, CallbackFailure>;
    /// Original addClient, including calling identity and same-client death registration.
    fn add_client(&self, client: Option<SpIBinder>, fallback: Option<SpIBinder>, display: i32)
        -> Result<(), CallbackFailure>;
    /// Original getter's null IME ID/implicit-selection/user values. Nullable transport is
    /// retained separately from an empty real list, even though IMMS normally returns a list.
    fn enabled_subtypes(&self, id: Option<&[u16]>, implicit: bool, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodSubtype>>>>, CallbackFailure>;
    /// Original oneway report, locally synchronous with unchanged Binder identity.
    fn report_perceptible_async(&self, window: Option<SpIBinder>, perceptible: bool)
        -> Result<(), CallbackFailure>;
    /// Original oneway removal for the same nullable window token.
    fn remove_ime_surface_from_window_async(&self, window: Option<SpIBinder>)
        -> Result<(), CallbackFailure>;
    /// Original permission-enforced synchronous enqueue of MSG_REMOVE_IME_SURFACE.
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure>;
    /// Original live tracing service getter, not a hardcoded constructor default.
    fn is_ime_trace_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Original synchronous startProtoDump; null is not an empty proto/string.
    fn start_proto_dump(&self, bytes: Option<&[u8]>, source: i32, where_: Option<&[u16]>)
        -> Result<(), CallbackFailure>;
    /// Same IMMS.onTransact RuntimeException catch; direct local calls do not enter it.
    fn on_transact_exception(&self, failure: &CallbackFailure) -> Result<(), CallbackFailure>;
}
/// Original AIDL argument group. No policy, caches, validation or caller
/// identity live here; server receives the actual local values or Parcel values.
#[derive(Clone)]
pub struct StartInputRequest {
    /// Original startInputReason.
    pub reason: i32,
    /// Same nullable IInputMethodClient Binder.
    pub client: Option<SpIBinder>,
    /// Same nullable focused-window Binder.
    pub window: Option<SpIBinder>,
    /// Original startInputFlags.
    pub start_input_flags: i32,
    /// Original softInputMode.
    pub soft_input_mode: i32,
    /// Original windowFlags.
    pub window_flags: i32,
    /// Same nullable EditorInfo allocation.
    pub editor: Option<Arc<crate::native_editor_info::EditorInfo>>,
    /// Same nullable remote input-connection Binder.
    pub input_connection: Option<SpIBinder>,
    /// Same nullable accessibility input-connection Binder.
    pub accessibility_connection: Option<SpIBinder>,
    /// Original unverified target SDK argument.
    pub unverified_target_sdk: i32,
    /// Original userId argument.
    pub user_id: i32,
    /// Same nullable IME back-dispatcher allocation.
    pub ime_dispatcher: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>,
}
declare_binder_interface! {
    IInputMethodManager[DESCRIPTOR] {
        native: BnInputMethodManager(on_transact), proxy: BpInputMethodManager {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IInputMethodManager for Binder<BnInputMethodManager> {
    fn show_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32, tool_type: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        self.0.show_soft_input(client, window, token, flags, tool_type, receiver, reason)
    }
    fn hide_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        self.0.hide_soft_input(client, window, token, flags, receiver, reason)
    }
    fn input_method_list(&self, user: i32, direct_boot: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure> {
        self.0.input_method_list(user, direct_boot)
    }
    fn enabled_input_method_list(&self, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure> {
        self.0.enabled_input_method_list(user)
    }
    fn current_input_method_subtype(&self, user: i32)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        self.0.current_input_method_subtype(user)
    }
    fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        subtypes: Option<&[Option<Arc<InputMethodSubtype>>]>, user: i32)
        -> Result<(), CallbackFailure> { self.0.set_additional_input_method_subtypes(id, subtypes, user) }
    fn start_input_or_window_gained_focus(&self, request: StartInputRequest)
        -> Result<Option<Arc<crate::native_input_bind_result::InputBindResult>>, CallbackFailure> {
        self.0.start_input_or_window_gained_focus(request)
    }
    fn get_ime_tracker_service(&self)
        -> Result<Option<Strong<dyn crate::native_ime_tracker_interface::IImeTracker>>, CallbackFailure> {
        self.0.get_ime_tracker_service()
    }
    fn report_perceptible_async(&self, window: Option<SpIBinder>, perceptible: bool)
        -> Result<(), CallbackFailure> { self.0.report_perceptible_async(window, perceptible) }
    fn remove_ime_surface_from_window_async(&self, window: Option<SpIBinder>)
        -> Result<(), CallbackFailure> { self.0.remove_ime_surface_from_window_async(window) }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> { self.0.remove_ime_surface() }
    fn is_ime_trace_enabled(&self) -> Result<bool, CallbackFailure> { self.0.is_ime_trace_enabled() }
    fn start_proto_dump(&self, bytes: Option<&[u8]>, source: i32, where_: Option<&[u16]>)
        -> Result<(), CallbackFailure> { self.0.start_proto_dump(bytes, source, where_) }
    fn on_transact_exception(&self, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
        self.0.on_transact_exception(failure)
    }
    fn add_client(&self, client: Option<SpIBinder>, fallback: Option<SpIBinder>, display: i32)
        -> Result<(), CallbackFailure> { self.0.add_client(client, fallback, display) }
    fn enabled_subtypes(&self, id: Option<&[u16]>, implicit: bool, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodSubtype>>>>, CallbackFailure> {
        self.0.enabled_subtypes(id, implicit, user)
    }
}
impl IInputMethodManager for BpInputMethodManager {
    fn show_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32, tool_type: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        let reply = query_reply(&self.binder, SHOW_SOFT_INPUT, |mut parcel| {
            use native_binder_death::proxy::{write_int, write_strong_binder};
            let mut write = || -> binder::Result<()> {
                write_strong_binder(&mut parcel, client.as_ref())?;
                write_strong_binder(&mut parcel, window.as_ref())?;
                crate::native_ime_tracker_token::write_typed(&mut parcel, token.map(Arc::as_ref))?;
                write_int(&mut parcel, flags)?;
                write_int(&mut parcel, tool_type)?;
                write_int(&mut parcel, i32::from(receiver.is_some()))?;
                if let Some(receiver) = &receiver {
                    write_strong_binder(&mut parcel, receiver.as_ref())?;
                }
                write_int(&mut parcel, reason)
            };
            write().map_err(native_binder_failure_sdk::status_to_callback_failure)
        })?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn hide_soft_input(&self, client: Option<SpIBinder>, window: Option<SpIBinder>,
        token: Option<&Arc<crate::native_ime_tracker_token::Token>>, flags: i32,
        receiver: Option<Option<SpIBinder>>, reason: i32) -> Result<bool, CallbackFailure> {
        let reply = query_reply(&self.binder, HIDE_SOFT_INPUT, |mut parcel| {
            use native_binder_death::proxy::{write_int, write_strong_binder};
            let mut write = || -> binder::Result<()> {
                write_strong_binder(&mut parcel, client.as_ref())?;
                write_strong_binder(&mut parcel, window.as_ref())?;
                crate::native_ime_tracker_token::write_typed(&mut parcel, token.map(Arc::as_ref))?;
                write_int(&mut parcel, flags)?;
                write_int(&mut parcel, i32::from(receiver.is_some()))?;
                if let Some(receiver) = &receiver { write_strong_binder(&mut parcel, receiver.as_ref())?; }
                write_int(&mut parcel, reason)
            };
            write().map_err(native_binder_failure_sdk::status_to_callback_failure)
        })?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()) != 0)
    }
    fn input_method_list(&self, user: i32, direct_boot: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure> {
        let reply = query_reply(&self.binder, INPUT_METHOD_LIST, |mut parcel| {
            native_binder_death::proxy::write_int(&mut parcel, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut parcel, direct_boot)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        })?;
        read_info_list(reply.borrowed_ref())
    }
    fn enabled_input_method_list(&self, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure> {
        let reply = query_reply(&self.binder, ENABLED_INPUT_METHOD_LIST, |mut parcel| {
            native_binder_death::proxy::write_int(&mut parcel, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        })?;
        read_info_list(reply.borrowed_ref())
    }
    fn current_input_method_subtype(&self, user: i32)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        let reply = query_reply(&self.binder, CURRENT_SUBTYPE, |mut parcel| {
            native_binder_death::proxy::write_int(&mut parcel, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        })?;
        let parcel = reply.borrowed_ref();
        Ok(if native_binder_death::proxy::read_int(parcel) != 0 {
            Some(InputMethodSubtype::read_from_parcel(parcel)?)
        } else { None })
    }
    fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        subtypes: Option<&[Option<Arc<InputMethodSubtype>>]>, user: i32)
        -> Result<(), CallbackFailure> {
        query_reply(&self.binder, ADDITIONAL_SUBTYPES, |mut parcel| {
            native_binder_death::proxy::write_string16(&mut parcel, id)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_death::proxy::write_int(&mut parcel,
                subtypes.map_or(-1, |values| values.len() as i32))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            if let Some(subtypes) = subtypes {
                for value in subtypes {
                    native_binder_death::proxy::write_int(&mut parcel, i32::from(value.is_some()))
                        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                    if let Some(value) = value { value.write_to_parcel(&mut parcel)
                        .map_err(native_binder_failure_sdk::status_to_callback_failure)?; }
                }
            }
            native_binder_death::proxy::write_int(&mut parcel, user)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        }).map(|_| ())
    }
    fn start_input_or_window_gained_focus(&self, request: StartInputRequest)
        -> Result<Option<Arc<crate::native_input_bind_result::InputBindResult>>, CallbackFailure> {
        let mut reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), START_INPUT_OR_WINDOW_GAINED_FOCUS, 0, true,
            |mut parcel| {
                use native_binder_death::proxy::{write_int, write_strong_binder};
                macro_rules! integer { ($value:expr) => { write_int(&mut parcel, $value).map_err(native_binder_failure_sdk::status_to_callback_failure)? }; }
                write_int(&mut parcel, request.reason).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_strong_binder(&mut parcel, request.client.as_ref()).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_strong_binder(&mut parcel, request.window.as_ref()).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                integer!(request.start_input_flags); integer!(request.soft_input_mode); integer!(request.window_flags);
                integer!(i32::from(request.editor.is_some()));
                if let Some(editor) = &request.editor { editor.write_to_parcel(&mut parcel, 0)?; }
                write_strong_binder(&mut parcel, request.input_connection.as_ref()).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_strong_binder(&mut parcel, request.accessibility_connection.as_ref()).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                integer!(request.unverified_target_sdk); integer!(request.user_id);
                integer!(i32::from(request.ime_dispatcher.is_some()));
                if let Some(dispatcher) = &request.ime_dispatcher { dispatcher.write_to_parcel(&mut parcel, 0)?; }
                Ok(())
            }).map_err(|failure| failure.failure)?.parcel.expect("synchronous original startInputOrWindowGainedFocus reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let mut parcel = reply.borrowed();
        Ok(if native_binder_death::proxy::read_int(&parcel) != 0 {
            Some(Arc::new(crate::native_input_bind_result::InputBindResult::read_from_parcel(&mut parcel)?))
        } else { None })
    }
    fn get_ime_tracker_service(&self)
        -> Result<Option<Strong<dyn crate::native_ime_tracker_interface::IImeTracker>>, CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), GET_IME_TRACKER_SERVICE, 0, true,
            |_| Ok(())).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous original getImeTrackerService reply");
        let reply = reply.borrowed_ref();
        crate::native_parcel_owner::read_original_sync_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_death::proxy::read_strong_binder(reply).map(
            crate::native_ime_tracker_interface::from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn start_proto_dump(&self, bytes: Option<&[u8]>, source: i32, where_: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), START_PROTO_DUMP, 0, true,
            |mut request| {
                native_binder_death::proxy::write_byte_array(&mut request, bytes)?;
                native_binder_death::proxy::write_int(&mut request, source)?;
                native_binder_death::proxy::write_string16(&mut request, where_)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous original startProtoDump reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn report_perceptible_async(&self, window: Option<SpIBinder>, perceptible: bool)
        -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), REPORT_PERCEPTIBLE, FLAG_ONEWAY,
            false, |mut request| {
                native_binder_death::proxy::write_strong_binder(&mut request, window.as_ref())?;
                native_binder_death::proxy::write_int(&mut request, i32::from(perceptible))
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn remove_ime_surface_from_window_async(&self, window: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), REMOVE_IME_SURFACE_FROM_WINDOW,
            FLAG_ONEWAY, false, |mut request|
                native_binder_death::proxy::write_strong_binder(&mut request, window.as_ref()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        query_reply(&self.binder, REMOVE_IME_SURFACE, |_| Ok(())).map(|_| ())
    }
    fn is_ime_trace_enabled(&self) -> Result<bool, CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), IS_IME_TRACE_ENABLED, 0, true,
            |_| Ok(())).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous original isImeTraceEnabled reply");
        let reply = reply.borrowed_ref();
        crate::native_parcel_owner::read_original_sync_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(native_binder_death::proxy::read_int(reply) != 0)
    }
    fn on_transact_exception(&self, _: &CallbackFailure) -> Result<(), CallbackFailure> {
        Err(native_binder_failure_sdk::status_to_callback_failure(StatusCode::INVALID_OPERATION.into()))
    }
    fn add_client(&self, client: Option<SpIBinder>, fallback: Option<SpIBinder>, display: i32)
        -> Result<(), CallbackFailure> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), ADD_CLIENT, 0, true, |mut request| {
                native_binder_death::proxy::write_strong_binder(&mut request, client.as_ref())?;
                native_binder_death::proxy::write_strong_binder(&mut request, fallback.as_ref())?;
                native_binder_death::proxy::write_int(&mut request, display)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous original addClient reply");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn enabled_subtypes(&self, id: Option<&[u16]>, implicit: bool, user: i32)
        -> Result<Option<Vec<Option<Arc<InputMethodSubtype>>>>, CallbackFailure> {
        use native_binder_death::proxy::{read_int, write_int, write_string16};
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), ENABLED_SUBTYPES, 0, true, |mut request| {
                write_string16(&mut request, id)?;
                write_int(&mut request, i32::from(implicit))?;
                write_int(&mut request, user)
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .parcel.expect("synchronous original enabled subtype reply");
        let reply = reply.borrowed_ref();
        crate::native_parcel_owner::read_original_sync_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let count = read_int(reply);
        if count < 0 { return Ok(None); }
        let mut subtypes = Vec::new();
        for _ in 0..count {
            subtypes.push(if read_int(reply) != 0 {
                Some(InputMethodSubtype::read_from_parcel(reply)?)
            } else { None });
        }
        Ok(Some(subtypes))
    }
}

/// Original Stub.asInterface: same local receiver when available, otherwise its actual proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IInputMethodManager>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IInputMethodManager>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpInputMethodManager::from_binder(binder)?)))
}

fn query_reply(binder: &SpIBinder, code: TransactionCode,
    write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
    -> Result<binder::binder_impl::Parcel, CallbackFailure> {
    let reply = native_binder_failure_sdk::transact_with_descriptor(binder,
        &DESCRIPTOR.to_utf16_vec(), code, 0, true, write)
        .map_err(|failure| failure.failure)?.parcel.expect("synchronous original IMMS query reply");
    crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    Ok(reply)
}
fn read_info_list(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<Option<Arc<InputMethodInfo>>>>, CallbackFailure> {
    let length = native_binder_death::proxy::read_int(parcel);
    if length < 0 { return Ok(None); }
    let mut values = Vec::new();
    for _ in 0..length {
        values.push(if native_binder_death::proxy::read_int(parcel) == 0 { None }
            else { Some(InputMethodInfo::read_from_parcel(parcel)?) });
    }
    Ok(Some(values))
}
fn write_info_list(parcel: &mut BorrowedParcel<'_>, values: Option<Vec<Option<Arc<InputMethodInfo>>>>)
    -> Result<(), CallbackFailure> {
    native_binder_death::proxy::write_int(parcel, values.as_ref().map_or(-1, |values| values.len() as i32))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(values) = values {
        for value in values {
            native_binder_death::proxy::write_int(parcel, i32::from(value.is_some()))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            if let Some(value) = value { value.write_to_parcel(parcel)?; }
        }
    }
    Ok(())
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code {
        SHOW_SOFT_INPUT => ("showSoftInput", "AIDL::java::IInputMethodManager::showSoftInput::server"),
        HIDE_SOFT_INPUT => ("hideSoftInput", "AIDL::java::IInputMethodManager::hideSoftInput::server"),
        ADD_CLIENT => ("addClient", "AIDL::java::IInputMethodManager::addClient::server"),
        START_INPUT_OR_WINDOW_GAINED_FOCUS => ("startInputOrWindowGainedFocus",
            "AIDL::java::IInputMethodManager::startInputOrWindowGainedFocus::server"),
        INPUT_METHOD_LIST => ("getInputMethodList", "AIDL::java::IInputMethodManager::getInputMethodList::server"),
        ENABLED_INPUT_METHOD_LIST => ("getEnabledInputMethodList", "AIDL::java::IInputMethodManager::getEnabledInputMethodList::server"),
        CURRENT_SUBTYPE => ("getCurrentInputMethodSubtype", "AIDL::java::IInputMethodManager::getCurrentInputMethodSubtype::server"),
        ADDITIONAL_SUBTYPES => ("setAdditionalInputMethodSubtypes", "AIDL::java::IInputMethodManager::setAdditionalInputMethodSubtypes::server"),
        ENABLED_SUBTYPES => ("getEnabledInputMethodSubtypeList",
            "AIDL::java::IInputMethodManager::getEnabledInputMethodSubtypeList::server"),
        REPORT_PERCEPTIBLE => ("reportPerceptibleAsync",
            "AIDL::java::IInputMethodManager::reportPerceptibleAsync::server"),
        REMOVE_IME_SURFACE_FROM_WINDOW => ("removeImeSurfaceFromWindowAsync",
            "AIDL::java::IInputMethodManager::removeImeSurfaceFromWindowAsync::server"),
        REMOVE_IME_SURFACE => ("removeImeSurface", "AIDL::java::IInputMethodManager::removeImeSurface::server"),
        IS_IME_TRACE_ENABLED => ("isImeTraceEnabled",
            "AIDL::java::IInputMethodManager::isImeTraceEnabled::server"),
        START_PROTO_DUMP => ("startProtoDump",
            "AIDL::java::IInputMethodManager::startProtoDump::server"),
        GET_IME_TRACKER_SERVICE => ("getImeTrackerService",
            "AIDL::java::IInputMethodManager::getImeTrackerService::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.inputmethod.InputMethodManagerService",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(service: &dyn IInputMethodManager, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use native_binder_death::proxy::{read_int, read_string16, read_strong_binder, write_int};
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        match code {
            SHOW_SOFT_INPUT | HIDE_SOFT_INPUT => {
                let client = read_strong_binder(data); let window = read_strong_binder(data);
                let token = crate::native_ime_tracker_token::read_typed(data)?;
                let flags = read_int(data);
                let tool_type = if code == SHOW_SOFT_INPUT { Some(read_int(data)) } else { None };
                let receiver = if read_int(data) != 0 { Some(read_strong_binder(data)) } else { None };
                let reason = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let result = match tool_type {
                    Some(tool_type) => service.show_soft_input(client, window, token.as_ref(), flags,
                        tool_type, receiver, reason)?,
                    None => service.hide_soft_input(client, window, token.as_ref(), flags, receiver, reason)?,
                };
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_int(reply, i32::from(result)).map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            START_INPUT_OR_WINDOW_GAINED_FOCUS => {
                let reason = read_int(data); let client = read_strong_binder(data); let window = read_strong_binder(data);
                let start_input_flags = read_int(data); let soft_input_mode = read_int(data); let window_flags = read_int(data);
                let editor = if read_int(data) != 0 { Some(crate::native_editor_info::EditorInfo::read_from_parcel(data)?) } else { None };
                let input_connection = read_strong_binder(data); let accessibility_connection = read_strong_binder(data);
                let unverified_target_sdk = read_int(data); let user_id = read_int(data);
                let ime_dispatcher = if read_int(data) != 0 { Some(crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher::read_from_parcel(data)?) } else { None };
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let result = service.start_input_or_window_gained_focus(StartInputRequest { reason, client, window,
                    start_input_flags, soft_input_mode, window_flags, editor, input_connection, accessibility_connection,
                    unverified_target_sdk, user_id, ime_dispatcher })?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_int(reply, i32::from(result.is_some())).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(result) = result { result.write_to_parcel(reply, 1)?; }
                Ok(())
            },
            GET_IME_TRACKER_SERVICE => {
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let tracker = service.get_ime_tracker_service()?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                let tracker = tracker.as_ref().map(|service| service.as_binder());
                native_binder_death::proxy::write_strong_binder(reply, tracker.as_ref())
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            START_PROTO_DUMP => {
                let bytes = native_binder_death::proxy::create_byte_array(data)?;
                let source = read_int(data);
                let where_ = read_string16(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.start_proto_dump(bytes.as_deref(), source, where_.as_deref())?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            REPORT_PERCEPTIBLE => {
                let window = read_strong_binder(data);
                let perceptible = read_int(data) != 0;
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.report_perceptible_async(window, perceptible)
            },
            REMOVE_IME_SURFACE_FROM_WINDOW => {
                let window = read_strong_binder(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.remove_ime_surface_from_window_async(window)
            },
            REMOVE_IME_SURFACE => {
                service.remove_ime_surface()?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            IS_IME_TRACE_ENABLED => {
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let enabled = service.is_ime_trace_enabled()?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_int(reply, i32::from(enabled)).map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            ADD_CLIENT => {
                let client = read_strong_binder(data);
                let fallback = read_strong_binder(data);
                let display = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.add_client(client, fallback, display)?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            INPUT_METHOD_LIST => {
                let user = read_int(data); let direct_boot = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let list = service.input_method_list(user, direct_boot)?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_info_list(reply, list)
            },
            ENABLED_INPUT_METHOD_LIST => {
                let user = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let list = service.enabled_input_method_list(user)?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_info_list(reply, list)
            },
            CURRENT_SUBTYPE => {
                let user = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let subtype = service.current_input_method_subtype(user)?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_int(reply, i32::from(subtype.is_some()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(subtype) = subtype { subtype.write_to_parcel(reply)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?; }
                Ok(())
            },
            ADDITIONAL_SUBTYPES => {
                let id = read_string16(data);
                let length = read_int(data);
                let values = if length < 0 { None } else {
                    let mut values = Vec::new();
                    for _ in 0..length {
                        values.push(if read_int(data) == 0 { None }
                            else { Some(InputMethodSubtype::read_from_parcel(data)?) });
                    }
                    Some(values)
                };
                let user = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                service.set_additional_input_method_subtypes(id.as_deref(), values.as_deref(), user)?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)
            },
            ENABLED_SUBTYPES => {
                let id = read_string16(data);
                let implicit = read_int(data) != 0;
                let user = read_int(data);
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let list = service.enabled_subtypes(id.as_deref(), implicit, user)?;
                write_int(reply, 0).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                match list {
                    None => write_int(reply, -1).map_err(native_binder_failure_sdk::status_to_callback_failure),
                    Some(list) => {
                        write_int(reply, list.len() as i32)
                            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                        for subtype in list {
                            write_int(reply, i32::from(subtype.is_some()))
                                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                            if let Some(subtype) = subtype {
                                subtype.write_to_parcel(reply)
                                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                            }
                        }
                        Ok(())
                    },
                }
            },
            _ => unreachable!("selected original IInputMethodManager transaction"),
        }
    })();
    if let Err(failure) = result {
        // IMMS's own override runs before Binder.execTransact, preserving its
        // RuntimeException-only/SecurityException exclusion and same failure.
        let failure = service.on_transact_exception(&failure).err().unwrap_or(failure);
        let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        // Actual ingress mode, not the availability of a Throwable readout,
        // selects the original one-way catch/log or deferred fatal boundary.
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
#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::OriginalSyncReply;
    let result = unsafe { crate::native_framework_binder_dispatch_owner::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        crate::native_framework_binder_dispatch_owner::escape_original_sync_failure(dispatch.platform_session(), failure)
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
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Parcel#readException()
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
