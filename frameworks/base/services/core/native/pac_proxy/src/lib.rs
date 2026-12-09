// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PacProxyService constructor, Binder listener registry and PAC refresh receiver.
//! The PAC download/installation producer is not reached by ConnectivityService construction;
//! a non-empty PAC URL remains an explicit gate until its ProxyInfo/Alarm/APP binding owner is paired.

use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeSystemActivityThread, ReceiverCallbackError,
    ReceiverRegistrationSpec,
};
use native_framework::native_context_abi::StatusRef;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor, HandlerThread, THREAD_PRIORITY_DEFAULT};
use native_framework::native_intent::{Intent, IntentFilter};
use native_framework::native_pac_proxy_manager_client::{PacProxyManagerLocal, PacResult};
use native_framework::native_pending_intent_client::{
    NativePendingIntent, NativePendingIntentManager, PendingIntentCreateRequest, PendingIntentItem,
    PendingIntentKind, PendingIntentOptions, FLAG_IMMUTABLE,
};
use native_framework::native_remote_callback_list::RemoteCallbackList;
use std::error::Error;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Once, Weak};

const DESCRIPTOR: &str = "android.net.IPacProxyManager";
const ACTION_PAC_REFRESH: &str = "android.net.proxy.PAC_REFRESH";
const NETWORK_SETTINGS: &str = "android.permission.NETWORK_SETTINGS";
const NETWORK_STACK: &str = "android.permission.NETWORK_STACK";
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";

struct PacProxyState {
    context: NativeApplicationContext,
    _thread: HandlerThread,
    handler: Handler,
    _refresh: NativePendingIntent,
    callbacks: Arc<RemoteCallbackList>,
    // Original mPacUrl starts Uri.EMPTY; no PAC download is scheduled by construction.
    pac_url: Mutex<Option<String>>,
}

impl PacProxyState {
    fn check_permission(&self) -> binder::Result<()> {
        for permission in [NETWORK_SETTINGS, NETWORK_STACK, MAINLINE_NETWORK_STACK] {
            if self.context.check_calling_or_self_permission(permission)? == 0 {
                return Ok(());
            }
        }
        Err(Status::new_exception_str(ExceptionCode::SECURITY,
            Some("Requires one of the following permissions: android.permission.NETWORK_SETTINGS, android.permission.NETWORK_STACK, android.permission.MAINLINE_NETWORK_STACK.")))
    }

    fn add_listener(self: &Arc<Self>, token: Option<SpIBinder>) -> binder::Result<()> {
        self.check_permission()?;
        let token = token.ok_or_else(|| {
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("listener == null"))
        })?;
        // The original service ignores RemoteCallbackList.register's boolean return;
        // membership, death and duplicate replacement remain with the shared owner.
        let _ = self.callbacks.register(token)?;
        Ok(())
    }

    fn remove_listener(&self, token: Option<SpIBinder>) -> binder::Result<()> {
        self.check_permission()?;
        let token = token.ok_or_else(|| {
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("listener == null"))
        })?;
        let _ = self.callbacks.unregister(&token)?;
        Ok(())
    }

    fn on_refresh(self: &Arc<Self>) -> Result<(), ReceiverCallbackError> {
        let owner = self.clone();
        let posted = HandlerExecutor::new(&self.handler).execute_fallible(move || {
            if owner
                .pac_url
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some()
            {
                return Err(native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(
                        std::io::ErrorKind::Other,
                        "PacProxyService PAC download/installation path is unfinished",
                    ),
                ));
            }
            Ok(())
        });
        match posted {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ReceiverCallbackError::Original(
                native_framework::native_handler_runtime::CallbackFailure::new(error),
            )),
        }
    }
}

// The original non-static inner receiver retains its PacProxyService after registration.
// The Context dispatcher owns this receiver; PacProxyState must not also retain its handle.
struct RefreshReceiver(Arc<PacProxyState>);
impl NativeBroadcastReceiver for RefreshReceiver {
    fn on_receive(
        &mut self,
        _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        self.0.on_refresh()?;
        Ok(())
    }
}

struct PacProxyBinder(Arc<PacProxyState>);
impl Interface for PacProxyBinder {}
impl Remotable for PacProxyBinder {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        unsafe { CLASS.expect("IPacProxyManager Binder class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        match code {
            1 | 2 => {
                let token: Option<SpIBinder> = data.read()?;
                // API-34 generated Java Stub performs enforceNoDataAvail after this argument.
                if data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                let result = if code == 1 {
                    self.0.add_listener(token)
                } else {
                    self.0.remove_listener(token)
                };
                reply.write(&result.map(|()| Status::ok()).unwrap_or_else(|e| e))
            }
            3 => {
                let error = Status::new_exception_str(
                    ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("PacProxyService ProxyInfo/PAC update producer is unfinished"),
                );
                reply.write(&error)
            }
            _ => Err(StatusCode::UNKNOWN_TRANSACTION),
        }
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // This service does not override Binder.dump. The shared Java Binder.dump disabled/
        // security/flush path is not provided by this Binder adapter, so retain an explicit
        // unsupported boundary instead of reporting an empty successful dump.
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

struct LocalContext {
    owner: Weak<PacProxyState>,
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}
unsafe fn borrowed_binder(pointer: *mut c_void) -> Option<SpIBinder> {
    extern "C" {
        fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder);
    }
    let binder = pointer.cast::<binder::unstable_api::AIBinder>();
    if binder.is_null() {
        return None;
    }
    AIBinder_incStrong(binder);
    binder::unstable_api::new_spibinder(binder)
}
unsafe extern "C" fn local_listener(
    context: *mut c_void,
    token: *mut c_void,
    complete: PacResult,
    output: *mut c_void,
    add: bool,
) {
    let result = (*context.cast::<LocalContext>())
        .owner
        .upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
        .and_then(|owner| {
            let token = borrowed_binder(token);
            if add {
                owner.add_listener(token)
            } else {
                owner.remove_listener(token)
            }
        });
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_add(
    context: *mut c_void,
    token: *mut c_void,
    complete: PacResult,
    output: *mut c_void,
) {
    local_listener(context, token, complete, output, true);
}
unsafe extern "C" fn local_remove(
    context: *mut c_void,
    token: *mut c_void,
    complete: PacResult,
    output: *mut c_void,
) {
    local_listener(context, token, complete, output, false);
}
static LOCAL: PacProxyManagerLocal = PacProxyManagerLocal {
    add_listener: local_add,
    remove_listener: local_remove,
};

/// The same PacProxyService authority and Binder published from the original SystemServer slot.
pub struct PacProxyProduction {
    _owner: Arc<PacProxyState>,
    binder: SpIBinder,
}
impl PacProxyProduction {
    /// Performs the original constructor side effects before ServiceManager.addService.
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread,
    ) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let thread = HandlerThread::construct("android.pacproxyservice", THREAD_PRIORITY_DEFAULT)?;
        thread.start_constructed()?;
        let handler = thread.thread_handler()?;
        let pending = NativePendingIntentManager::connect()?
            .get(PendingIntentCreateRequest {
                kind: PendingIntentKind::Broadcast,
                package_name: context.package_name(),
                feature_id: context.attribution_tag().map(str::to_owned),
                activity_token: None,
                result_who: None,
                request_code: 0,
                intents: vec![PendingIntentItem {
                    intent: Intent::with_action(ACTION_PAC_REFRESH),
                    owner_payload: Vec::new(),
                    resolved_type: None,
                }],
                flags: FLAG_IMMUTABLE,
                options: PendingIntentOptions::default(),
                user_id: context.user_id() as i32,
            })?
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "PacProxyService PendingIntent.getBroadcast returned null",
                )
            })?;
        let owner = Arc::new(PacProxyState {
            context,
            _thread: thread,
            handler,
            _refresh: pending,
            callbacks: RemoteCallbackList::new(),
            pac_url: Mutex::new(None),
        });
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_PAC_REFRESH);
        let receiver_object =
            NativeBroadcastReceiverObject::new(Box::new(RefreshReceiver(owner.clone())));
        let receiver = activity_thread.broadcast_receiver_in_context(
            &owner.context,
            &receiver_object,
            None,
        )?;
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: owner.context.package_name(),
            feature_id: owner.context.attribution_tag().map(str::to_owned),
            receiver_id: None,
            required_permission: None,
            user_id: owner.context.user_id() as i32,
            flags: 0,
        })?;
        let binder = Binder::new(PacProxyBinder(owner.clone())).as_binder();
        let local = Box::new(LocalContext {
            owner: Arc::downgrade(&owner),
        });
        assert!(
            unsafe {
                native_framework::native_framework_binder_client::attach_interface(
                    &binder,
                    DESCRIPTOR,
                    Box::into_raw(local).cast(),
                    (&LOCAL as *const PacProxyManagerLocal).cast(),
                    release_local,
                )
            },
            "IPacProxyManager local interface must attach to its Binder"
        );
        Ok(Self {
            _owner: owner,
            binder,
        })
    }

    /// Returns the original `pac_proxy` Binder identity for Host's publication slot.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }
}
