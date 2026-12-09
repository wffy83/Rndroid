// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original CommandRegistry constructor and lazy registration state. Command
//! execution is not called by SysUI.init and is not made into a fake success.
use crate::media_mute_await_connection_cli::MediaMuteAwaitConnectionCli;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::Arc};

/// Original non-static command's enclosing CLI, constructed only by its lazy
/// factory when a real command dispatcher asks for it.
pub struct MediaMuteAwaitCommand { _owner: Arc<MediaMuteAwaitConnectionCli> }
impl MediaMuteAwaitCommand {
    pub(super) fn new(owner: Arc<MediaMuteAwaitConnectionCli>) -> Self { Self { _owner: owner } }
}
type CommandFactory = Arc<dyn Fn() -> MediaMuteAwaitCommand + Send + Sync>;
struct CommandWrapper { _factory: CommandFactory, _executor: Handler }
pub struct CommandRegistry {
    _context: InwardApplicationContext,
    main_executor: Handler,
    // Kotlin mutableMapOf preserves original first-insertion order.
    commands: ReentrantMutex<RefCell<Vec<(String, CommandWrapper)>>>,
    _initialized: bool,
}
impl CommandRegistry {
    pub fn new(context: InwardApplicationContext, main_executor: Handler) -> Arc<Self> {
        Arc::new(Self { _context: context, main_executor,
            commands: ReentrantMutex::new(RefCell::new(Vec::new())), _initialized: false })
    }
    pub(super) fn register_command(&self, name: &str, factory: CommandFactory)
        -> Result<(), CallbackFailure> {
        // Both original overloads use this SAME reentrant monitor. No field
        // borrow spans Throwable construction or retiring a captured object.
        let monitor = self.commands.lock();
        let exists = monitor.borrow().iter().any(|(registered, _)| registered == name);
        if exists {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("A command is already registered for ({name})")
                    .encode_utf16().collect::<Vec<_>>())));
        }
        monitor.borrow_mut().push((name.to_owned(), CommandWrapper {
            _factory: factory, _executor: self.main_executor.clone() }));
        Ok(())
    }
}
