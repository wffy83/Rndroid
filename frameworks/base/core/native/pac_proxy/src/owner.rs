// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PacProxyManager's original per-Context listener map and Binder forwarding.
//! The callback Binder identity survives registration and is used by RemoteCallbackList.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod abi;
use abi::{ConstructorContext, PacProxyManagerLocal, PacResult, DESCRIPTOR};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::unstable_api::AIBinder;
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_context_abi::StatusRef;
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::Handler;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Arc, Once};

const LISTENER_DESCRIPTOR: &str = "android.net.IPacProxyInstalledListener";

struct InstalledListenerBinder {
    // PacProxyManager's proxy retains the executor and the original listener. The only
    // registered consumer currently uses mConnectivityServiceHandler::post and its event code.
    // These live with the Binder held by RemoteCallbackList, not merely with ProxyTracker.
    _handler: Handler,
    _event: i32,
}
impl Interface for InstalledListenerBinder {}
impl Remotable for InstalledListenerBinder {
    fn get_descriptor() -> &'static str {
        LISTENER_DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        unsafe { CLASS.expect("IPacProxyInstalledListener Binder class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        _data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        if code == 1 {
            // The PAC script/ProxyInfo producer is outside the initial CS constructor. This
            // declared event cannot be acknowledged until its full payload/callback is paired.
            return Err(StatusCode::UNKNOWN_ERROR);
        }
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // The listener has no PAC dump implementation.  Generic Java Binder.dump (including
        // process-wide disabled-dump handling) is not supplied by this callback owner, so do
        // not acknowledge a dump request as if that shared Binder behavior had run.
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

struct InstalledListener {
    binder: SpIBinder,
}
impl InstalledListener {
    fn new(handler: Handler, event: i32) -> Arc<Self> {
        Arc::new(Self {
            binder: Binder::new(InstalledListenerBinder {
                _handler: handler,
                _event: event,
            })
            .as_binder(),
        })
    }
}

struct PacProxyManager {
    _context: Reference,
    service: SpIBinder,
    local: Option<Arc<LocalInterface>>,
    // Java synchronized(mListenerMap) remains held over the service call, but the inner
    // RefCell borrow is released first so a local Binder reentry can observe updated state.
    listeners: ReentrantMutex<RefCell<Vec<Arc<InstalledListener>>>>,
}
impl PacProxyManager {
    fn service_call(&self, code: u32, listener: &InstalledListener) -> binder::Result<()> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
                *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result = None;
            let call = unsafe { local.table::<PacProxyManagerLocal>() };
            unsafe {
                if code == 1 {
                    (call.add_listener)(
                        local.context(),
                        listener.binder.as_raw().cast(),
                        receive,
                        (&mut result as *mut Option<binder::Result<()>>).cast(),
                    );
                } else {
                    (call.remove_listener)(
                        local.context(),
                        listener.binder.as_raw().cast(),
                        receive,
                        (&mut result as *mut Option<binder::Result<()>>).cast(),
                    );
                }
            }
            return result.expect("synchronous IPacProxyManager local call");
        }
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.service,
            &descriptor,
            code,
            0,
            true,
            |mut parcel| parcel.write(&Some(listener.binder.clone())),
        )?
        .parcel
        .expect("synchronous IPacProxyManager reply");
        proxy::read_exception(reply.borrowed_ref())
    }

    fn add_listener(&self, listener: Arc<InstalledListener>) -> binder::Result<()> {
        let guard = self.listeners.lock();
        if guard
            .borrow()
            .iter()
            .any(|entry| Arc::ptr_eq(entry, &listener))
        {
            return Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some("Listener is already added."),
            ));
        }
        guard.borrow_mut().push(listener.clone());
        self.service_call(1, &listener)
    }

    fn remove_listener(&self, listener: &Arc<InstalledListener>) -> binder::Result<()> {
        let guard = self.listeners.lock();
        let previous = {
            let mut listeners = guard.borrow_mut();
            listeners
                .iter()
                .position(|entry| Arc::ptr_eq(entry, listener))
                .map(|index| listeners.remove(index))
        };
        if let Some(previous) = previous {
            self.service_call(2, &previous)
        } else {
            Ok(())
        }
    }
}

/// # Safety
/// `context` is borrowed for construction and `service` is a live borrowed Binder.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_manager_new(
    context: *const ConstructorContext,
    service: *mut AIBinder,
) -> *const c_void {
    extern "C" {
        fn AIBinder_incStrong(value: *mut AIBinder);
    }
    AIBinder_incStrong(service);
    let service = binder::unstable_api::new_spibinder(service)
        .expect("PacProxyManager missing IPacProxyManager");
    let manager = PacProxyManager {
        _context: (*context).context.clone(),
        local: LocalInterface::query(&service, DESCRIPTOR).map(Arc::new),
        service,
        listeners: ReentrantMutex::new(RefCell::new(Vec::new())),
    };
    Arc::into_raw(Arc::new(manager)).cast()
}

/// # Safety
/// Manager is live for this operation.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_manager_retain(manager: *const c_void) {
    Arc::increment_strong_count(manager.cast::<PacProxyManager>());
}
/// # Safety
/// Consumes one manager reference.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_manager_release(manager: *const c_void) {
    Arc::decrement_strong_count(manager.cast::<PacProxyManager>());
}
/// # Safety
/// Caller owns one listener reference and must release it through this owner.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_listener_new(
    handler: *const c_void,
    event: i32,
) -> *const c_void {
    let handler = Handler::from_owned_native_handle(handler);
    Arc::into_raw(InstalledListener::new(handler, event)).cast()
}
/// # Safety
/// Listener is live.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_listener_retain(listener: *const c_void) {
    Arc::increment_strong_count(listener.cast::<InstalledListener>());
}
/// # Safety
/// Consumes one listener reference.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_listener_release(listener: *const c_void) {
    Arc::decrement_strong_count(listener.cast::<InstalledListener>());
}
/// # Safety
/// Manager/listener remain live through synchronous completion; status is borrowed.
#[no_mangle]
pub unsafe extern "C" fn native_pac_proxy_manager_listener(
    manager: *const c_void,
    listener: *const c_void,
    add: bool,
    complete: PacResult,
    output: *mut c_void,
) {
    let manager = &*manager.cast::<PacProxyManager>();
    let listener = listener.cast::<InstalledListener>();
    // Reconstitute one owned Arc reference without changing the client's reference count.
    Arc::increment_strong_count(listener);
    let listener = Arc::from_raw(listener);
    let result = if add {
        manager.add_listener(listener)
    } else {
        manager.remove_listener(&listener)
    };
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}
