// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KeepaliveStatsTracker's constructor-time subscription caches and their original callbacks.
//! The active-list query runs directly on the Registry callback thread; only its cache write is
//! posted to ConnectivityService's Handler. An unknown (null) list does not clear known entries.

use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Error as ContextReceiverError, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_framework::ConnectivityBackgroundThread as BackgroundThread;
use native_context_sdk::{Context as NativeApplicationContext, SubscriptionManager as NativeContextSubscriptionManager};
use native_handler_runtime::{elapsed_realtime_millis, CallbackFailure, Handler, HandlerError};
use native_context_sdk::IntentFilter;
use native_subscription_listener_sdk::OnSubscriptionsChangedListener;
use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

const ACTION_DEFAULT_SUBSCRIPTION_CHANGED: &str =
    "android.telephony.action.DEFAULT_SUBSCRIPTION_CHANGED";
const INVALID_SUBSCRIPTION_ID: i32 = -1;

/// Original constructor's synchronous failures; the ignored BackgroundThread post result and
/// later callback failures remain on their respective Handler/Registry threads.
#[derive(Debug)]
pub enum KeepaliveStatsError {
    /// The selected Context could not provide its SubscriptionManager.
    Subscription(native_context_sdk::Error),
    /// Context/LoadedApk receiver registration failed, retaining any prior side effects.
    Receiver(ContextReceiverError),
    /// The original modules-utils BackgroundThread initialization failed.
    BackgroundThread(CallbackFailure),
    /// Original Handler.post threw rather than returning false during constructor registration.
    Post(HandlerError),
}
impl fmt::Display for KeepaliveStatsError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Subscription(error) => write!(output, "Keepalive SubscriptionManager: {error}"),
            Self::Receiver(error) => write!(output, "Keepalive receiver: {error}"),
            Self::BackgroundThread(error) => write!(output, "Keepalive BackgroundThread: {error}"),
            Self::Post(error) => write!(output, "Keepalive BackgroundThread.post: {error}"),
        }
    }
}
impl std::error::Error for KeepaliveStatsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Subscription(error) => Some(error),
            Self::Receiver(error) => Some(error),
            Self::BackgroundThread(error) => Some(error),
            Self::Post(error) => Some(error),
        }
    }
}

struct State {
    handler: Handler,
    // SparseIntArray's ordered integer keys are preserved; this is touched only by the CS
    // Handler, but the Rust lock lets the independently registered callbacks retain one state.
    carrier_ids: Mutex<BTreeMap<i32, i32>>,
    default_subscription_id: AtomicI32,
    metrics: Mutex<MetricsState>,
}

// These values start at zero in the original constructor. The live-keepalive producer is not
// part of this Job LISTEN path; it must update this very state before a nonempty metric can be
// emitted. The daily alarm still reports the real zero-keepalive elapsed duration.
struct MetricsState {
    last_update_durations_timestamp: i64,
    registered_duration_zero: i32,
    active_duration_zero: i32,
    registered_count: i32,
    active_count: i32,
}

extern "C" {
    fn native_connectivity_daily_keepalive_stats_write(
        durations: *const u8,
        durations_len: usize,
        lifetimes: *const u8,
        lifetimes_len: usize,
        requests: i32,
        automatic_requests: i32,
        distinct_uids: i32,
        uids: *const i32,
        uid_count: usize,
    );
}

struct DefaultSubscriptionReceiver(Arc<State>);
impl NativeBroadcastReceiver for DefaultSubscriptionReceiver {
    fn on_receive(
        &self,
        _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference,
    ) -> Result<(), ReceiverCallbackError> {
        // Intent.getIntExtra(EXTRA_SUBSCRIPTION_INDEX, INVALID_SUBSCRIPTION_ID).
        self.0.default_subscription_id.store(
            delivery
                .intent
                .extra_subscription_index
                .unwrap_or(INVALID_SUBSCRIPTION_ID),
            Ordering::Relaxed,
        );
        Ok(())
    }
}

/// The original receiver is retained by Context/LoadedApk, while RegistryManager retains the
/// anonymous subscription listener independently. Neither is unregistered by this Java owner.
pub struct KeepaliveStatsTracker {
    state: Arc<State>,
    _receiver: NativeBroadcastReceiverObject,
}

impl KeepaliveStatsTracker {
    /// Runs the original constructor through receiver registration, then posts listener
    /// construction/registration to the one process-shared BackgroundThread Looper.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
    ) -> Result<Self, KeepaliveStatsError> {
        let subscription_manager = context
            .subscription_manager()
            .map_err(KeepaliveStatsError::Subscription)?;
        let state = Arc::new(State {
            handler,
            carrier_ids: Mutex::new(BTreeMap::new()),
            default_subscription_id: AtomicI32::new(INVALID_SUBSCRIPTION_ID),
            metrics: Mutex::new(MetricsState {
                last_update_durations_timestamp: elapsed_realtime_millis() as i64,
                registered_duration_zero: 0,
                active_duration_zero: 0,
                registered_count: 0,
                active_count: 0,
            }),
        });
        let receiver_object = NativeBroadcastReceiverObject::new(
            "android.net.connectivity.com.android.server.connectivity.KeepaliveStatsTracker$1", Box::new(
            DefaultSubscriptionReceiver(state.clone()),
        ));
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_DEFAULT_SUBSCRIPTION_CHANGED);
        let _sticky = context
            .register_receiver(&receiver_object, ReceiverRegistrationSpec {
                filter,
                required_permission: None,
                flags: 0,
            }, Some(&state.handler))
            .map_err(KeepaliveStatsError::Receiver)?;

        let background_handler = BackgroundThread::handler()
            .map_err(KeepaliveStatsError::BackgroundThread)?
            .ok_or_else(|| KeepaliveStatsError::BackgroundThread(native_context_sdk::null_pointer_failure()))?;
        let registration_state = state.clone();
        // Handler.post(false) is ignored in the source; it does not turn the constructor into
        // success with a newly registered listener, nor into a synchronous exception.
        crate::handler_messages::post(&background_handler, move || {
            register_subscription_listener(subscription_manager, registration_state)
        })
        .map_err(KeepaliveStatsError::Post)?;
        Ok(Self {
            state,
            _receiver: receiver_object,
        })
    }

    /// The original default-subscription cache, read only on the CS Handler by later metrics.
    pub fn cached_default_subscription_id(&self) -> i32 {
        self.state.default_subscription_id.load(Ordering::Relaxed)
    }

    /// The original carrier-ID cache lookup, with UNKNOWN_CARRIER_ID (-1) for a missing subId.
    pub fn cached_carrier_id(&self, subscription_id: i32) -> i32 {
        self.state
            .carrier_ids
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&subscription_id)
            .copied()
            .unwrap_or(-1)
    }

    /// Original elapsedRealtime snapshot taken between manager fetch and receiver registration.
    pub fn last_update_durations_timestamp(&self) -> i64 {
        self.state
            .metrics
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last_update_durations_timestamp
    }

    /// The original daily alarm runs on the supplied CS Handler. With no KeepaliveInfo
    /// producer yet, count zero is the *actual* live count, not a substitute network query.
    /// The protocol-buffer bytes retain the zero-count row's optional field presence.
    pub fn write_and_reset_metrics(&self) -> Result<(), CallbackFailure> {
        if !self.state.handler.is_current_thread() {
            return Err(CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "KeepaliveStatsTracker is not running on its handler thread",
            )));
        }
        let mut metrics = self.state.metrics.lock().unwrap_or_else(|e| e.into_inner());
        if metrics.registered_count != 0 || metrics.active_count != 0 {
            return Err(CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                "nonempty KeepaliveStatsTracker producer is unfinished",
            )));
        }
        let now = elapsed_realtime_millis() as i64;
        let increase = now.wrapping_sub(metrics.last_update_durations_timestamp) as i32;
        metrics.registered_duration_zero = metrics.registered_duration_zero.wrapping_add(increase);
        metrics.active_duration_zero = metrics.active_duration_zero.wrapping_add(increase);
        metrics.last_update_durations_timestamp = now;

        let mut entry = Vec::new();
        write_varint_field(&mut entry, 1, 0);
        write_varint_field(&mut entry, 2, metrics.registered_duration_zero);
        write_varint_field(&mut entry, 3, metrics.active_duration_zero);
        let mut durations = vec![10]; // DurationPerNumOfKeepalive field 1, length-delimited.
        write_varint(&mut durations, entry.len() as u64);
        durations.extend_from_slice(&entry);

        // Original buildAndResetMetrics clears the buckets, then immediately recreates the
        // zero-count row. It does not reset the elapsedRealtime reference.
        metrics.registered_duration_zero = 0;
        metrics.active_duration_zero = 0;
        drop(metrics);
        unsafe {
            native_connectivity_daily_keepalive_stats_write(
                durations.as_ptr(),
                durations.len(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                std::ptr::null(),
                0,
            );
        }
        Ok(())
    }
}

fn write_varint_field(output: &mut Vec<u8>, field: u8, value: i32) {
    output.push(field << 3);
    write_varint(output, value as i64 as u64);
}

fn write_varint(output: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        output.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn register_subscription_listener(
    manager: NativeContextSubscriptionManager,
    state: Arc<State>,
) -> Result<(), CallbackFailure> {
    let callback_manager = manager.clone();
    let listener = OnSubscriptionsChangedListener::new(move || {
        // The explicit direct executor runs this query on the incoming Registry thread, not on
        // the BackgroundThread that created the listener. Null means unknown, not empty.
        let Some(subscriptions) = callback_manager
            .active_subscription_info_list()
            .map_err(native_context_sdk::Error::into_callback_failure)?
        else {
            return Ok(());
        };
        let update_state = state.clone();
        let update_handler = update_state.handler.clone();
        crate::handler_messages::post(&update_handler, move || {
            let mut carrier_ids = update_state
                .carrier_ids
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            carrier_ids.clear();
            for subscription in subscriptions {
                carrier_ids.insert(subscription.subscription_id, subscription.carrier_id);
            }
            Ok(())
        })
        .map_err(CallbackFailure::new)?;
        Ok(())
    })?;
    manager
        .add_on_subscriptions_changed_listener_direct(&listener)
        .map_err(native_context_sdk::Error::into_callback_failure)
}
