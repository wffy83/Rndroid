// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IStatusBarService's selected biometric context/session transactions.
//! The service owner supplies permission, locks and state. Unselected transactions
//! are not acknowledged as success by this original-protocol component.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_statusbar_interfaces::{CallFailure, session_listener::{self, SessionListener}};
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
use crate::native_biometric_interfaces::context_listener::{self, IBiometricContextListener};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_instance_id::InstanceId;
use crate::native_statusbar_interfaces::status_bar::IStatusBar;
use crate::native_biometric_interfaces::udfps_refresh_rate_callback::IUdfpsRefreshRateRequestCallback;
use crate::native_status_bar_icon::register_result::RegisterStatusBarResult;
use std::sync::Arc;

const DESCRIPTOR: &str = "com.android.internal.statusbar.IStatusBarService";
// Original sequential AIDL declarations. The same endpoint also supports its
// @UnsupportedAppUsage overload, which the selected code generator rejects.
const DISABLE: u32 = FIRST_CALL_TRANSACTION + 3;
const DISABLE_FOR_USER: u32 = FIRST_CALL_TRANSACTION + 4;
const DISABLE2: u32 = FIRST_CALL_TRANSACTION + 5;
const DISABLE2_FOR_USER: u32 = FIRST_CALL_TRANSACTION + 6;
const SET_CONTEXT: u32 = FIRST_CALL_TRANSACTION + 51;
const REGISTER_SESSION: u32 = FIRST_CALL_TRANSACTION + 64;
const UNREGISTER_SESSION: u32 = FIRST_CALL_TRANSACTION + 65;
const SESSION_STARTED: u32 = FIRST_CALL_TRANSACTION + 66;
const SESSION_ENDED: u32 = FIRST_CALL_TRANSACTION + 67;

/// Original selected synchronous service interface, using the issued listener objects.
pub trait IStatusBarService: Interface {
    /// Original disable family. None selects the caller's current-user overload.
    fn disable_public(&self, what: i32, token: Option<&SpIBinder>, package: Option<&[u16]>,
        user: Option<i32>, secondary: bool) -> Result<(), CallFailure>;
    /// Original permission-checked registration and complete default-display result.
    fn register_status_bar(&self, callbacks: Option<Strong<dyn IStatusBar>>)
        -> Result<Option<RegisterStatusBarResult>, CallFailure>;
    /// Original public UDFPS setter; it forwards without replacing the internal saved callback.
    fn set_udfps_refresh_rate_callback(&self, callback: Option<Strong<dyn IUdfpsRefreshRateRequestCallback>>)
        -> Result<(), CallFailure>;
    /// Original spelling setBiometicContextListener and nullable listener.
    fn set_biometic_context_listener(&self, listener: Option<Strong<dyn IBiometricContextListener>>)
        -> Result<(), CallFailure>;
    /// Registers session flags, with permissions checked in original SessionMonitor.
    fn register_session_listener(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallFailure>;
    /// Original unregistration has no listener-permission check.
    fn unregister_session_listener(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallFailure>;
    /// Original setter permission precedes validity check and broadcast.
    fn on_session_started(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure>;
    /// Original session-end notification.
    fn on_session_ended(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure>;
}
declare_binder_interface! {
    IStatusBarService[DESCRIPTOR] {
        native: BnStatusBarService(on_transact), proxy: BpStatusBarService {},
        stability: binder::binder_impl::Stability::default(), framework_binder_dispatch: configure,
    }
}
impl IStatusBarService for Binder<BnStatusBarService> {
    fn disable_public(&self, what: i32, token: Option<&SpIBinder>, package: Option<&[u16]>,
        user: Option<i32>, secondary: bool) -> Result<(), CallFailure> {
        self.0.disable_public(what, token, package, user, secondary)
    }
    fn register_status_bar(&self, callbacks: Option<Strong<dyn IStatusBar>>)
        -> Result<Option<RegisterStatusBarResult>, CallFailure> { self.0.register_status_bar(callbacks) }
    fn set_udfps_refresh_rate_callback(&self, callback: Option<Strong<dyn IUdfpsRefreshRateRequestCallback>>)
        -> Result<(), CallFailure> { self.0.set_udfps_refresh_rate_callback(callback) }
    fn set_biometic_context_listener(&self, listener: Option<Strong<dyn IBiometricContextListener>>)
        -> Result<(), CallFailure> { self.0.set_biometic_context_listener(listener) }
    fn register_session_listener(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallFailure> { self.0.register_session_listener(flags, listener) }
    fn unregister_session_listener(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallFailure> { self.0.unregister_session_listener(flags, listener) }
    fn on_session_started(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.0.on_session_started(kind, instance) }
    fn on_session_ended(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.0.on_session_ended(kind, instance) }
}
impl BpStatusBarService {
    fn transact(&self, code: u32,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
        -> Result<(), CallFailure> {
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), code, 0, true, write)
            .map_err(CallFailure::from)?;
        let data = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "StatusBarService reply absent"))))?;
        native_binder_failure_sdk::read_exception(data.borrowed_ref()).map_err(CallFailure::from)
    }
    fn listener(&self, code: u32, flags: i32, listener: Option<&SpIBinder>)
        -> Result<(), CallFailure> {
        self.transact(code, |mut data| {
            native_binder_death::proxy::write_int(&mut data, flags)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            native_binder_failure_sdk::write_strong_binder(&mut data, listener)
        })
    }
    fn session(&self, code: u32, kind: i32, instance: Option<&InstanceId>)
        -> Result<(), CallFailure> {
        self.transact(code, |mut data| {
            native_binder_death::proxy::write_int(&mut data, kind)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            session_listener::write_instance(&mut data, instance)
        })
    }
}
impl IStatusBarService for BpStatusBarService {
    fn disable_public(&self, what: i32, token: Option<&SpIBinder>, package: Option<&[u16]>,
        user: Option<i32>, secondary: bool) -> Result<(), CallFailure> {
        let code = match (user, secondary) {
            (None, false) => DISABLE,
            (None, true) => DISABLE2,
            (Some(_), false) => DISABLE_FOR_USER,
            (Some(_), true) => DISABLE2_FOR_USER,
        };
        self.transact(code, |mut data| {
            use native_binder_failure_sdk::{write_int, write_strong_binder, status_to_callback_failure};
            write_int(&mut data, what)?;
            write_strong_binder(&mut data, token)?;
            native_binder_death::proxy::write_string16(&mut data, package)
                .map_err(status_to_callback_failure)?;
            if let Some(user) = user {
                write_int(&mut data, user)?;
            }
            Ok(())
        })
    }
    fn register_status_bar(&self, callbacks: Option<Strong<dyn IStatusBar>>)
        -> Result<Option<RegisterStatusBarResult>, CallFailure> {
        crate::native_statusbar_interfaces::registration::register_status_bar(&self.binder, callbacks)
    }
    fn set_udfps_refresh_rate_callback(&self, callback: Option<Strong<dyn IUdfpsRefreshRateRequestCallback>>)
        -> Result<(), CallFailure> {
        crate::native_statusbar_interfaces::registration::set_udfps_refresh_rate_callback(&self.binder, callback)
    }
    fn set_biometic_context_listener(&self, listener: Option<Strong<dyn IBiometricContextListener>>)
        -> Result<(), CallFailure> {
        let binder = listener.as_ref().map(|listener| listener.as_binder());
        self.transact(SET_CONTEXT, |mut data|
            native_binder_failure_sdk::write_strong_binder(&mut data, binder.as_ref()))
    }
    fn register_session_listener(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallFailure> {
        let binder = listener.as_ref().map(|listener| listener.binder());
        self.listener(REGISTER_SESSION, flags, binder.as_ref())
    }
    fn unregister_session_listener(&self, flags: i32, listener: Option<SessionListener>)
        -> Result<(), CallFailure> {
        let binder = listener.as_ref().map(|listener| listener.binder());
        self.listener(UNREGISTER_SESSION, flags, binder.as_ref())
    }
    fn on_session_started(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.session(SESSION_STARTED, kind, instance.as_deref()) }
    fn on_session_ended(&self, kind: i32, instance: Option<Arc<InstanceId>>)
        -> Result<(), CallFailure> { self.session(SESSION_ENDED, kind, instance.as_deref()) }
}
/// Original true-local Stub.asInterface, otherwise the declared remote proxy.
pub fn from_binder(binder: SpIBinder) -> binder::Result<Strong<dyn IStatusBarService>> {
    if !binder.is_remote() {
        if let Ok(local) = binder.clone().into_interface::<dyn IStatusBarService>() { return Ok(local); }
    }
    Ok(Strong::new(Box::new(BpStatusBarService::from_binder(binder)?)))
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method, trace) = match code {
        DISABLE => ("disable", "AIDL::java::IStatusBarService::disable::server"),
        DISABLE_FOR_USER => ("disableForUser", "AIDL::java::IStatusBarService::disableForUser::server"),
        DISABLE2 => ("disable2", "AIDL::java::IStatusBarService::disable2::server"),
        DISABLE2_FOR_USER => ("disable2ForUser", "AIDL::java::IStatusBarService::disable2ForUser::server"),
        SET_CONTEXT => ("setBiometicContextListener", "AIDL::java::IStatusBarService::setBiometicContextListener::server"),
        REGISTER_SESSION => ("registerSessionListener", "AIDL::java::IStatusBarService::registerSessionListener::server"),
        UNREGISTER_SESSION => ("unregisterSessionListener", "AIDL::java::IStatusBarService::unregisterSessionListener::server"),
        SESSION_STARTED => ("onSessionStarted", "AIDL::java::IStatusBarService::onSessionStarted::server"),
        SESSION_ENDED => ("onSessionEnded", "AIDL::java::IStatusBarService::onSessionEnded::server"),
        _ => return crate::native_statusbar_interfaces::registration::endpoint(code),
    };
    Some(Endpoint { binder_class: "com.android.internal.statusbar.IStatusBarService$Stub",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace) })
}
fn on_transact(service: &dyn IStatusBarService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result: Result<(), CallbackFailure> = (|| {
        if crate::native_statusbar_interfaces::registration::is_selected(code) {
            return crate::native_statusbar_interfaces::registration::on_transact(service, code, data, reply);
        }
        match code {
            DISABLE | DISABLE_FOR_USER | DISABLE2 | DISABLE2_FOR_USER => {
                use native_binder_death::proxy;
                let what = proxy::read_int(data);
                let token = proxy::read_strong_binder(data);
                let package = proxy::read_string16_original(data)?;
                let user = matches!(code, DISABLE_FOR_USER | DISABLE2_FOR_USER)
                    .then(|| proxy::read_int(data));
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.disable_public(what, token.as_ref(), package.as_deref(), user,
                    matches!(code, DISABLE2 | DISABLE2_FOR_USER)).map_err(|failure| failure.original)?;
            }
            SET_CONTEXT => {
                let listener = native_binder_death::proxy::read_strong_binder(data)
                    .map(context_listener::from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                service.set_biometic_context_listener(listener).map_err(|failure| failure.original)?;
            }
            REGISTER_SESSION | UNREGISTER_SESSION => {
                let flags = native_binder_death::proxy::read_int(data);
                let listener = native_binder_death::proxy::read_strong_binder(data)
                    .map(session_listener::from_binder).transpose()
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                if code == REGISTER_SESSION { service.register_session_listener(flags, listener) }
                    else { service.unregister_session_listener(flags, listener) }
                    .map_err(|failure| failure.original)?;
            }
            SESSION_STARTED | SESSION_ENDED => {
                let kind = native_binder_death::proxy::read_int(data);
                let instance = session_listener::read_instance(data);
                native_binder_failure_sdk::enforce_no_data_avail(data)?;
                if code == SESSION_STARTED { service.on_session_started(kind, instance) }
                    else { service.on_session_ended(kind, instance) }
                    .map_err(|failure| failure.original)?;
            }
            _ => unreachable!("selected endpoint"),
        }
        native_binder_death::proxy::write_no_exception(reply)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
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
