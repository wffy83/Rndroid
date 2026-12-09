// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ISessionListener oneway transactions and InstanceId CREATOR.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_statusbar_interfaces::CallFailure;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_instance_id::InstanceId;
use std::sync::Arc;
const DESCRIPTOR: &str = "com.android.internal.statusbar.ISessionListener";

/// An original asInterface object reference. Remote Proxy object identity is not
/// Binder identity: two fresh Proxy objects over the same remote Binder compare
/// unequal in Java's HashSet. Cloning this issued reference keeps the same Proxy.
/// True-local Stub references continue to compare by the same local Binder object.
#[derive(Clone)]
pub struct SessionListener {
    interface: Arc<Strong<dyn ISessionListener>>,
    object_class: &'static str,
}
impl SessionListener {
    /// Issued original interface; one outward reference owns its implementation.
    pub fn new(listener: Strong<dyn ISessionListener>) -> Self {
        let object_class = if listener.as_binder().is_remote() {
            "com.android.internal.statusbar.ISessionListener$Stub$Proxy"
        } else { "com.android.internal.statusbar.ISessionListener$Stub" };
        Self::new_with_class(listener, object_class)
    }
    /// Actual local anonymous subclass declaration retained for Object.toString.
    /// This is constructor metadata, not class lookup or an independent query API.
    pub fn new_with_class(listener: Strong<dyn ISessionListener>, object_class: &'static str) -> Self {
        Self { interface: Arc::new(listener), object_class }
    }
    /// Original asBinder, without an independent Binder lookup or cache.
    pub fn binder(&self) -> SpIBinder { self.interface.as_binder() }
    /// Original Object.equals for remote Proxy, same-object Stub equality locally.
    pub fn same_object(&self, other: &Self) -> bool {
        let own = self.binder();
        let theirs = other.binder();
        if !own.is_remote() && !theirs.is_remote() { own == theirs }
        else { Arc::ptr_eq(&self.interface, &other.interface) }
    }
    /// Diagnostic representation of this same interface reference. The original
    /// Object identity suffix is a VM mechanism, not another session identifier.
    pub fn description(&self) -> String {
        format!("{}@{:x}", self.object_class, Arc::as_ptr(&self.interface) as usize)
    }
    /// Original callback on this same issued interface.
    pub fn started(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.interface.on_session_started(session, instance) }
    /// Original callback on this same issued interface.
    pub fn ended(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.interface.on_session_ended(session, instance) }
}

/// Original listener object, not an independently cached session.
pub trait ISessionListener: Interface {
    /// Original nullable typed InstanceId, session type is not validated by AIDL.
    fn on_session_started(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure>;
    /// Original onSessionEnded.
    fn on_session_ended(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure>;
}
declare_binder_interface! {
    ISessionListener[DESCRIPTOR] {
        native: BnSessionListener(on_transact), proxy: BpSessionListener {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl ISessionListener for Binder<BnSessionListener> {
    fn on_session_started(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.0.on_session_started(session, instance) }
    fn on_session_ended(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.0.on_session_ended(session, instance) }
}
impl BpSessionListener {
    fn send(&self, code: u32, session: i32, instance: Option<&InstanceId>)
        -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, FLAG_ONEWAY, false,
            |mut data| {
                native_binder_death::proxy::write_int(&mut data, session)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                write_instance(&mut data, instance)
            }).map_err(CallFailure::from)?;
        drop(reply);
        Ok(())
    }
}
impl ISessionListener for BpSessionListener {
    fn on_session_started(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.send(FIRST_CALL_TRANSACTION, session, instance.as_deref()) }
    fn on_session_ended(&self, session: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.send(FIRST_CALL_TRANSACTION + 1, session, instance.as_deref()) }
}
/// Original true-local asInterface, otherwise the declared proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<SessionListener> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn ISessionListener>() {
            return Ok(SessionListener::new(local));
        }
    }
    Ok(SessionListener::new(Strong::new(Box::new(BpSessionListener::from_binder(binder)?))))
}
pub(in crate::native_statusbar_interfaces) fn read_instance(data: &BorrowedParcel<'_>) -> Option<Arc<InstanceId>> {
    (native_binder_death::proxy::read_int(data) != 0).then(|| Arc::new(InstanceId::read(data)))
}
pub(in crate::native_statusbar_interfaces) fn write_instance(data: &mut BorrowedParcel<'_>, instance: Option<&InstanceId>)
    -> Result<(), CallbackFailure> {
    native_binder_death::proxy::write_int(data, i32::from(instance.is_some()))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(instance) = instance { instance.write(data)?; }
    Ok(())
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code {
        FIRST_CALL_TRANSACTION => ("onSessionStarted", "AIDL::java::ISessionListener::onSessionStarted::server"),
        value if value == FIRST_CALL_TRANSACTION + 1 =>
            ("onSessionEnded", "AIDL::java::ISessionListener::onSessionEnded::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.internal.statusbar.ISessionListener$Stub",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(listener: &dyn ISessionListener, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        let session = native_binder_death::proxy::read_int(data);
        let instance = read_instance(data);
        native_binder_failure_sdk::enforce_no_data_avail(data)?;
        if code == FIRST_CALL_TRANSACTION { listener.on_session_started(session, instance) }
            else { listener.on_session_ended(session, instance) }.map_err(|failure| failure.original)
    })();
    if let Err(original) = result { return crate::native_statusbar_interfaces::recover(&mut dispatch, original, data, reply); }
    dispatch.finish(data, reply);
    Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
