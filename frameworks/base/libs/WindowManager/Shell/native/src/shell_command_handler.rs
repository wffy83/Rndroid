// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/sysui/ShellCommandHandler.java
// Copyright (C) 2019 The Android Open Source Project

//! Original ShellCommandHandler's class-keyed ordered callback registrations.
//! No command is started by construction/registration and no PrintWriter exists
//! until the actual caller supplies one. Command execution surfaces not reached
//! by the selected initializer are not replaced with successful empty handlers.
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard}};

/// Actual original dump method callback with the caller's supplied Writer.
pub type DumpCallback = dyn Fn(&PrintWriter, &str) -> Result<(), CallbackFailure> + Send + Sync;
/// Original Shell command virtuals; implementations must supply real bodies.
pub trait CommandAction: Send + Sync {
    /// Selected original command entry; return is the actual handler result.
    fn on_shell_command(&self, args: &[Vec<u16>], writer: &PrintWriter)
        -> Result<bool, CallbackFailure>;
    /// Original command-specific help on the supplied Writer.
    fn print_help(&self, writer: &PrintWriter, prefix: &str) -> Result<(), CallbackFailure>;
}
/// Original transformed WM_SHELL_INIT logging, supplied by ShellProtoLogImpl.
/// No optional/default/no-op logging implementation is supplied here.
pub trait RegistrationLogging: Send + Sync {
    /// Original post-put dump registration log.
    fn adding_dump(&self, actual_simple_name: &str) -> Result<(), CallbackFailure>;
    /// Original post-put command registration log.
    fn adding_command(&self, command: &str, actual_simple_name: &str) -> Result<(), CallbackFailure>;
}
struct Dumps {
    callbacks: BTreeMap<&'static str, Arc<DumpCallback>>,
    mod_count: u32,
}
/// Original class-keyed dump and command maps for this WM component.
pub struct ShellCommandHandler {
    dumps: Mutex<Dumps>,
    commands: Mutex<BTreeMap<String, Arc<dyn CommandAction>>>,
    logging: Arc<dyn RegistrationLogging>,
}
impl ShellCommandHandler {
    /// Constructs original empty maps without executing a command or opening output.
    pub fn new(logging: Arc<dyn RegistrationLogging>) -> Arc<Self> {
        Arc::new(Self { dumps: Mutex::new(Dumps { callbacks: BTreeMap::new(), mod_count: 0 }),
            commands: Mutex::new(BTreeMap::new()), logging })
    }
    /// Commit the actual same dump callback before its original log call.
    pub fn add_dump_callback(&self, callback: Arc<DumpCallback>, actual_simple_name: &'static str)
        -> Result<(), CallbackFailure> {
        // Original put precedes ProtoLog; the replaced object/code may be
        // retired outside the map borrow and a logging failure keeps this put.
        let retired = {
            let mut dumps = lock(&self.dumps);
            let retired = dumps.callbacks.insert(actual_simple_name, callback);
            if retired.is_none() { dumps.mod_count = dumps.mod_count.wrapping_add(1); }
            retired
        };
        drop(retired);
        self.logging.adding_dump(actual_simple_name)
    }
    /// Commit the actual command receiver before logging the registration.
    pub fn add_command_callback(&self, command: String, actions: Arc<dyn CommandAction>,
        actual_simple_name: &'static str) -> Result<(), CallbackFailure> {
        let retired = lock(&self.commands).insert(command.clone(), actions);
        drop(retired);
        self.logging.adding_command(&command, actual_simple_name)
    }
    /// Original TreeMap live-value dump traversal and fail-fast structural mutation.
    pub fn dump(&self, writer: &PrintWriter) -> Result<(), CallbackFailure> {
        // Original TreeMap key iterator captures modCount, not its values.
        // These registrations only put: replacement is nonstructural and a
        // later get sees the current callback; insertion fails at the next
        // nextEntry, but not after the already-terminal hasNext=false.
        let (keys, expected_mod_count): (Vec<_>, _) = {
            let dumps = lock(&self.dumps);
            (dumps.callbacks.keys().copied().collect(), dumps.mod_count)
        };
        for key in keys {
            let callback = {
                let dumps = lock(&self.dumps);
                if dumps.mod_count != expected_mod_count {
                    drop(dumps);
                    return Err(native_throwable_sdk::concurrent_modification_failure());
                }
                dumps.callbacks.get(key).cloned()
            }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            callback(writer, "")?;
            writer.println(Some(&[]))?;
        }
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
