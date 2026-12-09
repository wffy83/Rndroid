// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemUiProxy's Overview endpoints and original death/listener reconnect paths.
use super::SystemUiProxy;
use crate::util::looper_executor::Runnable;
use binder::{DeathRecipient, IBinder, SpIBinder};
use native_bundle_object_client::Bundle;
use native_handler_runtime::CallbackFailure;
use native_systemui_overview_wire::{SystemUiEvent, EXTRA_SYSTEM_UI_PROXY};
use std::sync::PoisonError;

// ShellSharedConstants.KEY_EXTRA_SHELL_RECENT_TASKS.
const EXTRA_RECENT_TASKS: &str = "extra_shell_recent_tasks";
const EXTRA_SHELL_TRANSITIONS: &str = "extra_shell_shell_transitions";
const EXTRA_SPLIT_SCREEN: &str = "extra_shell_split_screen";
const EXTRA_STARTING_WINDOW: &str = "extra_shell_starting_window";

impl SystemUiProxy {
    /// The ISystemUiProxy and IRecentTasks fields received from TISBinder.onInitialize.
    /// These are the original Bundle's nullable Binder handles.
    pub(in crate::quickstep) fn set_overview_proxies(&self, parameters: &Bundle)
        -> Result<(), CallbackFailure> {
        let system_ui = parameters.get_binder(Some(EXTRA_SYSTEM_UI_PROXY))?;
        let recent_tasks = parameters.get_binder(Some(EXTRA_RECENT_TASKS))?;
        let shell_transitions = parameters.get_binder(Some(EXTRA_SHELL_TRANSITIONS))?;
        let split_screen = parameters.get_binder(Some(EXTRA_SPLIT_SCREEN))?;
        let starting_window = parameters.get_binder(Some(EXTRA_STARTING_WINDOW))?;
        self.replace_overview_proxies(system_ui, recent_tasks, shell_transitions, split_screen, starting_window)
    }

    pub(in crate::quickstep) fn clear_overview_proxies(&self) -> Result<(), CallbackFailure> {
        self.replace_overview_proxies(None, None, None, None, None)
    }

    pub(in crate::quickstep) fn set_last_system_ui_state_flags(&self, flags: i32) {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).last_system_ui_flags = flags;
    }

    pub(super) fn send_system_ui(&self, event: SystemUiEvent) -> Result<(), CallbackFailure> {
        self.transact_system_ui(|binder| event.send(binder), || event.transaction().to_string())
    }

    pub(crate) fn on_status_bar_motion_event(&self, event: native_motion_event_client::BorrowedMotionEvent<'_>)
        -> Result<(), CallbackFailure> {
        self.transact_system_ui(|binder| SystemUiEvent::send_status_bar_motion(binder, event),
            || "onStatusBarMotionEvent".to_owned())
    }

    fn transact_system_ui(&self,
        transact: impl FnOnce(&binder::SpIBinder) -> Result<(), native_binder_failure_sdk::BinderTransactionFailure>,
        operation: impl FnOnce() -> String) -> Result<(), CallbackFailure> {
        let binder = self.fields.lock().unwrap_or_else(PoisonError::into_inner).system_ui.clone();
        let Some(binder) = binder else { return Ok(()); };
        match transact(&binder) {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => {
                native_log_output::warning(native_log_output::MAIN, "SystemUiProxy",
                    &format!("ISystemUiProxy transaction {} failed: {}", operation(), error.failure));
                Ok(())
            }
            Err(error) => Err(error.failure),
        }
    }

    fn replace_overview_proxies(&self, system_ui: Option<SpIBinder>, recent_tasks: Option<SpIBinder>,
        shell_transitions: Option<SpIBinder>, split_screen: Option<SpIBinder>, starting_window: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let executors = crate::image::class_fields()?.executors(&self.context)?;
        if !executors.main.handler().is_current_thread() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"This method must be called on the UI thread.".encode_utf16().collect::<Vec<_>>())));
        }
        let (old_ui, old_death) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.system_ui.clone(), fields.system_ui_death.take())
        };
        if let (Some(mut binder), Some(mut death)) = (old_ui, old_death) {
            let _ = binder.unlink_to_death(&mut death);
        }
        let (old_ui, old_recent, old_shell, old_split, old_starting, generation, listener, changed) = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.system_ui_generation = fields.system_ui_generation.wrapping_add(1);
            let old_ui = std::mem::replace(&mut fields.system_ui, system_ui.clone());
            let changed = match (&fields._recent_tasks, &recent_tasks) {
                (Some(old), Some(current)) => old.cmp(current) != std::cmp::Ordering::Equal,
                (None, None) => false,
                _ => true,
            };
            let old_recent = std::mem::replace(&mut fields._recent_tasks, recent_tasks);
            let old_shell = std::mem::replace(&mut fields.shell_transitions, shell_transitions);
            let old_split = std::mem::replace(&mut fields.split_screen, split_screen);
            let old_starting = std::mem::replace(&mut fields.starting_window, starting_window);
            (old_ui, old_recent, old_shell, old_split, old_starting, fields.system_ui_generation,
                fields.recent_tasks_listener.clone(), changed)
        };
        drop((old_ui, old_recent, old_shell, old_split, old_starting));
        if let Some(mut binder) = system_ui.filter(SpIBinder::is_remote) {
            let same = self.same.clone();
            let mut death = DeathRecipient::new(move || {
                let Some(proxy) = same.upgrade() else { return; };
                let same = same.clone();
                let posted = (|| {
                    let source = proxy.context.rooted()?;
                    let executors = crate::image::class_fields()?.executors(&proxy.context)?;
                    executors.main.execute(Runnable::new(move || {
                        if let Some(proxy) = same.upgrade() { proxy.clear_dead_overview(generation)?; }
                        Ok(())
                    }), &source.shared_application_reference())
                })();
                if let Err(failure) = posted {
                    native_log_output::warning(native_log_output::MAIN, "SystemUiProxy",
                        &format!("Failed to deliver SystemUI death: {failure}"));
                }
            });
            match binder.link_to_death(&mut death) {
                Ok(()) => self.fields.lock().unwrap_or_else(PoisonError::into_inner).system_ui_death = Some(death),
                Err(status) => {
                    native_log_output::warning(native_log_output::MAIN, "SystemUiProxy",
                        &format!("Failed to link SystemUI death: {status:?}"));
                }
            }
        }
        self.restore_split_screen_listener()?;
        self.restore_starting_window_listener()?;
        self.restore_shell_transitions()?;
        self.register_recent_tasks_listener(listener.as_ref())?;
        // Shell's first real connection may arrive after the Launcher has
        // already queried its early nullable Proxy. Retire that result and
        // snapshots from the previous Shell before serving another query.
        if changed {
            if let Some(listener) = listener.as_ref() {
                listener.on_recent_tasks_changed()?;
            }
        }
        Ok(())
    }

    fn clear_dead_overview(&self, generation: u64) -> Result<(), CallbackFailure> {
        let current = self.fields.lock().unwrap_or_else(PoisonError::into_inner).system_ui_generation;
        if current == generation {
            self.clear_overview_proxies()?;
        }
        Ok(())
    }
}
