// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-reached KeepaliveTracker and TcpKeepaliveController state. The service retains
//! these objects; live KeepaliveInfo/NetworkAgentInfo producers are separate later edges.

use crate::keepalive_resources::{KeepaliveResourceConfiguration, KeepaliveResourceError};
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::Handler;
use std::collections::BTreeMap;
use std::os::fd::OwnedFd;
use std::sync::Mutex;

/// TcpKeepaliveController's original `mFdHandlerQueue` is the supplied CS Handler's queue.
/// The SparseArray remains empty at construction; a future socket-monitor producer must add
/// the actual FileDescriptor identities before consuming it.
pub struct TcpKeepaliveController {
    #[allow(dead_code)] // The later socket-monitor producer uses this same Handler/queue.
    handler: Handler,
    #[allow(dead_code)] // Original SparseArray order is ascending slot order.
    listeners: Mutex<BTreeMap<i32, OwnedFd>>,
}

impl TcpKeepaliveController {
    /// `new TcpKeepaliveController(handler)` has no Binder or socket side effect.
    pub fn new(handler: Handler) -> Self {
        Self {
            handler,
            listeners: Mutex::new(BTreeMap::new()),
        }
    }
}

/// The original KeepaliveTracker constructor's retained Context, TCP controller and selected
/// overlay values. No socket keepalive is synthesized by this initial state.
pub struct KeepaliveTracker {
    #[allow(dead_code)] // Same Context is used by later permission and BatteryStats consumers.
    context: NativeApplicationContext,
    #[allow(dead_code)] // Created first, before either ConnectivityResources read.
    tcp_controller: TcpKeepaliveController,
    resources: KeepaliveResourceConfiguration,
}

impl KeepaliveTracker {
    /// Original constructor order: TCP controller on the CS Handler, then
    /// KeepaliveResourceUtil's string-array read, followed by the two integer overlays.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
    ) -> Result<Self, KeepaliveResourceError> {
        let tcp_controller = TcpKeepaliveController::new(handler);
        let resources = KeepaliveResourceConfiguration::read(&context)?;
        Ok(Self {
            context,
            tcp_controller,
            resources,
        })
    }

    /// Original supported-keepalive array is retained by this same tracker instance.
    pub fn supported_keepalives(&self) -> &[i32; 10] {
        &self.resources.supported_keepalives
    }

    /// Original reserved privileged slot limit from the selected Connectivity resources.
    pub fn reserved_privileged_slots(&self) -> i32 {
        self.resources.reserved_privileged_slots
    }

    /// Original unprivileged per-UID slot limit from the selected Connectivity resources.
    pub fn allowed_unprivileged_slots_per_uid(&self) -> i32 {
        self.resources.allowed_unprivileged_slots_per_uid
    }
}
