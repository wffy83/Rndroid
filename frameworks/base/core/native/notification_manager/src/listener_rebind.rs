// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one original NMS Stub, including requestBindListener's canonical ComponentName.
//! The six existing generated transactions and their local calls retain the same owner.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable,
    TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{FromIBinder, Interface, SpIBinder, StatusCode, Strong};
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_binder_failure_sdk as failure_sdk;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
use native_handler_runtime::CallbackFailure;
use crate::native_intent::{component_reference::ComponentReference, Utf16ComponentName};
use native_notification_manager_aidl::aidl::android::app::nativenotification::
    INativeNotificationManager::{self as generated, INativeNotificationManager};
use std::{ffi::c_void, ops::Deref, sync::{Arc, Once}};

const DESCRIPTOR: &str = "android.app.nativenotification.INativeNotificationManager";
// The original Native interface's six slots remain unchanged. This paired slot
// belongs to that same interface, not Java's differently numbered full interface.
const REQUEST_BIND_LISTENER: TransactionCode = FIRST_CALL_TRANSACTION + 6;
const GET_ZEN_MODE_CONFIG: TransactionCode = FIRST_CALL_TRANSACTION + 7;
#[path = "system_listener.rs"]
mod system_listener;
pub use system_listener::ActiveNotification;

/// The original BinderService bodies on the same NMS allocation. This ordinary
/// Rust interface stays inside Framework/system_server, never in an APP SDK.
pub trait NotificationService: INativeNotificationManager {
    /// Borrows the same service for the unchanged six generated methods.
    fn as_generated(&self) -> &(dyn INativeNotificationManager + 'static);
    /// Original requestBindListener body, retaining canonical nullable arguments
    /// and the original Throwable rather than projecting it through a Status.
    fn request_bind_listener(&self, component: Option<&Utf16ComponentName>)
        -> Result<(), CallbackFailure>;
    /// Original service-owned configuration snapshot.
    fn zen_mode_config(&self) -> Result<super::ZenModeConfig, CallbackFailure>;
    /// Original system-only registration on the same NotificationListeners owner.
    fn register_listener(&self, listener: Option<SpIBinder>, component: Option<Utf16ComponentName>,
        user: i32) -> Result<(), CallbackFailure>;
    /// Original unregister by the registered Binder identity and user.
    fn unregister_listener(&self, listener: Option<&SpIBinder>, user: i32)
        -> Result<(), CallbackFailure>;
    /// Original authorized ordered record selection for the given listener.
    fn active_notifications(&self, listener: Option<&SpIBinder>, keys: Option<&[Option<Vec<u16>>]>,
        trim: i32) -> Result<Vec<Arc<ActiveNotification>>, CallbackFailure>;
}

struct Receiver { service: Arc<dyn NotificationService> }
impl Interface for Receiver {}

#[derive(Clone)]
enum Cap {
    // Binder itself is not Clone. The cap shares this checked same native Binder,
    // without Strong::clone re-running generated FromIBinder and losing direct calls.
    Local(Arc<Binder<Receiver>>),
    Remote(Strong<dyn INativeNotificationManager>),
}

/// Original local/remote INotificationManager interface on the one published Binder.
/// Its local clone does not serialize or replace the same service with a Proxy.
#[derive(Clone)]
pub struct NotificationInterface(Cap);
impl NotificationInterface {
    /// Same original Binder identity, retained independently by this returned loan.
    pub fn as_binder(&self) -> SpIBinder {
        match &self.0 { Cap::Local(local) => local.as_binder(), Cap::Remote(remote) => remote.as_binder() }
    }

    pub(super) fn zen_mode_config(&self) -> Result<Option<super::ZenModeConfig>, CallbackFailure> {
        match &self.0 {
            Cap::Local(local) => local.service.zen_mode_config().map(Some),
            Cap::Remote(remote) => {
                let descriptor = DESCRIPTOR.to_utf16_vec();
                let reply = failure_sdk::transact_with_descriptor(&remote.as_binder(), &descriptor,
                    GET_ZEN_MODE_CONFIG, 0, true, |_| Ok(())).map_err(|error| error.failure)?;
                let parcel = reply.parcel.as_ref().ok_or_else(||
                    native_throwable_sdk::illegal_state_message(Some(
                        &"getZenModeConfig missing synchronous reply".to_utf16_vec())))?.borrowed_ref();
                failure_sdk::read_exception(parcel).map_err(|error| error.failure)?;
                if proxy::read_int(parcel) == 0 {
                    Ok(None)
                } else {
                    super::ZenModeConfig::read_from_parcel(parcel).map(Some)
                }
            }
        }
    }
}
impl Deref for NotificationInterface {
    type Target = dyn INativeNotificationManager;
    fn deref(&self) -> &Self::Target {
        match &self.0 {
            Cap::Local(local) => local.service.as_generated(),
            Cap::Remote(remote) => remote.as_ref(),
        }
    }
}

/// Stub.asInterface on this process's actual Frame receiver class, otherwise the
/// original generated remote Proxy. The Frame class is issued only in this crate.
pub fn as_interface(binder: SpIBinder) -> Result<NotificationInterface, StatusCode> {
    if let Ok(local) = Binder::<Receiver>::try_from(binder.clone()) {
        return Ok(NotificationInterface(Cap::Local(Arc::new(local))));
    }
    FromIBinder::try_from(binder).map(|remote| NotificationInterface(Cap::Remote(remote)))
}

/// Constructs the one published Stub. The service never stores this outward cap.
pub fn new_stub(service: Arc<dyn NotificationService>) -> NotificationInterface {
    NotificationInterface(Cap::Local(Arc::new(Binder::new(Receiver { service }))))
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        REQUEST_BIND_LISTENER => ("requestBindListener",
            "AIDL::java::INotificationManager::requestBindListener::server"),
        GET_ZEN_MODE_CONFIG => ("getZenModeConfig",
            "AIDL::java::INotificationManager::getZenModeConfig::server"),
        _ => system_listener::endpoint(code)?,
    };
    Some(Endpoint { binder_class: "com.android.server.notification.NotificationManagerService$11",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
// Original NDK Binder ingress before interface validation, not an owner-to-owner bridge.
// ABI-INTEROP: AIBinder_Class_define
extern "C" fn before_header(code: u32, _data: *const c_void, _reply: *mut c_void,
    flags: u32, _context: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}

fn original_failure(mut dispatch: Transaction, data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>, failure: CallbackFailure) -> Result<(), StatusCode> {
    let original = failure_sdk::callback_failure_local_exception(failure.clone());
    match dispatch.report_original_oneway_exception(&original, false) {
        Some(true) => { dispatch.finish(data, reply); return Ok(()); },
        Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
        None => {}
    }
    let result = unsafe { recovery::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result {
        Ok(result) => Ok(result),
        Err(failure) => unsafe { recovery::escape_original_sync_failure(
            dispatch.platform_session(), failure) },
    };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}

impl Remotable for Receiver {
    fn get_descriptor() -> &'static str { DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original NMS Stub class") }
    }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        self.service.dump(file, args)
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else {
            return match generated::on_transact(self.service.as_generated(), code, data, reply) {
                Err(StatusCode::UNEXPECTED_NULL) => reply.write(&binder::Status::new_exception(
                    binder::ExceptionCode::NULL_POINTER, None)),
                result => result,
            };
        };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            if code >= system_listener::REGISTER {
                return system_listener::dispatch(self.service.as_ref(), code, data, reply);
            }
            if code == GET_ZEN_MODE_CONFIG {
                crate::native_parcel_owner::enforce_no_data_avail(data)?;
                let config = self.service.zen_mode_config()?;
                proxy::write_no_exception(reply).map_err(failure_sdk::status_to_callback_failure)?;
                proxy::write_int(reply, 1).map_err(failure_sdk::status_to_callback_failure)?;
                return config.write_to_parcel(reply);
            }
            let component = if proxy::read_int(data) == 0 { None }
                else { Some(ComponentReference::read_from_parcel(data)?) };
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            let value = component.as_ref().map(ComponentReference::as_utf16_component).transpose()?;
            self.service.request_bind_listener(value.as_ref())?;
            proxy::write_no_exception(reply).map_err(failure_sdk::status_to_callback_failure)
        })();
        if let Err(failure) = result { return original_failure(dispatch, data, reply, failure); }
        dispatch.finish(data, reply);
        Ok(())
    }
}

fn invoke(binder: &SpIBinder, component: Option<&Reference>) -> Result<(), CallbackFailure> {
    let component = component.map(ComponentReference::from_borrowed_reference).transpose()?;
    if let Ok(local) = Binder::<Receiver>::try_from(binder.clone()) {
        let value = component.as_ref().map(ComponentReference::as_utf16_component).transpose()?;
        return local.service.request_bind_listener(value.as_ref());
    }
    // Stub.asInterface does not perform a remote descriptor IPC. Marshal this
    // original method directly on its selected Binder; no cached NM.sService.
    let descriptor = DESCRIPTOR.to_utf16_vec();
    let reply = failure_sdk::transact_with_descriptor(binder, &descriptor,
        REQUEST_BIND_LISTENER, 0, true, |mut parcel| {
            proxy::write_int(&mut parcel, i32::from(component.is_some()))
                .map_err(failure_sdk::status_to_callback_failure)?;
            if let Some(component) = &component { component.write_to_parcel(&mut parcel)?; }
            Ok(())
        }).map_err(|error| error.failure)?;
    let parcel = reply.parcel.as_ref().ok_or_else(||
        native_throwable_sdk::illegal_state_message(Some(
            &"requestBindListener missing synchronous reply".to_utf16_vec())))?;
    failure_sdk::read_exception(parcel.borrowed_ref()).map_err(|error| error.failure)
}

/// Original static NotificationListenerService.requestRebind: ServiceManager
/// lookup precedes its RemoteException-only invocation catch and never uses NM's cache.
/// # Safety
/// A non-null argument is a live canonical ComponentName API loan for this call.
pub unsafe fn request_rebind(component: Option<&Reference>) -> Result<(), CallbackFailure> {
    let binder = native_framework_service_manager::get_service_original("notification")?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    invoke(&binder, component).map_err(|failure| {
        native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure)
    })
}
