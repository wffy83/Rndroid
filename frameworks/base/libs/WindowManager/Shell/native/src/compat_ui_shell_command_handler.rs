// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CompatUI command owner, registering with the same ShellCommandHandler.
use crate::{
    compat_ui_configuration::CompatUIConfiguration,
    shell_command_handler::{CommandAction, ShellCommandHandler},
};
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use std::sync::{Arc, Weak};
/// Same constructor inputs; inverse stored command edge is inward.
pub struct CompatUIShellCommandHandler {
    command: Weak<ShellCommandHandler>,
    configuration: Arc<CompatUIConfiguration>,
}
impl CompatUIShellCommandHandler {
    /// Original assignments only; registration occurs in actual CompatUIController.onInit.
    pub fn new(
        command: &Arc<ShellCommandHandler>,
        configuration: Arc<CompatUIConfiguration>,
    ) -> Arc<Self> {
        Arc::new(Self {
            command: Arc::downgrade(command),
            configuration,
        })
    }
    /// Original command put before registration log; failure does not roll back membership.
    pub fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.command
            .upgrade()
            .ok_or_else(retired)?
            .add_command_callback(
                "compatui".to_owned(),
                self.clone(),
                "CompatUIShellCommandHandler",
            )
    }
}
impl CommandAction for CompatUIShellCommandHandler {
    fn on_shell_command(
        &self,
        args: &[Vec<u16>],
        writer: &PrintWriter,
    ) -> Result<bool, CallbackFailure> {
        let first = args.first().ok_or_else(|| {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &"length=0; index=0".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        if args.len() != 2 {
            let mut text: Vec<_> = "Invalid command: ".encode_utf16().collect();
            text.extend(first);
            writer.println(Some(&text))?;
            return Ok(false);
        }
        let restart = first == &"restartDialogEnabled".encode_utf16().collect::<Vec<_>>();
        let reachability = first
            == &"reachabilityEducationEnabled"
                .encode_utf16()
                .collect::<Vec<_>>();
        if !restart && !reachability {
            let mut text: Vec<_> = "Invalid command: ".encode_utf16().collect();
            text.extend(first);
            writer.println(Some(&text))?;
            return Ok(false);
        }
        let value = &args[1];
        let value = if value == &"1".encode_utf16().collect::<Vec<_>>()
            || value == &"true".encode_utf16().collect::<Vec<_>>()
        {
            true
        } else if value == &"0".encode_utf16().collect::<Vec<_>>()
            || value == &"false".encode_utf16().collect::<Vec<_>>()
        {
            false
        } else {
            writer.println(Some(
                &"Error: expected true, 1, false, 0."
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))?;
            return Ok(false);
        };
        if restart {
            self.configuration
                .set_restart_dialog_override_enabled(value);
        } else {
            self.configuration
                .set_reachability_education_override_enabled(value);
        }
        Ok(true)
    }
    fn print_help(&self, writer: &PrintWriter, prefix: &str) -> Result<(), CallbackFailure> {
        for line in [
            "restartDialogEnabled [0|false|1|true]",
            "  Enable/Disable the restart education dialog for Size Compat Mode",
            "reachabilityEducationEnabled [0|false|1|true]",
            "  Enable/Disable the restart education dialog for letterbox reachability",
            "  Disable the restart education dialog for letterbox reachability",
        ] {
            writer.println(Some(
                &format!("{prefix}{line}").encode_utf16().collect::<Vec<_>>(),
            ))?;
        }
        Ok(())
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original CompatUI command/Application graph retired",
    ))
}
