// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's original mPolicyCallback and Handler event 51.
//! The manager owns the callback after registration; this service owns the same state until
//! process shutdown. A registered network agent must use the later real NAI callback path.

use crate::request_dispatch::LiveNetworkCollections;
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_network_policy_manager_client::NetworkPolicyCallback;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

const EVENT_UID_BLOCKED_REASON_CHANGED: i32 = 51;

#[derive(Clone, Copy)]
struct BlockedReasonChange {
    uid: i32,
    reasons: i32,
}

struct State {
    // Original mUidBlockedReasons; the first constructor value is empty, not a copied NPMS map.
    reasons: Mutex<BTreeMap<i32, i32>>,
    networks: Arc<LiveNetworkCollections>,
}

impl TypedEventDispatcher<BlockedReasonChange> for State {
    fn dispatch(&self, event: BlockedReasonChange) {
        self.try_dispatch(event)
            .expect("ConnectivityService policy Handler callback failed");
    }

    fn try_dispatch(&self, event: BlockedReasonChange) -> Result<(), CallbackFailure> {
        // maybeNotifyNetworkBlockedForNewState precedes setUidBlockedReasons. With no actual
        // NetworkAgentInfo the original ordered loop is empty; later agents must compute each
        // NAI's metered/VPN state and notify its matching NetworkRequestInfo before this write.
        if self.networks.has_agents() {
            return Err(CallbackFailure::new(io::Error::new(
                io::ErrorKind::Unsupported,
                "live NetworkAgent policy blocked-state notifications are unfinished",
            )));
        }
        let mut reasons = self
            .reasons
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if event.reasons == 0 {
            reasons.remove(&event.uid);
        } else {
            reasons.insert(event.uid, event.reasons);
        }
        Ok(())
    }
}

struct Callback {
    handler: TypedHandler<BlockedReasonChange>,
}

impl NetworkPolicyCallback for Callback {
    fn on_uid_blocked_reason_changed(&self, uid: i32, reasons: i32) -> Result<(), CallbackFailure> {
        match self.handler.send(
            BlockedReasonChange { uid, reasons },
            MessageOptions {
                what: EVENT_UID_BLOCKED_REASON_CHANGED,
                ..MessageOptions::default()
            },
        ) {
            // Handler.sendMessage returns false after quit; the original callback ignores it.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

/// The callback object passed once to Context-cached NetworkPolicyManager before disk load.
pub struct PolicyCallback {
    _state: Arc<State>,
    callback: Arc<dyn NetworkPolicyCallback>,
}

impl PolicyCallback {
    /// Uses the same CS Handler and actual initially empty NetworkAgentInfo collection.
    pub fn new(handler: &Handler, networks: Arc<LiveNetworkCollections>) -> Self {
        let state = Arc::new(State {
            reasons: Mutex::new(BTreeMap::new()),
            networks,
        });
        let callback = Arc::new(Callback {
            handler: handler.typed(state.clone()),
        });
        Self {
            _state: state,
            callback,
        }
    }

    /// Exactly the same callback reference is retained by the manager's callback map.
    pub fn callback(&self) -> Arc<dyn NetworkPolicyCallback> {
        self.callback.clone()
    }
}
