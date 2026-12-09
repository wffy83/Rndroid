// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one `ActivityTaskSupervisor` created by `ActivityTaskManagerService.initialize`.
//! Its DisplayThread Handler, metrics owner and unstarted PersisterQueue are retained here;
//! later Root/RecentTasks and user-unlock consumers must use these same instances.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::launch_observer::ActivityMetricsLogger;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::launch_params_persister::LaunchParamsPersister;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::recent_tasks::RecentTasksState;
use crate::native_activity_task_manager::{ActivityTaskSleepTokenAcquirer, TaskHandle};
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::ActivityTaskGlobal;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::CallerIdentity;
#[cfg(target_os = "android")]
use crate::native_activity_task_manager::{ActivityTaskManagerError, ActivityTaskRootWindowManager, ActivityTaskWindowManager};
use native_framework::native_handler_runtime::Handler;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime::CallbackFailure;

/// ActivityTaskSupervisor.OpaqueActivityHelper's view of the same WMS ActivityRecord.
/// The helper owns the predicate; WMS supplies its original top-to-bottom child traversal.
#[cfg(target_os = "android")]
pub trait ActivityTaskOpaqueActivity: Send + Sync {
    /// Original visibility state, before the Keyguard visibility filter.
    fn visible_ignoring_keyguard(&self) -> bool;
    /// Same ActivityRecord's original finishing-aware occlusion predicate.
    fn occludes_parent(&self, including_finishing: bool) -> Result<bool, CallbackFailure>;
}

/// Same retained WMS ActivityRecord used by ActivityClientController.activityIdle.
/// This Rust view borrows the original fields; it is not a token or lifecycle registry.
#[cfg(target_os = "android")]
pub trait ActivityIdleRecord: Send + Sync {
    /// Original shortComponentName read for ACC's orientation EventLog.
    fn short_component_name_for_orientation(&self)->Result<String,CallbackFailure>;
    /// Original same ActivityRecord.setRequestedOrientation, not another request cache.
    fn set_requested_orientation(self:std::sync::Arc<Self>,orientation:i32)->Result<(),CallbackFailure>;
    /// Original field assignment then same-runner death registration on this Record.
    fn register_remote_animations(self:std::sync::Arc<Self>,definition:Option<std::sync::Arc<
        native_framework::RemoteAnimationDefinition>>)->Result<(),CallbackFailure>;
    /// Original explicit field clear; death uses this same owner operation.
    fn unregister_remote_animations(&self)->Result<(),CallbackFailure>;
    /// The original retained ActivityRecord viewed by Supervisor/RecentTasks/metrics.
    /// Conversion keeps the same allocation; it is not a lookup by token or task ID.
    fn starter_record(self: Arc<Self>) -> Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>;
    /// Original LocalService getServiceConnectionsHolder follows Token's weak Record
    /// then inHistory, without requiring Root membership or acquiring mGlobalLock.
    fn service_connections_holder(self: Arc<Self>) -> Result<Arc<dyn
        native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>, CallbackFailure>;
    /// Original ACK/timeout acts on this same Record, not a numeric lifecycle harness.
    fn activity_paused(self: Arc<Self>, timeout: bool) -> Result<(), CallbackFailure>;
    /// Original resumed ACK clears this same Record's saved state and display unknown state.
    fn activity_resumed(self: Arc<Self>, handle_splash_screen_exit: bool)
        -> Result<(), CallbackFailure>;
    /// Original nullable mSizeConfigurations assignment on this same Record.
    fn set_size_configurations(&self,
        sizes: Option<native_framework::native_size_configuration_buckets::SizeConfigurationBuckets>);
    /// Original DestroyActivityItem completion removes this same Record from history.
    fn activity_destroyed(self: Arc<Self>, reason: &str) -> Result<(), CallbackFailure>;
    /// Records the original relaunch start on this same ActivityRecord.
    fn start_relaunching(&self) -> Result<(), CallbackFailure>;
    /// Completes the original relaunch on this same retained ActivityRecord.
    fn finish_relaunching(self: Arc<Self>) -> Result<(), CallbackFailure>;
    /// Original StopInfo ACK, retaining the actual same state objects.
    fn activity_stopped(self: Arc<Self>, state: Option<native_framework::native_bundle_object::BundleReference>,
        persistent: Option<native_framework::native_persistable_bundle::PersistableBundle>,
        description: Option<native_framework::native_application_abi::Reference>) -> Result<(), CallbackFailure>;
    /// Exact lifecycle predicate and recovery commit used by the ACC stop receiver.
    fn is_stopping_or_restarting(&self) -> bool;
    /// Original RESTARTING_PROCESS recovery, not a new timeout producer.
    fn mark_restarting_for_stop(&self) -> Result<(), CallbackFailure>;
    /// Reads the actual lifecycle state after the recovery commit.
    fn is_restarting_for_stop(&self) -> bool;
    /// Reads this same ActivityRecord.inHistory after the unlocked grants query.
    fn in_history_for_finish(&self) -> bool;
    /// Same nullable resultTo allocation; null does not query the UGM owner.
    fn result_target_for_finish(&self) -> Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>;
    /// Task.getRootActivity on the actual Task retained by this Record.
    fn root_activity_for_finish(&self) -> Result<Option<Arc<dyn ActivityIdleRecord>>, CallbackFailure>;
    /// The original Task lockTaskAuth field, not the Activity launch-mode value.
    fn task_lock_auth_for_finish(&self) -> Result<crate::native_activity_task_manager::LockTaskAuth, CallbackFailure>;
    /// Record's original finishing bit, which finishActivity returns after requesting finish.
    fn is_finishing_for_finish(&self) -> bool;
    /// Original result-bearing finishIfPossible overload on this same Record.
    fn finish_if_possible_with_result(self: Arc<Self>, result_code: i32,
        data: Option<&native_framework::native_intent::ParcelledIntent>,
        grants: Option<&crate::native_uri_grants::NeededUriGrants>, reason: &str, oom_adjustment: bool)
        -> Result<i32, CallbackFailure>;
    /// forTokenLocked reads the original nullable root-Task relationship.
    fn has_root_task(&self) -> Result<bool, CallbackFailure>;
    /// isInRootTaskLocked additionally follows this record's physical parent chain.
    fn is_in_root_task(&self) -> Result<bool, CallbackFailure>;
    /// Original ActivityRecord flag for app-theme capture instead of real pixels.
    fn set_recents_screenshot_enabled(&self, enabled: bool);
    /// Original root Task's display, including INVALID_DISPLAY before attachment.
    fn root_task_display_id(&self) -> Result<i32, CallbackFailure>;
    /// Same physical Task traversal, excluding finishing Activities before the uid check.
    fn activity_token_below_same_uid(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure>;
    /// Dispatches through this same Record's actual root Task, not a cached bool.
    fn root_task_will_activity_be_visible(&self, token: Option<&binder::SpIBinder>)
        -> Result<bool, CallbackFailure>;
    /// Original shouldBeVisible updates this same Record before its Keyguard query.
    fn should_be_visible(&self) -> Result<bool, CallbackFailure>;
    /// Original Record.toString at Task's conditional error log.
    fn activity_record_string(&self) -> Result<String, CallbackFailure>;
    /// Replaces this same ActivityRecord's description and updates its actual Task.
    fn set_task_description(&self,
        description: Option<Arc<native_framework::native_activity_manager_task_values::TaskDescription>>)
        -> Result<(), CallbackFailure>;
    /// Original Handler Message.obj identity for IDLE_TIMEOUT_MSG matching.
    fn message_object_token(&self) -> native_framework::native_handler_runtime::ObjectToken;
    /// Sets launch tick time to zero, then cancels every tick in the current root Task.
    fn finish_launch_ticking_locked(&self) -> Result<(), CallbackFailure>;
    /// Updates global only, preserving the original merged override value.
    fn set_last_reported_global_configuration(&self,
        configuration: &native_framework::native_configuration::Configuration)
        -> Result<(), CallbackFailure>;
    /// Original activityIdleInternal write to this record's idle field.
    fn set_idle(&self);
    /// Clears mRelaunchReason only after the original boot-completion branch returns.
    fn clear_relaunch_reason(&self);
    /// Reads the same nullable ActivityRecord.app; no process lookup or clone of its state.
    fn window_process(&self) -> Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>;
    /// ActivityClientController.onBackPressed's reads under mGlobalLock on this record's Task.
    fn back_pressed_state(&self) -> Result<BackPressedState, CallbackFailure>;
    /// Original moveActivityTaskToBack(token, nonRoot=true) after its token lookup:
    /// getRootTask(token).moveTaskToBack(this record's Task).
    fn move_activity_task_to_back(self: Arc<Self>) -> Result<bool, CallbackFailure>;
}

/// ActivityClientController.onBackPressed's facts, read once under mGlobalLock.
#[cfg(target_os = "android")]
pub struct BackPressedState {
    /// r == task.getRootActivity(false, true).
    pub is_task_root: bool,
    /// isRelativeTaskRootActivity(r, root); meaningful only when not the task root.
    pub is_relative_root: bool,
    /// r.getRootTask() for TaskOrganizerController.handleInterceptBackPressedOnTaskRoot.
    pub root_task: Option<Arc<dyn crate::native_activity_task_manager::OrganizedTask>>,
    /// baseActivityIntent != null && isLastRunningActivity && launchedFromHome && isMainIntent.
    pub move_task_to_back: bool,
}
#[cfg(target_os = "android")]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
#[cfg(target_os = "android")]
use std::sync::Weak;
#[cfg(target_os = "android")]
use crate::native_wm_persister_queue::PersisterQueue;
#[cfg(target_os = "android")]
mod removal;

/// Constructor-only state of the original KeyguardController sleep-token acquirer.
#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct KeyguardController {
    sleep_token_acquirer: Arc<ActivityTaskSleepTokenAcquirer>,
    #[cfg(target_os = "android")]
    window_manager: Mutex<Option<Arc<dyn ActivityTaskWindowManager>>>,
    #[cfg(target_os = "android")]
    root_window_container: Mutex<Option<Arc<dyn ActivityTaskRootWindowManager>>>,
    #[cfg(target_os = "android")]
    display_states: parking_lot::Mutex<KeyguardDisplayStates>,
    #[cfg(target_os = "android")]
    waiting_for_wake_transition: Mutex<bool>,
}

// The original two KeyguardDisplayState flags read by Task.shouldSleepActivities.
// Their actual setKeyguardShown/keyguardGoingAway writers remain with this controller;
// adding this read does not claim those currently unpaired policy transitions complete.
#[cfg(target_os = "android")]
#[derive(Default)]
struct KeyguardDisplayState {
    keyguard_showing: bool,
    aod_showing: bool,
    keyguard_occluded: bool,
    keyguard_going_away: bool,
    dismissal_requested: bool,
    request_dismiss_keyguard: bool,
    showing_dream: bool,
    top_occludes_activity: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
    dismissing_keyguard_activity: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
    top_turn_screen_on_activity: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
}

// Keyguard uses the original SparseArray display-id order; a flat table keeps
// the common single-display case compact and preserves index order in dumps.
#[cfg(target_os = "android")]
#[derive(Default)]
struct KeyguardDisplayStates {
    entries: Vec<(i32, KeyguardDisplayState)>,
}

#[cfg(target_os = "android")]
impl KeyguardDisplayStates {
    #[inline(never)]
    fn find(&self, id: &i32) -> Result<usize, usize> {
        self.entries.binary_search_by_key(id, |(display_id, _)| *display_id)
    }

    fn get(&self, id: &i32) -> Option<&KeyguardDisplayState> {
        self.find(id).ok().map(|index| &self.entries[index].1)
    }

    fn get_mut(&mut self, id: &i32) -> Option<&mut KeyguardDisplayState> {
        let index = self.find(id).ok()?;
        Some(&mut self.entries[index].1)
    }

    fn get_or_insert_default(&mut self, id: i32) -> &mut KeyguardDisplayState {
        let index = match self.find(&id) {
            Ok(index) => index,
            Err(index) => {
                self.entries.insert(index, (id, KeyguardDisplayState::default()));
                index
            }
        };
        &mut self.entries[index].1
    }
}

/// Same-platform projection of an actual DisplayContent, used only by KeyguardController.
#[cfg(target_os = "android")]
pub trait ActivityTaskKeyguardDisplay: Send + Sync {
    /// Original display identity and removal fields on this same child.
    fn display_id(&self) -> i32;
    /// Original short-circuit order: isRemoving before isRemoved.
    fn is_removing(&self) -> bool;
    /// Original completed-removal field.
    fn is_removed(&self) -> bool;
    /// Selects the actual focusable/visible non-pinned root; the caller then reads its top.
    fn top_root_task_for_keyguard(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>, CallbackFailure>;
    /// Original live Display flags, not a policy cache.
    fn can_show_with_insecure_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Original DisplayContent.isSleeping field.
    fn is_sleeping_for_keyguard(&self) -> bool;
    /// Reads the same WallpaperController's actual nullable target.
    fn has_wallpaper_target_for_keyguard(&self) -> Result<bool, CallbackFailure>;
    /// Original pendingLayoutChanges wallpaper bit on this same DisplayContent.
    fn request_wallpaper_layout_for_keyguard(&self);
    /// Original prepareAppTransition followed by requestTransitionIfNeeded.
    fn request_occlusion_transition(&self, occluded: bool,
        top: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>) -> Result<(), CallbackFailure>;
    /// Original going-away legacy prepare and same transition request.
    fn request_going_away_transition(&self) -> Result<(), CallbackFailure>;
    /// Original going-away request from SystemUI, with flags on the same display transition.
    fn request_going_away_to_back(&self, transit_flags: i32) -> Result<(), CallbackFailure>;
    /// Selects home wallpaper through the same WallpaperController during unlock.
    fn show_home_wallpaper_for_keyguard_exit(&self) -> Result<(), CallbackFailure>;
    /// Original default-display legacy transit request membership.
    fn contains_unocclude_transition(&self) -> Result<bool, CallbackFailure>;
    /// Original collect(top), on the same collecting Transition.
    fn collect_keyguard_activity(&self, top: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure>;
    /// Reads the original DisplayPolicy field, not a inferred absence of a dream producer.
    fn policy_showing_dream(&self) -> Result<bool, CallbackFailure>;
    /// Original live DisplayContent display flags.
    fn is_keyguard_always_unlocked(&self) -> bool;
    /// Same default DisplayContent DisplayInfo.state at the snapshot gate.
    fn display_info_state_for_keyguard(&self) -> Result<i32, CallbackFailure>;
    /// Canceled keyguard-going-away transition on this same default display.
    fn request_keyguard_appearing_transition(&self) -> Result<(), CallbackFailure>;
}

#[cfg(target_os = "android")]
pub(in crate::native_activity_task_manager) const KEYGUARD_GOING_AWAY_FLAG_CLEAR_SNAPSHOT: i32 = 1 << 4;

#[cfg(target_os = "android")]
impl KeyguardController {
    fn required_root(&self) -> Result<Arc<dyn ActivityTaskRootWindowManager>, CallbackFailure> {
        self.root_window_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn required_window_manager(&self) -> Result<Arc<dyn ActivityTaskWindowManager>, CallbackFailure> {
        self.window_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original setKeyguardShown, entered with the one ATMS/WMS global monitor held.
    pub(in crate::native_activity_task_manager) fn set_keyguard_shown(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        display: Arc<dyn ActivityTaskKeyguardDisplay>, keyguard_showing: bool, aod_showing: bool)
        -> Result<(), CallbackFailure> {
        let id = display.display_id();
        if display.is_keyguard_always_unlocked() {
            let message = format!("setKeyguardShown ignoring always unlocked display {id}");
            native_framework::native_log_output::info_record(3, "ActivityTaskManager", &message);
            return Ok(());
        }
        let (aod_changed, aod_removed, going_away_removed, keyguard_changed, going_away, occluded) = {
            let mut states = self.display_states.lock();
            let state = states.get_or_insert_default(id);
            let aod_changed = aod_showing != state.aod_showing;
            let aod_removed = state.aod_showing && !aod_showing;
            let going_away_removed = state.keyguard_going_away && keyguard_showing;
            (aod_changed, aod_removed, going_away_removed,
                keyguard_showing != state.keyguard_showing || going_away_removed && !aod_removed,
                state.keyguard_going_away, state.keyguard_occluded)
        };
        if aod_removed { self.cancel_defer_transition_for_aod(service)?; }
        if !keyguard_changed && !aod_changed { return self.set_wake_transition_ready(service); }
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(30067, Some(&[
            EventItem::Int32(id), EventItem::Int32(i32::from(keyguard_showing)),
            EventItem::Int32(i32::from(aod_showing)), EventItem::Int32(i32::from(going_away)),
            EventItem::Int32(i32::from(occluded)), EventItem::String("setKeyguardShown")]));
        if ((aod_showing ^ keyguard_showing) || aod_showing && aod_changed && keyguard_changed)
            && !going_away {
            let default = self.required_root()?.default_keyguard_display()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if matches!(default.display_info_state_for_keyguard()?, 2 | 5 | 6) {
                self.required_window_manager()?.snapshot_for_sleeping_keyguard(0)?;
            }
        }
        {
            let mut states = self.display_states.lock();
            let state = states.get_or_insert_default(id);
            state.keyguard_showing = keyguard_showing;
            state.aod_showing = aod_showing;
            if keyguard_changed {
                state.keyguard_going_away = false;
                if keyguard_showing { state.dismissal_requested = false; }
            }
        }
        if keyguard_changed && going_away_removed {
            self.required_root()?.default_keyguard_display()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .request_keyguard_appearing_transition()?;
        }
        self.update_keyguard_sleep_tokens(service)?;
        self.required_root()?.ensure_activities_visible_after_resume_for_launch()?;
        #[cfg(native_services_image)]
        if let Some(ime) = crate::input_method::InputMethodManagerService::get_local_service() {
            ime.update_ime_window_status(false)?;
        }
        self.set_wake_transition_ready(service)?;
        if aod_changed { self.required_window_manager()?.perform_surface_placement_for_keyguard()?; }
        Ok(())
    }

    /// Original display-state transition that resumes window layout even when a downstream owner fails.
    pub(in crate::native_activity_task_manager) fn keyguard_going_away(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        display_id: i32, flags: i32) -> Result<(), CallbackFailure> {
        let (showing, aod, occluded) = {
            let mut states = self.display_states.lock();
            let state = states.get_or_insert_default(display_id);
            if !state.keyguard_showing || state.keyguard_going_away { return Ok(()); }
            (state.keyguard_showing, state.aod_showing, state.keyguard_occluded)
        };
        use native_framework::native_trace_client::{trace_begin, trace_end};
        const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
        trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("keyguardGoingAway"));
        service.defer_window_layout_for_launch()?;
        self.display_states.lock()
            .get_mut(&display_id).expect("keyguard state under the global monitor").keyguard_going_away = true;
        let result = (|| {
            use native_framework::native_event_log_client::{EventItem, write_event_array};
            let _ = write_event_array(30067, Some(&[
                EventItem::Int32(display_id), EventItem::Int32(i32::from(showing)),
                EventItem::Int32(i32::from(aod)), EventItem::Int32(1),
                EventItem::Int32(i32::from(occluded)), EventItem::String("keyguardGoingAway"),
            ]));
            const TRANSIT_FLAG_KEYGUARD_GOING_AWAY: i32 = 1 << 8;
            const TRANSIT_FLAG_CLEAR_SNAPSHOT: i32 = 1 << 9;
            // TO_SHADE, NO_ANIMATION, WITH_WALLPAPER and SUBTLE use the same bit positions.
            let mut transit_flags = TRANSIT_FLAG_KEYGUARD_GOING_AWAY | (flags & 0x0f);
            if flags & KEYGUARD_GOING_AWAY_FLAG_CLEAR_SNAPSHOT != 0 {
                transit_flags |= TRANSIT_FLAG_CLEAR_SNAPSHOT;
            }
            let root = self.required_root()?;
            let display = root.default_keyguard_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.request_going_away_to_back(transit_flags)?;
            self.update_keyguard_sleep_tokens(service)?;
            display.show_home_wallpaper_for_keyguard_exit()?;
            root.resume_focused_tasks_top_activities(None, None, None, false)?;
            root.ensure_activities_visible_after_resume_for_launch()?;
            root.add_starting_windows_for_keyguard()?;
            self.required_window_manager()?.execute_app_transition_for_keyguard()
        })();
        service.continue_window_layout_for_launch()?;
        trace_end(TRACE_TAG_WINDOW_MANAGER);
        result
    }
    fn update_keyguard_sleep_tokens(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<(), CallbackFailure> {
        let root = self.required_root()?;
        let count = root.keyguard_display_count();
        for index in (0..count).rev() {
            let id = root.keyguard_display_at(index)?.display_id();
            self.update_keyguard_sleep_token(service, id)?;
        }
        Ok(())
    }
    fn update_keyguard_sleep_token(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority, id: i32)
        -> Result<(), CallbackFailure> {
        let hold = {
            let mut states = self.display_states.lock();
            let state = states.get_or_insert_default(id);
            if id == 0 && state.aod_showing { !state.keyguard_going_away }
            else { (state.keyguard_showing || state.aod_showing)
                && !state.keyguard_going_away && !state.keyguard_occluded }
        };
        if hold { service.acquire_sleep_token(&self.sleep_token_acquirer, id, false) }
        else { service.release_sleep_token(&self.sleep_token_acquirer, id) }
            .map_err(crate::native_activity_task_manager::ActivityTaskSleepTokenError::into_callback_failure)
    }
    fn set_wake_transition_ready(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<(), CallbackFailure> {
        let controller = service.get_transition_controller();
        if controller.collecting_transition_type_for_launch()? == 11 {
            let display = self.required_root()?.display_for_activity_start_transition(0)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            controller.mark_wake_ready(display.as_ref())?;
        }
        Ok(())
    }
    fn cancel_defer_transition_for_aod(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<(), CallbackFailure> {
        if !*self.waiting_for_wake_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) { return Ok(()); }
        if !service.get_transition_controller().is_collecting() { return Ok(()); }
        *self.waiting_for_wake_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "TransitionController.continueTransitionReady/reset-wait callback is not paired")))
    }
    pub(in crate::native_activity_task_manager) fn update_defer_transition_for_aod(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        waiting: bool) -> Result<(), CallbackFailure> {
        if waiting == *self.waiting_for_wake_transition.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) { return Ok(()); }
        if !service.get_transition_controller().is_collecting() { return Ok(()); }
        let aod_showing = self.display_states.lock()
            .get(&0).map_or(false, |state| state.aod_showing);
        if waiting && aod_showing {
            *self.waiting_for_wake_transition.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            // This is the original committed prefix, not successful transition readiness.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "KeyguardController AOD deferTransitionReady and original reset callback are not paired")));
        }
        if !waiting { self.cancel_defer_transition_for_aod(service)?; }
        Ok(())
    }
    fn can_dismiss_keyguard(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<bool, CallbackFailure> {
        let wm = self.required_window_manager()?;
        if wm.keyguard_trusted_for_visibility()? { return Ok(true); }
        Ok(!wm.keyguard_secure_for_visibility(service.current_user_id_for_keyguard()?)?)
    }
    fn can_show_while_occluded(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        dismiss_keyguard: bool, show_when_locked: bool) -> Result<bool, CallbackFailure> {
        if show_when_locked { return Ok(true); }
        if !dismiss_keyguard { return Ok(false); }
        Ok(!self.required_window_manager()?.keyguard_secure_for_visibility(
            service.current_user_id_for_keyguard()?)?)
    }
    pub(in crate::native_activity_task_manager) fn check_activity_visibility(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        can_show_with_insecure_keyguard: bool,
        mut display_id: impl FnMut() -> Result<i32, CallbackFailure>,
        activity: &dyn crate::native_activity_task_manager::ActivityTaskStarterRecord)
        -> Result<bool, CallbackFailure> {
        if can_show_with_insecure_keyguard && self.can_dismiss_keyguard(service)? {
            return Ok(true);
        }
        if self.is_keyguard_or_aod_showing(display_id()?) {
            // getDisplayState precedes all window predicates in the original helper.
            let id = display_id()?;
            self.display_states.lock()
                .get_or_insert_default(id);
            if !activity.contains_dismiss_keyguard_for_keyguard()?
                || !self.can_dismiss_keyguard(service)? { return Ok(false); }
            let (aod, dismissal) = {
                let states = self.display_states.lock();
                let state = states.get(&id).expect("original allocated display state");
                (state.aod_showing, state.dismissal_requested)
            };
            if aod { return Ok(false); }
            if dismissal { return Ok(true); }
            if !activity.can_show_when_locked_for_keyguard()? { return Ok(false); }
            let states = self.display_states.lock();
            return Ok(!states.get(&id).expect("original allocated display state")
                .dismissing_keyguard_activity.as_ref().map_or(false, |dismissing|
                    std::ptr::eq(Arc::as_ptr(dismissing).cast::<()>(),
                        (activity as *const dyn crate::native_activity_task_manager::ActivityTaskStarterRecord).cast::<()>())));
        }
        if self.is_keyguard_locked(display_id()?) {
            // Both Java arguments are evaluated before the helper's own short circuit.
            let dismiss = activity.contains_dismiss_keyguard_for_keyguard()?;
            let show_when_locked = activity.can_show_when_locked_for_keyguard()?;
            return self.can_show_while_occluded(service, dismiss, show_when_locked);
        }
        Ok(true)
    }

    fn update_visibility(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority)
        -> Result<(), CallbackFailure> {
        let root = self.required_root()?;
        let count = root.keyguard_display_count();
        for index in (0..count).rev() {
            let display = root.keyguard_display_at(index)?;
            if display.is_removing() || display.is_removed() { continue; }
            let id = display.display_id();
            let (last_occluded, last_going_away, last_dismiss, last_turn, old_occluder) = {
                let mut states = self.display_states.lock();
                let state = states.get_or_insert_default(id);
                let last_occluded = state.keyguard_occluded;
                let last_going_away = state.keyguard_going_away;
                state.request_dismiss_keyguard = false;
                state.keyguard_occluded = false;
                state.showing_dream = false;
                (last_occluded, last_going_away, state.dismissing_keyguard_activity.take(),
                    state.top_turn_screen_on_activity.take(), state.top_occludes_activity.take())
            };
            // Only the original last-dismiss/last-turn locals retain those old roots.
            // No callback or final Arc release occurs with the short field guard held.
            drop(old_occluder);
            let task = display.top_root_task_for_keyguard()?;
            let top = match task.as_ref() {
                Some(task) => task.top_non_finishing_activity_including_overlays()?, None => None,
            };
            let mut occluded_by_activity = false;
            if let Some(top) = top.as_ref() {
                if top.contains_dismiss_keyguard_for_keyguard()? {
                    self.display_states.lock()
                        .get_mut(&id).expect("allocated display state").dismissing_keyguard_activity = Some(top.clone());
                }
                if top.turn_screen_on_flag_for_keyguard()?
                    && top.current_launch_can_turn_screen_on_for_keyguard() {
                    self.display_states.lock()
                        .get_mut(&id).expect("allocated display state").top_turn_screen_on_activity = Some(top.clone());
                }
                if top.dismiss_keyguard_request_for_keyguard()
                    && self.display_states.lock()
                        .get(&id).expect("allocated display state").keyguard_showing {
                    self.display_states.lock()
                        .get_mut(&id).expect("allocated display state").keyguard_going_away = true;
                } else if top.can_show_when_locked_for_keyguard()? {
                    self.display_states.lock()
                        .get_mut(&id).expect("allocated display state").top_occludes_activity = Some(top.clone());
                }
                top.clear_dismiss_keyguard_request_for_keyguard();
                let (occludes, dismissing) = {
                    let states = self.display_states.lock();
                    let state = states.get(&id).expect("allocated display state");
                    (state.top_occludes_activity.is_some(), state.dismissing_keyguard_activity.clone())
                };
                occluded_by_activity = occludes;
                if !occludes {
                    if let Some(dismissing) = dismissing.as_ref() {
                        let running = task.as_ref().expect("top selected from task").top_running_activity_for_result()?;
                        if Self::same_activity(running.as_ref(), Some(dismissing)) {
                            occluded_by_activity = self.can_show_while_occluded(service, true, false)?;
                        }
                    }
                }
                if id != 0 {
                    // Java |= evaluates this RHS even if the existing value is true.
                    let insecure = display.can_show_with_insecure_keyguard()?
                        && self.can_dismiss_keyguard(service)?;
                    occluded_by_activity |= insecure;
                }
            }
            let showing_dream = display.policy_showing_dream()?
                && top.as_ref().map_or(false, |top| top.activity_type() == 5);
            let (occluded, showing, aod, going_away, request_dismiss, occluder, turn) = {
                let mut states = self.display_states.lock();
                let state = states.get_mut(&id).expect("allocated display state");
                state.showing_dream = showing_dream;
                state.keyguard_occluded = showing_dream || occluded_by_activity;
                state.request_dismiss_keyguard = !Self::same_activity(last_dismiss.as_ref(),
                    state.dismissing_keyguard_activity.as_ref()) && !state.keyguard_occluded
                    && !state.keyguard_going_away && state.dismissing_keyguard_activity.is_some();
                (state.keyguard_occluded, state.keyguard_showing, state.aod_showing,
                    state.keyguard_going_away, state.request_dismiss_keyguard,
                    state.top_occludes_activity.clone(), state.top_turn_screen_on_activity.clone())
            };
            if occluded && showing && !display.is_sleeping_for_keyguard()
                && !top.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.fills_parent_for_keyguard()?
                && !display.has_wallpaper_target_for_keyguard()? {
                display.request_wallpaper_layout_for_keyguard();
            }
            if !Self::same_activity(turn.as_ref(), last_turn.as_ref()) && turn.is_some()
                && !self.required_window_manager()?.power_interactive_for_keyguard()?
                && (request_dismiss || occluded_by_activity) {
                service.wake_up_for_launch("handleTurnScreenOn")?;
                turn.as_ref().expect("original nonnull turn guard")
                    .set_current_launch_can_turn_screen_on_for_keyguard(false);
            }
            let mut changed = false;
            if last_occluded != occluded {
                if id == 0 {
                    use native_framework::native_event_log_client::{EventItem, write_event_array};
                    let _ = write_event_array(30067, Some(&[EventItem::Int32(id),
                        EventItem::Int32(i32::from(showing)), EventItem::Int32(i32::from(aod)),
                        EventItem::Int32(i32::from(going_away)), EventItem::Int32(i32::from(occluded)),
                        EventItem::String("updateVisibility")]));
                }
                self.handle_occluded_changed(service, id, occluder.as_ref())?;
                changed = true;
            } else if !last_going_away && going_away {
                self.handle_going_away_changed(service, display.as_ref())?;
                changed = true;
            }
            if changed && top.is_some() && (occluded || going_away) {
                display.collect_keyguard_activity(top.clone().expect("original top guard"))?;
            }
            // Original outer loop observes the live flag after updateVisibility returns.
            if self.display_states.lock()
                .get(&id).expect("allocated display state").request_dismiss_keyguard {
                self.handle_dismiss_keyguard(service, id)?;
            }
        }
        Ok(())
    }
    fn same_activity(left: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
        right: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => std::ptr::eq(Arc::as_ptr(left).cast::<()>(),
                Arc::as_ptr(right).cast::<()>()),
            _ => false,
        }
    }
    fn handle_occluded_changed(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority, id: i32,
        top: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>) -> Result<(), CallbackFailure> {
        if id != 0 { return self.update_keyguard_sleep_token(service, id); }
        let controller = service.get_transition_controller();
        let occluded = self.is_display_occluded(id);
        let perform = self.is_keyguard_locked(id);
        let execute = perform && !controller.is_collecting();
        let wm = self.required_window_manager()?;
        wm.on_keyguard_occluded_changed(occluded)?;
        service.defer_window_layout_for_launch()?;
        let result = (|| {
            if self.is_keyguard_locked(id) {
                self.required_root()?.default_keyguard_display()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .request_occlusion_transition(occluded, top)?;
            } else if controller.in_transition() {
                let policy = wm.clone();
                controller.validate_after_transitions(Arc::new(move || policy.apply_keyguard_occlusion_change()));
            } else { wm.apply_keyguard_occlusion_change()?; }
            self.update_keyguard_sleep_token(service, id)?;
            if perform && execute { wm.execute_app_transition_for_keyguard()?; }
            Ok(())
        })();
        // Java finally replaces an earlier failure if continuation itself fails.
        service.continue_window_layout_for_launch()?;
        result
    }
    fn handle_going_away_changed(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        display: &dyn ActivityTaskKeyguardDisplay) -> Result<(), CallbackFailure> {
        service.defer_window_layout_for_launch()?;
        let result = (|| {
            display.request_going_away_transition()?;
            self.update_keyguard_sleep_tokens(service)?;
            self.required_window_manager()?.execute_app_transition_for_keyguard()
        })();
        service.continue_window_layout_for_launch()?;
        result
    }
    fn handle_dismiss_keyguard(&self, service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority, id: i32)
        -> Result<(), CallbackFailure> {
        let wm = self.required_window_manager()?;
        if !wm.keyguard_secure_for_visibility(service.current_user_id_for_keyguard()?)? { return Ok(()); }
        wm.dismiss_keyguard_for_activity()?;
        self.display_states.lock()
            .get_or_insert_default(id).dismissal_requested = true;
        let display = self.required_root()?.default_keyguard_display()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let showing = self.display_states.lock()
            .get(&id).expect("allocated display state").keyguard_showing;
        if showing && self.can_dismiss_keyguard(service)? && display.contains_unocclude_transition()? {
            wm.execute_app_transition_for_keyguard()?;
        }
        Ok(())
    }
    pub(in crate::native_activity_task_manager) fn is_keyguard_showing(&self, display_id: i32) -> bool {
        let mut states = self.display_states.lock();
        let state = states.get_or_insert_default(display_id);
        state.keyguard_showing && !state.keyguard_going_away && !state.keyguard_occluded
    }
    pub(in crate::native_activity_task_manager) fn is_keyguard_locked(&self, display_id: i32) -> bool {
        let mut states = self.display_states.lock();
        let state = states.get_or_insert_default(display_id);
        state.keyguard_showing && !state.keyguard_going_away
    }
    pub(in crate::native_activity_task_manager) fn top_activity_occludes_keyguard(&self, display_id: i32,
        activity: &dyn crate::native_activity_task_manager::ActivityTaskStarterRecord) -> bool {
        let mut states = self.display_states.lock();
        states.get_or_insert_default(display_id).top_occludes_activity.as_ref()
            .map_or(false, |top| std::ptr::eq(Arc::as_ptr(top).cast::<()>(),
                (activity as *const dyn crate::native_activity_task_manager::ActivityTaskStarterRecord).cast::<()>()))
    }
    pub(in crate::native_activity_task_manager) fn is_display_occluded(&self, display_id: i32) -> bool {
        self.display_states.lock()
            .get_or_insert_default(display_id).keyguard_occluded
    }
    pub(in crate::native_activity_task_manager) fn occlusion_for_wake(&self, display_id: i32)
        -> Result<(bool, Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>>), CallbackFailure> {
        let (occluded, activity) = {
            let mut states = self.display_states.lock();
            let state = states.get_or_insert_default(display_id);
            (state.keyguard_occluded, state.top_occludes_activity.clone())
        };
        let task = match activity {
            Some(activity) => activity.task()?.map(|task| task.transition_participant()).transpose()?,
            None => None,
        };
        Ok((occluded, task))
    }
    pub(in crate::native_activity_task_manager) fn is_keyguard_or_aod_showing(&self, display_id: i32) -> bool {
        let mut states = self.display_states.lock();
        let state = states.get_or_insert_default(display_id);
        (state.keyguard_showing || state.aod_showing) && !state.keyguard_going_away
            && !state.keyguard_occluded
    }
    pub(in crate::native_activity_task_manager) fn is_aod_showing(&self, display_id: i32) -> bool {
        self.display_states.lock()
            .get_or_insert_default(display_id).aod_showing
    }
    pub(in crate::native_activity_task_manager) fn is_showing_dream(&self) -> bool {
        self.display_states.lock()
            .get_or_insert_default(0).showing_dream
    }
    pub(in crate::native_activity_task_manager) fn is_keyguard_going_away(&self, display_id: i32) -> bool {
        let mut states = self.display_states.lock();
        // getDisplayState allocates this original per-display entry lazily.
        let state = states.get_or_insert_default(display_id);
        state.keyguard_going_away && state.keyguard_showing
    }

    fn set_window_manager(&self, window_manager: Arc<dyn ActivityTaskWindowManager>,
        root: Option<Arc<dyn ActivityTaskRootWindowManager>>) {
        let old_wm = self.window_manager.lock()
            .unwrap_or_else(|error| error.into_inner()).replace(window_manager);
        drop(old_wm);
        let old_root = std::mem::replace(&mut *self.root_window_container.lock()
            .unwrap_or_else(|error| error.into_inner()), root);
        drop(old_root);
    }
}

/// The order of LaunchParamsController's default modifiers is observable when launches begin.
#[allow(dead_code)]
enum LaunchParamsModifier {
    Task,
    DesktopMode,
}

#[allow(dead_code)]
struct LaunchParamsController {
    modifiers: Vec<LaunchParamsModifier>,
    #[cfg(target_os = "android")]
    persister: Arc<LaunchParamsPersister>,
}

#[cfg(target_os = "android")]
impl LaunchParamsController {
    #[allow(clippy::too_many_arguments)] // Original calculate inputs, not replacement defaults.
    fn calculate(&self, service: &ActivityTaskManagerAuthority,
        guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        task: Option<&Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTask>>,
        activity: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        request: Option<crate::native_activity_task_manager::launch_params::LaunchRequest>, phase: crate::native_activity_task_manager::launch_params::Phase)
        -> Result<crate::native_activity_task_manager::launch_params::LaunchParams, CallbackFailure> {
        use crate::native_activity_task_manager::launch_params::{LaunchParams, ModifierResult, Phase};
        let root = service.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "LaunchParamsController.mRootWindowContainer is null")))?;
        let mut result = LaunchParams::default();
        let identity = if let Some(task) = task { Some(task.persistence_identity()?) }
            else if let Some(activity) = activity {
                Some(activity.launch_params_persistence_identity()?)
            } else { None };
        if let Some((name, user, affinity)) = identity {
            if let Some(persisted) = self.persister.get_launch_params(guard, name.as_ref(),
                user, affinity.as_deref()) {
                // End the persister's extra storage borrow before the live Root lookup.
                result.preferred_area = root.launch_area_for_display_unique_id(
                    persisted.display_unique_id.as_deref())?;
                result.windowing_mode = persisted.windowing_mode;
                result.bounds = persisted.bounds;
            }
        }
        for modifier in self.modifiers.iter().rev() {
            let next = match modifier {
                LaunchParamsModifier::Task => root.calculate_task_launch_params(task, activity,
                    options, request, phase, &result)?,
                LaunchParamsModifier::DesktopMode => {
                    // Original Desktop modifier skips null Task, non-bounds phases, then
                    // non-standard Task *before* querying configuration or writing output.
                    let Some(task) = task else { continue; };
                    if phase != Phase::Bounds || task.activity_type() != 1
                        || !result.bounds.is_empty() { continue; }
                    // The non-Home branch requires the Desktop class's original static width/
                    // height initializer. Do not fabricate dimensions for an unpaired class.
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "DesktopModeLaunchParamsModifier static default dimensions not paired")));
                }
            };
            match next {
                ModifierResult::Skip => (),
                ModifierResult::Done(value) => return Ok(value),
                ModifierResult::Continue(value) => result = value,
            }
        }
        if activity.map_or(false, |activity| activity.has_requested_vr_component()) {
            result.preferred_area = Some(root.launch_area_for_display_id(0)?);
        } else {
            let display = service.vr_2d_display_id.load(std::sync::atomic::Ordering::Relaxed);
            if display != -1 { result.preferred_area = Some(root.launch_area_for_display_id(display)?); }
        }
        Ok(result)
    }
}

/// `RunningTasks`' separate scratch ordering is owned by TaskSupervisor, not TaskHierarchy.
#[allow(dead_code)]
#[derive(Default)]
struct RunningTasks {
    sorted: Vec<TaskHandle>,
    visible: Vec<TaskHandle>,
    invisible: Vec<TaskHandle>,
    focused: Vec<TaskHandle>,
    calling_uid: i32,
    user_id: i32,
    cross_user: bool,
    profile_ids: BTreeSet<i32>,
    allowed: bool,
    filter_only_visible_recents: bool,
    keep_intent_extra: bool,
}

#[cfg(target_os = "android")]
#[allow(dead_code)] // Original wait-for-launch entry producer is outside internal Home.
struct ActivityLaunchWaitResult {
    result: i32,
    timeout: bool,
    who: Option<native_framework::native_intent::ComponentName>,
    total_time: i64,
    launch_state: i32,
}
#[cfg(target_os = "android")]
struct ActivityLaunchWaitInfo {
    result: Arc<Mutex<ActivityLaunchWaitResult>>,
    target: native_framework::native_intent::ComponentName,
    launching: Arc<crate::native_activity_task_manager::launch_observer::LaunchingState>,
}

#[allow(dead_code)]
#[cfg(target_os = "android")]
struct MultiWindowModeDispatcher;
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<Arc<ActivityTaskSupervisor>>
    for MultiWindowModeDispatcher {
    fn dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) {
        self.try_dispatch(supervisor).expect("Supervisor multi-window callback failed");
    }
    fn try_dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) -> Result<(), CallbackFailure> {
        let service = supervisor.service_for_sleep()?;
        let _global = service.global_lock.enter_monitor();
        let count = supervisor.multi_window_mode_changed_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            // remove before invoke, as the original Handler. Callback failure keeps earlier slots.
            let activity = supervisor.multi_window_mode_changed_activities.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).remove(index);
            activity.update_multi_window_mode()?;
        }
        Ok(())
    }
}

pub(in crate::native_activity_task_manager) struct ActivityTaskSupervisor {
    /// Java mService is this ATMS, not a second boot-state authority.
    #[cfg(target_os = "android")]
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    handler: Handler,
    #[cfg(target_os = "android")]
    multi_window_mode_changed_activities: Mutex<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    _running_tasks: RunningTasks,
    pub(in crate::native_activity_task_manager) metrics_logger: Arc<ActivityMetricsLogger>,
    keyguard_controller: Arc<KeyguardController>,
    #[cfg(target_os = "android")]
    window_manager: Mutex<Option<Arc<dyn ActivityTaskWindowManager>>>,
    #[cfg(target_os = "android")]
    persister_queue: Arc<PersisterQueue>,
    #[cfg(target_os = "android")]
    launch_params_persister: Arc<LaunchParamsPersister>,
    launch_params_controller: LaunchParamsController,
    root_window_container: Mutex<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowContainer>>>,
    /// Java mDeferResumeCount belongs to this Supervisor. The ATMS global monitor serializes
    /// callers; this short storage lock must not be held across WMS Task callbacks.
    defer_resume_count: Mutex<i32>,
    /// Original Supervisor members, serialized by ATMS.mGlobalLock. They retain the
    /// actual Record, not its Binder token or an ATMS-owned duplicate top slot.
    #[cfg(target_os = "android")]
    top_resumed_activity: Mutex<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    #[cfg(target_os = "android")]
    top_resumed_activity_waiting_for_prev: Mutex<bool>,
    /// API-34 mCurTaskIdForUser is distinct from RecentTasks' persisted-ID set and Root tasks.
    #[cfg(target_os = "android")]
    cur_task_id_for_user: Mutex<BTreeMap<i32, i32>>,
    #[cfg(target_os = "android")]
    recent_tasks: Mutex<Option<Arc<RecentTasksState>>>,
    #[cfg(target_os = "android")]
    system_chooser_activity: Mutex<Option<native_framework::native_intent::ComponentName>>,
    /// Original mVirtualDeviceManager, lazily retaining the same Context-cached manager.
    #[cfg(target_os = "android")]
    virtual_device_manager: Mutex<Option<Arc<native_framework::native_activity_thread_runtime::
        NativeContextVirtualDeviceManager>>>,
    #[cfg(target_os = "android")]
    user_leaving: Mutex<bool>,
    /// Original mStoppingActivities; references are the same WMS ActivityRecords.
    #[cfg(target_os = "android")]
    stopping_activities: Mutex<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    #[cfg(target_os = "android")]
    no_animation_activities: Mutex<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    #[cfg(target_os = "android")]
    no_history_activities: Mutex<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    #[cfg(target_os = "android")]
    finishing_activities: Mutex<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    /// Original mStartingUsers, initially empty. A migrated Root.switchUser must
    /// append the same AMS UserState allocation, not an ID/generation surrogate.
    /// That non-empty UserState/finishUserSwitch path is not yet paired.
    #[cfg(target_os = "android")]
    starting_users: Mutex<Vec<Arc<dyn std::any::Any + Send + Sync>>>,
    #[cfg(target_os = "android")]
    app_visibilities_changed_since_last_pause: Mutex<bool>,
    #[cfg(target_os = "android")]
    waiting_activity_launched: Mutex<Vec<Arc<ActivityLaunchWaitInfo>>>,
    #[cfg(target_os = "android")]
    activity_state_changed_processes: Mutex<Vec<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>>,
    #[cfg(target_os = "android")]
    visibility_transaction_depth: Mutex<i32>,
    #[cfg(target_os = "android")]
    defer_root_visibility_update: Mutex<bool>,
    #[cfg(target_os = "android")]
    power_manager: Mutex<Option<native_framework::native_activity_thread_runtime::NativeContextPowerManager>>,
    #[cfg(target_os = "android")]
    going_to_sleep_wake_lock: Mutex<Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>>>,
    #[cfg(target_os = "android")]
    launching_activity_wake_lock: Mutex<Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>>>,
    #[cfg(target_os = "android")]
    launch_timeout_millis: i32,
    #[cfg(target_os = "android")]
    sleep_timeout_millis: i32,
}

#[cfg(target_os = "android")]
struct LaunchWakeLockTimeout;

#[cfg(target_os = "android")]
struct SleepTimeout;

#[cfg(target_os = "android")]
struct StartHomeMessage {
    supervisor: Arc<ActivityTaskSupervisor>,
    reason: String,
}

#[cfg(target_os = "android")]
struct StartHomeMessageDispatcher;

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<StartHomeMessage>
    for StartHomeMessageDispatcher {
    fn dispatch(&self, event: StartHomeMessage) {
        self.try_dispatch(event).expect("TaskSupervisor START_HOME_MSG failed");
    }
    fn try_dispatch(&self, event: StartHomeMessage) -> Result<(), CallbackFailure> {
        let service = event.supervisor.service_for_sleep()?;
        let _global = service.global_lock.enter_monitor();
        event.supervisor.handler.remove_messages(216);
        event.supervisor.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .start_home_on_empty_displays_for_launch(&event.reason)
    }
}

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<Arc<ActivityTaskSupervisor>> for SleepTimeout {
    fn dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) {
        self.try_dispatch(supervisor).expect("Supervisor sleep timeout callback failed");
    }
    fn try_dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) -> Result<(), CallbackFailure> {
        let service = supervisor.service_for_sleep()?;
        let _global = service.global_lock.enter_monitor();
        if service.is_sleeping() || service.is_shutting_down_for_resume()? {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "ActivityTaskManager", "Sleep timeout!  Sleeping now.");
            supervisor.check_ready_for_sleep(false)?;
        }
        Ok(())
    }
}

#[cfg(target_os = "android")]
struct ResumeTopActivities;

#[cfg(target_os = "android")]
struct ActivityIdleMessage {
    supervisor: Arc<ActivityTaskSupervisor>,
    service: Arc<ActivityTaskManagerAuthority>,
    record: Option<Arc<dyn ActivityIdleRecord>>,
    from_timeout: bool,
}

#[cfg(target_os = "android")]
struct ActivityIdleMessageDispatcher;

#[cfg(target_os = "android")]
struct TopResumedLossTimeout {
    supervisor: Arc<ActivityTaskSupervisor>,
    service: Arc<ActivityTaskManagerAuthority>,
    record: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
}
#[cfg(target_os = "android")]
struct TopResumedLossTimeoutDispatcher;
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime_owner::TypedEventDispatcher<Arc<TopResumedLossTimeout>>
    for TopResumedLossTimeoutDispatcher {
    fn dispatch(&self, event: Arc<TopResumedLossTimeout>) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: Arc<TopResumedLossTimeout>)
        -> Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        Self::handle(&event).map_err(|failure| unsafe {
            native_framework::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle()) })
    }
}
#[cfg(target_os = "android")]
impl TopResumedLossTimeoutDispatcher {
    fn handle(event: &TopResumedLossTimeout) -> Result<(), CallbackFailure> {
        let _global = event.service.global_lock.enter_monitor();
        let name = event.record.top_resumed_record_string()?;
        native_framework::native_log_output::warning_record(
            native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
            &format!("Activity top resumed state loss timeout for {name}"));
        if let Some(process) = event.record.window_process() {
            let time = event.record.top_resumed_state_loss_time();
            let message = format!("top state loss for {}", event.record.top_resumed_record_string()?);
            event.service.log_app_too_slow(Some(&process), time, &message);
        }
        event.supervisor.handle_top_resumed_state_released()
    }
}

#[cfg(target_os = "android")]
struct ProcessStoppingMessage {
    supervisor: Arc<ActivityTaskSupervisor>,
    service: Arc<ActivityTaskManagerAuthority>,
}

#[cfg(target_os = "android")]
struct ProcessStoppingDispatcher;

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<ProcessStoppingMessage>
    for ProcessStoppingDispatcher {
    fn dispatch(&self, event: ProcessStoppingMessage) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: ProcessStoppingMessage) -> Result<(), CallbackFailure> {
        let _global = event.service.global_lock.enter_monitor();
        event.supervisor.process_stopping_and_finishing_activities(None, false, "transit")
    }
}

#[cfg(target_os = "android")]
struct RecheckStoppingDispatcher;

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<ProcessStoppingMessage>
    for RecheckStoppingDispatcher {
    fn dispatch(&self, event: ProcessStoppingMessage) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: ProcessStoppingMessage) -> Result<(), CallbackFailure> {
        let _global = event.service.global_lock.enter_monitor();
        event.supervisor.schedule_process_stopping_and_finishing_if_needed()
    }
}

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<ActivityIdleMessage>
    for ActivityIdleMessageDispatcher {
    fn dispatch(&self, event: ActivityIdleMessage) {
        if let Err(failure) = self.try_dispatch(event) { std::panic::panic_any(failure); }
    }
    fn try_dispatch(&self, event: ActivityIdleMessage) -> Result<(), CallbackFailure> {
        let _global = event.service.global_lock.enter_monitor();
        event.supervisor.activity_idle_internal(event.record, event.from_timeout,
            event.from_timeout, None)
    }
}

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<Arc<ActivityTaskSupervisor>>
    for ResumeTopActivities {
    fn dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) {
        self.try_dispatch(supervisor).expect("Supervisor resume-top callback failed");
    }
    fn try_dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) -> Result<(), CallbackFailure> {
        let service = supervisor.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "TaskSupervisor.mService released")))?;
        let _global = service.global_lock.enter_monitor();
        let root = service.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.resume_focused_tasks_top_activities(None, None, None, false)?;
        Ok(())
    }
}

#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime::TypedEventDispatcher<Arc<ActivityTaskSupervisor>>
    for LaunchWakeLockTimeout {
    fn dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>) {
        self.try_dispatch(supervisor).expect("Supervisor launch timeout callback failed");
    }

    fn try_dispatch(&self, supervisor: Arc<ActivityTaskSupervisor>)
        -> Result<(), CallbackFailure> {
        let service = supervisor.service.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).upgrade()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "TaskSupervisor.mService released")))?;
        let _global = service.global_lock.enter_monitor();
        let lock = supervisor.launching_wake_lock()?;
        if lock.is_held() {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                "Launch timeout has expired, giving up wake lock!");
            lock.release()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }
}

impl ActivityTaskSupervisor {
    #[cfg(target_os = "android")]
    fn device_id_for_launch_display(&self, display_id: i32) -> Result<i32, CallbackFailure> {
        if display_id == 0 || display_id == -1 { return Ok(0); }
        let service = self.service_for_sleep()?;
        let mut manager = self.virtual_device_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if manager.is_none() {
            // Read the actual ATMS onSystemReady feature, not a new PM query at launch.
            let has_feature = service.system_ready.snapshot().map_err(|detail|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail)))?
                .has_companion_device_setup_feature;
            if has_feature {
                manager = service.context.virtual_device_manager()?;
                let old = std::mem::replace(&mut *self.virtual_device_manager.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner), manager.clone());
                drop(old);
            }
            if manager.is_none() { return Ok(0); }
        }
        manager.expect("nonnull manager after original nullable guard")
            .get_device_id_for_display_id(display_id)
    }

    /// Original Home-process assignment: enqueue before committing the strong mHomeProcess.
    #[cfg(target_os = "android")]
    pub fn update_home_process_for_launch(&self,
        process: Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>)
        -> Result<(), CallbackFailure> {
        let Some(process) = process else { return Ok(()); };
        let service = self.service_for_sleep()?;
        let same = service.home_process.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map_or(false, |home| Arc::ptr_eq(home, &process));
        if same { return Ok(()); }
        service.supervisor.schedule_start_home("homeChanged")?;
        service.set_home_process(process);
        Ok(())
    }

    /// Original scheduleStartHome: keep the first queued reason and use the Supervisor's
    /// existing Handler. The event roots this same Supervisor only until dispatch/recycling.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn schedule_start_home(self: &Arc<Self>, reason: &str)
        -> Result<(), CallbackFailure> {
        if !self.handler.has_messages(216, None) {
            let event = StartHomeMessage { supervisor: Arc::clone(self),
                reason: reason.to_owned() };
            // This escaping view binds the original inner Handler's enclosing Supervisor
            // through dispatch and recycling, not a resident strong back-reference.
            let handler = unsafe {
                let raw = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                    self.handler.clone().into_owned_native_handle(),
                    native_framework::native_application_abi::SourceLease::Rust(
                        event.supervisor.clone()));
                native_framework::native_handler_runtime::Handler::from_owned_native_handle(raw)
            };
            match handler.typed(Arc::new(StartHomeMessageDispatcher)).send(event,
                native_framework::native_handler_runtime::MessageOptions {
                    what: 216, ..Default::default() }) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
                Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) =>
                    return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    /// Original reportResumedActivityLocked, with normal-only visibility/transition suffix.
    #[cfg(target_os = "android")]
    pub fn report_resumed_activity_for_launch(&self,
        activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<bool, CallbackFailure> {
        self.remove_stopping_activity(&activity);
        let task = activity.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root_task = task.root_task()?;
        if !root_task.all_resumed_complete_in_display_area_for_launch()? { return Ok(false); }
        let root = self.root_window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.ensure_activities_visible_after_resume_for_launch()?;
        root.execute_app_transitions_for_launch()?;
        Ok(true)
    }

    /// Same constructor-cached PowerManager, original uptime/reason/details argument order.
    #[cfg(target_os = "android")]
    pub fn wake_up_for_launch(&self, reason: &str) -> Result<(), CallbackFailure> {
        let manager = self.power_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.wake_up(native_framework::native_handler_runtime::uptime_millis() as i64,
            2, &format!("android.server.am:TURN_ON:{reason}"))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    /// Original realStart prefix, same-owner publication and remote-only retry/resume.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn real_start_activity_locked(&self, guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        process: &Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>, mut and_resume: bool,
        check_configuration: bool) -> Result<bool, CallbackFailure> {
        let root = self.root_window_container()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !root.all_paused_activities_complete_for_launch()? { return Ok(false); }
        let task = activity.task()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root_task = Arc::clone(&task).root_task()?;
        self.begin_defer_resume(guard);
        // Java places pauseConfigurationDispatch outside the try. Neither primitive throws.
        process.pause_configuration_dispatch();
        let result = (|| -> Result<bool, CallbackFailure> {
            activity.start_freezing_screen_for_launch(process, 0)?;
            Arc::clone(activity).start_launch_ticking()?;
            activity.set_last_launch_time_for_launch(
                native_framework::native_handler_runtime::uptime_millis() as i64);
            Arc::clone(activity).set_launch_process(Arc::clone(process))?;
            if and_resume && !activity.can_resume_by_compat_for_launch()? { and_resume = false; }
            Arc::clone(activity).notify_unknown_visibility_launched()?;
            if check_configuration {
                let service = self.service_for_sleep()?;
                let root = service.lock_state().map_err(CallbackFailure::new)?
                    .root_window_container.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                root.ensure_visibility_and_config_for_start(activity)?;
            }
            if activity.check_keyguard_visibility_for_launch()?
                && activity.allow_move_to_front_for_launch() {
                Arc::clone(activity).set_visibility_for_launch(true)?;
            }
            let service = self.service_for_sleep()?;
            if activity.user_id_for_resume() != process.info().user_id {
                // Preserve the actual original mismatch gate, rather than fabricating a
                // Java ProcessRecord/WindowProcessController string from Rust Debug.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "realStartActivity user-ID mismatch WTF object formatting is not paired")));
            }
            let controller = if process.has_ever_launched_activity() { None }
                else { Some(service.activity_client_controller_binder.clone()) };
            activity.increment_launch_count_for_launch();
            let auth = task.lock_task_auth_for_launch()?;
            if matches!(auth, crate::native_activity_task_manager::LockTaskAuth::Launchable | crate::native_activity_task_manager::LockTaskAuth::LaunchablePrivileged)
                || (auth == crate::native_activity_task_manager::LockTaskAuth::Allowlisted
                    && service.lock_task_mode_state() == crate::native_activity_task_manager::LockTaskModeState::Locked) {
                // Never convert the actual WMS Task into the old numeric TaskHandle model.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "LockTaskController.startLockTaskMode actual launch Task is not paired")));
            }
            let sent = (|| -> Result<(), CallbackFailure> {
                let thread = process.application_thread().map_err(CallbackFailure::new)?
                    .ok_or_else(native_framework::native_binder_death::remote_exception::
                        new_exception_without_message)?;
                let lists = activity.pending_lists_for_launch(and_resume);
                activity.log_restart_activity_for_launch(&task)?;
                if activity.activity_type() == 2 {
                    let bottom = task.bottom_most_activity_for_launch()?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    self.update_home_process_for_launch(bottom.window_process())?;
                }
                let package = service.package_manager_internal_locked()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let component = activity.intent_component()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                package.notify_package_use(component.package_name(), 0)?;
                activity.clear_force_new_config_for_launch();
                service.app_warnings.on_start_activity(activity)?;
                let process_configuration = process.prepare_configuration_for_launching_activity()?;
                let merged = activity.prepare_reported_configuration_for_launch(&process_configuration)?;
                self.log_if_transaction_too_large(activity)?;
                activity.dispatch_pending_task_fragment_info_for_launch()?;
                self.schedule_activity_launch(activity, &task, process, &thread, &merged,
                    lists, controller, and_resume)?;
                let global = service.global_configuration_for_record()?;
                if process_configuration.seq > global.seq {
                    process.set_last_reported_configuration_after_launch(&process_configuration);
                }
                if process.info().application_private_flags & 0x0000_0002 != 0
                    && service.lock_state().map_err(CallbackFailure::new)?.system_ready.has_heavy_weight_feature
                    && process.info().process_name == process.info().package_name {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "realStartActivity setHeavyWeightProcess positive branch is not paired")));
                }
                Ok(())
            })();
            match sent {
                Ok(()) => Ok(true),
                Err(failure) if native_framework::native_binder_death::
                    is_remote_callback_failure(&failure) => {
                    if activity.launch_failed_for_launch() {
                        let component = activity.intent_component()?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let message = format!("Second failure launching {}, giving up",
                            component.flatten_to_short_string());
                        let readout = native_throwable_sdk::borrowed_readout(&failure)
                            .ok_or_else(|| failure.clone())?;
                        let tag = "ActivityTaskManager".to_utf16_vec();
                        let text = message.to_utf16_vec();
                        unsafe { native_framework::native_log_output::write_exception_utf16(
                            3, 6, &tag, &text, readout) }
                            .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                        process.app_died_for_launch("2nd-crash")?;
                        Arc::clone(activity).finish_if_possible("2nd-crash", false)?;
                        Ok(false)
                    } else {
                        activity.set_launch_failed_for_launch(true);
                        Arc::clone(activity).detach_from_process_after_launch_failure()?;
                        Err(failure)
                    }
                }
                Err(failure) => Err(failure),
            }
        })();
        self.end_defer_resume(guard);
        process.resume_configuration_dispatch();
        if !result? { return Ok(false); }
        activity.set_launch_failed_for_launch(false);
        if and_resume && self.ready_to_resume(guard) {
            Arc::clone(&root_task).minimal_resume_activity_for_launch(activity)?;
        } else {
            Arc::clone(activity).set_paused_after_launch()?;
            root.execute_app_transitions_for_launch()?;
        }
        let service = self.service_for_sleep()?;
        let top_state = service.lock_state().map_err(CallbackFailure::new)?.top_process_state;
        process.on_start_activity(top_state, &activity.activity_info())?;
        let manager_root = service.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if manager_root.is_top_display_focused_root_task_for_start(&root_task)? {
            service.activity_start_controller.start_setup_activity()?;
        }
        if let Some(app) = activity.window_process() {
            app.update_service_connection_activities()?;
        }
        Ok(true)
    }

    #[cfg(target_os = "android")]
    fn log_if_transaction_too_large(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        let intent = activity.intent_reference();
        let extras_size = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .extras.as_ref().map_or(0, |extras| extras.parcelled_data_size_for_launch());
        let icicle_size = activity.saved_state_for_launch().as_ref()
            .map_or(0, |state| state.parcelled_data_size_for_launch());
        if extras_size.wrapping_add(icicle_size) > 200_000 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Transaction too large original Intent.toString logging is not paired")));
        }
        Ok(())
    }

    /// realStartActivity's same-owner launch-item construction and actual remote scheduling.
    /// Configuration and options writes made earlier are never rolled back by a later writer
    /// or IPC failure. The caller supplies the controller already chosen before launchCount.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)] // Original realStart inputs, not a new scheduling authority.
    pub(in crate::native_activity_task_manager) fn schedule_activity_launch(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>,
        process: &Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>,
        thread: &binder::SpIBinder,
        merged: &native_framework::native_configuration::MergedConfiguration,
        lists: (
            Option<Vec<Option<Arc<native_framework::native_application_thread_client::
                launch_activity_transport::ActivityResultInfo>>>>,
            Option<Vec<Option<Arc<native_framework::native_application_thread_client::
                launch_activity_transport::ReferrerIntent>>>>),
        controller: Option<binder::SpIBinder>, and_resume: bool) -> Result<(), CallbackFailure> {
        use native_framework::native_application_thread_client::{self as client,
            launch_activity_transport::LaunchActivityData};
        use native_framework::native_configuration::ConfigurationReference;
        let is_forward = activity.is_transition_forward_for_launch()?;
        let fragment_token = activity.task_fragment_token_for_launch()?;
        let device_id = self.device_id_for_launch_display(
            activity.display_id_for_process_configuration().map_err(|detail|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail)))?)?;

        // Preserve Java's argument evaluation order. In particular takeOptions precedes
        // ProfilerInfo, so a failed dup/close/copy does not retain the old options field.
        let intent = activity.intent_reference();
        let intent = Arc::new(Mutex::new(intent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()));
        let ident = activity.identity_for_launch();
        let info = Arc::new(activity.activity_info());
        let current_configuration = ConfigurationReference::copy_of(&merged.global_configuration());
        let override_configuration = ConfigurationReference::copy_of(&merged.override_configuration());
        let referrer = activity.filtered_referrer_for_launch()?;
        let voice_interactor = task.voice_interactor_for_launch()?;
        let process_state = process.reported_proc_state_for_launch();
        let state = activity.saved_state_for_launch();
        let persistent_state = activity.persistent_state_for_launch();
        let activity_options = activity.take_options_for_launch()?;
        let profiler_info = process.create_profiler_info_for_launch()?;
        let assist_token = Some(activity.assist_token_for_launch());
        let shareable_activity_token = Some(activity.shareable_token_for_launch());
        let launched_from_bubble = activity.launched_from_bubble_for_launch();
        let launch = LaunchActivityData { intent, ident, info, current_configuration,
            override_configuration, device_id, referrer, voice_interactor, process_state,
            state, persistent_state, pending_results: lists.0, pending_new_intents: lists.1,
            activity_options, is_forward, profiler_info, assist_token,
            activity_client_controller: controller, shareable_activity_token,
            launched_from_bubble, task_fragment_token: fragment_token };
        let fake_focus = if and_resume { activity.should_send_compat_fake_focus_for_launch()? }
            else { false };
        client::schedule_launch_activity(thread, Some(&activity.token_for_launch()),
            &launch, and_resume, fake_focus,
            native_framework::native_application_info_parcel::write_activity_member)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn service_for_sleep(&self) -> Result<Arc<ActivityTaskManagerAuthority>, CallbackFailure> {
        self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "TaskSupervisor.mService released")))
    }

    #[cfg(target_os = "android")]
    fn sleep_wake_lock(&self) -> Result<Arc<native_framework::native_power_manager_client::PowerWakeLock>, CallbackFailure> {
        self.going_to_sleep_wake_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn going_to_sleep(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
        self.handler.remove_messages(203);
        match self.handler.typed(Arc::new(SleepTimeout)).send_delayed(self.clone(),
            self.sleep_timeout_millis.max(0) as u64, MessageOptions { what: 203, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => (),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let sleep = self.sleep_wake_lock()?;
        if !sleep.is_held() {
            sleep.acquire().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            let launch = self.launching_wake_lock()?;
            if launch.is_held() {
                // API-34 VALIDATE_WAKE_LOCK_CALLER is the class constant false.
                launch.release().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                self.handler.remove_messages(204);
            }
        }
        self.root_window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .apply_sleep_tokens(false)?;
        self.check_ready_for_sleep(true)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn come_out_of_sleep_if_needed(&self) -> Result<(), CallbackFailure> {
        self.handler.remove_messages(203);
        let lock = self.sleep_wake_lock()?;
        if lock.is_held() {
            lock.release().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn check_ready_for_sleep(&self, allow_delay: bool) -> Result<(), CallbackFailure> {
        let service = self.service_for_sleep()?;
        let global = service.global_lock.enter_monitor();
        let shutting_down = service.is_shutting_down_for_resume()?;
        if !service.is_sleeping() && !shutting_down { return Ok(()); }
        let root = self.root_window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !root.put_tasks_to_sleep(allow_delay, false)? { return Ok(()); }
        service.end_launch_power_mode(3)?;
        root.rank_task_layers()?;
        self.handler.remove_messages(203);
        let sleep = self.sleep_wake_lock()?;
        if sleep.is_held() {
            sleep.release().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        if shutting_down { global._monitor.notify_all(); }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn contains_stopping_activity_for_sleep(&self, task: &dyn crate::native_activity_task_manager::ActivityTaskStarterTask)
        -> Result<bool, CallbackFailure> {
        let count = self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let activity = self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData, "Stopping Activity index changed")))?;
            if activity.task()?.as_ref().map_or(false, |parent|
                std::ptr::eq(Arc::as_ptr(parent).cast::<()>(), (task as *const dyn crate::native_activity_task_manager::ActivityTaskStarterTask).cast::<()>())) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn schedule_resume_top_activities(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
        if self.handler.has_messages(202, None) { return Ok(()); }
        match self.handler.typed(Arc::new(ResumeTopActivities)).send(Arc::clone(self),
            MessageOptions { what: 202, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn remove_no_history_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        let removed = {
            let mut rows = self.no_history_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            rows.iter().position(|row| std::ptr::eq(Arc::as_ptr(row).cast::<()>(), Arc::as_ptr(activity).cast::<()>())).map(|index| rows.remove(index))
        };
        drop(removed);
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn add_no_history_activity(&self, activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        let mut rows = self.no_history_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !rows.iter().any(|row| std::ptr::eq(Arc::as_ptr(row).cast::<()>(),
            Arc::as_ptr(&activity).cast::<()>())) { rows.push(activity); }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn app_visibilities_changed_since_last_pause(&self) -> bool {
        *self.app_visibilities_changed_since_last_pause.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_app_visibilities_changed_since_last_pause(&self, changed: bool) {
        *self.app_visibilities_changed_since_last_pause.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = changed;
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn add_finishing_activity(&self, activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        let mut rows = self.finishing_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !rows.iter().any(|row| std::ptr::eq(Arc::as_ptr(row).cast::<()>(), Arc::as_ptr(&activity).cast::<()>())) { rows.push(activity); }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn cleanup_activity_for_finish(&self, guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        let removed = {
            let mut rows = self.finishing_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            rows.iter().position(|row| std::ptr::eq(Arc::as_ptr(row).cast::<()>(), Arc::as_ptr(activity).cast::<()>())).map(|index| rows.remove(index))
        };
        drop(removed);
        self.stop_waiting_for_activity_visible(guard, activity)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn remove_idle_timeout_for_finish(&self, object: native_framework::native_handler_runtime::ObjectToken) {
        // This is Handler.removeMessages(int,Object), with the actual non-null
        // Record identity. The shared-handler null-token rejection is unreachable.
        let _ = self.handler.remove_messages_with_token(200, Some(object));
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn contains_stopping_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> bool {
        self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter()
            .any(|old| std::ptr::eq(Arc::as_ptr(old).cast::<()>(), Arc::as_ptr(activity).cast::<()>()))
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn add_stopping_activity(&self, activity: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(activity);
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn stopping_activity_count(&self) -> usize {
        self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Original removeHistoryRecords, under the caller's same ATMS global monitor. Removal
    /// precedes timeout cancellation; no list storage borrow spans Record/Handler callbacks.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn remove_process_history_records(&self,
        process: &Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>) -> Result<(), CallbackFailure> {
        for list in [&self.stopping_activities, &self.finishing_activities, &self.no_history_activities] {
            let count = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev() {
                let record = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if record.window_process().as_ref().map_or(false, |app| Arc::ptr_eq(app, process)) {
                    let removed = list.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(index);
                    drop(removed);
                    record.remove_timeouts_for_process_death()?;
                }
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn process_stopping_and_finishing_activities(self: &Arc<Self>,
        launched_activity: Option<Arc<dyn ActivityIdleRecord>>, process_pausing: bool, reason: &str)
        -> Result<(), CallbackFailure> {
        let service = self.service_for_sleep()?;
        let mut display_swapping = false;
        let mut ready = Vec::new();
        let mut index = 0;
        loop {
            // ArrayList.get occurs at each visit, rather than capturing all stopped
            // records before the original potentially reentrant Record queries.
            let activity = self.stopping_activities.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned();
            let Some(activity) = activity else { break; };
            let animating = activity.animating_for_stopping()?;
            // Java |= evaluates the next display query even after a preceding true.
            display_swapping |= activity.display_swapping_for_stopping()?;
            if (!animating && !display_swapping) || service.is_shutting_down_for_resume()? {
                if !process_pausing && activity.is_pausing_for_stopping() {
                    match launched_activity.as_ref() {
                        Some(record) => self.remove_idle_timeout_for_finish(record.message_object_token()),
                        // Handler.removeMessages(int,null) matches every object. Do
                        // not route this through the SDK's null-token restriction.
                        None => { self.handler.remove_messages(200); }
                    }
                    self.schedule_idle_timeout(launched_activity.clone())?;
                    index += 1;
                    continue;
                }
                ready.push(activity);
                let removed = self.stopping_activities.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).remove(index);
                drop(removed);
            } else { index += 1; }
        }
        if display_swapping {
            use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
            let event = ProcessStoppingMessage { supervisor: self.clone(), service: service.clone() };
            match self.handler.typed(Arc::new(RecheckStoppingDispatcher)).send_delayed(event, 200,
                MessageOptions::default()) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        for activity in &ready {
            activity.clone().process_stopping_from_idle(reason)?;
        }
        // clear precedes all destroy callbacks, and released members are retained
        // by this exact copied list outside the Rust storage borrow.
        let finishing = std::mem::take(&mut *self.finishing_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        let reason = format!("finish-{reason}");
        for activity in &finishing {
            activity.clone().process_finishing_from_idle(&reason)?;
        }
        drop(finishing);
        drop(ready);
        // Keep this caller's ATMS root through the live stop/destroy callbacks, independently
        // of the delayed event's root. This is the original local Arc's normal scope-end drop.
        drop(service);
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn schedule_process_stopping_and_finishing_if_needed(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        if self.stopping_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
            && self.finishing_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Ok(());
        }
        let service = self.service_for_sleep()?;
        let root = service.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if root.all_resumed_activities_idle()? {
            self.schedule_idle()?;
            return Ok(());
        }
        if !self.handler.has_messages(205, None) && root.all_resumed_activities_visible()? {
            use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
            let event = ProcessStoppingMessage { supervisor: self.clone(), service };
            match self.handler.typed(Arc::new(ProcessStoppingDispatcher)).send(event,
                MessageOptions { what: 205, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn schedule_idle(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
        if self.handler.has_messages(201, None) { return Ok(()); }
        let event = ActivityIdleMessage { supervisor: self.clone(), service: self.service_for_sleep()?,
            record: None, from_timeout: false };
        match self.handler.typed(Arc::new(ActivityIdleMessageDispatcher)).send(event,
            MessageOptions { what: 201, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn schedule_idle_timeout(self: &Arc<Self>, record: Option<Arc<dyn ActivityIdleRecord>>)
        -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
        let object_token = record.as_ref().map(|record| record.message_object_token());
        let event = ActivityIdleMessage { supervisor: self.clone(), service: self.service_for_sleep()?,
            record, from_timeout: true };
        match self.handler.typed(Arc::new(ActivityIdleMessageDispatcher)).send_delayed(event, 10_000,
            MessageOptions { what: 200, object_token, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn init_power_management(&self,
        context: &native_framework::native_activity_thread_runtime::NativeApplicationContext)
        -> Result<(), CallbackFailure> {
        let manager = context.power_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let previous = std::mem::replace(&mut *self.power_manager.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), manager.clone());
        drop(previous);
        let manager = manager.ok_or_else(
            native_throwable_sdk::null_pointer_failure)?;
        let sleep = Arc::new(manager.new_wake_lock(1, "ActivityManager-Sleep")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?);
        let previous = self.going_to_sleep_wake_lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(sleep);
        drop(previous);
        let launch = Arc::new(manager.new_wake_lock(1, "*launch*")
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?);
        let previous = self.launching_activity_wake_lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(Arc::clone(&launch));
        drop(previous);
        launch.set_reference_counted(false);
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn launching_wake_lock(&self)
        -> Result<Arc<native_framework::native_power_manager_client::PowerWakeLock>, CallbackFailure> {
        self.launching_activity_wake_lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_launch_source(&self, uid: i32) -> Result<(), CallbackFailure> {
        self.launching_wake_lock()?.set_work_source_uid(Some(uid))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Original realStartActivityLocked acquisition caller is still unpaired.
    pub(in crate::native_activity_task_manager) fn acquire_launch_wake_lock(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
        self.launching_wake_lock()?.acquire()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if !self.handler.has_messages(204, None) {
            // Java Handler clamps a negative signed delay to zero. The class constant
            // retains Build's shared multiplier; it is not re-read during resume.
            match self.handler.typed(Arc::new(LaunchWakeLockTimeout))
                .send_delayed(Arc::clone(self), self.launch_timeout_millis.max(0) as u64,
                    MessageOptions { what: 204, ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => (),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Original Activity idle release caller is outside this frozen service slice.
    pub(in crate::native_activity_task_manager) fn release_launch_wake_lock_if_held(&self) -> Result<(), CallbackFailure> {
        let lock = self.launching_wake_lock()?;
        if lock.is_held() {
            self.handler.remove_messages(204);
            lock.release()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn on_recent_task_added(&self, task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<(), CallbackFailure> {
        task.touch_active_time()
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn on_recent_task_removed(&self, task: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>,
        was_trimmed: bool, kill_process: bool) -> Result<(), CallbackFailure> {
        if was_trimmed {
            let service = self.service_for_sleep()?;
            self.remove_task_by_id(&service, task.launch_task_id(), kill_process, false, "recent-task-trimmed")?;
        }
        task.removed_from_recents()
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn note_process_activity_state_changed_for_rank(&self,
        process: Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>) {
        // rankTaskLayers uses forceBatch=true. Preserve the actual WPC identity,
        // including a queued process that is encountered through several activities.
        let mut processes = self.activity_state_changed_processes.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !processes.iter().any(|existing| Arc::ptr_eq(existing, &process)) {
            processes.push(process);
        }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn on_process_activity_state_changed(&self,
        process: Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>, force_batch: bool)
        -> Result<(), CallbackFailure> {
        let in_visibility_update = *self.visibility_transaction_depth.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) > 0;
        if force_batch || in_visibility_update {
            self.note_process_activity_state_changed_for_rank(process);
            return Ok(());
        }
        process.compute_process_activity_state()
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn activity_visibility_update_deferred(&self) -> bool {
        *self.visibility_transaction_depth.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) > 0
            || *self.defer_root_visibility_update.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_defer_root_visibility_update(&self, defer: bool) {
        *self.defer_root_visibility_update.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = defer;
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn begin_activity_visibility_update(&self) -> Result<(), CallbackFailure> {
        let first = *self.visibility_transaction_depth.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) == 0;
        if first { self.keyguard_controller.update_visibility(self.service_for_sleep()?.as_ref())?; }
        let mut depth = self.visibility_transaction_depth.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *depth = depth.wrapping_add(1);
        Ok(())
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn end_activity_visibility_update(&self) -> Result<(), CallbackFailure> {
        let zero = {
            let mut depth = self.visibility_transaction_depth.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *depth = depth.wrapping_sub(1);
            *depth == 0
        };
        if zero { self.finish_process_activity_state_batch_for_rank()?; }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn schedule_update_multi_window_mode(&self, activities: Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>)
        -> Result<(), CallbackFailure> {
        for activity in activities {
            if activity.attached_to_process()? {
                self.multi_window_mode_changed_activities.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).push(activity);
            }
        }
        // Java posts even when forAllActivities found no attached Record.
        if self.handler.has_messages(214, None) { return Ok(()); }
        let service = self.service_for_sleep()?;
        let owner = service.supervisor.clone();
        let handler = unsafe {
            let raw = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self.handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(owner.clone()));
            native_framework::native_handler_runtime::Handler::from_owned_native_handle(raw)
        };
        match handler.typed(Arc::new(MultiWindowModeDispatcher)).send(owner,
            native_framework::native_handler_runtime::MessageOptions { what: 214, ..Default::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn finish_process_activity_state_batch_for_rank(&self)
        -> Result<(), CallbackFailure> {
        let processes = self.activity_state_changed_processes.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        for process in processes.into_iter().rev() { process.compute_process_activity_state()?; }
        let old = std::mem::take(&mut *self.activity_state_changed_processes.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(old);
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn has_stopping_dream_activity(&self) -> bool {
        let activities = self.stopping_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        activities.iter().any(|activity| activity.activity_type() == 5)
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_user_leaving(&self, leaving: bool) {
        *self.user_leaving.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = leaving;
    }

    pub(in crate::native_activity_task_manager) fn user_leaving(&self) -> bool {
        *self.user_leaving.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn handle_non_resizable_home_task(&self,
        task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>,
        _preferred_mode: i32, preferred_area: &Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>)
        -> Result<(), CallbackFailure> {
        let _secondary_preferred = preferred_area.display_id()? != 0;
        if !matches!(Arc::clone(task).launch_task().activity_type(), 0 | 1) { return Ok(()); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "TaskSupervisor standard-task non-resizable effects are not paired")))
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn report_waiting_activity_launched_for_start(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, result: i32)
        -> Result<(), CallbackFailure> {
        if self.waiting_activity_launched.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() { return Ok(()); }
        if !matches!(result, 2 | 3) { return Ok(()); }
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let guard = service.global_lock.enter_monitor();
        let mut changed = false;
        let count = self.waiting_activity_launched.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let info = self.waiting_activity_launched.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !info.launching.matches_waiting_activity(activity, &info.target)? { continue; }
            info.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).result = result;
            if result == 3 {
                let component = activity.component_for_metrics()?;
                info.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).who = Some(component);
                let removed = {
                    let mut waiting = self.waiting_activity_launched.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if index >= waiting.len() { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
                    waiting.remove(index)
                };
                drop(removed);
                changed = true;
            }
        }
        if changed { guard._monitor.notify_all(); }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn stop_waiting_for_activity_visible(&self, guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        self.report_activity_launched(guard, false, activity, -1, 0)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn report_activity_launched(&self, guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>,
        timeout: bool, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, total_time: i64,
        launch_state: i32) -> Result<(), CallbackFailure> {
        let count = self.waiting_activity_launched.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let mut changed = false;
        for index in (0..count).rev() {
            // The original ArrayList.get is repeated after each callback. The
            // global monitor remains held, but its same-thread reentrancy must
            // not be replaced by a pre-call clone of the entire waiting list.
            let info = self.waiting_activity_launched.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !info.launching.matches_waiting_activity(activity, &info.target)? { continue; }
            info.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).timeout = timeout;
            let component = activity.component_for_metrics()?;
            {
                let mut result = info.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                result.who = Some(component);
                result.total_time = total_time; result.launch_state = launch_state;
            }
            let removed = {
                let mut waiting = self.waiting_activity_launched.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= waiting.len() { return Err(native_throwable_sdk::index_out_of_bounds_failure()); }
                waiting.remove(index)
            };
            drop(removed);
            changed = true;
        }
        if changed { guard._monitor.notify_all(); }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn finish_no_history_activities_for_resume(&self,
        _next: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        if self.no_history_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Ok(());
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "No-history sleep-resume finish/display receiver is not paired")))
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn take_user_leaving(&self) -> bool {
        std::mem::replace(&mut *self.user_leaving.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), false)
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn remove_stopping_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        let removed = {
            let mut rows = self.stopping_activities.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            rows.iter().position(|row| std::ptr::eq(Arc::as_ptr(row).cast::<()>(), Arc::as_ptr(activity).cast::<()>())).map(|index| rows.remove(index))
        };
        drop(removed);
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn kill_task_processes_on_destroyed_if_needed(&self,
        task: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>) -> Result<(), CallbackFailure> {
        let Some(task) = task else { return Ok(()); };
        if !task.kill_processes_on_destroyed()? { return Ok(()); }
        self.complete_deferred_task_removal(task)
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn contains_no_animation_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> bool {
        self.no_animation_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().any(|row| std::ptr::eq(Arc::as_ptr(row).cast::<()>(), Arc::as_ptr(activity).cast::<()>()))
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn remove_no_animation_activity(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) {
        let removed = {
            let mut activities = self.no_animation_activities.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = activities.iter().position(|row| std::ptr::eq(
                Arc::as_ptr(row).cast::<()>(), Arc::as_ptr(activity).cast::<()>()));
            index.map(|index| activities.remove(index))
        };
        drop(removed);
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn clear_no_animation_activities(&self) {
        let old = std::mem::take(&mut *self.no_animation_activities.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(old);
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn layout_task(&self, task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>)
        -> Result<bool, CallbackFailure> {
        let launch_task = Arc::clone(task).launch_task();
        let params = self.calculate_launch_params(Some(&launch_task), Some(activity), options,
            None, crate::native_activity_task_manager::launch_params::Phase::Bounds)?;
        if params.is_empty() { return Ok(false); }
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "TaskSupervisor.mService released")))?;
        service.defer_window_layout_for_launch()?;
        let result = (|| {
            if params.bounds.is_empty() { return Ok(false); }
            if Arc::clone(task).root_task()?.in_multi_window_mode()? {
                task.set_launch_bounds(params.bounds)?;
                Ok(true)
            } else {
                task.set_last_non_fullscreen_bounds(params.bounds);
                Ok(false)
            }
        })();
        // layoutTask defers before the Java try; its finally covers the bounds operations.
        service.continue_window_layout_for_launch()?;
        result
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn calculate_launch_params(&self,
        task: Option<&Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTask>>,
        activity: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
        options: Option<&native_framework::native_activity_options::ActivityOptionsReference>,
        request: Option<crate::native_activity_task_manager::launch_params::LaunchRequest>, phase: crate::native_activity_task_manager::launch_params::Phase)
        -> Result<crate::native_activity_task_manager::launch_params::LaunchParams, CallbackFailure> {
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "TaskSupervisor.mService released")))?;
        let global = service.global_lock.enter_monitor();
        self.launch_params_controller.calculate(&service, &global, task, activity, options,
            request, phase)
    }
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn system_chooser_activity(&self,
        read_config: impl FnOnce() -> Result<String, CallbackFailure>)
        -> Result<Option<native_framework::native_intent::ComponentName>, CallbackFailure> {
        if let Some(component) = self.system_chooser_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(Some(component));
        }
        // getSystemChooserActivity lazily reads mService.mContext; a null unflatten result
        // remains retryable. The original global monitor spans the read and assignment,
        // while the extra Rust field borrow does not survive the resource call.
        let component = native_framework::native_intent::ComponentName::unflatten(&read_config()?);
        let former = {
            let mut field = self.system_chooser_activity.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *field, component.clone())
        };
        drop(former);
        Ok(component)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn get_visible_opaque_activity(&self,
        activities: &[Arc<dyn ActivityTaskOpaqueActivity>],
        starting: Option<&dyn ActivityTaskOpaqueActivity>)
        -> Result<Option<Arc<dyn ActivityTaskOpaqueActivity>>, CallbackFailure> {
        // The Java helper's mStarting/mIncludeInvisibleAndFinishing are per-call predicate
        // scratch, not a second activity store. Borrow the actual starting object while
        // visiting the same retained records, with no field guard across virtual calls.
        for activity in activities {
            let is_starting = starting.map_or(false, |starting|
                std::ptr::eq(Arc::as_ptr(activity).cast::<()>(), (starting as *const dyn ActivityTaskOpaqueActivity).cast::<()>()));
            if !activity.visible_ignoring_keyguard() && !is_starting { continue; }
            if activity.occludes_parent(false)? { return Ok(Some(Arc::clone(activity))); }
        }
        Ok(None)
    }

    /// SafeActivityOptions.checkPermissions reached Home TDA/display checks. The caller supplies
    /// the exact AMS checkComponentPermission(INTERNAL_SYSTEM_WINDOW,pid,uid) callback; that
    /// permission is evaluated separately for the TDA and explicit launch-display branches.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn check_home_launch_display_options(&self,
        options: &native_framework::native_activity_options::ParsedHomeOptions,
        options_caller: CallerIdentity,
        check_internal_system_window: impl Fn(i32, i32) -> Result<bool, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        const FLAG_REAR: i32 = 1 << 13;
        const INVALID_DISPLAY: i32 = -1;
        let service = self.service.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "TaskSupervisor.mService field poisoned")))?.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "TaskSupervisor ATMS owner released")))?;
        let root = service.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                "ATMS.mRootWindowContainer is null at SafeActivityOptions")))?;
        let uid = options_caller.uid as i32;
        let pid = options_caller.pid;
        let check_display = |display_id: i32| -> Result<(), CallbackFailure> {
            // TaskSupervisor.isCallerAllowedToLaunchOnDisplay first checks caller sentinel,
            // then the actual attached Display and FLAG_REAR before the AMS permission query.
            if pid == -1 && uid == -1 { return Ok(()); }
            let flags = root.home_launch_display_flags(display_id).map_err(|message|
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, message)))?.ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                    "Home launch DisplayContent is absent")))?;
            if flags & FLAG_REAR != 0 {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "Home launch on rear display is not allowed")));
            }
            if check_internal_system_window(pid, uid)? { return Ok(()); }
            Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Home nonprivileged display visibility/embedding checks are not paired")))
        };
        if let Some(token) = options.task_display_area.as_ref() {
            if let Some(display_id) = root.home_task_display_area_for_token(token)? {
                check_display(display_id)?;
            }
        }
        if options.launch_display_id != INVALID_DISPLAY {
            check_display(options.launch_display_id)?;
        }
        Ok(())
    }
    /// Reached first branch of `checkStartAnyActivityPermission` for the internal Home Starter.
    /// Home has `inTask == null`; a missing START_ANY grant must continue through component and
    /// action restrictions, so that not-yet-paired branch is an explicit gate, never an allow.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn check_start_any_activity_permission_for_home(&self,
        calling_pid: i32, calling_uid: i32) -> Result<(), CallbackFailure> {
        use crate::native_activity_task_manager::activity_client_controller::home_handoff_diagnostic as diag;
        let diagnostic_object = self as *const Self as usize;
        let service = self.service.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "TaskSupervisor.mService field poisoned")))?.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "TaskSupervisor ATMS owner released")))?;
        diag("ActivityTaskSupervisor", "home_permission.service.ready", diagnostic_object, None);
        let has_recent_tasks = self.recent_tasks.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "TaskSupervisor.mRecentTasks field poisoned")))?.is_some();
        let _is_caller_recents = if has_recent_tasks {
            service.is_caller_recents(calling_uid).map_err(CallbackFailure::new)?
        } else { false };
        diag("ActivityTaskSupervisor", "home_permission.recents.ready", diagnostic_object, None);
        // `launchingInTask` is false for this original startHomeActivity setter chain, so
        // isCallerRecents cannot bypass this permission, but its read still precedes the check.
        let am = service.activity_manager_internal.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ATMS.mAmInternal field poisoned")))?.clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "ATMS.mAmInternal is null at Home permission check")))?;
        diag("ActivityTaskSupervisor", "home_permission.ami.ready", diagnostic_object, None);
        let permission_result = am.check_start_any_activity_permission(calling_pid, calling_uid);
        diag("ActivityTaskSupervisor", "home_permission.return", diagnostic_object, Some(permission_result.is_ok()));
        if permission_result? {
            return Ok(());
        }
        Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Home START_ANY_ACTIVITY denied; component/action restriction branch is not paired")))
    }
    /// Complete the original constructor's retained mService link after ATMS allocation.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        self.metrics_logger.bind_service(service.clone());
        *self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = service;
    }

    /// Called only from a genuine ActivityRecord idle/timeout while holding ATMS.mGlobalLock.
    /// AMS's volatile boot fields are written in the Java order; the follow-up runs on ATMS.mH.
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Paired by ActivityClientController.activityIdle in this Home batch.
    pub(in crate::native_activity_task_manager) fn check_finish_booting_locked(&self) -> Result<(), CallbackFailure> {
        let service = self.service.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "TaskSupervisor.mService field poisoned")))?.upgrade().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "TaskSupervisor ATMS owner released")))?;
        let am = service.activity_manager_internal.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ATMS.mAmInternal field poisoned")))?.clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                "ATMS.mAmInternal is null at activity idle")))?;
        let booting = am.is_booting();
        am.set_booting(false);
        let mut enable_screen = false;
        if !am.is_booted() {
            am.set_booted(true);
            enable_screen = true;
        }
        if booting || enable_screen {
            service.post_finish_booting(booting, enable_screen)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn activity_idle_internal(self: &Arc<Self>, record: Option<Arc<dyn ActivityIdleRecord>>,
        from_timeout: bool, process_pausing: bool,
        configuration: Option<&native_framework::native_configuration::Configuration>)
        -> Result<(), CallbackFailure> {
        let service = self.service_for_sleep()?;
        // Every real caller already holds this original reentrant monitor. Retain
        // its typed guard for reportActivityLaunched's original notifyAll.
        let global = service.global_lock.enter_monitor();
        let root = service.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(record) = record.as_ref() {
            self.remove_idle_timeout_for_finish(record.message_object_token());
            record.finish_launch_ticking_locked()?;
            if from_timeout {
                self.report_activity_launched(&global, true, &Arc::clone(record).starter_record(), -1, -1)?;
            }
            if let Some(configuration) = configuration {
                record.set_last_reported_global_configuration(configuration)?;
            }
            record.set_idle();
            let am = service.activity_manager_internal.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if (am.is_booting() && root.all_resumed_activities_idle()?) || from_timeout {
                self.check_finish_booting_locked()?;
            }
            record.clear_relaunch_reason();
        }
        if root.all_resumed_activities_idle()? {
            if let Some(record) = record.as_ref() {
                // scheduleAppGcs is only the removed VM's GC mechanism. The
                // following Android RecentTasks/trimApplications behavior is
                // independent and must not be dropped with that mechanism.
                service.on_activity_idle_recent_tasks(&Arc::clone(record).starter_record())?;
            }
            self.release_launch_wake_lock_if_held()?;
            root.ensure_activity_visibility_for_finish(true)?;
        }
        self.process_stopping_and_finishing_activities(record, process_pausing, "idle")?;
        // The actual user0 systemReady/startHome tail does not call Root.switchUser.
        // Preserve mStartingUsers' constructor value and real guard. Future user
        // switching must supply the original UserState object and its drain;
        // UserController's numeric generation is not that object.
        if !self.starting_users.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Supervisor non-empty mStartingUsers same-UserState finishUserSwitch is not paired")));
        }
        service.post_trim_applications_for_idle()
    }

    /// Task.java creates `new ActivityTaskHandler(mTaskSupervisor.mLooper)` after its created
    /// notification. This is a distinct synchronous Handler on the Supervisor's one Looper,
    /// not a reuse of ATMS.mH, DisplayThread, or the Supervisor Handler object itself.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn new_task_handler(&self) -> Handler {
        self.handler.queue().create_handler(false, false)
    }

    /// Original Supervisor hasMessages(RESTART_ACTIVITY_PROCESS_TIMEOUT_MSG,r).
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn has_scheduled_restart_timeouts(&self, record: &dyn ActivityIdleRecord) -> bool {
        self.handler.has_messages(213, Some(record.message_object_token()))
    }
    /// Remove only this SAME record's original restart timeout messages.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn remove_restart_timeouts(&self, record: &dyn ActivityIdleRecord) {
        let _ = self.handler.remove_messages_with_token(213, Some(record.message_object_token()));
    }

    /// `startHomeActivity` begins deferral before asking the same WMS TaskDisplayArea to create
    /// its root Home Task. The caller must hold ATMS's original global monitor.
    #[allow(dead_code)] // Used when WMS publishes its real TaskDisplayArea/Home Task identity.
    pub(in crate::native_activity_task_manager) fn begin_defer_resume(&self, _guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>) {
        let mut count = self.defer_resume_count.lock()
            .unwrap_or_else(|error| error.into_inner());
        *count = count.wrapping_add(1);
    }

    /// Paired with `beginDeferResume` in the Java `finally`; do not turn an exceptional WMS
    /// return into a retained deferral or silently clamp an unmatched decrement.
    #[allow(dead_code)] // Used by the same Home `finally` once the WMS Task exists.
    pub(in crate::native_activity_task_manager) fn end_defer_resume(&self, _guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>) {
        let mut count = self.defer_resume_count.lock()
            .unwrap_or_else(|error| error.into_inner());
        *count = count.wrapping_sub(1);
    }

    #[allow(dead_code)] // Consumed by WMS Task resume after the Home launch path is attached.
    pub(in crate::native_activity_task_manager) fn ready_to_resume(&self, _guard: &crate::native_activity_task_manager::ActivityTaskMonitorGuard<'_>) -> bool {
        *self.defer_resume_count.lock()
            .unwrap_or_else(|error| error.into_inner()) == 0
    }

    pub(in crate::native_activity_task_manager) fn keyguard_controller(&self) -> Arc<KeyguardController> {
        Arc::clone(&self.keyguard_controller)
    }

    /// Java assigns Supervisor.mWindowManager before Keyguard reads ATMS's current Root.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_window_manager(&self, window_manager: Arc<dyn ActivityTaskWindowManager>,
        current_root: impl FnOnce() -> Result<Option<Arc<dyn ActivityTaskRootWindowManager>>,
            ActivityTaskManagerError>) -> Result<(), ActivityTaskManagerError> {
        let old = self.window_manager.lock()
            .unwrap_or_else(|error| error.into_inner()).replace(Arc::clone(&window_manager));
        drop(old);
        // KeyguardController reads ATMS.mRootWindowContainer only after Supervisor's assignment.
        self.keyguard_controller.set_window_manager(window_manager, current_root()?);
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_recent_tasks(self: &Arc<Self>, recent: Arc<RecentTasksState>) {
        let previous = self.recent_tasks.lock()
            .unwrap_or_else(|error| error.into_inner()).replace(Arc::clone(&recent));
        if let Some(previous) = previous {
            previous.unregister_supervisor_callback(self);
        }
        recent.register_supervisor_callback(self);
    }

    pub(in crate::native_activity_task_manager) fn attach_root_window_container(
        &self, root: Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowContainer>,
    ) {
        let previous = self.root_window_container.lock()
            .unwrap_or_else(|error| error.into_inner()).replace(root);
        // A replaced Root may release/re-enter its owner. Do that after the Rust data lock.
        drop(previous);
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn root_window_container(
        &self,
    ) -> Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowContainer>> {
        self.root_window_container.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn update_top_resumed_activity_if_needed(self: &Arc<Self>, reason: &str)
        -> Result<(), CallbackFailure> {
        let service = self.service_for_sleep()?;
        let previous = self.top_resumed_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let root = self.root_window_container().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task = root.focused_root_task_for_top_resumed()?;
        let unchanged = match task.as_ref() {
            None => true,
            Some(task) => match (task.top_resumed_activity()?, previous.as_ref()) {
                (None, None) => true,
                (Some(top), Some(previous)) => std::ptr::eq(
                    Arc::as_ptr(&top).cast::<()>(), Arc::as_ptr(previous).cast::<()>()),
                _ => false,
            },
        };
        if unchanged {
            if service.is_sleeping() { service.update_top_app(None)?; }
            return Ok(());
        }
        let received_top = previous.is_some() && !*self.top_resumed_activity_waiting_for_prev
            .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if received_top {
            let previous = previous.as_ref().expect("checked nonnull previous top");
            if previous.schedule_top_resumed_activity_changed(false)? {
                self.schedule_top_resumed_state_loss_timeout(Arc::clone(previous))?;
                *self.top_resumed_activity_waiting_for_prev.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            }
        }
        // Original evaluates the retained Task again after the old app's Binder callback.
        let top = task.expect("null Task returned above").top_resumed_activity()?;
        let retired = std::mem::replace(&mut *self.top_resumed_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), top);
        drop(retired);
        if self.top_resumed_activity.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some() && previous.is_some() {
            let process = self.top_resumed_activity.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .and_then(|record| record.window_process());
            if let Some(process) = process {
                process.add_to_pending_top()?;
            }
            service.schedule_oom_adjustment()?;
        }
        let top = self.top_resumed_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(top) = top {
            service.set_last_resumed_activity_unchecked(top, reason)?;
        }
        self.schedule_top_resumed_activity_state_if_needed()?;
        // The live Supervisor member is re-read after scheduling, as in the original.
        let top = self.top_resumed_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        service.update_top_app(top)
    }

    #[cfg(target_os = "android")]
    fn schedule_top_resumed_activity_state_if_needed(&self) -> Result<(), CallbackFailure> {
        let top = self.top_resumed_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(top) = top {
            if !*self.top_resumed_activity_waiting_for_prev.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) {
                top.schedule_top_resumed_activity_changed(true)?;
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn schedule_top_resumed_state_loss_timeout(self: &Arc<Self>, record: Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        use native_framework::native_handler_runtime_owner::{MessageOptions, ObjectToken};
        record.set_top_resumed_state_loss_time(native_framework::native_handler_runtime::uptime_millis() as i64);
        let object_token = Some(unsafe { ObjectToken::from_raw(record.top_resumed_message_object_raw()) });
        let event = Arc::new(TopResumedLossTimeout { supervisor: Arc::clone(self),
            service: self.service_for_sleep()?, record });
        crate::native_activity_task_manager::post_owner_message(&self.handler, Arc::clone(&event),
            Arc::new(TopResumedLossTimeoutDispatcher), 500,
            MessageOptions { what: 217, object_token, ..Default::default() }, event)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn handle_top_resumed_state_released(&self) -> Result<(), CallbackFailure> {
        use crate::native_activity_task_manager::activity_client_controller::home_handoff_diagnostic as diag;
        let object = self as *const Self as usize;
        diag("ActivityTaskSupervisor", "top_loss.remove217.enter", object, None);
        self.handler.remove_messages(217);
        diag("ActivityTaskSupervisor", "top_loss.remove217.return", object, None);
        if !*self.top_resumed_activity_waiting_for_prev.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) {
            diag("ActivityTaskSupervisor", "top_loss.not_waiting.return", object, Some(true));
            return Ok(());
        }
        diag("ActivityTaskSupervisor", "top_loss.waiting.clear.enter", object, None);
        *self.top_resumed_activity_waiting_for_prev.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        diag("ActivityTaskSupervisor", "top_loss.schedule.enter", object, None);
        let result = self.schedule_top_resumed_activity_state_if_needed();
        diag("ActivityTaskSupervisor", "top_loss.schedule.return", object, Some(result.is_ok()));
        result
    }

    /// Original getNextTaskIdForUser: start one above the last allocated ID, query RecentTasks
    /// before Root for every candidate, wrap within the user's range, then commit only success.
    /// Caller holds ATMS's reentrant global monitor across the complete search.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn next_task_id_for_user(
        &self, user_id: i32,
        mut contains_recent: impl FnMut(i32, i32) -> Result<bool, String>,
        mut contains_root: impl FnMut(i32) -> Result<bool, String>,
    ) -> Result<i32, String> {
        const MAX_TASK_IDS_PER_USER: i32 = 100_000;
        let first = user_id.checked_mul(MAX_TASK_IDS_PER_USER)
            .ok_or_else(|| format!("Task ID range overflows for user {user_id}"))?;
        let upper = first.checked_add(MAX_TASK_IDS_PER_USER)
            .ok_or_else(|| format!("Task ID range overflows for user {user_id}"))?;
        let current = self.cur_task_id_for_user.lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&user_id).copied().unwrap_or(first);
        let next = |id| if id + 1 == upper { first } else { id + 1 };
        let mut candidate = next(current);
        while contains_recent(candidate, user_id)? || contains_root(candidate)? {
            candidate = next(candidate);
            if candidate == current {
                return Err(format!("Cannot get an available task id. Reached limit of \
                    {MAX_TASK_IDS_PER_USER} running tasks per user."));
            }
        }
        self.cur_task_id_for_user.lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(user_id, candidate);
        Ok(candidate)
    }

    /// Original setNextTaskIdForUser after accepting a restored task.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn set_next_task_id_for_user(&self, task_id: i32, user_id: i32) {
        let mut ids = self.cur_task_id_for_user.lock().unwrap_or_else(|error| error.into_inner());
        let current = ids.entry(user_id).or_insert(-1);
        *current = (*current).max(task_id);
    }

    /// Original resolveIntent's visibility caller, default-only flags and identity scope.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn resolve_intent_for_start(
        intent: &native_framework::native_intent::Intent,
        resolved_type: Option<&str>,
        user_id: i32,
        filter_calling_uid: i32,
        calling_pid: i32,
    ) -> Result<Option<native_package_manager_internal_client::ResolvedActivity>, CallbackFailure> {
        use native_framework::native_binder_process::BinderCallingIdentity;
        use native_framework::native_trace_client::{trace_begin, trace_end};
        const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
        const MATCH_DEFAULT_ONLY_AND_STOCK: i64 = 0x0001_0400;
        const MATCH_INSTANT: i64 = 0x0080_0000;
        const FLAG_MATCH_EXTERNAL: u32 = 0x0800;
        const FLAG_REQUIRE_NON_BROWSER: u32 = 0x0400;
        const FLAG_REQUIRE_DEFAULT: u32 = 0x0200;
        const RESOLVE_NON_BROWSER_ONLY: i64 = 1;
        const RESOLVE_NON_RESOLVER_ONLY: i64 = 2;

        trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("resolveIntent"));
        let result = (|| {
            let web = intent.action.as_deref() == Some("android.intent.action.VIEW")
                && intent.data_uri.is_some()
                && matches!(intent.matching_data().scheme.as_deref(), Some("http" | "https"));
            let mut flags = MATCH_DEFAULT_ONLY_AND_STOCK;
            let mut private_flags = 0;
            if web || intent.flags & FLAG_MATCH_EXTERNAL != 0 {
                flags |= MATCH_INSTANT;
            }
            if web && intent.flags & FLAG_REQUIRE_NON_BROWSER != 0 {
                private_flags |= RESOLVE_NON_BROWSER_ONLY;
            }
            if intent.flags & FLAG_REQUIRE_DEFAULT != 0 {
                private_flags |= RESOLVE_NON_RESOLVER_ONLY;
            }
            let _identity = BinderCallingIdentity::clear();
            let package = native_package_manager_internal_client::PackageManagerInternal::get()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            package.resolve_intent_exported(intent, resolved_type, flags, private_flags, user_id,
                true, filter_calling_uid, calling_pid)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
        })();
        trace_end(TRACE_TAG_WINDOW_MANAGER);
        result
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn persister_queue(&self) -> &Arc<PersisterQueue> { &self.persister_queue }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn launch_params_persister(&self) -> &Arc<LaunchParamsPersister> {
        &self.launch_params_persister
    }

    pub(in crate::native_activity_task_manager) fn construct(atm_handler: &Handler,
        #[cfg(target_os = "android")] global: &Arc<ActivityTaskGlobal>) -> Result<Self, String> {
        #[cfg(target_os = "android")]
        let timeout_multiplier = native_framework::native_build_time::hw_timeout_multiplier()
            .map_err(|error| error.to_string())?;
        #[cfg(target_os = "android")]
        let launch_timeout_millis = 10_000i32.wrapping_mul(timeout_multiplier);
        #[cfg(target_os = "android")]
        let sleep_timeout_millis = 5_000i32.wrapping_mul(timeout_multiplier);
        // ActivityTaskSupervisor's own Handler is distinct from ATMS.mH, on the same Looper.
        let handler = atm_handler.queue().create_handler(false, false);
        let running_tasks = RunningTasks::default();
        let metrics_logger = Arc::new(ActivityMetricsLogger::new(&handler)?);
        let keyguard_controller = Arc::new(KeyguardController {
            sleep_token_acquirer: ActivityTaskSleepTokenAcquirer::new("keyguard"),
            #[cfg(target_os = "android")]
            window_manager: Mutex::new(None),
            #[cfg(target_os = "android")]
            root_window_container: Mutex::new(None),
            #[cfg(target_os = "android")]
            display_states: parking_lot::Mutex::new(KeyguardDisplayStates::default()),
            #[cfg(target_os = "android")]
            waiting_for_wake_transition: Mutex::new(false),
        });
        #[cfg(target_os = "android")]
        let persister_queue = Arc::new(PersisterQueue::new().map_err(|error| error.to_string())?);
        #[cfg(target_os = "android")]
        let launch_params_persister = LaunchParamsPersister::new(
            Arc::clone(&persister_queue), Arc::clone(global));
        // CE-directory loads and PackageList observation belong to the original later calls.
        #[allow(unused_mut)] // Desktop-mode modifier is an Android product-only branch.
        let mut modifiers = vec![LaunchParamsModifier::Task];
        #[cfg(target_os = "android")]
        {
            let desktop_mode = native_framework::native_system_properties::get_boolean(
                "persist.wm.debug.desktop_mode", false)
                .map_err(|error| error.to_string())?
                || native_framework::native_system_properties::get_boolean(
                    "persist.wm.debug.desktop_mode_2", false)
                    .map_err(|error| error.to_string())?;
            if desktop_mode { modifiers.push(LaunchParamsModifier::DesktopMode); }
        }
        Ok(Self {
            #[cfg(target_os = "android")]
            service: Mutex::new(Weak::new()),
            handler, _running_tasks: running_tasks, metrics_logger, keyguard_controller,
            #[cfg(target_os = "android")]
            multi_window_mode_changed_activities: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            window_manager: Mutex::new(None),
            #[cfg(target_os = "android")]
            persister_queue,
            #[cfg(target_os = "android")]
            launch_params_persister: Arc::clone(&launch_params_persister),
            launch_params_controller: LaunchParamsController { modifiers,
                #[cfg(target_os = "android")]
                persister: launch_params_persister,
            },
            root_window_container: Mutex::new(None),
            defer_resume_count: Mutex::new(0),
            #[cfg(target_os = "android")]
            top_resumed_activity: Mutex::new(None),
            #[cfg(target_os = "android")]
            top_resumed_activity_waiting_for_prev: Mutex::new(false),
            #[cfg(target_os = "android")]
            cur_task_id_for_user: Mutex::new(BTreeMap::new()),
            #[cfg(target_os = "android")]
            recent_tasks: Mutex::new(None),
            #[cfg(target_os = "android")]
            system_chooser_activity: Mutex::new(None),
            #[cfg(target_os = "android")]
            virtual_device_manager: Mutex::new(None),
            #[cfg(target_os = "android")]
            user_leaving: Mutex::new(false),
            #[cfg(target_os = "android")]
            stopping_activities: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            no_animation_activities: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            no_history_activities: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            finishing_activities: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            starting_users: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            app_visibilities_changed_since_last_pause: Mutex::new(false),
            #[cfg(target_os = "android")]
            waiting_activity_launched: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            activity_state_changed_processes: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            visibility_transaction_depth: Mutex::new(0),
            #[cfg(target_os = "android")]
            defer_root_visibility_update: Mutex::new(false),
            #[cfg(target_os = "android")]
            power_manager: Mutex::new(None),
            #[cfg(target_os = "android")]
            going_to_sleep_wake_lock: Mutex::new(None),
            #[cfg(target_os = "android")]
            launching_activity_wake_lock: Mutex::new(None),
            #[cfg(target_os = "android")]
            launch_timeout_millis,
            #[cfg(target_os = "android")]
            sleep_timeout_millis,
        })
    }
}

#[cfg(target_os="android")]
impl ActivityTaskSupervisor {
    pub(in crate::native_activity_task_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        use super::anr_diagnostics::{line,print,prefixed,record_string};
        line(writer,&[])?;line(writer,&"ActivityTaskSupervisor state:".to_utf16_vec())?;
        let root=self.root_window_container.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.dump_anr_state(writer,prefix)?;
        self.keyguard_controller.dump_anr(writer,prefix)?;
        let service=self.service_for_sleep()?;service.dump_anr_lock_task(writer,prefix)?;
        print(writer,prefix)?;print(writer,&"mCurTaskIdForUser=".to_utf16_vec())?;
        print(writer,&[123])?;
        let count=self.cur_task_id_for_user.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..count {
            let (user,task)=self.cur_task_id_for_user.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().nth(index).map(|(a,b)|(*a,*b)).expect("same Global SparseIntArray index");
            if index!=0{print(writer,&[44,32])?;}print(writer,&format!("{user}={task}").to_utf16_vec())?;
        }
        line(writer,&[125])?;root.dump_user_root_tasks_in_front(writer,prefix)?;
        let depth=*self.visibility_transaction_depth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        prefixed(writer,prefix,&format!("mVisibilityTransactionDepth={depth}"))?;
        print(writer,prefix)?;print(writer,&"isHomeRecentsComponent=".to_utf16_vec())?;
        let recent=self.recent_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user=root.current_user().map_err(super::anr_diagnostics::native_error)?;
        let home=recent.is_recents_component_home_activity(&service,user)?;
        line(writer,&format!("{home}").to_utf16_vec())?;
        if !self.waiting_activity_launched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty(){
            prefixed(writer,prefix,"mWaitingActivityLaunched=")?;
            let count=self.waiting_activity_launched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in (0..count).rev(){
                let info=self.waiting_activity_launched.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                let mut inner=prefix.to_vec();inner.extend([32,32]);info.dump_anr(writer,&inner)?;
            }
        }
        print(writer,prefix)?;print(writer,&"mNoHistoryActivities=[".to_utf16_vec())?;
        let count=self.no_history_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..count {
            let record=self.no_history_activities.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
            if index!=0{print(writer,&[44,32])?;}print(writer,&record_string(&record)?)?;
        }
        line(writer,&[93])?;line(writer,&[])
    }
}
#[cfg(target_os="android")]
impl ActivityLaunchWaitInfo {
    fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use super::anr_diagnostics::prefixed;
        prefixed(writer,prefix,"WaitInfo:")?;
        prefixed(writer,prefix,&format!("  mTargetComponent={}",self.target))?;
        prefixed(writer,prefix,"  mResult=")?;
        let mut inner=prefix.to_vec();inner.extend([32,32,32,32]);
        prefixed(writer,&inner,"WaitResult:")?;
        let result=self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).result;
        prefixed(writer,&inner,&format!("  result={result}"))?;
        let timeout=self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).timeout;
        prefixed(writer,&inner,&format!("  timeout={timeout}"))?;
        let who=self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).who.clone();
        prefixed(writer,&inner,&format!("  who={}",who.as_ref().map(ToString::to_string).unwrap_or_else(||"null".to_owned())))?;
        let total=self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).total_time;
        prefixed(writer,&inner,&format!("  totalTime={total}"))?;
        let state=self.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_state;
        prefixed(writer,&inner,&format!("  launchState={state}"))
    }
}
#[cfg(target_os="android")]
impl KeyguardController {
    fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use super::anr_diagnostics::{line,prefixed,record_string};
        // getDisplayState(DEFAULT_DISPLAY) has its original lazy insertion effect.
        self.display_states.lock().get_or_insert_default(0);
        prefixed(writer,prefix,"KeyguardController:")?;
        let showing=self.display_states.lock().get(&0).expect("default display state allocated above").keyguard_showing;
        prefixed(writer,prefix,&format!("  mKeyguardShowing={showing}"))?;
        let aod=self.display_states.lock().get(&0).expect("default display state allocated above").aod_showing;
        prefixed(writer,prefix,&format!("  mAodShowing={aod}"))?;
        let going=self.display_states.lock().get(&0).expect("default display state allocated above").keyguard_going_away;
        prefixed(writer,prefix,&format!("  mKeyguardGoingAway={going}"))?;
        let count=self.display_states.lock().entries.len();
        for index in 0..count {
            let (id,showing,aod,going,dismissal,occluded,dismissing,turn)={
                let states=self.display_states.lock();
                let (id,s)=states.entries.get(index).expect("same Global Keyguard SparseArray index");
                (*id,s.keyguard_showing,s.aod_showing,s.keyguard_going_away,s.dismissal_requested,s.keyguard_occluded,
                    s.dismissing_keyguard_activity.clone(),s.top_turn_screen_on_activity.clone())
            };
            let mut text=prefix.to_vec();text.extend(format!(" KeyguardShowing={showing} AodShowing={aod} KeyguardGoingAway={going} DismissalRequested={dismissal}  Occluded={occluded} DismissingKeyguardActivity=").encode_utf16());
            if let Some(record)=dismissing{text.extend(record_string(&record)?);}else{text.extend("null".encode_utf16());}
            text.extend(" TurnScreenOnActivity=".encode_utf16());
            if let Some(record)=turn{text.extend(record_string(&record)?);}else{text.extend("null".encode_utf16());}
            text.extend(format!(" at display={id}").encode_utf16());line(writer,&text)?;
        }
        let dismissal=self.display_states.lock().get(&0).expect("default display state allocated above").dismissal_requested;
        prefixed(writer,prefix,&format!("  mDismissalRequested={dismissal}"))?;line(writer,&[])
    }
}

#[cfg(target_os="android")]
impl ActivityTaskSupervisor {
    /// Original finishing then stopping dumpHistoryList, each with its own first header.
    pub(in crate::native_activity_task_manager) fn dump_anr_pending_activity_history(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>)->Result<bool,CallbackFailure>{
        self.dump_anr_history_list(writer,&self.finishing_activities,"Fin","  Activities waiting to finish:")?;
        self.dump_anr_history_list(writer,&self.stopping_activities,"Stop","  Activities waiting to stop:")?;
        // AOSP dumpHistoryList deliberately never changes its local printed=false.
        Ok(false)
    }
    fn dump_anr_history_list(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,list:&Mutex<Vec<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,label:&str,header:&str)->Result<bool,CallbackFailure>{
        let count=list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let label=label.to_utf16_vec();let header=header.to_utf16_vec();
        let mut last_task=None;let mut first=true;
        for index in (0..count).rev(){
            let record={list.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()};
            let record=record.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            record.clone().dump_history_entry_for_anr(writer,&super::ActivityHistoryDump{
                index,prefix:&[32,32],label:&label,complete:false,brief:false,need_newline:first,
                header:if first{Some(&header)}else{None},last_task:last_task.as_ref(),
            })?;
            // Read only after dumpActivity returns; client=false short-circuits attachedToProcess.
            let next=record.task()?;
            last_task=next;first=false;
        }Ok(false)
    }
}
