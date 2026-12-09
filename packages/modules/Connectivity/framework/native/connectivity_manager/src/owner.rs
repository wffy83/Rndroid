// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 ConnectivityManager constructor/sInstance and synchronous getActiveNetworkInfo.
//! ConnectivityService alone owns UID filtering, VPN/default selection and connectivity.
#![allow(missing_docs)]

#[cfg(target_os = "android")]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_connectivity_manager_client as abi;
use abi::{
    ConnectivityCountResult, ConnectivityManagerLocal, ConnectivityResult, ConstructorContext,
    NetworkCallbackRef,
    NetworkInfoResult, DESCRIPTOR,
};
use binder::{
    binder_impl::BorrowedParcel, unstable_api::AIBinder, ExceptionCode, SpIBinder, Status,
};
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_bundle_object_client::{Bundle, Parcelable};
use native_context_abi::StatusRef;
use crate::native_framework_binder_client::{new_binder_token, LocalInterface};
use native_handler_runtime::{
    message_abi::HandlerDispatchReference, CallbackFailure, Handler, HandlerThread,
    THREAD_PRIORITY_DEFAULT,
};
use native_message_client::Message;
use crate::native_messenger::Messenger;
use native_monitor_client::Monitor;
use native_network_client::Network;
use native_network_request_client::{
    Error as RequestValueError, NetworkCapabilities, NetworkRequest,
};
use once_cell::sync::Lazy;
use native_core_oj::native_integer_hash_map::sdk_owner::object_api::{ResidentKey,ResidentMap,ResidentValue};
use native_array_list_client::ResidentArrayList;
use std::{
    ffi::c_void,
    io,
    sync::{Arc, Mutex},
};
mod callback_payload;
mod network_capabilities;

#[derive(Debug)]
enum ConnectivityRequestError {
    Binder(Status),
    Value(RequestValueError),
}
impl std::fmt::Display for ConnectivityRequestError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binder(error) => std::fmt::Display::fmt(error, out),
            Self::Value(error) => std::fmt::Display::fmt(error, out),
        }
    }
}
impl std::error::Error for ConnectivityRequestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Binder(error) => Some(error),
            Self::Value(error) => Some(error),
        }
    }
}
fn request_failure(error: ConnectivityRequestError) -> CallbackFailure {
    match error {
        ConnectivityRequestError::Binder(status) => {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else {
                status
            };
            native_binder_death::failure::status_to_callback_failure(status)
        }
        ConnectivityRequestError::Value(error) => CallbackFailure::new(error),
    }
}
fn register_request_failure(error: ConnectivityRequestError) -> CallbackFailure {
    if let ConnectivityRequestError::Binder(status) = &error {
        if status.exception_code() == ExceptionCode::SERVICE_SPECIFIC {
            let code = status.service_specific_error();
            if code == 1 {
                // Original empty subclass invokes RuntimeException() with a null message.
                return native_throwable_sdk::runtime_exception_declared_message(
                    "android.net.ConnectivityManager$TooManyRequestsException", None);
            }
            crate::native_log_output::warning(crate::native_log_output::MAIN, "ConnectivityManager",
                &format!("Unknown service error code {code}"));
            let original = request_failure(error);
            let Some(cause) = native_throwable_sdk::retained_cause(&original) else {
                return original;
            };
            return native_throwable_sdk::runtime_exception_cause(cause);
        }
    }
    request_failure(error)
}

struct ConnectivityManager {
    _context: native_application_abi::SharedReference,
    op_package_name: unsafe extern "C" fn(
        *const c_void,
        *mut c_void,
        native_application_abi::ErrorReceiver,
    ) -> *mut c_void,
    attribution_tag: unsafe extern "C" fn(
        *const c_void,
        *mut c_void,
        native_application_abi::NullableStringReceiver,
    ),
    service: SpIBinder,
    local: Option<Arc<LocalInterface>>,
}

// The five original ConnectivityManager firewall/metered methods forward through the same
// IConnectivityManager reference; no NetworkManagementService state lives in this client.
#[derive(Clone, Copy)]
enum PolicyCall<'a> {
    MeteredAllow(i32, bool),
    MeteredDeny(i32, bool),
    UidFirewall(i32, i32, i32),
    ChainEnabled(i32, bool),
    ReplaceChain(i32, &'a [i32]),
}

enum CallbackRequestState {
    NeverRegistered,
    Registered(native_network_request_client::NetworkRequest),
    AlreadyUnregistered,
}

// The original NetworkCallback.networkRequest field lives with the framework callback object,
// not in Job or the ConnectivityService request authority.
struct NetworkCallbackObject {
    listener: CallbackListener,
    request: Mutex<CallbackRequestState>,
    // Frame holds this independent clone until the foreign descriptor's release returned.
    _code: Option<native_application_abi::SharedReference>,
}

// The original sCallbacks value's strong capture is EXTERNAL to the callback object.
// Storing it in that object would create Netd -> mCallback -> Netd, whereas the
// original registry is the independent root of this registered inner callback.
#[derive(Clone)]
struct RegisteredCallback {
    callback:Arc<NetworkCallbackObject>, _source:Option<native_application_abi::SharedReference>, _loan:Option<ResidentValue>,
}
impl std::ops::Deref for RegisteredCallback {
    type Target=NetworkCallbackObject;
    fn deref(&self)->&Self::Target{&self.callback}
}
impl NetworkCallbackObject {
    fn registration(self:&Arc<Self>)->Result<RegisteredCallback,CallbackFailure>{
        let mut source=None;
        if let CallbackListener::Existing(listener)=&self.listener{
            if let Some(acquire)=listener.acquire_source{
                let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
                let failure=unsafe{acquire(listener.context,&mut present,output.as_mut_ptr())};
                if !failure.is_null(){let failure=unsafe{CallbackFailure::from_owned_handle(failure)};
                    return Err(failure);}
                if present{source=Some(unsafe{native_application_abi::SharedReference::from_owned(output.assume_init())});}
            }
        }
        Ok(RegisteredCallback{callback:self.clone(),_source:source,_loan:None})
    }
}
impl RegisteredCallback{
    fn table_value(&self)->ResidentValue{
        let object=unsafe { Reference::from_class_parts(Arc::into_raw(self.callback.clone()).cast(),
            native_connectivity_network_callback_retain,native_connectivity_network_callback_release, native_application_abi::ReferenceClass::CONNECTIVITY_NETWORK_CALLBACK) };
        // This is the SAME resident Frame callback allocation. Its external
        // per-entry source remains here, not in Netd.mCallback; supplying APP
        // code is distinct and stays strong through descriptor release RETURN.
        unsafe{ResidentValue::new(&object,self._source.as_ref().map(native_application_abi::SharedReference::as_reference))}
    }
    fn from_table(value:ResidentValue)->Result<Self,CallbackFailure>{
        let object=value.object();
        if !object.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_NETWORK_CALLBACK){
            return Err(unpaired_callback("CM table has a different callback issuer"));
        }
        let callback=unsafe{Arc::increment_strong_count(object.as_ptr().cast::<NetworkCallbackObject>());
            Arc::from_raw(object.as_ptr().cast::<NetworkCallbackObject>())};
        Ok(Self{callback,_source:value.source().map(|source| unsafe { native_application_abi::SharedReference::from_owned(source.clone()) }),_loan:Some(value)})
    }
}

enum CallbackListener {
    Existing(NetworkCallbackRef),
    Default(Arc<dyn DefaultNetworkCallback>),
}

/// Original NetworkCallback subclass surface used by the same-platform Job controller.
/// This Rust projection does not create an API C bridge or another callback map.
pub trait DefaultNetworkCallback: Send + Sync {
    fn on_available(&self, network: Network) -> Result<(), CallbackFailure>;
    fn on_blocked_status_changed(&self, network: Network, reasons: i32) -> Result<(), CallbackFailure>;
    fn on_lost(&self, network: Network) -> Result<(), CallbackFailure>;
}

/// The SAME framework NetworkCallback object, not a Job-owned request table or proxy.
#[derive(Clone)]
pub struct DefaultNetworkCallbackHandle(Arc<NetworkCallbackObject>);
impl DefaultNetworkCallbackHandle {
    pub fn new(callback: Arc<dyn DefaultNetworkCallback>) -> Self {
        Self(Arc::new(NetworkCallbackObject { listener: CallbackListener::Default(callback),
            request: Mutex::new(CallbackRequestState::NeverRegistered),_code:None }))
    }
}

fn callback_key(request:&NetworkRequest)->ResidentKey{
    let key=unsafe{crate::native_network_request::original_request_key(request.as_owner_reference())};
    // Request's declaring owner supplies actual hash/equals and canonical
    // allocation. Its code is permanently resident Framework, not APP code.
    unsafe{ResidentKey::new(&key.object,key.hash_code,key.equals)}
}
fn retained_request(object:&Reference)->Result<NetworkRequest,CallbackFailure>{
    if !object.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_NETWORK_REQUEST){
        return Err(unpaired_callback("CM request list received another declaring issuer"));
    }
    unsafe{NetworkRequest::retain_from_borrowed(object.as_ptr())}
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

struct CallbackState {
    // The original static CallbackHandler is initialized only by getDefaultHandler, never by
    // constructing a ConnectivityManager or its callback object.
    default_handler: Option<Handler>,
    callbacks: ResidentMap,
}

struct CallbackGlobals {
    // Java synchronizes on the one static sCallbacks object. Do not hold the added Rust field
    // mutex while starting a thread, calling Binder, or invoking any callback.
    monitor: Monitor,
    state: Mutex<CallbackState>,
}

static CALLBACKS: Lazy<CallbackGlobals> = Lazy::new(|| CallbackGlobals {
    monitor: Monitor::new(),
    state: Mutex::new(CallbackState {
        default_handler: None,
        callbacks: ResidentMap::new(),
    }),
});
fn callback_map()->ResidentMap{
    CALLBACKS.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callbacks.clone()
}

// ConnectivityThread.Singleton.INSTANCE is process-wide and lazy, independent of CM instances.
static CONNECTIVITY_THREAD: Lazy<Mutex<Option<HandlerThread>>> = Lazy::new(|| Mutex::new(None));

fn get_default_callback_handler() -> Result<Handler,CallbackFailure> {
    let _monitor = CALLBACKS.monitor.enter();
    if let Some(handler) = CALLBACKS
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .default_handler
        .clone()
    {
        return Ok(handler);
    }
    let mut thread = CONNECTIVITY_THREAD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if thread.is_none() {
        *thread = Some(HandlerThread::start(
            "ConnectivityThread",
            THREAD_PRIORITY_DEFAULT,
        ).map_err(native_handler_runtime::callback_failure_from_io)?);
    }
    // CallbackHandler(Looper) creates a distinct Handler on the singleton's original queue.
    let queue=thread.as_ref().expect("started ConnectivityThread").looper_queue();
    drop(thread);
    // SAME original CallbackHandler(Looper) allocation, with its actual class
    // name/dispatcher. No intermediate base Handler or new Callback object.
    // Producer code is permanently resident Framework, so no APP image root.
    let handler = unsafe { Handler::new_message_on_queue(queue.as_ref(),&callback_dispatch_reference(),None) }?;
    CALLBACKS
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .default_handler = Some(handler.clone());
    Ok(handler)
}

unsafe extern "C" fn retain_callback_dispatch(_: *const c_void) {}
unsafe extern "C" fn release_callback_dispatch(_: *const c_void) {}
unsafe extern "C" fn dispatch_callback_message(
    _: *const c_void,
    raw: *const c_void,
) -> *mut c_void {
    let message = Message::from_borrowed(raw);
    handle_callback_message(&message)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn callback_dispatch_reference() -> HandlerDispatchReference {
    const NAME: &[u8] = b"android.net.ConnectivityManager$CallbackHandler";
    HandlerDispatchReference {
        context: (&*CALLBACKS as *const CallbackGlobals).cast(),
        retain: retain_callback_dispatch,
        release: release_callback_dispatch,
        dispatch: dispatch_callback_message,
        class_name: NAME.as_ptr(),
        class_name_length: NAME.len(),
    }
}
fn payload(bundle: &Bundle, key: &str) -> Result<Option<Parcelable>, CallbackFailure> {
    // The same Framework Bundle object/monitor resolves its actual wire class.
    // This is an owner reference, not a copied map or an expected-type codec.
    let original=unsafe{crate::native_bundle_object::BundleReference::from_owner_reference(bundle.as_owner_reference())};
    original.get_parcelable_with_creator(key,callback_payload::create,callback_payload::object_text)
        .map(|value|value.map(|value|unsafe{
            // Transfer the getter's owned SAME object/operations reference into
            // the existing SDK carrier. No retain, allocation or map copy.
            Parcelable::from_owned(value.into_owned())
        }))
}
fn unpaired_callback(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, message))
}
struct CallbackName(i32);
impl std::fmt::Display for CallbackName{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        match self.0{
            1=>out.write_str("CALLBACK_PRECHECK"),2=>out.write_str("CALLBACK_AVAILABLE"),
            3=>out.write_str("CALLBACK_LOSING"),4=>out.write_str("CALLBACK_LOST"),
            5=>out.write_str("CALLBACK_UNAVAIL"),6=>out.write_str("CALLBACK_CAP_CHANGED"),
            7=>out.write_str("CALLBACK_IP_CHANGED"),8=>out.write_str("EXPIRE_LEGACY_REQUEST"),
            9=>out.write_str("CALLBACK_SUSPENDED"),10=>out.write_str("CALLBACK_RESUMED"),
            11=>out.write_str("CALLBACK_BLK_CHANGED"),_=>write!(out,"{}",self.0),
        }
    }
}
fn handle_callback_message(message: &Message) -> Result<(), CallbackFailure> {
    let what = message.scalars().what;
    if what == 8 {
        return Err(unpaired_callback(
            "Connectivity legacy request expiration is unfinished",
        ));
    }
    // CallbackHandler.getObject always asks for NetworkRequest then Network, before map lookup,
    // even for an eventual unavailable or unknown callback code.
    let data = message.get_data();
    let request = payload(&data, "NetworkRequest")?
        .map(|value| {
            NetworkRequest::from_parcelable(&value).ok_or_else(|| {
                callback_payload::class_cast(&value,"android.net.NetworkRequest")
            })
        })
        .transpose()?;
    let network = payload(&data, "Network")?
        .map(|value| {
            Network::from_parcelable(&value).ok_or_else(|| {
                callback_payload::class_cast(&value,"android.net.Network")
            })
        })
        .transpose()?;
    let (callback,retired) = {
        let _monitor = CALLBACKS.monitor.enter();
        let map=callback_map();
        let key=request.as_ref().map(callback_key);
        let selected=unsafe{map.get(key.as_ref())}?.map(RegisteredCallback::from_table).transpose()?;
        let mut retired=None;
        if let Some(callback) = &selected {
            if what == 5 {
                retired=unsafe{map.remove(key.as_ref())}?;
                *callback
                    .request
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    CallbackRequestState::AlreadyUnregistered;
            }
        }
        (selected,retired)
    };
    // Preserve the selected old callback/source independently, then retire the
    // removed map entry outside short field storage (under no callback invocation).
    drop(retired);
    let Some(callback) = callback else {
        crate::native_log_output::warning(crate::native_log_output::MAIN,
            "ConnectivityManager.CallbackHandler",
            &format!("callback not found for {} message",CallbackName(what)));
        return Ok(());
    };
    let invoke = |failure: *mut c_void| {
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    };
    let dispatch = || -> Result<(), CallbackFailure> {
        match what {
            4 => {
                let network = network.ok_or_else(|| unpaired_callback(
                    "Connectivity CALLBACK_LOST null Network is unpaired"))?;
                match &callback.listener {
                    CallbackListener::Existing(listener) => unsafe { invoke((listener.lost)(
                        listener.context, network.as_owner_reference())) },
                    CallbackListener::Default(listener) => listener.on_lost(network),
                }
            },
            6 => {
                let capabilities = payload(&data, "NetworkCapabilities")?.ok_or_else(||
                    unpaired_callback("Connectivity CALLBACK_CAP_CHANGED null capabilities is unpaired"))?;
                let capabilities = NetworkCapabilities::from_parcelable(&capabilities).ok_or_else(||
                    callback_payload::class_cast(&capabilities,"android.net.NetworkCapabilities"))?;
                let network = network.ok_or_else(|| unpaired_callback(
                    "Connectivity CALLBACK_CAP_CHANGED null Network is unpaired"))?;
                match &callback.listener {
                    CallbackListener::Existing(listener) => unsafe { invoke((listener.capabilities_changed)(
                        listener.context, network.as_owner_reference(), capabilities.as_owner_reference())) },
                    CallbackListener::Default(_) => Ok(()), // inherited original base method
                }
            },
            11 => {
                let network = network.ok_or_else(|| unpaired_callback(
                    "Connectivity CALLBACK_BLK_CHANGED null Network is unpaired"))?;
                match &callback.listener {
                    CallbackListener::Existing(_) => Ok(()), // existing all-networks subclass inherits base
                    CallbackListener::Default(listener) =>
                        listener.on_blocked_status_changed(network, message.scalars().arg1),
                }
            },
            2 => {
                // Original CallbackHandler reads NC then LP before invoking
                // final onAvailable. Preserve decoding even for inherited noops.
                let capabilities=payload(&data,"NetworkCapabilities")?
                    .map(|value|NetworkCapabilities::from_parcelable(&value).ok_or_else(||
                        callback_payload::class_cast(&value,"android.net.NetworkCapabilities"))).transpose()?;
                let link_properties=payload(&data,"LinkProperties")?
                    .map(|value|crate::native_connectivity_network_values::LinkProperties::from_parcelable(&value).ok_or_else(||
                        callback_payload::class_cast(&value,"android.net.LinkProperties"))).transpose()?;
                let available_network=network.as_ref().ok_or_else(||unpaired_callback(
                    "Connectivity actual onAvailable(null Network) receiver is not paired"))?;
                match &callback.listener{
                    CallbackListener::Existing(listener)=>unsafe{invoke((listener.available)(listener.context,
                        available_network.as_owner_reference()))?;},
                    CallbackListener::Default(listener)=>listener.on_available(available_network.clone())?,
                }
                // The NC dereference is AFTER virtual onAvailable, not before
                // LP decoding or an earlier null-annotation precheck.
                let capabilities=capabilities.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // Both currently issued subclasses inherit the exact empty
                // onNetworkSuspended. Its original condition is still evaluated
                // here, including the actual receiver dereference/read.
                let _suspended=!capabilities.has_capability(21);
                match &callback.listener{
                    CallbackListener::Existing(listener)=>unsafe{invoke((listener.capabilities_changed)(listener.context,
                        available_network.as_owner_reference(),capabilities.as_owner_reference()))?;},
                    CallbackListener::Default(_)=>{}, // inherited exact base
                }
                // onLinkPropertiesChanged is inherited for these actual two
                // issuer families. Keep its decoded nullable SAME LP through all
                // callbacks/CF; null itself causes no dereference in that body.
                let _link_properties=link_properties;
                match &callback.listener{
                    CallbackListener::Existing(_)=>Ok(()), // inherited bool overload
                    CallbackListener::Default(listener)=>listener.on_blocked_status_changed(
                        available_network.clone(),message.scalars().arg1),
                }
            },
            7 => {
                let link_properties=payload(&data,"LinkProperties")?
                    .map(|value|crate::native_connectivity_network_values::LinkProperties::from_parcelable(&value).ok_or_else(||
                        callback_payload::class_cast(&value,"android.net.LinkProperties"))).transpose()?;
                // Actual issued subclasses inherit this original empty callback.
                drop(link_properties);Ok(())
            },
            1 | 3 | 5 | 9 | 10 => Ok(()),
            _ => Ok(()),
        }
    };
    let result = dispatch();
    result
}

/// # Safety
/// `listener` transfers its owned reference into this framework callback object.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_callback_new(
    listener: NetworkCallbackRef,
) -> *const c_void {
    let code=listener.source_code.as_ref().map(|source| native_application_abi::SharedReference::from_owned(source.clone()));
    Arc::into_raw(Arc::new(NetworkCallbackObject {
        listener: CallbackListener::Existing(listener),
        request: Mutex::new(CallbackRequestState::NeverRegistered),
        _code:code,
    }))
    .cast()
}

/// # Safety
/// Callback is a live framework-owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_callback_retain(callback: *const c_void) {
    Arc::increment_strong_count(callback.cast::<NetworkCallbackObject>());
}

/// # Safety
/// Consumes one callback reference and its original listener lease when last released.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_callback_release(callback: *const c_void) {
    Arc::decrement_strong_count(callback.cast::<NetworkCallbackObject>());
}

/// # Safety
/// All three references come from their original live owners. This call retains the callback
/// only in sCallbacks after a successful nonnull LISTEN result; failure is an owned carrier.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_register_network_callback(
    manager: *const c_void,
    request: *const c_void,
    callback: *const c_void,
) -> *mut c_void {
    let request = NetworkRequest::retain_from_borrowed(request).expect("NetworkRequest");
    Arc::increment_strong_count(callback.cast::<NetworkCallbackObject>());
    let callback = Arc::from_raw(callback.cast::<NetworkCallbackObject>());
    (*manager.cast::<ConnectivityManager>())
        .register_network_callback(&request, &callback, None)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The Handler handle is transferred and always adopted, even if registration subsequently
/// fails. It supplies only the Looper for the distinct original CallbackHandler subclass.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_register_network_callback_on_handler(
    manager: *const c_void,
    request: *const c_void,
    callback: *const c_void,
    handler: *const c_void,
) -> *mut c_void {
    let handler = Handler::from_owned_native_handle(handler);
    let request = NetworkRequest::retain_from_borrowed(request).expect("NetworkRequest");
    Arc::increment_strong_count(callback.cast::<NetworkCallbackObject>());
    let callback = Arc::from_raw(callback.cast::<NetworkCallbackObject>());
    (*manager.cast::<ConnectivityManager>())
        .register_network_callback(&request, &callback, Some(handler))
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The manager and callback are live original owner references. A failed release leaves the
/// callback's request state and all unprocessed map entries unchanged, as in Java.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_unregister_network_callback(
    manager: *const c_void,
    callback: *const c_void,
) -> *mut c_void {
    Arc::increment_strong_count(callback.cast::<NetworkCallbackObject>());
    let callback = Arc::from_raw(callback.cast::<NetworkCallbackObject>());
    (*manager.cast::<ConnectivityManager>())
        .unregister_network_callback(&callback)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static INSTANCE: Lazy<Mutex<Option<Arc<ConnectivityManager>>>> = Lazy::new(|| Mutex::new(None));

// NetworkInfo is a value snapshot supplied by ConnectivityService, never a live-network cache.
// Keep the full CREATOR payload, including nullable strings and separate coarse/detailed state.
#[allow(dead_code)]
struct NetworkInfo {
    network_type: i32,
    subtype: i32,
    type_name: Option<Vec<u16>>,
    subtype_name: Option<Vec<u16>>,
    state: usize,
    detailed_state: usize,
    failover: bool,
    available: bool,
    roaming: bool,
    reason: Option<Vec<u16>>,
    extra_info: Option<Vec<u16>>,
}

/// # Safety
/// Transfers the API-34 `new NetworkInfo(TYPE_NONE, 0, "", "")` value used only by the
/// ConnectivityService no-service sentinel. The constructor's setDetailedState(IDLE) runs
/// before its final State.UNKNOWN assignment; all remaining fields keep their Java defaults.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_no_service_network_info_new() -> *const c_void {
    Arc::into_raw(Arc::new(NetworkInfo {
        network_type: -1,
        subtype: 0,
        type_name: Some(Vec::new()),
        subtype_name: Some(Vec::new()),
        state: 5,          // State.UNKNOWN
        detailed_state: 0, // DetailedState.IDLE
        failover: false,
        available: false,
        roaming: false,
        reason: None,
        extra_info: None,
    }))
    .cast()
}

fn enum_value(parcel: &BorrowedParcel<'_>, class: &str, names: &[&str]) -> binder::Result<usize> {
    let name = proxy::read_string16(parcel).ok_or_else(|| {
        Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("name == null"))
    })?;
    names
        .iter()
        .position(|candidate| candidate.encode_utf16().eq(name.iter().copied()))
        .ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!(
                    "No enum constant {class}.{}",
                    String::from_utf16_lossy(&name)
                )),
            )
        })
}

fn read_network_info(parcel: &BorrowedParcel<'_>) -> binder::Result<Arc<NetworkInfo>> {
    let network_type = proxy::read_int(parcel);
    let subtype = proxy::read_int(parcel);
    let type_name = proxy::read_string16(parcel);
    let subtype_name = proxy::read_string16(parcel);
    // NetworkInfo constructor executes only after the first four CREATOR fields were read.
    if !(-1..=18).contains(&network_type) {
        return Err(Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT,
            Some(&format!("Invalid network type: {network_type}")),
        ));
    }
    let state = enum_value(
        parcel,
        "android.net.NetworkInfo.State",
        &[
            "CONNECTING",
            "CONNECTED",
            "SUSPENDED",
            "DISCONNECTING",
            "DISCONNECTED",
            "UNKNOWN",
        ],
    )?;
    let detailed_state = enum_value(
        parcel,
        "android.net.NetworkInfo.DetailedState",
        &[
            "IDLE",
            "SCANNING",
            "CONNECTING",
            "AUTHENTICATING",
            "OBTAINING_IPADDR",
            "CONNECTED",
            "SUSPENDED",
            "DISCONNECTING",
            "DISCONNECTED",
            "FAILED",
            "BLOCKED",
            "VERIFYING_POOR_LINK",
            "CAPTIVE_PORTAL_CHECK",
        ],
    )?;
    Ok(Arc::new(NetworkInfo {
        network_type,
        subtype,
        type_name,
        subtype_name,
        state,
        detailed_state,
        failover: proxy::read_int(parcel) != 0,
        available: proxy::read_int(parcel) != 0,
        roaming: proxy::read_int(parcel) != 0,
        reason: proxy::read_string16(parcel),
        extra_info: proxy::read_string16(parcel),
    }))
}

/// Same-platform MODULE_LIBRARIES API consumer. Both SDK parameters retain the same owner
/// allocations; no new C interface, manager cache or local CS authority is introduced.
pub fn register_default_network_callback_for_uid(manager: &abi::ConnectivityManager, uid: i32,
    callback: &DefaultNetworkCallbackHandle, handler: &Handler) -> Result<(), CallbackFailure> {
    let manager = manager.reference();
    unsafe { &*manager.as_ptr().cast::<ConnectivityManager>() }
        .register_default_callback(uid, &callback.0, handler)
}

pub fn unregister_default_network_callback(manager: &abi::ConnectivityManager,
    callback: &DefaultNetworkCallbackHandle) -> Result<(), CallbackFailure> {
    let manager = manager.reference();
    unsafe { &*manager.as_ptr().cast::<ConnectivityManager>() }.unregister_network_callback(&callback.0)
}

impl ConnectivityManager {
    fn register_default_callback(&self, uid: i32, callback: &Arc<NetworkCallbackObject>,
        source: &Handler) -> Result<(), CallbackFailure> {
        let handler = unsafe { source.create_message_handler(&callback_dispatch_reference()) };
        let package = self.op_package_name()
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let _monitor = CALLBACKS.monitor.enter();
        if matches!(&*callback.request.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            CallbackRequestState::Registered(_)) {
            crate::native_log_output::error(crate::native_log_output::MAIN, "ConnectivityManager",
                "NetworkCallback was already registered");
        }
        let messenger = Messenger::new(&handler)?;
        let token = new_binder_token().map_err(|error|
            native_binder_death::failure::status_to_callback_failure(Status::from(error)))?;
        let args = abi::RequestNetwork { as_uid: uid, capabilities: None, kind: 2,
            messenger: messenger.as_binder(), timeout_ms: 0, token, legacy_type: -1,
            callback_flags: 0, package, attribution: self.attribution_tag() };
        let assigned = if let Some(local) = &self.local {
            unsafe { (local.table::<ConnectivityManagerLocal>().request_network)(
                local.context(), args) }.map_err(ConnectivityRequestError::Binder)
        } else { self.request_network_remote(args) }.map_err(register_request_failure)?;
        if let Some(request) = &assigned {
            let registration=callback.registration()?;
            let map=callback_map();let key=callback_key(request);let value=registration.table_value();
            let retired=unsafe{map.put(Some(&key),Some(&value))}?;
            drop(retired);
        }
        *callback.request.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            assigned.map_or(CallbackRequestState::NeverRegistered, CallbackRequestState::Registered);
        Ok(())
    }

    fn request_network_remote(&self, args: abi::RequestNetwork)
        -> Result<Option<NetworkRequest>, ConnectivityRequestError> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&self.service, &descriptor, 42, 0, true,
            |mut parcel| {
                parcel.write(&args.as_uid)?;
                parcel.write(&0i32)?; // TRACK_DEFAULT deliberately sends null capabilities.
                parcel.write(&args.kind)?;
                parcel.write(&1i32)?;
                parcel.write(&Some(args.messenger))?;
                parcel.write(&args.timeout_ms)?;
                parcel.write(&Some(args.token))?;
                parcel.write(&args.legacy_type)?;
                parcel.write(&args.callback_flags)?;
                parcel.write(&Some(args.package))?;
                parcel.write(&args.attribution)
            }).map_err(ConnectivityRequestError::Binder)?
            .parcel.expect("synchronous requestNetwork reply");
        proxy::read_exception(reply.borrowed_ref()).map_err(ConnectivityRequestError::Binder)?;
        if proxy::read_int(reply.borrowed_ref()) == 0 { Ok(None) }
        else { NetworkRequest::read_from_parcel(reply.borrowed_ref())
            .map(Some).map_err(ConnectivityRequestError::Value) }
    }

    fn system_ready(&self) -> binder::Result<()> {
        let result = if let Some(local) = &self.local {
            // API: M:android.net.ConnectivityManager#systemReady()
            unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result = None;
            unsafe { (local.table::<ConnectivityManagerLocal>().system_ready)(
                local.context(), receive,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
            ); }
            result.expect("synchronous IConnectivityManager systemReady local call")
        } else {
            (|| {
                let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                let reply = proxy::transact_with_descriptor(
                    &self.service, &descriptor, 70, 0, true, |_| Ok(()),
                )?.parcel.expect("synchronous IConnectivityManager systemReady reply");
                proxy::read_exception(reply.borrowed_ref())
            })()
        };
        result.map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    fn op_package_name(&self) -> binder::Result<String> {
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
            let text = if length == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(bytes, length)
            };
            *output.cast::<String>() = String::from_utf8_lossy(text).into_owned();
        }
        let mut package = String::new();
        let failure = unsafe {
            (self.op_package_name)(
                self._context.as_ptr(),
                (&mut package as *mut String).cast(),
                receive,
            )
        };
        if failure.is_null() {
            Ok(package)
        } else {
            Err(native_binder_death::failure::callback_failure_to_status(
                unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) },
            ))
        }
    }

    fn attribution_tag(&self) -> Option<String> {
        unsafe extern "C" fn receive(
            output: *mut c_void,
            bytes: *const u8,
            length: usize,
            present: bool,
        ) {
            *output.cast::<Option<String>>() = if present {
                let text = if length == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(bytes, length)
                };
                Some(String::from_utf8_lossy(text).into_owned())
            } else {
                None
            };
        }
        let mut tag = None;
        unsafe {
            (self.attribution_tag)(
                self._context.as_ptr(),
                (&mut tag as *mut Option<String>).cast(),
                receive,
            );
        }
        tag
    }

    fn register_network_callback(
        &self,
        request: &NetworkRequest,
        callback: &Arc<NetworkCallbackObject>,
        source_handler: Option<Handler>,
    ) -> Result<(), CallbackFailure> {
        // The two-argument API first obtains the process default CallbackHandler; the
        // three-argument overload then constructs a distinct CallbackHandler on its Looper.
        let source = match source_handler {
            Some(handler) => handler,
            None => get_default_callback_handler()?,
        };
        let handler = unsafe { source.create_message_handler(&callback_dispatch_reference()) };
        let capabilities = request.copy_capabilities();
        let package = self
            .op_package_name()
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let _monitor = CALLBACKS.monitor.enter();
        {
            let state = callback
                .request
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if matches!(&*state, CallbackRequestState::Registered(_)) {
                crate::native_log_output::error(
                    crate::native_log_output::MAIN,
                    "ConnectivityManager",
                    "NetworkCallback was already registered",
                );
            }
        }
        // Messenger and Binder token are constructed under sCallbacks, before the synchronous
        // LISTEN Binder call. Failure leaves map/field unchanged; a null response writes the
        // original callback.networkRequest = null without inserting a map entry.
        let messenger = Messenger::new(&handler)?;
        let token = new_binder_token().map_err(|error| {
            native_binder_death::failure::status_to_callback_failure(Status::from(error))
        })?;
        let attribution = self.attribution_tag();
        let assigned = self
            .listen_for_network(
                &capabilities,
                &messenger.as_binder(),
                &token,
                0,
                &package,
                attribution.as_deref(),
            )
            .map_err(register_request_failure)?;
        if let Some(value) = &assigned {
            let registration=callback.registration()?;
            let map=callback_map();let key=callback_key(value);let stored=registration.table_value();
            let retired=unsafe{map.put(Some(&key),Some(&stored))}?;
            drop(retired);
        }
        *callback
            .request
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = assigned.map_or(
            CallbackRequestState::NeverRegistered,
            CallbackRequestState::Registered,
        );
        Ok(())
    }

    fn unregister_network_callback(
        &self,
        callback: &Arc<NetworkCallbackObject>,
    ) -> Result<(), CallbackFailure> {
        // Original new ArrayList is before entering sCallbacks and before its
        // registration guards. No Frame Vec substitutes the original collection.
        let requests=ResidentArrayList::new()?;
        let _monitor = CALLBACKS.monitor.enter();
        {
            let state = callback
                .request
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*state {
                CallbackRequestState::NeverRegistered => {
                    return Err(native_binder_death::failure::status_to_callback_failure(
                        Status::new_exception_str(
                            ExceptionCode::ILLEGAL_ARGUMENT,
                            Some("NetworkCallback was not registered"),
                        ),
                    ))
                }
                CallbackRequestState::AlreadyUnregistered => {
                    crate::native_log_output::debug(
                        crate::native_log_output::MAIN,
                        "ConnectivityManager",
                        "NetworkCallback was already unregistered",
                    );
                    return Ok(());
                }
                CallbackRequestState::Registered(request) => {
                    // The same last NetworkRequest field remains live until all associated
                    // service releases succeed, even if the map contains additional entries.
                    let _ = request;
                }
            }
        }
        let map=callback_map();
        let mut entries=unsafe{map.entry_iterator()};
        while entries.has_next(){
            let entry=unsafe{entries.next_entry()}?;
            let same=entry.value.as_ref().map_or(false,|value|{
                let value=value.object();value.as_ptr()==Arc::as_ptr(callback).cast()
                    &&value.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_NETWORK_CALLBACK)
            });
            if same{
                let key=entry.key.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe{requests.add_resident(Some(key.object()),key.object().as_ptr() as usize as u64)}?;
            }
        }
        let iterator=requests.iterator()?;
        while iterator.has_next()?{
            let loan=unsafe{iterator.next_resident()}?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let request=retained_request(loan.as_reference())?;
            self.release_network_request(&request)
                .map_err(request_failure)?;
            // Java removes only after this individual RPC succeeded; a later failure retains
            // all remaining mappings and the original callback.networkRequest value.
            let key=callback_key(&request);
            let retired=unsafe{map.remove(Some(&key))}?;
            drop(retired);
        }
        *callback
            .request
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            CallbackRequestState::AlreadyUnregistered;
        Ok(())
    }

    // The original generated IConnectivityManager LISTEN call is transaction 45. The callback
    // map is mutated only by the surrounding sendRequestForNetwork after this returns.
    fn listen_for_network(
        &self,
        capabilities: &NetworkCapabilities,
        messenger: &SpIBinder,
        token: &SpIBinder,
        flags: i32,
        package: &str,
        attribution: Option<&str>,
    ) -> Result<Option<NetworkRequest>, ConnectivityRequestError> {
        let request = if let Some(local) = &self.local {
            unsafe extern "C" fn receive(
                output: *mut c_void,
                request: *const c_void,
                status: StatusRef,
            ) {
                *output.cast::<Option<binder::Result<Option<NetworkRequest>>>>() = Some(
                    status
                        .copy_result()
                        .map(|()| NetworkRequest::retain_from_borrowed(request)),
                );
            }
            let mut result: Option<binder::Result<Option<NetworkRequest>>> = None;
            let tag = attribution.unwrap_or("");
            unsafe {
                (local.table::<ConnectivityManagerLocal>().listen_for_network)(
                    local.context(),
                    capabilities.as_owner_reference(),
                    messenger.as_raw().cast(),
                    token.as_raw().cast(),
                    flags,
                    package.as_ptr(),
                    package.len(),
                    tag.as_ptr(),
                    tag.len(),
                    attribution.is_some(),
                    receive,
                    (&mut result as *mut Option<binder::Result<Option<NetworkRequest>>>).cast(),
                );
            }
            result
                .expect("synchronous IConnectivityManager local LISTEN")
                .map_err(ConnectivityRequestError::Binder)?
        } else {
            let mut value_error = None;
            let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
            let transaction = proxy::transact_with_descriptor(
                &self.service,
                &descriptor,
                45,
                0,
                true,
                |mut parcel| {
                    // Generated Java AIDL writeTypedObject: presence marker then CREATOR data.
                    parcel.write(&1i32)?;
                    capabilities.write_to_parcel(&mut parcel).map_err(|error| {
                        value_error = Some(error);
                        binder::StatusCode::BAD_VALUE
                    })?;
                    parcel.write(&1i32)?; // Messenger is Parcelable with one IMessenger Binder.
                    parcel.write(&Some(messenger.clone()))?;
                    parcel.write(&Some(token.clone()))?;
                    parcel.write(&flags)?;
                    parcel.write(&Some(package.to_owned()))?;
                    parcel.write(&attribution.map(str::to_owned))
                },
            );
            let reply = match transaction {
                Ok(reply) => reply.parcel.expect("synchronous LISTEN reply"),
                Err(error) => {
                    return Err(value_error.map_or(
                        ConnectivityRequestError::Binder(error),
                        ConnectivityRequestError::Value,
                    ))
                }
            };
            proxy::read_exception(reply.borrowed_ref())
                .map_err(ConnectivityRequestError::Binder)?;
            if proxy::read_int(reply.borrowed_ref()) == 0 {
                None
            } else {
                Some(
                    NetworkRequest::read_from_parcel(reply.borrowed_ref())
                        .map_err(ConnectivityRequestError::Value)?,
                )
            }
        };
        Ok(request)
    }

    fn release_network_request(
        &self,
        request: &NetworkRequest,
    ) -> Result<(), ConnectivityRequestError> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result: Option<binder::Result<()>> = None;
            unsafe {
                (local
                    .table::<ConnectivityManagerLocal>()
                    .release_network_request)(
                    local.context(),
                    request.as_owner_reference(),
                    receive,
                    (&mut result as *mut Option<binder::Result<()>>).cast(),
                );
            }
            return result
                .expect("synchronous IConnectivityManager local release")
                .map_err(ConnectivityRequestError::Binder);
        }
        let mut value_error = None;
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let transaction = proxy::transact_with_descriptor(
            &self.service,
            &descriptor,
            47,
            0,
            true,
            |mut parcel| {
                parcel.write(&1i32)?;
                request.write_to_parcel(&mut parcel).map_err(|error| {
                    value_error = Some(error);
                    binder::StatusCode::BAD_VALUE
                })
            },
        );
        let reply = match transaction {
            Ok(reply) => reply.parcel.expect("synchronous release reply"),
            Err(error) => {
                return Err(value_error.map_or(
                    ConnectivityRequestError::Binder(error),
                    ConnectivityRequestError::Value,
                ))
            }
        };
        proxy::read_exception(reply.borrowed_ref()).map_err(ConnectivityRequestError::Binder)
    }

    fn call_policy(&self, call: PolicyCall<'_>) -> binder::Result<()> {
        let result = if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result: Option<binder::Result<()>> = None;
            let table = unsafe { local.table::<ConnectivityManagerLocal>() };
            let context = local.context();
            let output = (&mut result as *mut Option<binder::Result<()>>).cast();
            unsafe {
                match call {
                    PolicyCall::MeteredAllow(uid, add) => {
                        (table.update_metered_allow_list)(context, uid, add, receive, output)
                    }
                    PolicyCall::MeteredDeny(uid, add) => {
                        (table.update_metered_deny_list)(context, uid, add, receive, output)
                    }
                    PolicyCall::UidFirewall(chain, uid, rule) => {
                        (table.set_uid_firewall_rule)(context, chain, uid, rule, receive, output)
                    }
                    PolicyCall::ChainEnabled(chain, enabled) => {
                        (table.set_firewall_chain_enabled)(context, chain, enabled, receive, output)
                    }
                    PolicyCall::ReplaceChain(chain, uids) => (table.replace_firewall_chain)(
                        context,
                        chain,
                        uids.as_ptr(),
                        uids.len(),
                        receive,
                        output,
                    ),
                }
            }
            result.expect("synchronous IConnectivityManager policy call")
        } else {
            // Generated IConnectivityManager AIDL order, including methods interleaved with
            // getUidFirewallRule/getFirewallChainEnabled. Stub.asInterface adds no probe.
            let code = match call {
                PolicyCall::MeteredAllow(..) => 82,
                PolicyCall::MeteredDeny(..) => 83,
                PolicyCall::UidFirewall(..) => 84,
                PolicyCall::ChainEnabled(..) => 86,
                PolicyCall::ReplaceChain(..) => 88,
            };
            let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
            let reply = proxy::transact_with_descriptor(
                &self.service,
                &descriptor,
                code,
                0,
                true,
                |mut parcel| match call {
                    PolicyCall::MeteredAllow(uid, add) | PolicyCall::MeteredDeny(uid, add) => {
                        parcel.write(&uid)?;
                        parcel.write(&(add as i32))
                    }
                    PolicyCall::UidFirewall(chain, uid, rule) => {
                        parcel.write(&chain)?;
                        parcel.write(&uid)?;
                        parcel.write(&rule)
                    }
                    PolicyCall::ChainEnabled(chain, enabled) => {
                        parcel.write(&chain)?;
                        parcel.write(&(enabled as i32))
                    }
                    PolicyCall::ReplaceChain(chain, uids) => {
                        parcel.write(&chain)?;
                        parcel.write(&uids.to_vec())
                    }
                },
            )
            .map_err(|error| {
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else {
                    error
                }
            })?;
            proxy::read_exception(
                reply
                    .parcel
                    .expect("synchronous policy reply")
                    .borrowed_ref(),
            )
        };
        result.map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else {
                error
            }
        })
    }

    fn get_active_network_info(&self) -> binder::Result<Option<Arc<NetworkInfo>>> {
        let result = if let Some(local) = &self.local {
            unsafe extern "C" fn receive(
                output: *mut c_void,
                value: *const c_void,
                status: StatusRef,
            ) {
                let value = (!value.is_null()).then(|| Arc::from_raw(value.cast::<NetworkInfo>()));
                *output.cast::<Option<binder::Result<Option<Arc<NetworkInfo>>>>>() =
                    Some(status.copy_result().map(|()| value));
            }
            let mut result = None;
            unsafe {
                (local
                    .table::<ConnectivityManagerLocal>()
                    .get_active_network_info)(
                    local.context(),
                    receive,
                    (&mut result as *mut Option<binder::Result<Option<Arc<NetworkInfo>>>>).cast(),
                );
            }
            result.expect("synchronous IConnectivityManager local call")
        } else {
            (|| {
                // IConnectivityManager AIDL declaration 3; no parameters, flags or identity clear.
                // Stub.asInterface construction never probes the remote descriptor.
                let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                let reply = proxy::transact_with_descriptor(
                    &self.service,
                    &descriptor,
                    3,
                    0,
                    true,
                    |_| Ok(()),
                )?
                .parcel
                .expect("synchronous IConnectivityManager reply");
                proxy::read_exception(reply.borrowed_ref())?;
                if proxy::read_int(reply.borrowed_ref()) == 0 {
                    Ok(None)
                } else {
                    read_network_info(reply.borrowed_ref()).map(Some)
                }
            })()
        };
        result.map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else {
                error
            }
        })
    }

    fn get_all_network_state_snapshots_count(&self) -> binder::Result<usize> {
        let Some(local) = &self.local else {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("remote getAllNetworkStateSnapshots Parcelable is unpaired")));
        };
        unsafe extern "C" fn receive(output: *mut c_void, count: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<usize>>>() =
                Some(status.copy_result().map(|()| count));
        }
        let mut result = None;
        unsafe { (local.table::<ConnectivityManagerLocal>()
            .get_all_network_state_snapshots_count)(
                local.context(), receive,
                (&mut result as *mut Option<binder::Result<usize>>).cast(),
            ) };
        result.expect("synchronous IConnectivityManager snapshot count")
    }
}

/// # Safety
/// service is a borrowed live Binder; context is borrowed for this synchronous constructor.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_new(
    context: *const ConstructorContext,
    service: *mut AIBinder,
) -> *const c_void {
    let context = &*context;
    extern "C" {
        fn AIBinder_incStrong(service: *mut AIBinder);
    }
    AIBinder_incStrong(service);
    let service =
        binder::unstable_api::new_spibinder(service).expect("missing IConnectivityManager");
    let local = LocalInterface::query(&service, DESCRIPTOR).map(Arc::new);
    let manager = Arc::new(ConnectivityManager {
        _context: native_application_abi::SharedReference::from_owned(context.context.context.clone()),
        op_package_name: context.context.op_package_name,
        attribution_tag: context.context.attribution_tag,
        service,
        local,
    });
    let initialize = INSTANCE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_none();
    if initialize {
        // Java sInstance is unsynchronized. Preserve competing constructions and assignment;
        // the mutex only makes the Rust reference slot safe and is never held across Context.
        let application = (context.application_context)(context.application_context_source.as_ptr());
        let instance = Arc::new(ConnectivityManager {
            _context: native_application_abi::SharedReference::from_owned(application.context),
            op_package_name: application.op_package_name,
            attribution_tag: application.attribution_tag,
            service: manager.service.clone(),
            local: manager.local.clone(),
        });
        let previous = INSTANCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(instance);
        drop(previous);
    }
    Arc::into_raw(manager).cast()
}

/// # Safety
/// manager is a live owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_retain(manager: *const c_void) {
    Arc::increment_strong_count(manager.cast::<ConnectivityManager>());
}

/// # Safety
/// Consumes one owned reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_release(manager: *const c_void) {
    Arc::decrement_strong_count(manager.cast::<ConnectivityManager>());
}

/// Original module-library API, not a ConnectivityService lifecycle entry point.
///
/// # Safety
/// Manager and completion context remain live through the synchronous completion; Status
/// borrows its producing owner until the callback returns.
// API: M:android.net.ConnectivityManager#systemReady()
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_system_ready(
    manager: *const c_void, complete: ConnectivityResult, output: *mut c_void,
) {
    match (*manager.cast::<ConnectivityManager>()).system_ready() {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}

/// # Safety
/// manager/output remain live during complete; complete adopts a successful NetworkInfo.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_active_network_info(
    manager: *const c_void,
    complete: NetworkInfoResult,
    output: *mut c_void,
) {
    match (*manager.cast::<ConnectivityManager>()).get_active_network_info() {
        Ok(value) => complete(
            output,
            value.map_or(std::ptr::null(), |v| Arc::into_raw(v).cast()),
            StatusRef::OK,
        ),
        Err(error) => complete(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}

/// # Safety
/// The manager and output live for this synchronous original-CS local-interface call.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_network_state_snapshots_count(
    manager: *const c_void,
    complete: ConnectivityCountResult,
    output: *mut c_void,
) {
    match (*manager.cast::<ConnectivityManager>()).get_all_network_state_snapshots_count() {
        Ok(count) => complete(output, count, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)),
    }
}

/// # Safety
/// manager and output are live for this synchronous call; uids is a borrowed `length`-element
/// array for replace-chain only. The completion borrows the original Status until it returns.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_policy_call(
    manager: *const c_void,
    operation: u32,
    first: i32,
    second: i32,
    third: i32,
    uids: *const i32,
    length: usize,
    complete: ConnectivityResult,
    output: *mut c_void,
) {
    let call = match operation {
        1 => PolicyCall::MeteredAllow(first, second != 0),
        2 => PolicyCall::MeteredDeny(first, second != 0),
        3 => PolicyCall::UidFirewall(first, second, third),
        4 => PolicyCall::ChainEnabled(first, second != 0),
        5 => PolicyCall::ReplaceChain(
            first,
            if length == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(uids, length)
            },
        ),
        _ => {
            let error = Status::new_exception_str(
                ExceptionCode::ILLEGAL_ARGUMENT,
                Some("unknown ConnectivityManager policy operation"),
            );
            complete(output, StatusRef::borrow(&error));
            return;
        }
    };
    match (*manager.cast::<ConnectivityManager>()).call_policy(call) {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}

/// # Safety
/// Consumes one owned NetworkInfo reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_info_release(info: *const c_void) {
    Arc::decrement_strong_count(info.cast::<NetworkInfo>());
}

/// # Safety
/// info is a live NetworkInfo reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_info_type(info: *const c_void) -> i32 {
    (*info.cast::<NetworkInfo>()).network_type
}

/// # Safety
/// info is a live NetworkInfo reference.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_info_connected(info: *const c_void) -> bool {
    (*info.cast::<NetworkInfo>()).state == 1
}
mod factory;
