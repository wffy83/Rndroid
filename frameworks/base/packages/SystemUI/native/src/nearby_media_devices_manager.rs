// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! NearbyMediaDevicesManager's actual constructor/CommandQueue registration.
//! The later provider/update Binder APIs are not advertised by this prefix.
use crate::{command_queue::{CommandCallback, CommandQueue},
    media_nearby_devices_logger::NearbyMediaDevicesLogger};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

// The original anonymous callback inherits disable/onDisplayRemoved defaults.
// Its actual provider-registration overrides are not selected by this constructor
// or published as a successful unimplemented IStatusBar command.
struct QueueCallbacks { _manager: Weak<NearbyMediaDevicesManager> }
impl CommandCallback for QueueCallbacks {}
struct DeathRecipient { _manager: Weak<NearbyMediaDevicesManager> }
#[allow(dead_code)] // Original constructor fields; no provider has registered yet.
pub struct NearbyMediaDevicesManager {
    logger: Arc<NearbyMediaDevicesLogger>,
    providers: Mutex<Vec<binder::SpIBinder>>,
    active_callbacks: Mutex<Vec<binder::SpIBinder>>,
    command_callbacks: Arc<QueueCallbacks>,
    death_recipient: Arc<DeathRecipient>,
}
impl NearbyMediaDevicesManager {
    pub fn new(queue: Arc<CommandQueue>, logger: Arc<NearbyMediaDevicesLogger>)
        -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new_cyclic(|weak| Self { logger,
            providers: Mutex::new(Vec::new()), active_callbacks: Mutex::new(Vec::new()),
            command_callbacks: Arc::new(QueueCallbacks { _manager: weak.clone() }),
            death_recipient: Arc::new(DeathRecipient { _manager: weak.clone() }) });
        // Original init calls addCallback: append precedes the existing default
        // display disable notification. A notification failure does not undo it.
        let callback: Arc<dyn CommandCallback> = value.command_callbacks.clone();
        queue.add_callback(callback)?;
        Ok(value)
    }
}
