// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Reached MediaMuteAwaitConnectionCli constructor. The original command
//! factory remains lazy; AudioManager/AudioDeviceAttributes are not queried.
use crate::command_registry::{CommandRegistry, MediaMuteAwaitCommand};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct MediaMuteAwaitConnectionCli { _context: InwardApplicationContext }
impl MediaMuteAwaitConnectionCli {
    pub fn new(registry: &CommandRegistry, context: InwardApplicationContext)
        -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new(Self { _context: context });
        let enclosing = value.clone();
        registry.register_command("media-mute-await",
            Arc::new(move || MediaMuteAwaitCommand::new(enclosing.clone())))?;
        Ok(value)
    }
}
