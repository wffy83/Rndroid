// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/ActivityClientController.java
// Copyright (C) 2020 The Android Open Source Project

//! ActivityClientController's one constructor and reached onSystemReady AssistUtils field.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::system_ready::ActivityTaskManagerAssistService;
use crate::native_activity_task_manager::task_supervisor::ActivityTaskSupervisor;
use crate::native_activity_task_manager::{ActivityTaskGlobal, ActivityTaskManagerAuthority};
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use std::sync::{Arc, Mutex, Weak};
use binder::SpIBinder;
use binder::unstable_api::AsNative;
use crate::native_activity_task_manager::ActivityIdleRecord;
use native_framework::native_activity_manager_task_values::TaskDescription;
use native_framework::native_configuration::Configuration;
use native_framework::native_intent::ParcelledIntent;
use native_framework::native_handler_runtime::CallbackFailure;

/// DIAG for the reached Home loss ACK; observes no owner fields or Throwable payload.
/// This uses the existing Window diagnostic gate, without another tracing state owner.
pub(in crate::native_activity_task_manager) fn home_handoff_diagnostic(owner: &str, phase: &str, object: usize, ok: Option<bool>) {
    if ok != Some(false) && !native_framework::native_log_output::is_debug_loggable(c"NativeWindowDiag") {
        return;
    }
    let ready = native_framework::native_system_properties::get_boolean(
        "ro.boot.native_core_diagnostic_ams_ready", false)
        .unwrap_or(false);
    let core = native_framework::native_system_properties::get_boolean(
        "ro.boot.native_core_diagnostic", false)
        .unwrap_or(false);
    if !(ready || core) { return; }
    native_framework::native_log_output::info_record(3, "NativeWindowDiag",
        &format!("DIAG home_handoff owner={owner} phase={phase} object=0x{object:x} ok={ok:?} failure_readout=NOT_OBSERVED payload=REDACTED"));
}

#[allow(dead_code)]
struct AssistUtils {
    context: NativeApplicationContext,
    voice_interaction_service: Option<Arc<dyn ActivityTaskManagerAssistService>>,
}

/// The same controller returned by ATMS.getActivityClientController and initialized at
/// ATMS.onSystemReady. Its future Binder transactions must use the retained service/lock.
#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct ActivityClientController {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    global_lock: Arc<ActivityTaskGlobal>,
    supervisor: Arc<ActivityTaskSupervisor>,
    context: NativeApplicationContext,
    assist_utils: Mutex<Option<AssistUtils>>,
}

impl ActivityClientController {
    /// Original identity finally surrounds the same global monitor and Record lookup.
    pub(in crate::native_activity_task_manager) fn set_requested_orientation(&self,token:Option<&SpIBinder>,orientation:i32)->Result<(),CallbackFailure>{
        let identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        let result=(||{
            let _monitor=self.global_lock.enter_monitor();
            if let Some(record)=for_token_locked(token)?{
                if record.is_in_root_task()?{
                    let component=record.short_component_name_for_orientation()?;
                    use native_framework::native_event_log_client::{EventItem,write_event_array};
                    let _=write_event_array(31006,Some(&[EventItem::Int32(orientation),EventItem::String(&component)]));
                    record.set_requested_orientation(orientation)?;
                }
            }
            Ok(())
        })();
        drop(identity);result
    }
    /// Permission and definition caller identity precede the original identity clear.
    pub(in crate::native_activity_task_manager) fn register_remote_animations(&self,token:Option<&SpIBinder>,definition:Option<Arc<
        native_framework::RemoteAnimationDefinition>>)->Result<(),CallbackFailure>{
        let service=self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let am=service.activity_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        am.enforce_calling_permission("android.permission.CONTROL_REMOTE_APP_TRANSITION_ANIMATIONS","registerRemoteAnimations")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let definition=definition.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        definition.set_calling_pid_uid(native_framework::native_binder_process::calling_pid(),
            native_framework::native_binder_process::calling_uid() as i32)?;
        let identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        let result=(||{
            let _monitor=self.global_lock.enter_monitor();
            if let Some(record)=for_token_locked(token)?{
                if record.is_in_root_task()?{record.register_remote_animations(Some(definition.clone()))?;}
            }
            Ok(())
        })();
        // Keep the original incoming definition alive through identity restoration.
        drop(identity);
        drop(definition);
        result
    }
    /// Original permission, identity finally and same Record's explicit unregister.
    pub(in crate::native_activity_task_manager) fn unregister_remote_animations(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        let service=self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let am=service.activity_manager_internal.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        am.enforce_calling_permission("android.permission.CONTROL_REMOTE_APP_TRANSITION_ANIMATIONS","unregisterRemoteAnimations")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        let result=(||{
            let _monitor=self.global_lock.enter_monitor();
            if let Some(record)=for_token_locked(token)?{
                if record.is_in_root_task()?{record.unregister_remote_animations()?;}
            }
            Ok(())
        })();
        drop(identity);result
    }
    /// Original token-null permission preflight BEFORE the shared global monitor.
    /// No Binder.clearCallingIdentity is performed by this ACC method.
    pub(in crate::native_activity_task_manager) fn invalidate_home_task_snapshot(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        let service=self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if token.is_none(){service.enforce_task_permission("invalidateHomeTaskSnapshot")?;}
        let _monitor=self.global_lock.enter_monitor();
        let record=if token.is_none(){
            service.current_root_window_container().map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?
                .home_activity_for_snapshot()?
        }else{
            match for_token_locked(token)?{
                Some(record)if record.is_in_root_task()?=>Some(record.starter_record()),
                _=>None,
            }
        };
        if let Some(record)=record{if record.activity_type()==2{
            let task=record.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let snapshots=service.lock_state().map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?
                .window_manager_task_snapshot_cleanup.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            snapshots.remove_snapshot_cache(task.launch_task_id())?;
        }}Ok(())
    }
    // Core-only observation of this synchronous finish call. Identities are process-local;
    // current Binder identity is read at the actual phase, before/after the original clear.
    fn finish_diagnostic(&self, phase: &str, operation: &str, record: Option<usize>,
        finished: Option<bool>, failure: Option<&CallbackFailure>) {
        if failure.is_none() && !native_framework::native_log_output::is_debug_loggable(c"NativeWindowDiag") {
            return;
        }
        let fields = match failure {
            None => "status=ok".to_owned(),
            Some(failure) => {
                let readout = native_framework::native_throwable_sdk::borrowed_readout(failure);
                let root = readout.as_ref().and_then(|readout| unsafe { readout.root() });
                let class = root.as_ref().and_then(|root| unsafe { root.description.as_ref() })
                    .and_then(|description| description.resolved_class_name()).unwrap_or("UNKNOWN");
                format!("status=error category={} throwable={class} runtime_exception_flag={:?} java_error_flag={:?} thread_death_flag={:?} membership={:?} original_failure_preserved=true payload=REDACTED",
                    if readout.is_some() { "producer_readout" } else { "opaque" },
                    readout.as_ref().map(|readout| readout.operations.runtime_exception),
                    readout.as_ref().map(|readout| readout.operations.java_error),
                    readout.as_ref().map(|readout| readout.operations.thread_death),
                    native_framework::native_throwable_sdk::catch_membership(failure))
            }
        };
        native_framework::native_log_output::info_record(3, "NativeWindowDiag",
            &format!("DIAG finish owner=ActivityClientController phase={phase} operation={operation} controller=0x{:x} record_local={record:?} ident={:?} finished={finished:?} current_binder_pid={} current_binder_uid={} {fields}",
                self as *const Self as usize, record.map(|value| value as i32),
                binder::ThreadState::get_calling_pid(), binder::ThreadState::get_calling_uid()));
    }

    /// Original getActivityTokenBelow clears before mGlobalLock and restores in finally,
    /// including absent/invalid token and every original lookup/traversal failure.
    pub(in crate::native_activity_task_manager) fn get_activity_token_below(&self, token: Option<&SpIBinder>)
        -> Result<Option<SpIBinder>, CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let Some(record) = for_token_locked(token)? else { return Ok(None); };
        record.activity_token_below_same_uid()
    }
    /// Original synchronous loss ACK: clear before the global monitor and restore
    /// only after normal completion (the Java method does not use finally).
    pub(in crate::native_activity_task_manager) fn activity_top_resumed_state_lost(&self) -> Result<(), CallbackFailure> {
        let object = self as *const Self as usize;
        home_handoff_diagnostic("ActivityClientController", "loss_ack.enter", object, None);
        let identity = native_framework::native_binder_process::clear_calling_identity();
        home_handoff_diagnostic("ActivityClientController", "loss_ack.global.enter", object, None);
        {
            let _global = self.global_lock.enter_monitor();
            home_handoff_diagnostic("ActivityClientController", "loss_ack.global.acquired", object, None);
            let result = self.supervisor.handle_top_resumed_state_released();
            home_handoff_diagnostic("ActivityClientController", "loss_ack.supervisor.return", object, Some(result.is_ok()));
            result?;
        }
        home_handoff_diagnostic("ActivityClientController", "loss_ack.global.released", object, None);
        native_framework::native_binder_process::restore_calling_identity(identity);
        home_handoff_diagnostic("ActivityClientController", "loss_ack.return", object, Some(true));
        Ok(())
    }
    /// Original getRootTask(token) membership checks and its same Task query
    /// remain under mGlobalLock, with the current Binder identity unchanged.
    pub(in crate::native_activity_task_manager) fn will_activity_be_visible(&self, token: Option<&SpIBinder>)
        -> Result<bool, CallbackFailure> {
        let _monitor = self.global_lock.enter_monitor();
        let Some(record) = for_token_locked(token)? else { return Ok(false); };
        if !record.is_in_root_task()? { return Ok(false); }
        record.root_task_will_activity_be_visible(token)
    }
    /// Original resumed ACK restores identity only after the synchronized call returns.
    pub(in crate::native_activity_task_manager) fn activity_resumed(&self, token: Option<&SpIBinder>,
        handle_splash_screen_exit: bool) -> Result<(), CallbackFailure> {
        let identity = native_framework::native_binder_process::clear_calling_identity();
        {
            let _global = self.global_lock.enter_monitor();
            if let Some(record) = for_token_locked(token)? {
                record.activity_resumed(handle_splash_screen_exit)?;
            }
        }
        native_framework::native_binder_process::restore_calling_identity(identity);
        Ok(())
    }
    /// Original reportSizeConfigurations does not clear Binder identity. Its
    /// isInRootTaskLocked test and nullable assignment share the same global monitor.
    pub(in crate::native_activity_task_manager) fn report_size_configurations(&self, token: Option<&SpIBinder>,
        sizes: Option<native_framework::native_size_configuration_buckets::SizeConfigurationBuckets>)
        -> Result<(), CallbackFailure> {
        let _global = self.global_lock.enter_monitor();
        if let Some(record) = for_token_locked(token)? {
            if record.is_in_root_task()? { record.set_size_configurations(sizes); }
        }
        Ok(())
    }
    pub(in crate::native_activity_task_manager) fn set_recents_screenshot_enabled(&self, token: Option<&SpIBinder>, enabled: bool)
        -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _monitor = self.global_lock.enter_monitor();
        if let Some(record) = for_token_locked(token)? {
            if record.is_in_root_task()? { record.set_recents_screenshot_enabled(enabled); }
        }
        Ok(())
    }
    /// Original activityPaused has normal-only traceEnd/identity restoration, not finally.
    pub(in crate::native_activity_task_manager) fn activity_paused(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let identity = native_framework::native_binder_process::clear_calling_identity();
        {
            let _global = self.global_lock.enter_monitor();
            native_framework::native_trace_client::trace_begin(1 << 5, Some("activityPaused"));
            if let Some(record) = for_token_locked(token)? { record.activity_paused(false)?; }
            native_framework::native_trace_client::trace_end(1 << 5);
        }
        native_framework::native_binder_process::restore_calling_identity(identity);
        Ok(())
    }
    /// Original StopInfo ACK: FD rejection before identity clear; trace and identity
    /// restoration are normal-only, with trimApplications outside the global monitor.
    pub(in crate::native_activity_task_manager) fn activity_stopped(&self, token: Option<&SpIBinder>,
        state: Option<native_framework::native_bundle_object::BundleReference>,
        persistent: Option<native_framework::native_persistable_bundle::PersistableBundle>,
        description: Option<native_framework::native_application_abi::Reference>) -> Result<(), CallbackFailure> {
        if state.as_ref().map(|state| state.has_file_descriptors()).transpose()?.unwrap_or(false) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"File descriptors passed in Bundle".to_utf16_vec())));
        }
        let identity = native_framework::native_binder_process::clear_calling_identity();
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (record, restarting) = {
            let _global = self.global_lock.enter_monitor();
            native_framework::native_trace_client::trace_begin(1 << 5, Some("activityStopped"));
            let record = for_token_locked(token)?;
            let record = match record { Some(record) if record.is_in_root_task()? => Some(record), _ => None };
            let mut restarting = false;
            if let Some(record) = &record {
                if !record.is_stopping_or_restarting() && self.supervisor.has_scheduled_restart_timeouts(record.as_ref()) {
                    record.mark_restarting_for_stop()?;
                }
                // Original r.attachedToProcess requires the SAME app's actual
                // thread, not just a retained WPC. Reuse that Record predicate.
                restarting = record.clone().starter_record().attached_to_process()?
                    && record.is_restarting_for_stop();
                record.clone().activity_stopped(state, persistent, description)?;
            }
            native_framework::native_trace_client::trace_end(1 << 5);
            (record, restarting)
        };
        if restarting {
            self.supervisor.remove_restart_timeouts(record.as_ref().expect("restarting record").as_ref());
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "activityStopped restarting-process AMS.killProcess receiver is not paired")));
        }
        service.trim_applications_for_stopped()?;
        // Original method restores only normally; failed body/footer keeps its original identity prefix.
        native_framework::native_binder_process::restore_calling_identity(identity);
        Ok(())
    }

    /// Original destroy ACK's finally stays inside the same mGlobalLock block.
    pub(in crate::native_activity_task_manager) fn activity_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let identity = native_framework::native_binder_process::clear_calling_identity();
        let _global = self.global_lock.enter_monitor();
        native_framework::native_trace_client::trace_begin(1 << 5, Some("activityDestroyed"));
        let result = (|| {
            if let Some(record) = for_token_locked(token)? { record.activity_destroyed("activityDestroyed")?; }
            Ok(())
        })();
        native_framework::native_trace_client::trace_end(1 << 5);
        native_framework::native_binder_process::restore_calling_identity(identity);
        result
    }
    pub(in crate::native_activity_task_manager) fn activity_local_relaunch(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        if let Some(record) = for_token_locked(token)? { record.start_relaunching()?; }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn activity_relaunched(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        if let Some(record) = for_token_locked(token)? { record.finish_relaunching()?; }
        Ok(())
    }
    /// Activity.finish's synchronous receiver, including the unlocked grants window.
    /// An invalid/dead/detached token returns true before any lifecycle or process effect.
    pub(in crate::native_activity_task_manager) fn finish_activity(&self, token: Option<&SpIBinder>, result_code: i32,
        data: Option<&ParcelledIntent>, finish_task: i32) -> Result<bool, CallbackFailure> {
        let ready = native_framework::native_system_properties::get_boolean(
            "ro.boot.native_core_diagnostic_ams_ready", false)
            .expect("SystemProperties boolean read is infallible");
        let core = native_framework::native_system_properties::get_boolean(
            "ro.boot.native_core_diagnostic", false)
            .expect("SystemProperties boolean read is infallible");
        let diagnostics = ready || core;
        // Stack-only diagnostic labels; no business state or reference is published.
        let operation = std::cell::Cell::new("resultData.hasFileDescriptors");
        let record_identity = std::cell::Cell::new(None::<usize>);
        if diagnostics { self.finish_diagnostic("enter", operation.get(), None, None, None); }
        let outcome = (|| {
        if data.map_or(false, ParcelledIntent::has_file_descriptors) {
            let message: Vec<u16> = "File descriptors passed in Intent".to_utf16_vec();
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let record = {
            let _global = self.global_lock.enter_monitor();
            operation.set("ActivityRecord.forTokenLocked");
            let Some(record) = for_token_locked(token)? else { return Ok(true); };
            record_identity.set(Some(Arc::as_ptr(&record).cast::<()>() as usize));
            operation.set("ActivityRecord.isInRootTask");
            if !record.is_in_root_task()? { return Ok(true); }
            record
        };
        // collectGrants returns null only when the actual resultTo field is null. A real
        // result destination must enter the UGM query on this unlocked calling thread.
        operation.set("ActivityTaskManager.collectGrants");
        let target = record.result_target_for_finish();
        let grants: Option<crate::native_uri_grants::NeededUriGrants> = if target.is_none() { None }
            else {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "ATMS.collectGrants result-target UGM receiver is not paired")));
            };
        let _global = self.global_lock.enter_monitor();
        operation.set("ActivityRecord.isInHistory");
        if !record.in_history_for_finish() { return Ok(true); }
        operation.set("Task.getRootActivity");
        let root_record = record.root_activity_for_finish()?;
        if root_record.is_none() {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                "Finishing task with all activities already finished");
        }
        operation.set("ActivityClientController.getService");
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "ActivityClientController ATMS owner was released")))?;
        operation.set("LockTaskController.activityBlockedFromFinish");
        if service.activity_blocked_from_finish(record.as_ref())? { return Ok(false); }
        operation.set("ActivityController.activityResuming");
        if service.activity_controller_for_finish().is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ACC finishActivity nonnull IActivityController/Watchdog effects are not paired")));
        }
        if let Some(process) = record.window_process() {
            process.set_last_activity_finish_time_if_needed(
                native_framework::native_handler_runtime::uptime_millis() as i64);
        }
        let identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        native_framework::native_trace_client::trace_begin(1 << 5, Some("finishActivity"));
        let result = (|| {
            operation.set("TaskSupervisor.removeTask.branch");
            let finish_with_root = finish_task == 1;
            let same_root = root_record.as_ref().map_or(false, |root|
                std::ptr::eq(Arc::as_ptr(root).cast::<()>(), Arc::as_ptr(&record).cast::<()>()));
            if finish_task == 2 || (finish_with_root && same_root) {
                // Original removeTask(false, finishWithRoot, ...) must finish before clearing
                // relaunchReason. This non-public-finish branch is not a fake successful remove.
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "TaskSupervisor.removeTask finishTask branch is not paired")));
            }
            operation.set("ActivityRecord.finishIfPossible");
            Arc::clone(&record).finish_if_possible_with_result(result_code, data, grants.as_ref(),
                "app-request", true)?;
            operation.set("ActivityRecord.isFinishing");
            let finished = record.is_finishing_for_finish();
            if !finished {
                native_framework::native_log_output::info_record(
                    native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                    "Failed to finish by app-request");
            }
            Ok(finished)
        })();
        if diagnostics { self.finish_diagnostic("body_return", operation.get(), record_identity.get(),
            result.as_ref().ok().copied(), result.as_ref().err()); }
        // Original finally runs while the same mGlobalLock is held, including body failure.
        native_framework::native_trace_client::trace_end(1 << 5);
        drop(identity);
        if diagnostics { self.finish_diagnostic("identity_restored", operation.get(), record_identity.get(),
            result.as_ref().ok().copied(), result.as_ref().err()); }
        result
        })();
        if diagnostics { self.finish_diagnostic("return", operation.get(), record_identity.get(),
            outcome.as_ref().ok().copied(), outcome.as_ref().err()); }
        outcome
    }
    /// Original oneway onBackPressed: an organizer intercept, moving a Home-launched main
    /// task to back, or RequestFinishCallback.requestFinish, all with cleared identity.
    pub(in crate::native_activity_task_manager) fn on_back_pressed(&self, token: Option<&SpIBinder>, callback: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let state = {
            let _global = self.global_lock.enter_monitor();
            let Some(record) = for_token_locked(token)? else { return Ok(()); };
            let state = record.back_pressed_state()?;
            if state.is_task_root {
                let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if service.handle_intercept_back_pressed_on_task_root(state.root_task.clone())? {
                    // This task is handled by a task organizer that requested the callback.
                    return Ok(());
                }
            } else if !state.is_relative_root {
                // Finish the Activity if it is neither the task root nor the relative root.
                return request_callback_finish(callback);
            }
            state
        };
        // Launched from Home as the main entry, last running and base activity: move the
        // task to back to keep it in memory instead of finishing.
        if state.move_task_to_back {
            self.move_activity_task_to_back(token)?;
            return Ok(());
        }
        request_callback_finish(callback)
    }
    /// Original moveActivityTaskToBack(token, nonRoot=true) under the same global lock.
    pub(in crate::native_activity_task_manager) fn move_activity_task_to_back(&self, token: Option<&SpIBinder>)
        -> Result<bool, CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let Some(record) = for_token_locked(token)? else { return Ok(false); };
        record.move_activity_task_to_back()
    }
    /// Original setTaskDescription is synchronous under mGlobalLock, without clearing
    /// Binder identity or adding a Handler hop. Null/unknown/detached tokens return first.
    pub(in crate::native_activity_task_manager) fn set_task_description(&self, token: Option<&SpIBinder>,
        description: Option<Arc<TaskDescription>>) -> Result<(), CallbackFailure> {
        let _monitor = self.global_lock.enter_monitor();
        let Some(record) = for_token_locked(token)? else { return Ok(()); };
        if record.is_in_root_task()? { record.set_task_description(description)?; }
        Ok(())
    }

    /// Original getDisplayId tests root membership and then the root Task display.
    /// DEFAULT_DISPLAY is used only by the two explicit original branches.
    pub(in crate::native_activity_task_manager) fn get_display_id(&self, token: Option<&SpIBinder>)
        -> Result<i32, CallbackFailure> {
        const INVALID_DISPLAY: i32 = -1;
        const DEFAULT_DISPLAY: i32 = 0;
        let _monitor = self.global_lock.enter_monitor();
        let Some(record) = for_token_locked(token)? else { return Ok(DEFAULT_DISPLAY); };
        if !record.is_in_root_task()? { return Ok(DEFAULT_DISPLAY); }
        let display = record.root_task_display_id()?;
        Ok(if display == INVALID_DISPLAY { DEFAULT_DISPLAY } else { display })
    }

    /// Runs on the original calling Binder thread; identity and trace finally remain
    /// outside the synchronized block, including the early null-token return.
    pub(in crate::native_activity_task_manager) fn activity_idle(&self, token: Option<&SpIBinder>,
        configuration: Option<&Configuration>, stop_profiling: bool)
        -> Result<(), CallbackFailure> {
        const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
        let identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let result = (|| {
            let _monitor = self.global_lock.enter_monitor();
            native_framework::native_trace_client::trace_begin(
                TRACE_TAG_WINDOW_MANAGER, Some("activityIdle"));
            let Some(record) = for_token_locked(token)? else { return Ok(()); };
            self.supervisor.activity_idle_internal(Some(record.clone()), false, false, configuration)?;
            if stop_profiling {
                if let Some(process) = record.window_process() { process.clear_profiler_if_needed()?; }
            }
            Ok(())
        })();
        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        drop(identity);
        result
    }
    pub(in crate::native_activity_task_manager) fn construct(
        global_lock: Arc<ActivityTaskGlobal>,
        supervisor: Arc<ActivityTaskSupervisor>,
        context: NativeApplicationContext,
    ) -> Arc<Self> {
        Arc::new(Self {
            service: Mutex::new(Weak::new()),
            global_lock,
            supervisor,
            context,
            assist_utils: Mutex::new(None),
        })
    }

    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service;
    }

    /// Construct AssistUtils even when ServiceManager legitimately returned no Binder.
    pub(in crate::native_activity_task_manager) fn on_system_ready(
        &self,
        voice_interaction_service: Option<Arc<dyn ActivityTaskManagerAssistService>>,
    ) {
        let assist = AssistUtils {
            context: self.context.clone(),
            voice_interaction_service,
        };
        *self
            .assist_utils
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(assist);
    }

    pub(in crate::native_activity_task_manager) fn assist_service_present(&self) -> bool {
        self.assist_utils
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map_or(false, |assist| assist.voice_interaction_service.is_some())
    }
}

/// Token owns the original Weak. Do not substitute an attached Root tree search.
pub(in crate::native_activity_task_manager) fn for_token(token: Option<&SpIBinder>)
    -> Result<Option<Arc<dyn ActivityIdleRecord>>, CallbackFailure> {
    let Some(token) = token else { return Ok(None); };
    let record = unsafe {
        native_framework::native_framework_binder::upgrade_activity_record_token_weak::<dyn ActivityIdleRecord>(
            token.as_native().cast_mut().cast())
    };
    let record = match record {
        Ok(record) => record,
        Err(_wrong_class) => {
            // This is the actual explicit cast failure, not a class guessed from text.
            // Java/ART object formatting is not recreated: retain the project's real
            // Binder diagnostic, with a true ClassCastException cause at original WARN.
            let failure = native_throwable_sdk::class_cast_message(None);
            let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else {
                // A real constructor/capture failure is not the ClassCastException we
                // would have logged. Preserve that original owned failure instead.
                return Err(failure);
            };
            let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
            let message: Vec<u16> = format!("Bad activity token: {token:?}").to_utf16_vec();
            let result = unsafe {
                native_framework::native_log_output::write_exception_utf16(3, 5, &tag, &message, readout)
            };
            result.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
            return Ok(None);
        }
    };
    Ok(record)
}

/// Original requestCallbackFinish: a RemoteException is logged, not thrown.
fn request_callback_finish(callback: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
    use native_framework::native_activity_task_manager_framework::request_finish_callback as callback_api;
    let callback = callback_api::from_binder(callback.cloned())
        .map_err(|code| native_framework::native_binder_death::failure::status_to_callback_failure(
            binder::Status::from(code)))?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if callback.request_finish().is_err() {
        native_framework::native_log_output::error_record(
            native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
            "Failed to invoke request finish callback");
    }
    Ok(())
}

/// Original Token weak upgrade and root-membership read used by Task's query.
/// This shares the existing reader, not a second token registry or Root search.
pub fn for_token_locked(token: Option<&SpIBinder>)
    -> Result<Option<Arc<dyn ActivityIdleRecord>>, CallbackFailure> {
    match for_token(token)? {
        Some(record) if record.has_root_task()? => Ok(Some(record)),
        _ => Ok(None),
    }
}

impl native_framework::native_activity_task_manager_framework::activity_client::LocalActivityClientController
    for ActivityClientController {
    fn set_requested_orientation(&self,token:Option<&SpIBinder>,orientation:i32)->Result<(),CallbackFailure>{
        ActivityClientController::set_requested_orientation(self,token,orientation)
    }
    fn register_remote_animations(&self,token:Option<&SpIBinder>,definition:Option<Arc<
        native_framework::RemoteAnimationDefinition>>)->Result<(),CallbackFailure>{
        ActivityClientController::register_remote_animations(self,token,definition)
    }
    fn unregister_remote_animations(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        ActivityClientController::unregister_remote_animations(self,token)
    }
    fn invalidate_home_task_snapshot(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        ActivityClientController::invalidate_home_task_snapshot(self,token)
    }
    fn set_recents_screenshot_enabled(&self, token: Option<&SpIBinder>, enabled: bool)
        -> Result<(), CallbackFailure> {
        ActivityClientController::set_recents_screenshot_enabled(self, token, enabled)
    }
    fn get_activity_token_below(&self, token: Option<&SpIBinder>)
        -> Result<Option<SpIBinder>, CallbackFailure> {
        ActivityClientController::get_activity_token_below(self, token)
    }
    fn activity_top_resumed_state_lost(&self) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_top_resumed_state_lost(self)
    }
    fn will_activity_be_visible(&self, token: Option<&SpIBinder>)
        -> Result<bool, CallbackFailure> {
        ActivityClientController::will_activity_be_visible(self, token)
    }
    fn activity_resumed(&self, token: Option<&SpIBinder>, handle_splash_screen_exit: bool)
        -> Result<(), CallbackFailure> {
        ActivityClientController::activity_resumed(self, token, handle_splash_screen_exit)
    }
    fn report_size_configurations(&self, token: Option<&SpIBinder>,
        sizes: Option<native_framework::native_size_configuration_buckets::SizeConfigurationBuckets>)
        -> Result<(), CallbackFailure> {
        ActivityClientController::report_size_configurations(self, token, sizes)
    }
    fn activity_paused(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_paused(self, token)
    }
    fn activity_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_destroyed(self, token)
    }
    fn activity_local_relaunch(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_local_relaunch(self, token)
    }
    fn activity_relaunched(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_relaunched(self, token)
    }
    fn activity_stopped(&self, token: Option<&SpIBinder>,
        state: Option<native_framework::native_bundle_object::BundleReference>,
        persistent: Option<native_framework::native_persistable_bundle::PersistableBundle>,
        description: Option<native_framework::native_application_abi::Reference>) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_stopped(self, token, state, persistent, description)
    }
    fn finish_activity(&self, token: Option<&SpIBinder>, result_code: i32,
        data: Option<&ParcelledIntent>, finish_task: i32) -> Result<bool, CallbackFailure> {
        ActivityClientController::finish_activity(self, token, result_code, data, finish_task)
    }
    fn activity_idle(&self, token: Option<&SpIBinder>, configuration: Option<&Configuration>,
        stop_profiling: bool) -> Result<(), CallbackFailure> {
        ActivityClientController::activity_idle(self, token, configuration, stop_profiling)
    }
    fn set_task_description(&self, token: Option<&SpIBinder>, description: Option<Arc<TaskDescription>>)
        -> Result<(), CallbackFailure> {
        ActivityClientController::set_task_description(self, token, description)
    }
    fn on_back_pressed(&self, token: Option<&SpIBinder>, callback: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        ActivityClientController::on_back_pressed(self, token, callback)
    }
    fn get_display_id(&self, token: Option<&SpIBinder>) -> Result<i32, CallbackFailure> {
        ActivityClientController::get_display_id(self, token)
    }
}
