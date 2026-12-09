// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemUiProxy queries and one-way listener calls.
use super::SystemUiProxy;
use crate::quickstep::recent_tasks_list::RecentListener;
use native_handler_runtime::CallbackFailure;
use native_shell_recent_tasks_wire::{self as wire, GroupedRecentTaskInfo};
use native_task_organizer_sdk::TaskInfo;
use std::sync::Arc;
impl SystemUiProxy{
    pub(in crate::quickstep) fn recents_animation_remote(&self) -> Option<binder::SpIBinder> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._recent_tasks.clone()
    }

    pub(in crate::quickstep) fn start_recents_activity(&self, remote: &binder::SpIBinder,
        intent: &native_intent_sdk::Intent, options: &native_bundle_object_client::Bundle, runner: &binder::SpIBinder)
        -> Result<bool, CallbackFailure> {
        let pending = self.recents_pending_intent.get()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = self.context.rooted()?;
        let thread = native_context_sdk::Context::from(&application)
            .i_application_thread()?;
        match wire::start_recents_transition(remote, pending.as_ref(), Some(intent), options, &thread, runner) {
            Ok(()) => Ok(true),
            Err(error) if error.remote_exception => {
                warn_remote("Error starting recents via Shell", error.failure)?;
                Ok(false)
            }
            Err(error) => Err(error.failure),
        }
    }

    /// Original SystemUiProxy.getRecentTasks, using the same Shell Binder from setProxy.
    pub fn get_recent_tasks(&self, maximum: i32, user: i32)
        -> Result<Vec<Option<GroupedRecentTaskInfo>>, CallbackFailure> {
        const RECENT_IGNORE_UNAVAILABLE: i32 = 2;
        let remote = self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)._recent_tasks.clone();
        let Some(remote) = remote else {
            return Ok(Vec::new());
        };
        match wire::get_recent_tasks(&remote, maximum, RECENT_IGNORE_UNAVAILABLE, user) {
            Ok(tasks) => Ok(tasks.unwrap_or_default()),
            Err(error) if error.remote_exception => {
                warn_remote("Failed call getRecentTasks", error.failure)?;
                Ok(Vec::new())
            }
            Err(error) => Err(error.failure),
        }
    }

    pub(in crate::quickstep) fn register_recent_tasks_listener(&self, listener: Option<&Arc<RecentListener>>)
        -> Result<(), CallbackFailure> {
        let remote = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._recent_tasks.clone();
        if let Some(remote) = remote {
            let peer = listener.map(RecentListener::as_binder).transpose()?;
            if let Err(error) = wire::update_listener(&remote, peer.as_ref(), true) {
                if !error.remote_exception { return Err(error.failure); }
                warn_remote("Failed call registerRecentTasksListener", error.failure)?;
            }
        }
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).recent_tasks_listener, listener.cloned());
        drop(old);
        Ok(())
    }

    pub(in crate::quickstep) fn unregister_recent_tasks_listener(&self, listener: Option<&Arc<RecentListener>>)
        -> Result<(), CallbackFailure> {
        let remote = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._recent_tasks.clone();
        if let Some(remote) = remote {
            let peer = listener.map(RecentListener::as_binder).transpose()?;
            if let Err(error) = wire::update_listener(&remote, peer.as_ref(), false) {
                if !error.remote_exception { return Err(error.failure); }
                native_log_output::warning_nullable(native_log_output::MAIN,
                    Some(&"SystemUiProxy".encode_utf16().collect::<Vec<_>>()),
                    Some(&"Failed call unregisterRecentTasksListener".encode_utf16().collect::<Vec<_>>()))?;
            }
        }
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .recent_tasks_listener.take();
        drop(old);
        Ok(())
    }

    pub fn running_tasks(&self, maximum: i32) -> Result<Vec<Option<TaskInfo>>, CallbackFailure> {
        let remote = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._recent_tasks.clone();
        let Some(remote) = remote else { return Ok(Vec::new()); };
        let application = self.context.rooted()?;
        let manager = native_context_sdk::Context::from(&application).package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !manager.has_system_feature(Some("android.hardware.type.pc"), 0)
            .map_err(native_context_sdk::Error::into_callback_failure)? {
            return Ok(Vec::new());
        }
        match wire::get_running_tasks(&remote, maximum) {
            Ok(tasks) => tasks.ok_or_else(native_throwable_sdk::null_pointer_failure),
            Err(error) if error.remote_exception => {
                warn_remote("Failed call getRunningTasks", error.failure)?;
                Ok(Vec::new())
            }
            Err(error) => Err(error.failure),
        }
    }
}

fn warn_remote(message: &str, error: CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::failure_throwable(&error).ok_or_else(|| error.clone())?;
    native_log_output::write_failure_throwable(native_log_output::MAIN, 5,
        &"SystemUiProxy".encode_utf16().collect::<Vec<_>>(),
        &message.encode_utf16().collect::<Vec<_>>(), &readout).map(|_| ())
}
