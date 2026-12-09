// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TransitionController's Shell player and remote animation process accounting.
use super::ActivityTaskTransitionController;
use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskWindowProcessController};
use binder::SpIBinder;
use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, HandlerError, MessageOptions, TypedEventDispatcher,
};
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const REPORT_RUNNING_GRACE_PERIOD_MS: u64 = 100;

struct DelegateProcess {
    process: Arc<ActivityTaskWindowProcessController>,
    report_deadline: Option<CallbackToken>,
}

#[derive(Default)]
pub(super) struct TransitionRemotePlayer {
    delegates: Mutex<BTreeMap<SpIBinder, DelegateProcess>>,
}

impl TransitionRemotePlayer {
    fn delegates(&self) -> MutexGuard<'_, BTreeMap<SpIBinder, DelegateProcess>> {
        self.delegates.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

struct AwaitRemoteReport {
    service: Weak<ActivityTaskManagerAuthority>,
    thread: SpIBinder,
    deadline: CallbackToken,
}

struct AwaitRemoteReportDispatcher;
impl TypedEventDispatcher<AwaitRemoteReport> for AwaitRemoteReportDispatcher {
    fn dispatch(&self, event: AwaitRemoteReport) {
        self.try_dispatch(event).expect("TransitionController delegate report deadline");
    }

    fn try_dispatch(&self, event: AwaitRemoteReport) -> Result {
        let Some(service) = event.service.upgrade() else { return Ok(()); };
        let _global = service.global_lock.enter_monitor();
        let controller = service.get_transition_controller();
        let retired = {
            let mut delegates = controller.remote_player.delegates();
            if delegates.get(&event.thread).is_some_and(|entry| entry.report_deadline == Some(event.deadline)) {
                delegates.remove(&event.thread)
            } else {
                None
            }
        };
        retired.map_or(Ok(()), |entry| entry.process.set_running_remote_animation(false))
    }
}

impl ActivityTaskTransitionController {
    fn report_remote_transition(&self, thread: &SpIBinder) -> Result<bool> {
        let deadline = {
            let mut delegates = self.remote_player.delegates();
            let Some(entry) = delegates.get_mut(thread) else { return Ok(false); };
            entry.report_deadline.take()
        };
        if let Some(deadline) = deadline {
            self.service_for_transition()?.task_handler.remove_callbacks(deadline, None);
        }
        Ok(true)
    }

    fn start_remote_delegate(&self, service: &Arc<ActivityTaskManagerAuthority>,
        process: Arc<ActivityTaskWindowProcessController>, predict: bool) -> Result {
        if process.is_running_remote_transition() { return Ok(()); }
        let Some(thread) = process.application_thread().map_err(CallbackFailure::new)? else { return Ok(()); };
        let mut delegates = self.remote_player.delegates();
        if delegates.contains_key(&thread) { return Ok(()); }
        let started = process.set_running_remote_animation(true);
        if started.is_err() {
            drop(delegates);
            return started.and(process.set_running_remote_animation(false));
        }
        let deadline = predict.then(CallbackToken::new);
        delegates.insert(thread.clone(), DelegateProcess { process: process.clone(), report_deadline: deadline });

        if let Some(deadline) = deadline {
            let event = AwaitRemoteReport { service: Arc::downgrade(service), thread: thread.clone(), deadline };
            let options = MessageOptions { callback_token: Some(deadline), ..MessageOptions::default() };
            let sent = service.task_handler.typed(Arc::new(AwaitRemoteReportDispatcher))
                .send_delayed(event, REPORT_RUNNING_GRACE_PERIOD_MS, options);
            if let Err(error) = sent {
                delegates.remove(&thread);
                drop(delegates);
                let stopped = process.set_running_remote_animation(false);
                return match error {
                    HandlerError::QueueClosed => stopped,
                    HandlerError::CallbackFailed(error) => Err(error),
                    error => Err(CallbackFailure::new(error)),
                };
            }
        }
        Ok(())
    }

    fn stop_remote_delegate(&self, thread: &SpIBinder) -> Result {
        let retired = self.remote_player.delegates().remove(thread);
        retired.map_or(Ok(()), |entry| self.stop_delegate_process(entry))
    }

    fn stop_delegate_process(&self, entry: DelegateProcess) -> Result {
        let cleared = entry.report_deadline.map_or(Ok(()), |deadline| {
            self.service_for_transition()?.task_handler.remove_callbacks(deadline, None);
            Ok(())
        });
        cleared.and(entry.process.set_running_remote_animation(false))
    }

    pub(super) fn clear_remote_transition_delegates(&self) -> Result {
        let retired = std::mem::take(&mut *self.remote_player.delegates());
        retired.into_values().rev().fold(Ok(()), |result, entry|
            result.and(self.stop_delegate_process(entry)))
    }

    pub(super) fn update_remote_transition_processes(&self, thread: Option<&SpIBinder>, playing: bool)
        -> Result {
        let (player, remaining) = {
            let state = self.fields_for_transition();
            (state.transition_player_process.clone(), state.playing.values().cloned().collect::<Vec<_>>())
        };
        let Some(player) = player else { return Ok(()); };
        if playing {
            player.set_running_remote_animation(true)?;
        } else if remaining.is_empty() {
            return player.set_running_remote_animation(false).and(self.clear_remote_transition_delegates());
        }
        let Some(thread) = thread else { return Ok(()); };
        if player.application_thread().map_err(CallbackFailure::new)?.as_ref() == Some(thread) {
            return Ok(());
        }
        if playing {
            let service = self.service_for_transition()?;
            if let Some(process) = service.get_process_controller_for_thread(thread).map_err(CallbackFailure::new)? {
                self.start_remote_delegate(&service, process, true)?;
            }
        } else if !remaining.iter().any(|transition| transition.remote_animation_app().as_ref() == Some(thread)) {
            self.stop_remote_delegate(thread)?;
        }
        Ok(())
    }
}

impl ActivityTaskManagerAuthority {
    pub(in crate::native_activity_task_manager) fn set_running_remote_transition_delegate(&self, thread: Option<&SpIBinder>) -> Result {
        let controller = self.get_transition_controller();
        if let Some(thread) = thread {
            if controller.report_remote_transition(thread)? { return Ok(()); }
        }
        let am = self.activity_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        am.enforce_calling_permission("android.permission.CONTROL_REMOTE_APP_TRANSITION_ANIMATIONS",
            "setRunningRemoteTransition")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let pid = caller.calling_pid();
        let uid = caller.calling_uid() as i32;
        let _global = self.global_lock.enter_monitor();
        if !self.process_controller_for_launch_pid_uid(pid, uid)?
            .is_some_and(|process| process.is_running_remote_transition()) {
            let message = format!("Can't call setRunningRemoteTransition from a process (pid={pid} uid={uid}) which isn't itself running a remote transition.");
            native_framework::native_log_output::error_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager", &message);
            return Err(native_throwable_sdk::security_message(Some(&message.encode_utf16().collect::<Vec<_>>())));
        }
        let process = thread.map(|thread| self.get_process_controller_for_thread(thread)
            .map_err(CallbackFailure::new)).transpose()?.flatten();
        let Some(process) = process else {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                "setRunningRemoteTransition: no process for delegate");
            return Ok(());
        };
        let service = controller.service_for_transition()?;
        controller.start_remote_delegate(&service, process, false)
    }
}
