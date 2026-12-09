// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Resource-overlay management of the original FEATURE_HIDE_DISPLAY_CUTOUT display areas.

use crate::{
    display_controller::DisplayController,
    display_layout::context_resources,
    display_policy_resources::CONFIG_HIDEDISPLAYCUTOUTWITHDISPLAYAREA,
    handler_executor::{HandlerExecutor, Runnable},
    hide_display_cutout_organizer::HideDisplayCutoutOrganizer,
    shell_command_handler::ShellCommandHandler,
    shell_controller::{ConfigurationChangeListener, ShellController},
    shell_init::ShellInit,
};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use std::sync::{Arc, Weak, atomic::{AtomicBool, Ordering}};

const TAG: &str = "HideDisplayCutoutController";
const PROPERTY: &str = "ro.support_hide_display_cutout";

/// Optional controller resident in the same Shell component as its organizer.
pub struct HideDisplayCutoutController {
    context: InwardApplicationContext,
    commands: Weak<ShellCommandHandler>,
    shell: Weak<ShellController>,
    organizer: Arc<HideDisplayCutoutOrganizer>,
    enabled: AtomicBool,
}

impl HideDisplayCutoutController {
    /// Evaluates the platform feature property before constructing the organizer.
    pub fn create(
        context: InwardApplicationContext,
        init: &ShellInit,
        commands: &Arc<ShellCommandHandler>,
        shell: &Arc<ShellController>,
        displays: &Arc<DisplayController>,
        executor: Arc<HandlerExecutor>,
    ) -> Result<Option<Arc<Self>>, CallbackFailure> {
        if !native_system_properties_read_sdk::get_boolean(PROPERTY, false)? {
            return Ok(None);
        }
        let organizer = HideDisplayCutoutOrganizer::new(context.clone(), displays, executor)?;
        let controller = Arc::new(Self {
            context,
            commands: Arc::downgrade(commands),
            shell: Arc::downgrade(shell),
            organizer,
            enabled: AtomicBool::new(false),
        });
        let owner = controller.clone();
        init.add_init_callback(Runnable::new(move || owner.on_init()), TAG)?;
        Ok(Some(controller))
    }

    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let commands = self.commands.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = self.clone();
        commands.add_dump_callback(Arc::new(move |writer, _prefix| owner.dump(writer)), TAG)?;
        self.update_status()?;
        self.shell.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .add_configuration_change_listener(self.clone());
        Ok(())
    }

    fn update_status(&self) -> Result<(), CallbackFailure> {
        let root = self.context.rooted()?;
        let context = Context::from_borrowed(root.as_abi());
        let enabled = context_resources(&context)?.boolean(CONFIG_HIDEDISPLAYCUTOUTWITHDISPLAYAREA)
            .map_err(|error| error.into_callback_failure())?;
        if self.enabled.swap(enabled, Ordering::Relaxed) == enabled {
            return Ok(());
        }
        if enabled {
            self.organizer.enable()
        } else {
            self.organizer.disable()
        }
    }

    fn dump(&self, writer: &PrintWriter) -> Result<(), CallbackFailure> {
        let enabled = self.enabled.load(Ordering::Relaxed);
        writer.println(Some(&format!("{TAG} states: ").encode_utf16().collect::<Vec<_>>()))?;
        writer.println(Some(&format!("  mEnabled={enabled}").encode_utf16().collect::<Vec<_>>()))?;
        self.organizer.dump(writer)
    }
}

impl ConfigurationChangeListener for HideDisplayCutoutController {
    fn on_configuration_changed(&self, _configuration: &Configuration) -> Result<(), CallbackFailure> {
        self.update_status()
    }
}
