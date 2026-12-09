// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! VirtualDisplayAdapter construction and its inherited DisplayAdapter registration.
//! No virtual-display allocation API is exposed here yet. The original default factory is
//! stateless and has no constructor side effects; it must use DisplayControl when creation
//! is connected, never physical-display enumeration or a synthetic default display.
use crate::display_service::{SyncRoot, display_adapter::{DisplayAdapter, Listener, RegisteredAdapter},
    display_device::DisplayDevice};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::Handler;
use std::sync::{Arc, Mutex};

/// The actual adapter retained both by the DMS adapter list and mVirtualDisplayAdapter.
/// Its base retains the same Context, root, listener and Handler identity as LocalDisplayAdapter.
pub struct VirtualDisplayAdapter {
    _base: DisplayAdapter,
    // Original initially empty Binder-token -> device map. No fabricated display is inserted
    // to satisfy phase 100; future creation/removal must mutate this adapter's own map.
    _devices: Mutex<Vec<(binder::SpIBinder, Arc<dyn DisplayDevice>)>>,
}
impl VirtualDisplayAdapter {
    /// Original constructor, called under the DMS SyncRoot after local registration.
    pub fn new(root: Arc<SyncRoot>, context: NativeApplicationContext, handler: &Handler,
        listener: Arc<dyn Listener>) -> Arc<Self> {
        Arc::new(Self { _base: DisplayAdapter::new(root, context, handler, listener),
            _devices: Mutex::new(Vec::new()) })
    }
}
impl RegisteredAdapter for VirtualDisplayAdapter {}
