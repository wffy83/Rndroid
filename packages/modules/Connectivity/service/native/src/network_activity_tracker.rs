// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LegacyNetworkActivityTracker constructor state in ConnectivityService's original owner.

use binder::SpIBinder;
use native_binder_process::BinderCallingIdentity;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError};
use native_context_sdk::Intent;
use native_monitor_client::Monitor;
use native_context_sdk::{Error as SdkError, RemoteCallbackList};
use std::sync::{Arc, Mutex};
use std::{error::Error, fmt};

const EVENT_REPORT_NETWORK_ACTIVITY: i32 = 49;
const TYPE_NONE: i32 = -1;
const DATA_ACTIVITY_CHANGE: &str = "android.net.conn.DATA_ACTIVITY_CHANGE";
const RECEIVE_DATA_ACTIVITY_CHANGE: &str = "android.permission.RECEIVE_DATA_ACTIVITY_CHANGE";
/// Original Context.sendOrderedBroadcastAsUser producer, bound to the same CS Context.
pub type DataActivityBroadcast =
    dyn Fn(i32, bool, i64) -> Result<(), CallbackFailure> + Send + Sync;

/// Binds `sendDataActivityBroadcast` to the exact Context retained by the enclosing service.
/// The original clears Binder calling identity only around the ordered all-user send and
/// restores it on both success and failure; the shared Context/AMS path owns the broadcast.
pub fn data_activity_broadcast_for_context(
    context: NativeApplicationContext,
) -> Arc<DataActivityBroadcast> {
    Arc::new(move |device_type, active, timestamp_ns| {
        let mut intent = Intent { action: Some(DATA_ACTIVITY_CHANGE.to_owned()),
            ..Default::default() };
        intent.extra_device_type = Some(device_type);
        intent.extra_is_active = Some(active);
        intent.extra_realtime_ns = Some(timestamp_ns);
        let _identity = BinderCallingIdentity::clear();
        context.send_ordered_broadcast_as_user_no_result(
            &intent,
            -1, // UserHandle.ALL.
            Some(RECEIVE_DATA_ACTIVITY_CHANGE),
        ).map_err(SdkError::into_callback_failure)
    })
}

/// Original netd activity event errors stay at their broadcast, Handler or listener owner.
#[derive(Debug)]
pub enum NetworkActivityError {
    /// The ordered all-user broadcast failed before mNetworkActive is updated.
    Broadcast(CallbackFailure),
    /// Original CS Handler rejected an event for a reason other than post(false).
    Handler(HandlerError),
    /// RemoteCallbackList's begin/finish failed under the original active-idle-timer monitor.
    ListenerList(SdkError),
    /// Nonempty INetworkActivityListener dispatch is not yet paired with its Binder interface.
    ListenerDispatch,
}
impl fmt::Display for NetworkActivityError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Broadcast(error) => write!(out, "data-activity broadcast: {error}"),
            Self::Handler(error) => write!(out, "network-activity Handler: {error}"),
            Self::ListenerList(error) => write!(out, "network-activity listeners: {error}"),
            Self::ListenerDispatch => {
                out.write_str("INetworkActivityListener dispatch is unpaired")
            }
        }
    }
}
impl Error for NetworkActivityError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Broadcast(error) => Some(error),
            Self::Handler(error) => Some(error),
            Self::ListenerList(error) => Some(error),
            Self::ListenerDispatch => None,
        }
    }
}

impl NetworkActivityError {
    pub(crate) fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Broadcast(original)
            | Self::Handler(HandlerError::CallbackFailed(original)) => original,
            Self::ListenerList(original) => original.into_callback_failure(),
            other => CallbackFailure::new(other),
        }
    }
}

#[allow(dead_code)] // Populated by the later original netd idle-timer event producer.
struct IdleTimerParams {
    timeout: i32,
    transport_type: i32,
}

#[allow(dead_code)] // Updates occur on the same CS Handler and under the original monitor.
struct ActivityState {
    network_active: bool,
    active_idle_timers: Vec<(String, IdleTimerParams)>,
}

/// The same nullable netd Binder, Context and CS Handler as its enclosing ConnectivityService.
/// Listener registration/death is delegated to the existing RemoteCallbackList owner.
#[allow(dead_code)] // Listener/netd producers follow constructor and are not suppressed.
pub struct LegacyNetworkActivityTracker {
    context: NativeApplicationContext,
    netd: Option<SpIBinder>,
    handler: Handler,
    listeners: Arc<RemoteCallbackList>,
    monitor: Monitor,
    state: Mutex<ActivityState>,
    broadcast: Arc<DataActivityBroadcast>,
}

impl LegacyNetworkActivityTracker {
    /// Original constructor has no IPC; both initially empty collections remain live fields.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
        netd: Option<SpIBinder>,
        broadcast: Arc<DataActivityBroadcast>,
    ) -> Self {
        Self {
            context,
            netd,
            handler,
            listeners: RemoteCallbackList::new(),
            monitor: Monitor::new(),
            state: Mutex::new(ActivityState {
                network_active: false,
                active_idle_timers: Vec::new(),
            }),
            broadcast,
        }
    }

    /// Original NetdCallback call: send the ordered broadcast first, then update the same
    /// active-idle-timer monitor, then enqueue EVENT_REPORT_NETWORK_ACTIVITY while locked.
    /// The caller supplies the actual Context broadcast operation; no silent sender is used.
    pub fn set_and_report_network_active(
        self: &Arc<Self>,
        active: bool,
        transport: i32,
        timestamp_ns: i64,
    ) -> Result<(), NetworkActivityError> {
        let device_type = match transport {
            0 => 0, // TRANSPORT_CELLULAR -> TYPE_MOBILE.
            1 => 1, // TRANSPORT_WIFI -> TYPE_WIFI.
            2 => 7, // TRANSPORT_BLUETOOTH -> TYPE_BLUETOOTH.
            3 => 9, // TRANSPORT_ETHERNET -> TYPE_ETHERNET.
            other => {
                native_log_output::error(
                    native_log_output::MAIN,
                    "ConnectivityService",
                    &format!("Unexpected transport in transportTypeToLegacyType: {other}"),
                );
                TYPE_NONE
            }
        };
        (self.broadcast)(device_type, active, timestamp_ns)
            .map_err(NetworkActivityError::Broadcast)?;
        let _monitor = self.monitor.enter();
        let report = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.network_active = active;
            state.network_active || state.active_idle_timers.is_empty()
        };
        if report {
            let owner = self.clone();
            crate::handler_messages::send(
                &self.handler,
                EVENT_REPORT_NETWORK_ACTIVITY,
                move || owner.report_network_active().map_err(NetworkActivityError::into_callback_failure),
            )
            .map_err(NetworkActivityError::Handler)?;
        }
        Ok(())
    }

    fn report_network_active(&self) -> Result<(), NetworkActivityError> {
        let _monitor = self.monitor.enter();
        let snapshot = self
            .listeners
            .begin_broadcast()
            .map_err(NetworkActivityError::ListenerList)?;
        let result = if snapshot.is_empty() {
            Ok(())
        } else {
            Err(NetworkActivityError::ListenerDispatch)
        };
        snapshot
            .finish()
            .map_err(NetworkActivityError::ListenerList)?;
        result
    }
}
