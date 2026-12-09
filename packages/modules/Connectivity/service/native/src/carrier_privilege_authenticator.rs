// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor and listener lifecycle of ConnectivityService's API-34
//! CarrierPrivilegeAuthenticator. The same TelephonyManager, PackageManager, HandlerThread and
//! per-slot callbacks remain owned here; callback events re-run the synchronous UID lookup.

use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, ReceiverCallbackError,
    ReceiverRegistrationSpec,
};
use native_context_sdk::{Context as NativeApplicationContext, TelephonyManager as NativeContextTelephonyManager};
use native_handler_runtime::{CallbackFailure, Handler, HandlerThread, THREAD_PRIORITY_DEFAULT};
use native_context_sdk::IntentFilter;
use native_framework::native_context_impl::NativeContextTelephonyManager as PlatformTelephonyManager;
use native_monitor_client::Monitor;
use native_framework::native_telephony_registry_manager::{CarrierCallback, CarrierEventView};
use std::error::Error;
use std::sync::{Arc, Mutex};

const TAG: &str = "CarrierPrivilegeAuthenticator";
const MULTI_SIM_CHANGED: &str = "android.telephony.action.MULTI_SIM_CONFIG_CHANGED";
const INVALID_UID: i32 = -1;

type CarrierResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

fn telephony_query_error(error: native_context_sdk::Error) -> Box<dyn Error + Send + Sync> {
    Box::new(error)
}

fn carrier_failure(error: Box<dyn Error + Send + Sync>) -> CallbackFailure {
    if error.is::<CallbackFailure>() { return *error.downcast::<CallbackFailure>().unwrap(); }
    if error.is::<native_context_sdk::Error>() {
        return error.downcast::<native_context_sdk::Error>().unwrap().into_callback_failure();
    }
    CallbackFailure::from_boxed(error)
}

struct State {
    modem_count: i32,
    carrier_service_uids: Vec<i32>,
    listeners: Vec<CarrierCallback>,
}

struct Inner {
    context: NativeApplicationContext,
    telephony: NativeContextTelephonyManager,
    _thread: Mutex<HandlerThread>,
    handler: Handler,
    monitor: Monitor,
    state: Mutex<State>,
}

impl Inner {
    fn modem_count(&self) -> i32 {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .modem_count
    }

    fn register_listeners(self: &Arc<Self>) -> CarrierResult<()> {
        let executor = self.handler.clone();
        for slot in 0..self.modem_count() {
            let weak = Arc::downgrade(self);
            let callback = native_framework::create_carrier_callback(move |event| {
                if let CarrierEventView::Privileges(_, _) = event {
                    if let Some(owner) = weak.upgrade() {
                        owner
                            .update_carrier_service_uids()
                            .map_err(carrier_failure)?;
                    }
                }
                Ok(())
            });
            match PlatformTelephonyManager::from_sdk(&self.telephony).register_carrier_privileges_callback(
                slot,
                executor.clone(),
                &callback,
            ).map_err(native_context_sdk::Error::Framework) {
                Ok(()) => self
                    .state
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .listeners
                    .push(callback),
                Err(error) if error.exception_code() == Some(binder::ExceptionCode::ILLEGAL_ARGUMENT) => {
                    native_log_output::error(native_log_output::SYSTEM, TAG,
                        &format!("Encountered exception registering carrier privileges listeners: {error}"));
                    break;
                }
                Err(error) => return Err(Box::new(error)),
            }
        }
        Ok(())
    }

    fn unregister_listeners(&self) -> CarrierResult<()> {
        // Original removal iterates the same list before clearing it. A failure leaves the
        // remaining registrations and list visible, rather than pretending they were removed.
        let callbacks = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .listeners
            .clone();
        for callback in &callbacks {
            PlatformTelephonyManager::from_sdk(&self.telephony)
                .unregister_carrier_privileges_callback(callback)
                .map_err(native_context_sdk::Error::Framework)?;
        }
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .listeners
            .clear();
        Ok(())
    }

    fn update_carrier_service_uids(&self) -> CarrierResult<()> {
        let _monitor = self.monitor.enter();
        let count = self.modem_count();
        if count < 0 {
            return Err(Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "negative active modem count",
            )));
        }
        // Java assigns a new zeroed array before slot queries. A later failure leaves the
        // partially written array; do not compute a temporary complete replacement.
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .carrier_service_uids = vec![0; count as usize];
        for slot in 0..count {
            let package = self
                .telephony
                .carrier_service_package_for_logical_slot(slot)?;
            let uid = if let Some(package) = package {
                // getUidForPackage fetches the same Context's PackageManager at each slot,
                // after the Telephony query; it is not a constructor-time PM lookup.
                match self.context.package_manager()? {
                    Some(manager) => match manager.application_package_name_and_uid(&package, 0)? {
                        Some((_, uid)) => uid,
                        None => {
                            native_log_output::info(
                                native_log_output::SYSTEM,
                                TAG,
                                &format!("Unable to find uid for package {package}"),
                            );
                            INVALID_UID
                        }
                    },
                    None => INVALID_UID,
                }
            } else {
                INVALID_UID
            };
            self.state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .carrier_service_uids[slot as usize] = uid;
        }
        Ok(())
    }

    fn multi_sim_changed(self: &Arc<Self>) -> CarrierResult<()> {
        self.unregister_listeners()?;
        let count = self
            .telephony
            .active_modem_count()
            .map_err(telephony_query_error)?;
        {
            let _monitor = self.monitor.enter();
            self.state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .modem_count = count;
        }
        self.register_listeners()?;
        self.update_carrier_service_uids()
    }
}

// Context.registerReceiver(this, ...) retains the authenticator even when a later constructor
// step fails. A weak receiver would silently discard a still-registered original callback.
struct MultiSimReceiver(Arc<Inner>);
impl NativeBroadcastReceiver for MultiSimReceiver {
    fn on_receive(
        &self,
        _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() == Some(MULTI_SIM_CHANGED) {
            self.0
                .multi_sim_changed()
                .map_err(|error| {
                    ReceiverCallbackError::Original(carrier_failure(error))
                })?;
        } else {
            native_log_output::debug(
                native_log_output::SYSTEM,
                TAG,
                &format!(
                    "Unknown intent received with action: {:?}",
                    delivery.intent.action
                ),
            );
        }
        Ok(())
    }
}

/// The one authenticator retained by ConnectivityService from its original constructor slot.
pub struct CarrierPrivilegeAuthenticator {
    _owner: Arc<Inner>,
}

impl CarrierPrivilegeAuthenticator {
    /// Starts the original separate HandlerThread, registers the SIM receiver and one callback
    /// per active modem, then fills the carrier-service UID array in that order.
    pub fn new(
        context: NativeApplicationContext,
        telephony: NativeContextTelephonyManager,
    ) -> CarrierResult<Self> {
        let thread = HandlerThread::construct(TAG, THREAD_PRIORITY_DEFAULT)
            .map_err(native_handler_runtime::callback_failure_from_io)?;
        thread.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
        let queue = thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref())?;
        let owner = Arc::new(Inner {
            context: context.clone(),
            telephony,
            _thread: Mutex::new(thread),
            handler,
            monitor: Monitor::new(),
            state: Mutex::new(State {
                modem_count: 0,
                carrier_service_uids: Vec::new(),
                listeners: Vec::new(),
            }),
        });
        let _monitor = owner.monitor.enter();
        let count = owner
            .telephony
            .active_modem_count()
            .map_err(telephony_query_error)?;
        owner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .modem_count = count;
        let mut filter = IntentFilter::default();
        filter.add_action(MULTI_SIM_CHANGED);
        let receiver_object =
            NativeBroadcastReceiverObject::new(
                "android.net.connectivity.com.android.server.connectivity.CarrierPrivilegeAuthenticator",
                Box::new(MultiSimReceiver(owner.clone())));
        let _receiver = context.register_receiver(&receiver_object, ReceiverRegistrationSpec {
            filter,
            required_permission: None,
            flags: 0,
        }, Some(&owner.handler))?;
        owner.register_listeners()?;
        owner.update_carrier_service_uids()?;
        Ok(Self { _owner: Arc::clone(&owner) })
    }
}
