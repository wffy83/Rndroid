// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkManagementService authority: constructor, netd listener, observers and
//! the same Binder/LocalService state. No service-side copy belongs in NPMS or Connectivity.
#![allow(missing_docs)]

mod binder_service;
mod netd_calls;
mod netd_listener;

use binder::{BinderFeatures, ExceptionCode, SpIBinder, Status};
use crate::native_battery_stats_device_idle::BatteryStatsServiceClient;
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_context_impl::NativeApplicationContext;
use crate::native_fg_thread::FgThread;
use native_framework::native_handler_runtime::{
    CallbackFailure, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_monitor_client::Monitor;
use native_framework::native_network_management_client::{
    notify_observer, publish_network_management_internal, NetworkManagementInternalTable,
    ObserverEvent,
};
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_framework::native_trace_client::{trace_begin, trace_end, TAG_NETWORK};
use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use netd_calls::Netd;
use netd_listener::{NetdEvent, NetdListener};

const NETWORK_STACK: &str = "android.permission.NETWORK_STACK";
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";
const NETWORK_SETTINGS: &str = "android.permission.NETWORK_SETTINGS";
const SYSTEM_UID: u32 = 1000;

fn lock<T>(field: &Mutex<T>) -> MutexGuard<'_, T> {
    field.lock().unwrap_or_else(|poison| poison.into_inner())
}
fn unfinished(edge: &str) -> Status {
    Status::new_exception_str(
        ExceptionCode::UNSUPPORTED_OPERATION,
        Some(format!("NetworkManagement {edge} is unfinished")),
    )
}
fn illegal_state(error: impl Error) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(error.to_string()))
}

#[derive(Default)]
struct State {
    quotas: BTreeMap<String, i64>,
    alerts: BTreeMap<String, i64>,
    deny_metered: BTreeMap<i32, bool>,
    allow_metered: BTreeMap<i32, bool>,
    cleartext: BTreeMap<i32, i32>,
    firewall_rules: BTreeMap<i32, BTreeMap<i32, i32>>,
    firewall_chains: BTreeMap<i32, bool>,
    data_saver: bool,
    firewall_enabled: bool,
    strict_enabled: bool,
}

struct Core {
    context: NativeApplicationContext,
    netd: Mutex<Option<Netd>>,
    observers: Arc<RemoteCallbackList>,
    // mQuotaLock always precedes mRulesLock, including recursive prepareNativeDaemon calls.
    quota_monitor: Monitor,
    rules_monitor: Monitor,
    state: Mutex<State>,
    daemon_handler: TypedHandler<NetdEvent>,
    // NetworkManagementService.getBatteryStats synchronizes on this, separately from both
    // mQuotaLock and mRulesLock, and assigns the same selected IBatteryStats reference once.
    battery_monitor: Monitor,
    battery_stats: Mutex<Option<Arc<BatteryStatsServiceClient>>>,
}
struct DaemonDispatcher(Weak<Core>);
impl TypedEventDispatcher<NetdEvent> for DaemonDispatcher {
    fn dispatch(&self, event: NetdEvent) {
        if let Err(error) = self.try_dispatch(event) {
            panic!("NetworkManagement daemon Handler callback failed: {error}");
        }
    }
    fn try_dispatch(&self, event: NetdEvent) -> Result<(), CallbackFailure> {
        let Some(core) = self.0.upgrade() else {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::BrokenPipe,
                "NetworkManagement owner released before daemon Handler dispatch")));
        };
        core.notify_event(&event)
    }
}

impl Core {
    fn new(context: NativeApplicationContext) -> Result<Arc<Self>, io::Error> {
        let foreground = FgThread::process_shared()?;
        // Java `new Handler(FgThread.get().getLooper())` is a distinct Handler identity.
        let handler = foreground.handler().create_handler(false, false);
        Ok(Arc::new_cyclic(|owner| Self {
            context,
            netd: Mutex::new(None),
            observers: RemoteCallbackList::new(),
            quota_monitor: Monitor::new(),
            rules_monitor: Monitor::new(),
            state: Mutex::new(State::default()),
            daemon_handler: handler.typed(Arc::new(DaemonDispatcher(owner.clone()))),
            battery_monitor: Monitor::new(),
            battery_stats: Mutex::new(None),
        }))
    }

    fn netd(&self) -> binder::Result<Netd> {
        lock(&self.netd).clone().ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("NetworkManagementService mNetdService is null"),
            )
        })
    }
    fn check_network_stack(&self) -> binder::Result<()> {
        for permission in [NETWORK_STACK, MAINLINE_NETWORK_STACK] {
            if self.context.check_calling_or_self_permission(permission)? == 0 {
                return Ok(());
            }
        }
        Err(Status::new_exception_str(ExceptionCode::SECURITY,
            Some("Requires one of the following permissions: android.permission.NETWORK_STACK, android.permission.MAINLINE_NETWORK_STACK.")))
    }
    fn enforce_system_uid(&self) -> binder::Result<()> {
        let uid = BinderTransactionContext::capture().calling_uid();
        if uid == SYSTEM_UID {
            Ok(())
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some("Only available to AID_SYSTEM"),
            ))
        }
    }
    fn event_from_netd(&self, event: NetdEvent) -> Result<(), CallbackFailure> {
        let event = match event {
            NetdEvent::StrictCleartext { uid, hex } => {
                let first_packet = native_framework::native_hex_dump::hex_string_to_byte_array(
                    Some(&hex.encode_utf16().collect::<Vec<_>>()))?;
                native_framework::native_activity_manager_framework_client::notify_cleartext_network(
                    uid,
                    &first_packet,
                )
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                return Ok(());
            }
            other => other,
        };
        // The original ten mDaemonHandler.post boolean results are ignored. QueueClosed is
        // therefore not converted into an exception; an actual dispatch failure still escapes.
        match self.daemon_handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn notify_event(&self, event: &NetdEvent) -> Result<(), CallbackFailure> {
        if let NetdEvent::InterfaceRemoved(name) = event {
            // Original Handler callback clears active alert/quota validity before observers.
            let mut state = lock(&self.state);
            state.alerts.remove(name);
            state.quotas.remove(name);
        }
        let callback = match event {
            NetdEvent::Activity {
                active,
                label,
                timestamp_ns,
                uid,
            } => ObserverEvent::Activity(*label, *active, *timestamp_ns, *uid),
            NetdEvent::Limit { name, interface } => ObserverEvent::Limit(name, Some(interface)),
            NetdEvent::Dns {
                interface,
                lifetime,
                servers,
            } => ObserverEvent::Dns(interface, *lifetime, servers),
            NetdEvent::AddressUpdated { interface, address } => {
                ObserverEvent::AddressUpdated(interface, address)
            }
            NetdEvent::AddressRemoved { interface, address } => {
                ObserverEvent::AddressRemoved(interface, address)
            }
            NetdEvent::InterfaceAdded(name) => ObserverEvent::Added(name),
            NetdEvent::InterfaceRemoved(name) => ObserverEvent::Removed(name),
            NetdEvent::InterfaceChanged { interface, up } => ObserverEvent::Status(interface, *up),
            NetdEvent::LinkStateChanged { interface, up } => {
                ObserverEvent::LinkState(interface, *up)
            }
            NetdEvent::Route {
                updated: true,
                route,
            } => ObserverEvent::RouteUpdated(route),
            NetdEvent::Route {
                updated: false,
                route,
            } => ObserverEvent::RouteRemoved(route),
            NetdEvent::StrictCleartext { .. } => unreachable!("strict callback never posts"),
        };
        let snapshot = self
            .observers
            .begin_broadcast()
            .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
        for observer in snapshot.callbacks() {
            if let Err(error) = notify_observer(observer, &callback) {
                if observer_exception_is_caught(&error) {
                    continue;
                }
                // Original catches only RemoteException and RuntimeException. Preserve the
                // original Status/Throwable lease for an Error or unclassified failure.
                return Err(CallbackFailure::new(error));
            }
        }
        snapshot
            .finish()
            .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))
    }

    fn is_restricted(&self, uid: i32) -> bool {
        let _rules = self.rules_monitor.enter();
        let state = lock(&self.state);
        let rule = |chain: i32| {
            state
                .firewall_rules
                .get(&chain)
                .and_then(|rules| rules.get(&uid))
                .copied()
                .unwrap_or(0)
        };
        let active = |chain: i32| state.firewall_chains.get(&chain).copied().unwrap_or(false);
        (active(2) && rule(2) == 2)
            || ([1, 3, 4, 5]
                .iter()
                .any(|chain| active(*chain) && rule(*chain) != 1))
            || state.deny_metered.get(&uid).copied().unwrap_or(false)
            || (state.data_saver && !state.allow_metered.get(&uid).copied().unwrap_or(false))
    }

    fn battery_stats(
        &self,
    ) -> Result<Option<Arc<BatteryStatsServiceClient>>, Box<dyn Error + Send + Sync>> {
        let _this = self.battery_monitor.enter();
        if let Some(stats) = lock(&self.battery_stats).clone() {
            return Ok(Some(stats));
        }
        let selected = BatteryStatsServiceClient::get_service()?;
        if let Some(stats) = &selected {
            *lock(&self.battery_stats) = Some(stats.clone());
        }
        Ok(selected)
    }
}

fn observer_exception_is_caught(error: &Status) -> bool {
    if let Some(original) = error.local_exception() {
        if let Some(readout) = unsafe {
            original
                .readout()
                .cast::<native_throwable_print_abi::LocalExceptionReadout>()
                .as_ref()
        } {
            return readout.runtime_exception
                || native_framework::native_binder_death::is_remote_aidl_exception_status(error);
        }
    }
    native_framework::native_binder_death::is_remote_aidl_exception_status(error)
        || matches!(
            error.exception_code(),
            ExceptionCode::SECURITY
                | ExceptionCode::BAD_PARCELABLE
                | ExceptionCode::ILLEGAL_ARGUMENT
                | ExceptionCode::NULL_POINTER
                | ExceptionCode::ILLEGAL_STATE
                | ExceptionCode::NETWORK_MAIN_THREAD
                | ExceptionCode::UNSUPPORTED_OPERATION
                | ExceptionCode::PARCELABLE
                | ExceptionCode::SERVICE_SPECIFIC
        )
}

unsafe extern "C" fn local_is_restricted(context: *mut c_void, uid: i32) -> bool {
    (*context.cast::<Arc<Core>>()).is_restricted(uid)
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Core>>()));
}
static INTERNAL: NetworkManagementInternalTable = NetworkManagementInternalTable {
    is_network_restricted_for_uid: local_is_restricted,
};

/// Same constructed NMS object supplies the original ServiceManager Binder and LocalService.
pub struct NetworkManagementService {
    core: Arc<Core>,
    binder: SpIBinder,
    _netd_listener: Arc<NetdListener>,
}
impl NetworkManagementService {
    /// Original constructor publishes LocalService before NetdService.get/register and returns
    /// only after that registration attempt. Host publishes `network_management` afterwards.
    pub fn create(context: NativeApplicationContext) -> Result<Self, Box<dyn Error + Send + Sync>> {
        let core = Core::new(context)?;
        let binder = native_framework::native_network_management_client::BnNetworkManagementPolicy::new_binder(
            binder_service::NetworkManagementBinder(core.clone()),
            BinderFeatures::default(),
        )
        .as_binder();
        unsafe {
            publish_network_management_internal(
                Box::into_raw(Box::new(core.clone())).cast(),
                &INTERNAL,
                release_local,
            )?;
        }
        let callback_core = core.clone();
        let listener =
            NetdListener::new(Arc::new(move |event| callback_core.event_from_netd(event)));
        let netd_binder = crate::native_netd_service::get()?.ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("NetdService.get returned null"),
            )
        })?;
        *lock(&core.netd) = Some(Netd::new(netd_binder.clone()));
        if let Err(error) = listener.register(&netd_binder) {
            if error.is_constructor_caught() {
                native_framework::native_log_output::error(
                    native_framework::native_log_output::MAIN,
                    "NetworkManagement",
                    &format!("Failed to set Netd unsolicited event listener {error}"),
                );
            } else {
                return Err(Box::new(error));
            }
        }
        Ok(Self {
            core,
            binder,
            _netd_listener: listener,
        })
    }
    /// The original NMS Binder published as Context.NETWORKMANAGEMENT_SERVICE.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }

    /// Original phase-550 systemReady -> prepareNativeDaemon. Partial replays retain their
    /// original state advancement if an external call fails; BatteryStats follows outside
    /// mQuotaLock and must be paired before readiness is reported.
    pub fn system_ready(&self) -> Result<(), Box<dyn Error + Send + Sync>> {
        {
            let _quota = self.core.quota_monitor.enter();
            lock(&self.core.state).strict_enabled = true;
            let saver = lock(&self.core.state).data_saver;
            let _ = binder_service::set_data_saver(&self.core, saver)?;
            // Original HashMap quota/alert replay uses Java bucket iteration order and resets
            // each table before its first callback. Until that same order/state is paired,
            // nonempty data cannot be silently treated as an empty startup.
            if !lock(&self.core.state).quotas.is_empty() {
                return Err(Box::new(unfinished(
                    "nonempty interface-quota replay order",
                )));
            }
            if !lock(&self.core.state).alerts.is_empty() {
                return Err(Box::new(unfinished(
                    "nonempty interface-alert replay order",
                )));
            }
            for allowlist in [false, true] {
                let old = {
                    let _rules = self.core.rules_monitor.enter();
                    let mut state = lock(&self.core.state);
                    std::mem::take(if allowlist {
                        &mut state.allow_metered
                    } else {
                        &mut state.deny_metered
                    })
                };
                for (uid, enabled) in old {
                    binder_service::set_uid_metered(&self.core, uid, allowlist, enabled)?;
                }
            }
            let cleartext = std::mem::take(&mut lock(&self.core.state).cleartext);
            let service = binder_service::NetworkManagementBinder(self.core.clone());
            for (uid, policy) in cleartext {
                native_framework::native_network_management_client::NetworkManagementPolicy::set_uid_cleartext_network_policy(
                    &service, uid, policy)?;
            }
            let firewall = lock(&self.core.state).firewall_enabled;
            binder_service::set_firewall_enabled(&self.core, firewall)?;
            // Each SparseIntArray clone is detached and cleared before its replay, in Java's
            // ascending-key order. A failure leaves only the already-reapplied prefix live.
            for chain in [0, 2, 1, 3, 4, 5] {
                let old = {
                    let _rules = self.core.rules_monitor.enter();
                    let mut state = lock(&self.core.state);
                    std::mem::take(state.firewall_rules.entry(chain).or_default())
                };
                for (uid, rule) in old {
                    native_framework::native_network_management_client::NetworkManagementPolicy::set_firewall_uid_rule(
                        &service, chain, uid, rule)?;
                }
            }
            for chain in [2, 1, 3, 4, 5] {
                if lock(&self.core.state)
                    .firewall_chains
                    .get(&chain)
                    .copied()
                    .unwrap_or(false)
                {
                    native_framework::native_network_management_client::NetworkManagementPolicy::set_firewall_chain_enabled(
                        &service, chain, true)?;
                }
            }
        }
        let stats = self.core.battery_stats()?.ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER,
                Some("NetworkManagementService.getBatteryStats returned null"),
            )
        })?;
        if let Err(error) = stats.note_network_stats_enabled() {
            // Original catches only RemoteException from the call, after leaving mQuotaLock.
            // A service-side RuntimeException or an opaque failure is not a successful note.
            let remote = error
                .downcast_ref::<Status>()
                .map_or(false, native_framework::native_binder_death::is_remote_aidl_exception_status);
            if !remote {
                return Err(error);
            }
        }
        Ok(())
    }
}

struct TraceGuard;
impl TraceGuard {
    fn begin(name: &str) -> Self {
        trace_begin(TAG_NETWORK, Some(name));
        Self
    }
}
impl Drop for TraceGuard {
    fn drop(&mut self) {
        trace_end(TAG_NETWORK);
    }
}
