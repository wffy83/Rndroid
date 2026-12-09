// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's QosCallbackTracker constructor state. Its callback registrations
//! share the ordinary per-UID request counter and the same CS Handler, not a private limit or
//! separate queue.

use crate::request_counter::RequestInfoPerUidCounter;
use native_handler_runtime::Handler;
use std::sync::{Arc, Mutex};

/// One original tracker, created after the keepalive tracker and before the LingerMonitor.
#[allow(dead_code)] // The later IQosCallback producer fills mConnections on the same Handler.
pub struct QosCallbackTracker {
    handler: Handler,
    counter: Arc<RequestInfoPerUidCounter>,
    previous_agent_callback_id: Mutex<i32>,
    connections: Mutex<Vec<QosCallbackAgentConnection>>,
}

#[allow(dead_code)] // Allocated only by the original registerCallback producer, not constructor.
struct QosCallbackAgentConnection {
    id: i32,
    uid: i32,
    binder: binder::SpIBinder,
}

impl QosCallbackTracker {
    /// The constructor performs no IPC or counter increment. Its first future ID is 1.
    pub fn new(handler: Handler, counter: Arc<RequestInfoPerUidCounter>) -> Self {
        Self {
            handler,
            counter,
            previous_agent_callback_id: Mutex::new(0),
            connections: Mutex::new(Vec::new()),
        }
    }
}
