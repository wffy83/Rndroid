// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IInputMethod initialization wire. IMMS and the actual IME wrapper
//! retain their own state and lifecycle; constructing an interface is not readiness.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original token-scoped privileged-operations Binder interface.
pub mod privileged_operations;
/// Original token-scoped helper and weak registry, resident in Framework only.
pub mod privileged_wrapper;
/// Original nullable session-created callback Binder interface.
pub mod session_callback;
/// Original IAndroidFuture completion for void, text and cursor-mode results.
pub mod android_future;
mod start_input_params;
pub use start_input_params::StartInputParams;

/// Original generated interface descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.inputmethod.IInputMethod";
const INITIALIZE_INTERNAL: TransactionCode = FIRST_CALL_TRANSACTION;
const BIND_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const UNBIND_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 3;
const START_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const ON_NAV_BUTTON_FLAGS_CHANGED: TransactionCode = FIRST_CALL_TRANSACTION + 5;
const CREATE_SESSION: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const SET_SESSION_ENABLED: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const SHOW_SOFT_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 8;
const HIDE_SOFT_INPUT: TransactionCode = FIRST_CALL_TRANSACTION + 9;
const UPDATE_EDITOR_TOOL_TYPE: TransactionCode = FIRST_CALL_TRANSACTION + 10;

/// The original oneway showSoftInput/hideSoftInput arguments.
pub struct SoftInputRequest {
    /// Token of the input window that initiated the request.
    pub window: Option<SpIBinder>,
    /// Optional tracker token from this same request.
    pub stats: Option<Arc<crate::native_ime_tracker_token::Token>>,
    /// InputMethod show or hide flags.
    pub flags: i32,
    /// ResultReceiver presence and its original binder.
    pub receiver: Option<Option<SpIBinder>>,
}

/// Original structured InitParams. Each Binder is the same original allocation;
/// keeping its typed wire here does not create another IME/service authority.
pub struct InitParams {
    identity: native_handler_runtime::ObjectToken,
    identity_hash: std::sync::OnceLock<i32>,
    /// Original nullable window token.
    pub token: Option<SpIBinder>,
    /// Original nullable IInputMethodPrivilegedOperations Binder.
    pub privileged_operations: Option<SpIBinder>,
    /// Original InputMethodNavButtonFlags bit mask.
    pub navigation_bar_flags: i32,
}
impl Default for InitParams {
    fn default() -> Self { Self::new(None, None, 0) }
}
impl InitParams {
    /// Original allocation, retaining the actual nullable Binder fields.
    pub fn new(token: Option<SpIBinder>, privileged_operations: Option<SpIBinder>,
        navigation_bar_flags: i32) -> Self {
        Self { identity: native_handler_runtime::ObjectToken::new(),
            identity_hash: std::sync::OnceLock::new(), token,
            privileged_operations, navigation_bar_flags }
    }
    /// Same original object's constructor-issued identity, never an adapter token.
    pub fn object_token(&self) -> native_handler_runtime::ObjectToken { self.identity }
    /// InitParams has no JavaDerive(toString): it inherits Object's original body.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let hash = *self.identity_hash.get_or_init(|| {
            extern "C" { fn arc4random() -> u32; }
            (unsafe { arc4random() } & 0x7fff_ffff).max(1) as i32
        });
        native_object_sdk::default_to_string("com.android.internal.inputmethod.IInputMethod$InitParams", hash)
    }
    /// Transparent Message.obj projection of this SAME Parcelable allocation.
    pub fn message_object(value: Arc<Self>) -> Arc<dyn crate::native_message::RustMessageObject> {
        Arc::new(InitMessage(value))
    }
    /// Recovers that same original allocation, not a copy of its fields.
    pub fn from_message_object(object: &dyn crate::native_message::RustMessageObject) -> Option<Arc<Self>> {
        object.as_any().downcast_ref::<InitMessage>().map(|value| value.0.clone())
    }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        use native_binder_death::proxy::{write_int, write_strong_binder};
        let start = parcel.get_data_position();
        write_int(parcel, 0)?;
        write_strong_binder(parcel, self.token.as_ref())?;
        write_strong_binder(parcel, self.privileged_operations.as_ref())?;
        write_int(parcel, self.navigation_bar_flags)?;
        let end = parcel.get_data_position();
        // Generated Java updates the size/position only on the normal path.
        unsafe { parcel.set_data_position(start) }.map_err(binder::Status::from)?;
        write_int(parcel, end.wrapping_sub(start))?;
        unsafe { parcel.set_data_position(end) }.map_err(binder::Status::from)
    }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        use native_binder_death::proxy::{read_int, read_strong_binder};
        let start = parcel.get_data_position();
        let size = read_int(parcel);
        let result = (|| {
            if size < 4 { return Err(bad_parcelable("Parcelable too small")); }
            let mut value = Self::default();
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.token = read_strong_binder(parcel);
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.privileged_operations = read_strong_binder(parcel);
            if parcel.get_data_position().wrapping_sub(start) >= size { return Ok(value); }
            value.navigation_bar_flags = read_int(parcel);
            Ok(value)
        })();
        // Original generated readFromParcel finally, including its error priority.
        if start > i32::MAX.wrapping_sub(size) {
            return Err(bad_parcelable("Overflow in the size of parcelable"));
        }
        unsafe { parcel.set_data_position(start.wrapping_add(size)) }
            .map_err(|code| native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        result
    }
}
struct InitMessage(Arc<InitParams>);
impl crate::native_message::RustMessageObject for InitMessage {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.0.object_token() }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.0.to_string_utf16().map(Some)
    }
    fn original_parcelable(&self) -> Result<Option<native_bundle_object_client::Parcelable>, CallbackFailure> {
        Ok(Some(init_parcelable(self.0.clone())))
    }
}
fn init_parcelable(value: Arc<InitParams>) -> native_bundle_object_client::Parcelable {
    use native_bundle_object_client::{Parcelable, ParcelableOps, ParcelableReference, ParcelResult, Text};
    use std::ffi::c_void;
    // API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn clone_reference(value: *const c_void) -> *const c_void {
        Arc::increment_strong_count(value.cast::<InitParams>()); value
    }
    // API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<InitParams>())); }
    // API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn class_name(_: *const c_void) -> Text {
        let name = "com.android.internal.inputmethod.IInputMethod$InitParams";
        Text { data: name.as_ptr(), length: name.len() }
    }
    // API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn write(value: *const c_void, parcel: *mut c_void, _: i32) -> ParcelResult {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast()).expect("original Parcelable borrowed Parcel");
        let failure = (*value.cast::<InitParams>()).write_to_parcel(&mut parcel).err()
            .map(native_binder_failure_sdk::status_to_callback_failure)
            .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle);
        ParcelResult { status: 0, failure }
    }
    // API: M:android.os.Parcelable#describeContents()
    unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }
    static OPS: ParcelableOps = ParcelableOps { clone_reference, release, class_name, write, describe_contents };
    unsafe { Parcelable::from_owned(ParcelableReference { object: Arc::into_raw(value).cast(), operations: &OPS }) }
}
fn bad_parcelable(message: &str) -> CallbackFailure {
    native_framework_exception_sdk::bad_parcelable_message(Some(
        &message.to_utf16_vec()))
}

/// Required real wrapper operations; no default successful IME receiver exists.
pub trait IInputMethod: Interface {
    /// Original oneway show/hide, delivered in order with the editor session commands.
    fn set_soft_input_visibility(&self, show: bool, request: SoftInputRequest)
        -> Result<(), CallbackFailure>;
    /// Pointer tool most recently used to interact with the editor.
    fn update_editor_tool_type(&self, tool_type: i32) -> Result<(), CallbackFailure>;
    /// Same local wrapper operation; remote transport is original oneway.
    fn initialize_internal(&self, params: Option<InitParams>) -> Result<(), CallbackFailure>;
    /// Original bindInput retains the same immutable application binding value.
    fn bind_input(&self, binding: Option<Arc<crate::native_input_binding::InputBinding>>) -> Result<(), CallbackFailure>;
    /// Original unbindInput on the actual wrapper, not a local readiness toggle.
    fn unbind_input(&self) -> Result<(), CallbackFailure>;
    /// Original structured startInput operation on the actual selected wrapper.
    fn start_input(&self, params: Option<StartInputParams>) -> Result<(), CallbackFailure>;
    /// Original navigation flags notification; remote transport is oneway and
    /// the actual wrapper delivers it through its same HandlerCaller.
    fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure>;
    /// Original createSession retains this same InputChannel object through the
    /// wrapper's HandlerCaller delivery. Arc clones do not duplicate its endpoint or FD.
    fn create_session(&self, channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>,
        callback: Option<SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original enable/disable request retains the same nullable typed session.
    fn set_session_enabled(&self, session: Option<Strong<dyn crate::native_input_method_session::IInputMethodSession>>,
        enabled: bool) -> Result<(), CallbackFailure>;
    /// Original Object.toString diagnostic of this same allocation.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Generated interface wrapper identity, not IBinder.isRemote().
    fn is_proxy(&self) -> bool;
}
declare_binder_interface! {
    IInputMethod[DESCRIPTOR] {
        native: BnInputMethod(on_transact), proxy: BpInputMethod {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IInputMethod for Binder<BnInputMethod> {
    fn set_soft_input_visibility(&self, show: bool, request: SoftInputRequest)
        -> Result<(), CallbackFailure> { self.0.set_soft_input_visibility(show, request) }
    fn update_editor_tool_type(&self, tool_type: i32) -> Result<(), CallbackFailure> {
        self.0.update_editor_tool_type(tool_type)
    }
    fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        self.0.on_nav_button_flags_changed(flags)
    }
    fn bind_input(&self, binding: Option<Arc<crate::native_input_binding::InputBinding>>) -> Result<(), CallbackFailure> {
        self.0.bind_input(binding)
    }
    fn unbind_input(&self) -> Result<(), CallbackFailure> { self.0.unbind_input() }
    fn start_input(&self, params: Option<StartInputParams>) -> Result<(), CallbackFailure> {
        self.0.start_input(params)
    }
    fn initialize_internal(&self, params: Option<InitParams>) -> Result<(), CallbackFailure> {
        self.0.initialize_internal(params)
    }
    fn create_session(&self, channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>,
        callback: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        self.0.create_session(channel, callback)
    }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> { self.0.to_string_utf16() }
    fn set_session_enabled(&self, session: Option<Strong<dyn crate::native_input_method_session::IInputMethodSession>>,
        enabled: bool) -> Result<(), CallbackFailure> { self.0.set_session_enabled(session, enabled) }
    fn is_proxy(&self) -> bool { false }
}
impl IInputMethod for BpInputMethod {
    fn set_soft_input_visibility(&self, show: bool, request: SoftInputRequest)
        -> Result<(), CallbackFailure> {
        let code = if show { SHOW_SOFT_INPUT } else { HIDE_SOFT_INPUT };
        native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false, |mut data| {
                use native_binder_death::proxy::{write_int, write_strong_binder};
                write_strong_binder(&mut data, request.window.as_ref())?;
                crate::native_ime_tracker_token::write_typed(&mut data, request.stats.as_deref())?;
                write_int(&mut data, request.flags)?;
                write_int(&mut data, i32::from(request.receiver.is_some()))?;
                if let Some(receiver) = request.receiver.as_ref() {
                    write_strong_binder(&mut data, receiver.as_ref())?;
                }
                Ok(())
            }).map(|_| ()).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn update_editor_tool_type(&self, tool_type: i32) -> Result<(), CallbackFailure> {
        native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), UPDATE_EDITOR_TOOL_TYPE, FLAG_ONEWAY, false,
            |mut data| native_binder_death::proxy::write_int(&mut data, tool_type))
            .map(|_| ()).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        let result = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), ON_NAV_BUTTON_FLAGS_CHANGED,
            FLAG_ONEWAY, false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, flags)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }).map_err(|error| error.failure)?;
        drop(result); // Original unversioned oneway proxy ignores transact's boolean.
        Ok(())
    }
    fn set_session_enabled(&self, session: Option<Strong<dyn crate::native_input_method_session::IInputMethodSession>>,
        enabled: bool) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), SET_SESSION_ENABLED, FLAG_ONEWAY,
            false, |mut parcel| {
                let session = session.as_ref().map(|session| session.as_binder());
                native_binder_death::proxy::write_strong_binder(&mut parcel, session.as_ref())?;
                native_binder_death::proxy::write_int(&mut parcel, i32::from(enabled))
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn bind_input(&self, binding: Option<Arc<crate::native_input_binding::InputBinding>>) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), BIND_INPUT, FLAG_ONEWAY,
            false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, i32::from(binding.is_some()))?;
                if let Some(binding) = &binding { binding.write_to_parcel(&mut parcel)?; }
                Ok(())
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn unbind_input(&self) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), UNBIND_INPUT, FLAG_ONEWAY,
            false, |_| Ok(())).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result);
        Ok(())
    }
    fn start_input(&self, params: Option<StartInputParams>) -> Result<(), CallbackFailure> {
        let result = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), START_INPUT, FLAG_ONEWAY,
            false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, i32::from(params.is_some()))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                if let Some(params) = &params { params.write_to_parcel(&mut parcel)?; }
                Ok(())
            }).map_err(|error| error.failure)?;
        drop(result);
        Ok(())
    }
    fn create_session(&self, channel: Option<Arc<crate::native_framework_input_channel::InputChannel>>,
        callback: Option<SpIBinder>) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), CREATE_SESSION, FLAG_ONEWAY,
            false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, i32::from(channel.is_some()))?;
                if let Some(channel) = channel { channel.write_to_parcel(&mut parcel, false); }
                native_binder_death::proxy::write_strong_binder(&mut parcel, callback.as_ref())
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        drop(result); // Original oneway proxy ignores transact's boolean.
        Ok(())
    }
    fn initialize_internal(&self, params: Option<InitParams>) -> Result<(), CallbackFailure> {
        let result = native_binder_death::proxy::transact_with_descriptor_typed(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), INITIALIZE_INTERNAL, FLAG_ONEWAY,
            false, |mut parcel| {
                native_binder_death::proxy::write_int(&mut parcel, i32::from(params.is_some()))?;
                if let Some(params) = params.as_ref() { params.write_to_parcel(&mut parcel)?; }
                Ok(())
            }).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // Original unversioned Java oneway proxy ignores transact's boolean.
        drop(result);
        Ok(())
    }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    fn is_proxy(&self) -> bool { true }
}

/// Original Stub.asInterface: a matching local wrapper is returned directly;
/// otherwise create the proxy even when the underlying Binder is local.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IInputMethod>> {
    if let Ok(local) = Binder::<BnInputMethod>::try_from(binder.clone()) {
        return Ok(Strong::new(Box::new(local)));
    }
    Ok(Strong::new(Box::new(BpInputMethod::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        INITIALIZE_INTERNAL => ("initializeInternal", "AIDL::java::IInputMethod::initializeInternal::server"),
        BIND_INPUT => ("bindInput", "AIDL::java::IInputMethod::bindInput::server"),
        UNBIND_INPUT => ("unbindInput", "AIDL::java::IInputMethod::unbindInput::server"),
        START_INPUT => ("startInput", "AIDL::java::IInputMethod::startInput::server"),
        ON_NAV_BUTTON_FLAGS_CHANGED => ("onNavButtonFlagsChanged", "AIDL::java::IInputMethod::onNavButtonFlagsChanged::server"),
        CREATE_SESSION => ("createSession", "AIDL::java::IInputMethod::createSession::server"),
        SET_SESSION_ENABLED => ("setSessionEnabled", "AIDL::java::IInputMethod::setSessionEnabled::server"),
        SHOW_SOFT_INPUT => ("showSoftInput", "AIDL::java::IInputMethod::showSoftInput::server"),
        HIDE_SOFT_INPUT => ("hideSoftInput", "AIDL::java::IInputMethod::hideSoftInput::server"),
        UPDATE_EDITOR_TOOL_TYPE => ("updateEditorToolType", "AIDL::java::IInputMethod::updateEditorToolType::server"),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "android.inputmethodservice.IInputMethodWrapper",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name),
    })
}
fn on_transact(service: &dyn IInputMethod, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| {
        if matches!(code, SHOW_SOFT_INPUT | HIDE_SOFT_INPUT) {
            use native_binder_death::proxy::{read_int, read_strong_binder};
            let window = read_strong_binder(data);
            let stats = crate::native_ime_tracker_token::read_typed(data)?;
            let flags = read_int(data);
            let receiver = (read_int(data) != 0).then(|| read_strong_binder(data));
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.set_soft_input_visibility(code == SHOW_SOFT_INPUT,
                SoftInputRequest { window, stats, flags, receiver });
        }
        if code == UPDATE_EDITOR_TOOL_TYPE {
            let tool_type = native_binder_death::proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.update_editor_tool_type(tool_type);
        }
        if code == SET_SESSION_ENABLED {
            let session = native_binder_death::proxy::read_strong_binder(data)
                .map(crate::native_input_method_session::from_binder).transpose()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let enabled = native_binder_death::proxy::read_int(data) != 0;
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.set_session_enabled(session, enabled);
        }
        if code == BIND_INPUT {
            let binding = if native_binder_death::proxy::read_int(data) == 0 { None }
                else { Some(Arc::new(crate::native_input_binding::InputBinding::read_from_parcel(data))) };
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.bind_input(binding);
        }
        if code == UNBIND_INPUT {
            // Original generated no-argument oneway branch has no trailing-data check.
            return service.unbind_input();
        }
        if code == START_INPUT {
            let params = if native_binder_death::proxy::read_int(data) == 0 { None }
                else { Some(StartInputParams::read_from_parcel(data)?) };
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.start_input(params);
        }
        if code == ON_NAV_BUTTON_FLAGS_CHANGED {
            let flags = native_binder_death::proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.on_nav_button_flags_changed(flags);
        }
        if code == CREATE_SESSION {
            let channel = if native_binder_death::proxy::read_int(data) == 0 { None }
                else { Some(Arc::new(unsafe {
                    crate::native_framework_input_channel::InputChannel::read_from_borrowed_parcel(data)
                })) };
            let callback = native_binder_death::proxy::read_strong_binder(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            return service.create_session(channel, callback);
        }
        let params = if native_binder_death::proxy::read_int(data) == 0 { None }
            else { Some(InitParams::read_from_parcel(data)?) };
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        service.initialize_internal(params)
    })();
    finish_dispatch(&mut dispatch, result, data, reply)
}
pub(in crate::native_input_method_interface) fn finish_dispatch(dispatch: &mut Transaction, result: Result<(), CallbackFailure>,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if let Err(failure) = result {
        let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, checked_remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        return recover_failure(dispatch, failure, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}
#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
    let result = unsafe { recovery::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        recovery::escape_original_sync_failure(dispatch.platform_session(), failure)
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
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
