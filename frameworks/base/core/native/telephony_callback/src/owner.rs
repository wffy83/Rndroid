// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/telephony/TelephonyCallback.java
// Copyright (C) 2021 The Android Open Source Project

//! API-34 TelephonyCallback.IPhoneStateListenerStub for reached SensorPrivacy/Connectivity events.
//! Creating or initializing a callback does not register it with TelephonyRegistry.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
use native_binder_process::BinderCallingIdentity;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor, Looper};
use std::{ffi::c_void, sync::{Arc, Mutex, Once, Weak}};

const DESCRIPTOR: &str = "com.android.internal.telephony.IPhoneStateListener";

type Listener = dyn Fn(i32, Option<Payload>, i32) -> Result<(), CallbackFailure> + Send + Sync;
struct Callback {
    listener: Box<Listener>,
    events: Vec<i32>,
    callback: Mutex<Option<SpIBinder>>,
}

enum Payload {
    LegacyNumber(Option<Vec<u16>>),
    DisplayInfo(DisplayInfo),
    EmergencyNumber(Arc<EmergencyNumber>),
}

/// Original immutable TelephonyDisplayInfo Parcel fields.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DisplayInfo {
    pub network_type: i32,
    pub override_network_type: i32,
    pub is_roaming: bool,
}

// Original EmergencyNumber(Parcel), not a migration of its unrelated comparison/database
// algorithms. All seven serialized fields, null lists/strings and raw UTF-16 are retained.
#[allow(dead_code)]
pub struct EmergencyNumber {
    number: Option<Vec<u16>>,
    country_iso: Option<Vec<u16>>,
    mnc: Option<Vec<u16>>,
    categories: i32,
    urns: Option<Vec<Option<Vec<u16>>>>,
    sources: i32,
    routing: i32,
}
impl EmergencyNumber {
    fn read(data: &BorrowedParcel<'_>) -> Self {
        let number = proxy::read_string16(data);
        let country_iso = proxy::read_string16(data);
        let mnc = proxy::read_string16(data);
        let categories = proxy::read_int(data);
        // Parcel.createStringArrayList: unlike createIntArray there is no dataAvail bound.
        let count = proxy::read_int(data);
        let urns = (count >= 0).then(|| (0..count).map(|_| proxy::read_string16(data)).collect());
        Self { number, country_iso, mnc, categories, urns,
            sources: proxy::read_int(data), routing: proxy::read_int(data) }
    }
}
struct Stub { callback: Weak<Callback>, executor: HandlerExecutor, post_ignores_rejection: bool }
impl Stub {
    fn deliver(&self, event: i32, payload: Option<Payload>, value: i32)
        -> binder::Result<()> {
        // Original weak lookup precedes identity clearing and executor admission; the queued
        // Runnable retains that exact listener even if its external owner is later released.
        let Some(callback) = self.callback.upgrade() else { return Ok(()); };
        // The shared AIDL contains both classes' methods. Each original class inherits a
        // no-op for the other call-state form; no executor admission/identity clear occurs.
        if (event == 6 && callback.events.as_slice() == [36])
            || (event == 36 && callback.events.as_slice() != [36]) { return Ok(()); }
        if !callback.events.contains(&event) {
            // The original interface cast would fail. This unsupported bad-cast branch is
            // explicit, not a no-op or a callback to the wrong listener type.
            return Err(StatusCode::INVALID_OPERATION.into());
        }
        let legacy = callback.events.as_slice() == [36];
        // The original psl local remains strong until withCleanCallingIdentity restores the
        // caller, including rejection. The queued Runnable holds its independent listener.
        let _legacy_admission_listener = legacy.then(|| Arc::clone(&callback));
        let _identity = BinderCallingIdentity::clear();
        let task = move || (callback.listener)(event, payload, value);
        // The default PhoneStateListener constructor creates this exact plain Handler.
        // HandlerExecutor rejection comes from that same Runtime owner, including its
        // Handler identity, original Throwable/readout and failure lease. Other callback
        // executors, including r -> handler.post(r), keep their existing admission contract.
        let admission = if legacy && !self.post_ignores_rejection {
            self.executor.execute_fallible_classified("android.os.Handler", task)
        } else {
            self.executor.execute_fallible(task)
        };
        match admission {
            Err(HandlerError::QueueClosed) if self.post_ignores_rejection => Ok(()),
            other => other.map_err(admission_failure),
        }
    }
}

fn admission_failure(error: HandlerError) -> Status {
    // Preserve the shared producer, its existing readout (or honest opaque description),
    // and release operations through the same Framework Binder boundary. The admitted legacy
    // HandlerExecutor branch supplies the original rejection producer above; other executor
    // metadata and rejection branches remain outside that source-level closure.
    let failure = match error { HandlerError::CallbackFailed(error) => error,
        error => CallbackFailure::new(error) };
    native_binder_death::failure::callback_failure_to_status(failure)
}

fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        6 => ("onLegacyCallStateChanged", "AIDL::java::IPhoneStateListener::onLegacyCallStateChanged::server"),
        7 => ("onCallStateChanged", "AIDL::java::IPhoneStateListener::onCallStateChanged::server"),
        23 => ("onActiveDataSubIdChanged", "AIDL::java::IPhoneStateListener::onActiveDataSubIdChanged::server"),
        21 => ("onDisplayInfoChanged", "AIDL::java::IPhoneStateListener::onDisplayInfoChanged::server"),
        27 => ("onOutgoingEmergencyCall", "AIDL::java::IPhoneStateListener::onOutgoingEmergencyCall::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: if code == 6 {
            "android.telephony.PhoneStateListener$IPhoneStateListenerStub"
        } else { "android.telephony.TelephonyCallback$IPhoneStateListenerStub" },
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
/// Original IPhoneStateListener.onCallStateChanged, local interface or remote oneway proxy.
pub fn notify_call_state(callback: &SpIBinder, state: i32) -> binder::Result<()> {
    notify_integer(callback, 6, 7, state)
}

/// Original IPhoneStateListener.onActiveDataSubIdChanged.
pub fn notify_active_data(callback: &SpIBinder, sub_id: i32) -> binder::Result<()> {
    notify_integer(callback, 23, 23, sub_id)
}

fn notify_integer(callback: &SpIBinder, event: i32, transaction: u32, value: i32) -> binder::Result<()> {
    if let Ok(local) = Binder::<Stub>::try_from(callback.clone()) {
        return local.deliver(event, None, value);
    }
    proxy::transact_with_descriptor(callback, &DESCRIPTOR.to_utf16_vec(), transaction,
        binder::binder_impl::FLAG_ONEWAY, false, |mut data| data.write(&value)).map(|_| ())
}

/// Original IPhoneStateListener.onDisplayInfoChanged.
pub fn notify_display_info(callback: &SpIBinder, info: DisplayInfo) -> binder::Result<()> {
    if let Ok(local) = Binder::<Stub>::try_from(callback.clone()) {
        return local.deliver(21, Some(Payload::DisplayInfo(info)), 0);
    }
    proxy::transact_with_descriptor(callback, &DESCRIPTOR.to_utf16_vec(), 21,
        binder::binder_impl::FLAG_ONEWAY, false, |mut data| {
            data.write(&1i32)?;
            data.write(&info.network_type)?;
            data.write(&info.override_network_type)?;
            data.write(&info.is_roaming)
        }).map(|_| ())
}

/// Original legacy oneway call, including nullable UTF-16.
pub fn notify_legacy_call_state(callback: &SpIBinder, state: i32,
    number: Option<&[u16]>) -> binder::Result<()> {
    if let Ok(local) = Binder::<Stub>::try_from(callback.clone()) {
        return local.deliver(36, Some(Payload::LegacyNumber(number.map(<[u16]>::to_vec))), state);
    }
    proxy::transact_with_descriptor_typed(callback, &DESCRIPTOR.to_utf16_vec(), 6,
        binder::binder_impl::FLAG_ONEWAY, false, |mut data| {
            proxy::write_int(&mut data, state)?;
            proxy::write_string16(&mut data, number)
        }).map(|_| ())
}
extern "C" fn before_header(code: u32, _input: *const c_void, _output: *mut c_void,
    flags: u32, _context: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for Stub {
    fn get_descriptor() -> &'static str { DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("TelephonyCallback class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let (event, payload, value) = if code == 6 {
            let state = proxy::read_int(data);
            (36, Some(Payload::LegacyNumber(proxy::read_string16(data))), state)
        } else if code == 7 { (6, None, proxy::read_int(data)) }
        else if code == 23 { (23, None, proxy::read_int(data)) }
        else if code == 21 {
            // Java readTypedObject accepts any nonzero presence marker. TelephonyDisplayInfo's
            // Parcel order is networkType, overrideNetworkType, isRoaming.
            let info = (proxy::read_int(data) != 0).then(|| Payload::DisplayInfo(DisplayInfo {
                network_type: proxy::read_int(data), override_network_type: proxy::read_int(data),
                is_roaming: proxy::read_int(data) != 0,
            }));
            (21, info, 0)
        } else {
            // Java readTypedObject accepts any nonzero presence marker.
            let number = (proxy::read_int(data) != 0).then(|| Payload::EmergencyNumber(Arc::new(EmergencyNumber::read(data))));
            (29, number, proxy::read_int(data))
        };
        let result = if data.get_data_position() != data.get_data_size() {
            dispatch.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply)
        } else { match self.deliver(event, payload, value) {
            Ok(()) => Ok(()), Err(error) => dispatch.recover_service_failure(&error, reply),
        } };
        dispatch.finish(data, reply);
        result // Original oneway: never write a no-exception reply.
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

/// Original callback and the single Binder listener Stub initialized on registration.
#[derive(Clone)]
pub struct TelephonyCallback(Arc<Callback>);

impl TelephonyCallback {
    pub fn call_state(listener: impl Fn(i32) -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self::new(&[6], move |_, _, state| listener(state))
    }

    pub fn active_data_subscription_id(listener: impl Fn(i32) -> Result<(), CallbackFailure>
        + Send + Sync + 'static) -> Self {
        Self::new(&[23], move |_, _, sub_id| listener(sub_id))
    }

    pub fn outgoing_emergency_call(listener: impl Fn(Option<Arc<EmergencyNumber>>, i32)
        -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Self {
        Self::new(&[29], move |_, number, value| listener(emergency_number(number), value))
    }

    pub fn display_info(listener: impl Fn(DisplayInfo) -> Result<(), CallbackFailure>
        + Send + Sync + 'static) -> Self {
        Self::new(&[21], move |_, info, _| match info {
            Some(Payload::DisplayInfo(info)) => listener(info),
            None => Err(CallbackFailure::new(Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, None::<&str>))),
            _ => unreachable!("DisplayInfo listener received a different payload"),
        })
    }

    /// Both interfaces share the one DeviceIdleController callback and executor.
    pub fn call_state_and_outgoing_emergency_call(
        call_state: impl Fn(i32) -> Result<(), CallbackFailure> + Send + Sync + 'static,
        emergency_call: impl Fn(Option<Arc<EmergencyNumber>>, i32) -> Result<(), CallbackFailure>
            + Send + Sync + 'static,
    ) -> Self {
        Self::new(&[6, 29], move |event, number, value| match event {
            6 => call_state(value),
            29 => emergency_call(emergency_number(number), value),
            _ => unreachable!("owner invokes only implemented interfaces"),
        })
    }

    fn new(events: &[i32], listener: impl Fn(i32, Option<Payload>, i32) -> Result<(), CallbackFailure>
        + Send + Sync + 'static) -> Self {
        Self(Arc::new(Callback {
            listener: Box::new(listener),
            events: events.to_vec(),
            callback: Mutex::new(None),
        }))
    }

    pub(crate) fn events(&self) -> &[i32] {
        &self.0.events
    }

    /// Registry registration installs the original Handler executor and listener Stub.
    pub(crate) fn init_on_handler(&self, handler: Handler, post_ignores_rejection: bool) {
        let stub = Binder::new(Stub {
            callback: Arc::downgrade(&self.0),
            executor: HandlerExecutor::new(&handler),
            post_ignores_rejection,
        }).as_binder();
        *self.0.callback.lock().unwrap_or_else(|error| error.into_inner()) = Some(stub);
    }

    pub(crate) fn binder(&self) -> Option<SpIBinder> {
        self.0.callback.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }
}

fn emergency_number(number: Option<Payload>) -> Option<Arc<EmergencyNumber>> {
    match number {
        Some(Payload::EmergencyNumber(number)) => Some(number),
        None => None,
        _ => unreachable!("EmergencyNumber listener received a different payload"),
    }
}

/// Legacy PhoneStateListener, with its Stub created on the constructor's Looper.
pub struct PhoneStateListener {
    callback: TelephonyCallback,
    subscription: Mutex<Option<i32>>,
}
impl PhoneStateListener {
    pub fn call_state(listener: impl Fn(i32, Option<&[u16]>) -> Result<(), CallbackFailure>
        + Send + Sync + 'static) -> Result<Self, CallbackFailure> {
        let queue = Looper::current_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        let callback = TelephonyCallback::new(&[36], move |_, payload, state| {
            let Some(Payload::LegacyNumber(number)) = payload else {
                return listener(state, None);
            };
            listener(state, number.as_deref())
        });
        callback.init_on_handler(handler, false);
        Ok(Self { callback, subscription: Mutex::new(None) })
    }

    pub(crate) fn resolve_subscription(&self, sub_id: i32, registering: bool) -> i32 {
        let changed = native_compatibility_client::is_change_enabled(147_600_208);
        let mut subscription = self.subscription.lock().unwrap_or_else(|error| error.into_inner());
        if changed {
            *subscription = Some(if registering { sub_id } else { -1 });
            sub_id
        } else {
            subscription.unwrap_or(sub_id)
        }
    }

    pub(crate) fn callback(&self) -> &TelephonyCallback {
        &self.callback
    }
}
