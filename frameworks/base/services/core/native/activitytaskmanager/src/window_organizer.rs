// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ATMS's WindowOrganizerController and its one TransitionController, constructed before
//! `initialize`. WMS WindowContainer retains that same transition owner at `super(service)`.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod transaction;
pub(in crate::native_activity_task_manager) mod transition;
pub use transition::{ActivityTaskTransitionDisplay, ActivityTaskTransitionParticipant,
    Transition as ActivityTaskTransition, TransitionExitWindow, TransitionRootParent, TransitionSurfaceState};

use crate::native_activity_task_manager::{ActivityTaskAppTransitionListener, ActivityTaskGlobal, ActivityTaskManagerAuthority,
    ActivityTaskManagerError,
    ActivityTaskSyncEngine, ActivityTaskSyncIdleListener, ActivityTaskTransitionSnapshotController,
    ActivityTaskTransitionTracer, ActivityTaskWindowManager};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_handler_runtime::Handler;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

static TRANSITION_CLASS_PROPERTIES: Mutex<Option<Result<(bool, bool), String>>> = Mutex::new(None);

fn transition_class_properties() -> Result<(bool, bool), String> {
    let mut properties = TRANSITION_CLASS_PROPERTIES
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(previous) = properties.as_ref() {
        return previous.clone();
    }
    let result = (|| {
        let rotation =
            native_framework::native_system_properties::get_boolean("persist.wm.debug.shell_transit_rotate", false)
                .map_err(|error| error.to_string())?;
        let blast =
            native_framework::native_system_properties::get_boolean("persist.wm.debug.shell_transit_blast", false)
                .map_err(|error| error.to_string())?;
        Ok((rotation, blast))
    })();
    *properties = Some(result.clone());
    result
}

pub use crate::native_activity_task_manager::display_area_organizer::ActivityTaskDisplayAreaOrganizerController;
/// The TaskFragmentOrganizerController owned by this one WindowOrganizerController. WMS
/// TaskFragment retains this same identity during construction, before organizer callbacks.
#[allow(dead_code)]
pub struct ActivityTaskFragmentOrganizerController {
    global_lock: Arc<ActivityTaskGlobal>,
    window_organizer: Weak<WindowOrganizerController>,
    self_ref: Weak<ActivityTaskFragmentOrganizerController>,
    binder: Mutex<Option<binder::SpIBinder>>,
    organizer_states: Mutex<BTreeMap<u64, Arc<TaskFragmentOrganizerState>>>,
    pending_events: Mutex<BTreeMap<u64, Vec<Arc<dyn TaskFragmentPendingEvent>>>>,
}

// Original constructor-owned collections. Nonempty TaskFragment operations have
// their actual WMS/Transition receivers, not a count or fake successful removal.
trait OrganizedTaskFragment: Send + Sync {
    fn on_organizer_removed(&self) -> Result<(), CallbackFailure>;
    fn remove_immediately(&self) -> Result<(), CallbackFailure>;
}
trait DeferredTaskFragmentTransition: Send + Sync {
    fn on_transaction_finished(&self) -> Result<(), CallbackFailure>;
}
trait TaskFragmentPendingEvent: Send + Sync {}

struct TaskFragmentOrganizerState {
    organizer: binder::SpIBinder,
    _pid: i32,
    _uid: i32,
    death: native_framework::native_binder_death::BinderDeathRecipient,
    organized: Mutex<Vec<Arc<dyn OrganizedTaskFragment>>>,
    deferred: Mutex<Vec<Arc<dyn DeferredTaskFragmentTransition>>>,
}
impl TaskFragmentOrganizerState {
    fn dispose(&self, service: &ActivityTaskManagerAuthority) -> Result<(), CallbackFailure> {
        let organized = self.organized.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for fragment in organized.iter().rev() { fragment.on_organizer_removed()?; }
        service.defer_window_layout_for_launch()?;
        let removal: Result<(), CallbackFailure> = (|| {
            loop {
                let fragment = {
                    let mut fragments = self.organized.lock().unwrap_or_else(|e| e.into_inner());
                    if fragments.is_empty() { None } else { Some(fragments.remove(0)) }
                };
                let Some(fragment) = fragment else { break };
                fragment.remove_immediately()?;
            }
            Ok(())
        })();
        // Java's finally runs even when removal throws, and a finally exception replaces it.
        service.continue_window_layout_for_launch()?;
        removal?;
        let deferred = self.deferred.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for transition in deferred.iter().rev() { transition.on_transaction_finished()?; }
        self.death.unlink(&self.organizer).map_err(|error|
            native_framework::native_binder_death::failure::status_to_callback_failure(
                error.unlink_exception_status()))?;
        Ok(())
    }
}

impl ActivityTaskFragmentOrganizerController {
    pub(super) fn binder(self: &Arc<Self>) -> binder::SpIBinder {
        let mut binder = self.binder.lock().unwrap_or_else(|e| e.into_inner());
        binder.get_or_insert_with(|| super::organizer_binder::task_fragment_binder(
            Arc::downgrade(self))).clone()
    }
    fn remove_organizer(&self, organizer: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        let identity = native_framework::native_binder_death::object_identity(organizer);
        let state = self.organizer_states.lock().unwrap_or_else(|e| e.into_inner()).get(&identity).cloned();
        let Some(state) = state else {
            return organizer_slog(5, "The organizer has already been removed.");
        };
        self.pending_events.lock().unwrap_or_else(|e| e.into_inner()).remove(&identity);
        let controller = self.window_organizer.upgrade().ok_or_else(owner_retired)?;
        let service = controller.service.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
            .ok_or_else(owner_retired)?;
        state.dispose(&service)?;
        self.organizer_states.lock().unwrap_or_else(|e| e.into_inner()).remove(&identity);
        Ok(())
    }
}
impl native_framework::native_activity_task_manager_framework::window_organizer::LocalTaskFragmentOrganizerController
    for ActivityTaskFragmentOrganizerController {
    fn register_organizer(&self, organizer: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let pid = caller.calling_pid();
        // Binder.getCallingUid's original JNI returns uid_t as jint (same 32 bits).
        let uid = caller.calling_uid() as i32;
        let _global = self.global_lock.enter_monitor();
        organizer_diagnostic(organizer, pid, uid, false)?;
        let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let identity = native_framework::native_binder_death::object_identity(organizer);
        if self.organizer_states.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&identity) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Replacing existing organizer currently unsupported".to_utf16_vec())));
        }
        let owner = self.self_ref.clone();
        let original = organizer.clone();
        let death = native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            let _global = owner.global_lock.enter_monitor();
            owner.remove_organizer(&original)
        });
        if let Err(error) = death.link(organizer) {
            if error.is_remote_failure() {
                organizer_slog(6, "TaskFragmentOrganizer failed to register death recipient")?;
            } else {
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    error.original_link_exception_status()));
            }
        }
        // Original constructor's caught RemoteException does not prevent either insertion.
        let state = Arc::new(TaskFragmentOrganizerState { organizer: organizer.clone(),
            _pid: pid, _uid: uid, death, organized: Mutex::new(Vec::new()), deferred: Mutex::new(Vec::new()) });
        self.organizer_states.lock().unwrap_or_else(|e| e.into_inner()).insert(identity, state);
        self.pending_events.lock().unwrap_or_else(|e| e.into_inner()).insert(identity, Vec::new());
        Ok(())
    }
    fn unregister_organizer(&self, organizer: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let pid = caller.calling_pid();
        let uid = caller.calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        organizer_diagnostic(organizer, pid, uid, true)?;
        self.remove_organizer(organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

fn owner_retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
        "TaskFragmentOrganizerController's original ATMS owner retired"))
}
fn organizer_slog(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = "TaskFragmentOrganizerController".to_utf16_vec();
    let message: Vec<u16> = message.to_utf16_vec();
    let mut output = 0;
    let failure = unsafe {
        let call = if priority == 5 { native_framework::native_log_output::native_slog_sdk_warning }
            else { native_framework::native_log_output::native_slog_sdk_error };
        call(tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), &mut output)
    };
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn organizer_diagnostic(organizer: Option<&binder::SpIBinder>, pid: i32, uid: i32, unregister: bool)
    -> Result<(), CallbackFailure> {
    if !native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() { return Ok(()); }
    let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let text = native_framework::native_binder_death::binder_proxy_object_to_string_utf16(organizer)
        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "TaskFragmentOrganizer local subclass Object.toString receiver is not paired")))?;
    native_framework::native_protolog_owner::verbose_wm_debug_window_organizer(
        if unregister { -1311436264 } else { 1653025361 }, &text, uid, pid)
}

/// The actual ATMS-owned transition identity shared with every WMS WindowContainer. Its
/// constructor-started FgThread Handler and system-property snapshot are kept on this owner;
/// transition/player operations remain for their later reached consumers.
#[allow(dead_code)]
pub struct ActivityTaskTransitionController {
    self_reference: Weak<ActivityTaskTransitionController>,
    metrics: Arc<TransitionMetricsReporter>,
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    global_lock: Arc<ActivityTaskGlobal>,
    shell_transitions_rotation: bool,
    blast_sync_method: bool,
    logger_handler: Handler,
    remote_player: TransitionRemotePlayer,
    player_death: native_framework::native_binder_death::BinderDeathRecipient,
    running_lock: native_framework::native_monitor_client::Monitor,
    state: Mutex<TransitionState>,
}

mod remote_player;
use remote_player::TransitionRemotePlayer;

#[allow(dead_code)]
struct TransitionState {
    snapshot_controller: Option<Arc<dyn ActivityTaskTransitionSnapshotController>>,
    transition_tracer: Option<Arc<dyn ActivityTaskTransitionTracer>>,
    legacy_listeners: Vec<Arc<dyn ActivityTaskAppTransitionListener>>,
    sync_engine: Option<Arc<dyn ActivityTaskSyncEngine>>,
    transition_player: Option<native_framework::native_activity_task_manager_framework::transition_player::TransitionPlayerReference>,
    transition_player_process: Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>,
    playing: BTreeMap<binder::SpIBinder, Arc<transition::Transition>>,
    finishing: Option<Arc<transition::Transition>>,
    queued: Vec<QueuedCollection>,
    collecting: Option<Arc<transition::Transition>>,
    building_finish_layers: bool,
    waiting_for_display_enabled: bool,
    transition_waiters: usize,
    state_validators: std::collections::VecDeque<StateValidator>,
    animating_exit_windows: Vec<Arc<dyn TransitionExitWindow>>,
}

type StateValidator = Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>;
type OrganizerStart = Arc<dyn Fn(&Arc<transition::Transition>, bool) -> Result<(), CallbackFailure>
    + Send + Sync>;

#[derive(Clone)]
struct QueuedLegacySync {
    group: Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>,
    apply: Arc<dyn Fn(bool) -> Result<(), CallbackFailure> + Send + Sync>,
}
#[derive(Clone)]
enum QueuedCollection {
    Legacy(QueuedLegacySync),
    Sleep(Arc<transition::Transition>),
    Organizer { transition: Arc<transition::Transition>, apply: OrganizerStart },
}
struct StartCollectionMessage {
    service: Arc<ActivityTaskManagerAuthority>,
    queued: QueuedCollection,
}
struct StartCollectionDispatcher;
impl native_framework::native_handler_runtime::TypedEventDispatcher<StartCollectionMessage>
    for StartCollectionDispatcher {
    fn dispatch(&self, event: StartCollectionMessage) {
        self.try_dispatch(event).expect("TransitionController queued collection failure");
    }
    fn try_dispatch(&self, event: StartCollectionMessage) -> Result<(), CallbackFailure> {
        let _global = event.service.global_lock.enter_monitor();
        match event.queued {
            QueuedCollection::Legacy(sync) => (sync.apply)(true),
            QueuedCollection::Sleep(transition) =>
                event.service.get_transition_controller().play_sleep_transition(&transition, true),
            QueuedCollection::Organizer { transition, apply } =>
                event.service.get_transition_controller().apply_organizer_start(&transition, &apply, true),
        }
    }
}

impl ActivityTaskTransitionController {
    fn detach_player(&self) -> Result<(), CallbackFailure> {
        let (old, retired_transitions) = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.transition_player.is_none() { return Ok(()); }
            // Original nulling is committed before cleanup so no further start/queue sees a player.
            let all = std::mem::take(&mut state.queued);
            let (legacy, transitions): (Vec<_>, Vec<_>) = all.into_iter().partition(|request|
                matches!(request, QueuedCollection::Legacy(_)));
            state.queued = legacy;
            (state.transition_player.take(), transitions)
        };
        drop(old);
        drop(retired_transitions);
        let cleanup = self.retire_transitions();
        let old = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .transition_player_process.take();
        let stopped = old.map_or(Ok(()), |process| process.set_running_remote_animation(false));
        let delegates = self.clear_remote_transition_delegates();
        self.notify_transition_idle_waiters();
        cleanup.and(stopped).and(delegates).and(self.validate_idle_states())
    }

    fn register_player(self: &Arc<Self>, player: Option<&binder::SpIBinder>,
        process: Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>) -> Result<(), CallbackFailure> {
        let result: Result<(), CallbackFailure> = (|| {
            let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .transition_player.clone();
            if let Some(previous) = previous {
                self.player_death.unlink(previous.binder()).map_err(|error|
                    native_framework::native_binder_death::failure::status_to_callback_failure(
                        error.unlink_exception_status()))?;
                self.detach_player()?;
            }
            let player = native_framework::native_activity_task_manager_framework::transition_player::TransitionPlayerReference::from_binder(
                player.ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone());
            let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .upgrade().ok_or_else(owner_retired)?;
            let root = Arc::new(TransitionRegistrationRoot { _controller: self.clone(), _service: service });
            self.player_death.link_rooted(player.binder(), &root).map_err(|error|
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    error.original_link_exception_status()))?;
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.transition_player = Some(player);
            state.transition_player_process = process;
            Ok(())
        })();
        result.map_err(|original| {
            if native_framework::native_binder_death::is_remote_callback_failure(&original) {
                native_throwable_sdk::runtime_exception_message(Some(
                    &"Unable to set transition player".to_utf16_vec()))
            } else { original }
        })
    }
    /// Original TransitionController.Lock.runWhenIdle. The global lock is not held
    /// across the distinct running-lock wait; timeout and interruption keep their
    /// original priority and partial waiter-count state.
    pub(in crate::native_activity_task_manager) fn run_when_idle(&self, timeout: i64,
        operation: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        {
            let _global = self.global_lock.enter_monitor();
            if !self.in_transition() { return operation(); }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition_waiters += 1;
        }
        let end = native_framework::native_system_clock_client::uptime_millis().wrapping_add(timeout);
        loop {
            {
                let _global = self.global_lock.enter_monitor();
                if !self.in_transition() || native_framework::native_system_clock_client::uptime_millis() > end {
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition_waiters -= 1;
                    return operation();
                }
            }
            let wait = self.running_lock.enter();
            match wait.wait(timeout, 0) {
                Ok(()) => {},
                Err(native_framework::native_monitor_client::WaitError::Interrupted) => return Ok(()),
                Err(native_framework::native_monitor_client::WaitError::InvalidTimeout) =>
                    return Err(native_throwable_sdk::illegal_argument_message(None)),
            }
        }
    }

    pub(in crate::native_activity_task_manager) fn notify_transition_idle_waiters(&self) {
        let running = self.running_lock.enter();
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition_waiters > 0 {
            running.notify_all();
        }
    }
    /// Original getCollectingTransitionType on the same live Transition.
    pub fn collecting_transition_type_for_launch(&self) -> Result<i32, CallbackFailure> {
        Ok(self.fields_for_transition().collecting.as_ref().map_or(0, |transition| transition.transit))
    }

    /// Original collecting Transition only; a playing launch is queried separately.
    pub fn is_transient_collect(&self,
        activity: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let id = activity as *const dyn native_framework::native_window_container_token_client::WindowContainerIdentity
            as *const () as usize;
        let transition = self.fields_for_transition().collecting.clone();
        Ok(transition.is_some_and(|transition| transition.is_transient_launch(id)))
    }

    /// Original no-argument inTransition: collecting, playing, then queued state.
    pub fn in_transition(&self) -> bool {
        let state = self.fields_for_transition();
        state.collecting.is_some() || !state.playing.is_empty() || !state.queued.is_empty()
    }

    pub(in crate::native_activity_task_manager) fn validate_after_transitions(&self, validator: StateValidator) {
        self.fields_for_transition().state_validators.push_back(validator);
    }

    fn validate_idle_states(&self) -> Result<(), CallbackFailure> {
        while !self.in_transition() {
            let validator = self.fields_for_transition().state_validators.pop_front();
            let Some(validator) = validator else { break; };
            validator()?;
        }
        Ok(())
    }

    fn dispatch_legacy_app_transition_cancelled(&self) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let listener = self.fields_for_transition().legacy_listeners.get(index).cloned();
            let Some(listener) = listener else { return Ok(()); };
            listener.on_app_transition_cancelled_locked(false)?;
            index += 1;
        }
    }

    fn dispatch_legacy_app_transition_starting(&self, delay: i64) -> Result<(), CallbackFailure> {
        const STATUS_BAR_TRANSITION_DURATION: i64 = 120;
        let mut index = 0;
        loop {
            let listener = self.fields_for_transition().legacy_listeners.get(index).cloned();
            let Some(listener) = listener else { return Ok(()); };
            let now = native_framework::native_handler_runtime::uptime_millis() as i64;
            listener.on_app_transition_starting_locked(now.wrapping_add(delay), STATUS_BAR_TRANSITION_DURATION)?;
            index += 1;
        }
    }

    fn dispatch_legacy_app_transition_finished(&self, token: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let listener = self.fields_for_transition().legacy_listeners.get(index).cloned();
            let Some(listener) = listener else { return Ok(()); };
            listener.on_app_transition_finished_locked(token)?;
            index += 1;
        }
    }

    /// Original container overload tests collecting and playing participants.
    pub fn is_container_in_transition(&self,
        container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        self.is_container_identity_in_transition(container as *const _ as *const () as usize)
    }

    /// Tests the same allocation identity when a WMS traversal has a shared WindowContainer view.
    pub fn is_container_identity_in_transition(&self, identity: usize) -> Result<bool, CallbackFailure> {
        let (collecting, playing) = {
            let state = self.fields_for_transition();
            (state.collecting.clone(), state.playing.values().cloned().collect::<Vec<_>>())
        };
        for transition in collecting.into_iter().chain(playing) {
            if transition.includes_identity(identity, true)? { return Ok(true); }
        }
        Ok(false)
    }

    /// Tests actual participants in the currently playing transitions.
    pub fn in_playing_transition(&self,
        container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let playing: Vec<_> = self.fields_for_transition().playing.values().cloned().collect();
        for transition in playing {
            if transition.includes(container, true)? { return Ok(true); }
        }
        Ok(false)
    }

    /// Original ActivityRecord visibility lookup while applying the finish WCT.
    pub fn in_finishing_transition(&self,
        container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let transition = self.fields_for_transition().finishing.clone();
        transition.map_or(Ok(false), |transition| transition.includes(container, true))
    }

    /// Original collecting or playing transient launch of this exact ActivityRecord.
    pub fn is_transient_launch(&self,
        activity: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let id = activity as *const dyn native_framework::native_window_container_token_client::WindowContainerIdentity
            as *const () as usize;
        let state = self.fields_for_transition();
        Ok(state.collecting.iter().chain(state.playing.values()).any(|transition|
            transition.is_transient_launch(id)))
    }

    /// Only playing transitions constrain the Dimmer chosen by a window's Task.
    pub(crate) fn can_apply_dim(&self, dim_host: impl FnOnce() -> Result<Option<usize>, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        let mut playing = self.fields_for_transition().playing.values().cloned().collect::<Vec<_>>();
        playing.retain(|transition| transition.has_transient_launches());
        if playing.is_empty() {
            return Ok(true);
        }
        let dim_host = dim_host()?;
        for transition in playing.iter().rev() {
            if !transition.can_apply_dim(dim_host)? { return Ok(false); }
        }
        Ok(true)
    }

    /// Reads whether the same container is inside a live transient-hide Task.
    pub fn is_transient_hide(&self,
        task: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let id = task as *const dyn native_framework::native_window_container_token_client::WindowContainerIdentity
            as *const () as usize;
        let transitions = {
            let state = self.fields_for_transition();
            state.collecting.iter().chain(state.playing.values()).cloned().collect::<Vec<_>>()
        };
        for transition in transitions {
            if transition.is_in_transient_hide(id)? { return Ok(true); }
        }
        Ok(false)
    }

    /// Original Keyguard request after DisplayContent prepares its transition.
    pub fn request_keyguard_transition_if_needed(&self, transit: i32, flags: i32,
        trigger: Option<Arc<dyn ActivityTaskTransitionParticipant>>,
        display: Arc<dyn ActivityTaskTransitionDisplay>) -> Result<(), CallbackFailure> {
        self.request_display_transition(transit, flags, trigger, display)
    }

    /// Original setReady for the display readiness group reached through this container.
    pub fn set_activity_start_ready(&self,
        container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity,
        ready: bool) -> Result<(), CallbackFailure> {
        let transition = self.fields_for_transition().collecting.clone();
        if let Some(transition) = transition {
            if transition.includes(container, true)? { transition.set_ready(ready)?; }
        }
        Ok(())
    }

    /// The current Keyguard producer never allows auto-enter PiP.
    pub fn set_can_pip_on_finish(&self, can_pip: bool) -> Result<(), CallbackFailure> {
        if can_pip && self.is_collecting() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Transition.setCanPipOnFinish requires the PiP participant")));
        }
        Ok(())
    }

    /// Keyguard task order is captured as part of its real Surface snapshots.
    pub fn record_task_order(&self,
        _container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<(), CallbackFailure> {
        Ok(())
    }

    /// Original layout predicate across collecting and playing transitions.
    pub fn is_task_in_transient_hide(&self,
        task: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, String> {
        self.is_transient_hide(task).map_err(|failure| failure.to_string())
    }

    /// Original shouldKeepFocus selects only collecting-without-playing or exactly
    /// one playing Transition, then tests the same transient-hide membership.
    pub fn should_keep_focus(&self,
        container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let selected = {
            let state = self.fields_for_transition();
            match (state.collecting.as_ref(), state.playing.len()) {
                (Some(collecting), 0) => Some(collecting.clone()),
                (None, 1) => state.playing.values().next().cloned(),
                _ => None,
            }
        };
        let id = container as *const dyn native_framework::native_window_container_token_client::WindowContainerIdentity
            as *const () as usize;
        selected.map_or(Ok(false), |transition| transition.is_in_transient_hide(id))
    }

    /// WMS.performEnableScreen clears this same TransitionController bit only after its
    /// synchronous AMS callback and Policy/rotation suffix, while WMS mGlobalLock is held.
    pub fn clear_waiting_for_display_enabled(&self) {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .waiting_for_display_enabled = false;
    }

    /// Original display participation while collecting or playing.
    pub fn is_display_in_transition(&self, display: i32) -> Result<bool, String> {
        let _monitor = self.global_lock.enter_monitor();
        let state = self.fields_for_transition();
        Ok(state.collecting.iter().chain(state.playing.values())
            .any(|transition| transition.handles_display(display)))
    }

    /// Original `isShellTransitionsEnabled` reads the current transition-player field.
    /// WMS calls this under the shared global monitor during display reconfiguration.
    pub fn is_shell_transitions_enabled(&self) -> bool {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .transition_player.is_some()
    }

    /// Original isCollecting uses the current collecting Transition.
    pub fn is_collecting(&self) -> bool { self.fields_for_transition().collecting.is_some() }

    /// Original collection membership, separate from playing membership.
    pub fn is_collecting_container(&self,
        container: &dyn native_framework::native_window_container_token_client::WindowContainerIdentity)
        -> Result<bool, CallbackFailure> {
        let transition = self.fields_for_transition().collecting.clone();
        transition.map_or(Ok(false), |transition| transition.includes(container, true))
    }

    /// Original canAssignLayers for non-WindowState containers. Building finish
    /// layers permits these containers; otherwise a playing transition prevents it.
    pub fn can_assign_non_window_layers(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.building_finish_layers || state.playing.is_empty()
    }

    /// Original WindowState layer assignment gate: never assign during finish-layer building.
    pub fn can_assign_window_layers(&self) -> bool {
        !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).building_finish_layers
    }

    /// Original process-static shell rotation policy captured at construction.
    pub fn use_shell_transitions_rotation(&self) -> bool { self.shell_transitions_rotation }

    /// Process-static TransitionController.SYNC_METHOD used by rotating insets.
    pub fn uses_blast_sync(&self) -> bool { self.blast_sync_method }

    fn construct(global_lock: Arc<ActivityTaskGlobal>) -> Result<Arc<Self>, String> {
        // Java initializes these class-static properties on first construction, before its
        // instance fields. FgThread.getHandler follows during instance-field initialization.
        let (shell_transitions_rotation, blast_sync_method) = transition_class_properties()?;
        let logger_handler = crate::native_fg_thread::FgThread::process_shared()
            .map_err(|error| error.to_string())?
            .handler();
        Ok(Arc::new_cyclic(|self_ref: &Weak<Self>| Self {
            self_reference: self_ref.clone(),
            metrics: TransitionMetricsReporter::new(),
            service: Mutex::new(Weak::new()),
            global_lock,
            shell_transitions_rotation,
            blast_sync_method,
            logger_handler,
            remote_player: TransitionRemotePlayer::default(),
            player_death: {
                let controller = self_ref.clone();
                native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
                    let owner = controller.upgrade().ok_or_else(owner_retired)?;
                    let _global = owner.global_lock.enter_monitor();
                    owner.detach_player()
                })
            },
            running_lock: native_framework::native_monitor_client::Monitor::new(),
            state: Mutex::new(TransitionState {
                snapshot_controller: None,
                transition_tracer: None,
                legacy_listeners: Vec::new(),
                sync_engine: None,
                transition_player: None,
                transition_player_process: None,
                playing: BTreeMap::new(),
                finishing: None,
                queued: Vec::new(),
                collecting: None,
                building_finish_layers: false,
                waiting_for_display_enabled: false,
                transition_waiters: 0,
                state_validators: std::collections::VecDeque::new(),
                animating_exit_windows: Vec::new(),
            }),
        }))
    }

    fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service;
    }

    fn service_for_transition(&self) -> Result<Arc<ActivityTaskManagerAuthority>, CallbackFailure> {
        self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(owner_retired)
    }

    /// TransitionController.setWindowManager copies each final WMS subowner in Java order.
    /// SyncEngine retains a strong callback to this same controller after mSyncEngine is set.
    pub(in crate::native_activity_task_manager) fn set_window_manager(self: &Arc<Self>, wm: &dyn ActivityTaskWindowManager)
        -> Result<(), String> {
        let snapshot = wm.transition_snapshot_controller();
        let old = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .snapshot_controller.replace(snapshot);
        drop(old);
        let tracer = wm.transition_tracer();
        let old = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .transition_tracer.replace(tracer);
        drop(old);
        let waiting_for_display = !wm.display_enabled();
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .waiting_for_display_enabled = waiting_for_display;
        let notifier = wm.app_transition_notifier();
        self.register_legacy_listener(notifier);
        let sync_engine = wm.sync_engine();
        let old = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .sync_engine.replace(Arc::clone(&sync_engine));
        drop(old);
        let controller = Arc::clone(self);
        let listener: ActivityTaskSyncIdleListener = Arc::new(move ||
            controller.try_start_collect_from_queue());
        sync_engine.add_on_idle_listener(listener).map_err(|error| error.to_string())
    }

    /// Original `registerLegacyListener`: append the same WMS listener object while the
    /// caller already holds ATMS.mGlobalLock. Registration never invokes the listener.
    /// DisplayContent uses this after AppTransitionController construction for its one
    /// FixedRotationTransitionListener; setWindowManager uses it earlier for WMS's notifier.
    #[cfg(target_os = "android")]
    pub fn register_legacy_listener(&self, listener: Arc<dyn ActivityTaskAppTransitionListener>) {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .legacy_listeners.push(listener);
    }

    /// Original `unregisterLegacyListener`: remove the first matching listener from the
    /// ArrayList while the caller holds ATMS.mGlobalLock; it does not invoke callbacks.
    /// The admitted listeners are WMS-owned objects whose Java equality is identity.
    #[cfg(target_os = "android")]
    pub fn unregister_legacy_listener(&self, listener: &Arc<dyn ActivityTaskAppTransitionListener>) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.legacy_listeners.iter().position(|candidate|
                std::ptr::eq(Arc::as_ptr(candidate).cast::<()>(), Arc::as_ptr(listener).cast::<()>()))
                .map(|index| state.legacy_listeners.remove(index))
        };
        drop(removed);
    }

    /// Runs DisplayArea's pre-configuration collection against the current transition only
    /// when the same live DisplayArea was explicitly collected.
    #[cfg(target_os = "android")]
    pub fn collect_for_display_area_change(&self, identity: usize,
        collect_descendants: impl FnOnce(&ActivityTaskTransition) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _global_monitor = self.global_lock.monitor.enter();
        let transition = self.fields_for_transition().collecting.clone();
        let Some(transition) = transition.filter(|transition| transition.has_participant(identity))
            else { return Ok(()); };
        transition.collect_display_area_visible_change(identity)?;
        collect_descendants(&transition)
    }

    fn start_legacy_sync_or_queue(&self, group: Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>,
        apply: Arc<dyn Fn(bool) -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        let (has_queued, engine) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (!state.queued.is_empty(), state.sync_engine.clone())
        };
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if has_queued || engine.has_active_sync() {
            let id = group.sync_id();
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .queued.push(QueuedCollection::Legacy(QueuedLegacySync { group, apply }));
            if native_framework::native_protolog_owner::wm_debug_window_transitions_min_enabled() {
                native_framework::native_protolog_owner::verbose_wm_debug_window_transitions_min_strings(
                    1463355909, &"Queueing legacy sync-set: %s".to_utf16_vec(),
                    &[Some(&id.to_string().to_utf16_vec())])?;
            }
            return Ok(());
        }
        engine.start_sync_set(group)?;
        apply(false)
    }
    fn try_start_collect_from_queue(&self) -> Result<(), CallbackFailure> {
        let _global_monitor = self.global_lock.monitor.enter();
        let (queued, collecting, engine) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.queued.first().cloned(), state.collecting.is_some(), state.sync_engine.clone())
        };
        let Some(queued) = queued else { return self.validate_idle_states(); };
        if collecting { return Ok(()); }
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if engine.has_active_sync() { return Ok(()); }
        let removed = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).queued.remove(0);
        drop(removed);
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(owner_retired)?;
        match &queued {
            QueuedCollection::Legacy(sync) => engine.start_sync_set(sync.group.clone())?,
            QueuedCollection::Sleep(transition)
            | QueuedCollection::Organizer { transition, .. } => self.start_collecting_transition(transition)?,
        }
        let posted = service.task_handler.typed(Arc::new(StartCollectionDispatcher))
            .send(StartCollectionMessage { service: service.clone(), queued },
                native_framework::native_handler_runtime::MessageOptions::default());
        match posted {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) =>
                Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

struct TransitionRegistrationRoot {
    _controller: Arc<ActivityTaskTransitionController>,
    _service: Arc<ActivityTaskManagerAuthority>,
}

type MetricConsumer = dyn Fn(i64) -> Result<(), CallbackFailure> + Send + Sync;
pub(super) struct TransitionMetricsReporter {
    peer: Mutex<Option<binder::WpIBinder>>,
    consumers: Mutex<Vec<(Option<binder::SpIBinder>, Arc<MetricConsumer>)>>,
}
impl TransitionMetricsReporter {
    fn new() -> Arc<Self> { Arc::new(Self { peer: Mutex::new(None), consumers: Mutex::new(Vec::new()) }) }
    pub(super) fn binder(self: &Arc<Self>) -> binder::SpIBinder {
        let mut slot = self.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer) = slot.as_ref().and_then(binder::WpIBinder::promote) { return peer; }
        let mut peer = crate::native_activity_task_manager::organizer_binder::transition_metrics_binder(self.clone());
        *slot = Some(peer.downgrade());
        peer
    }
    #[allow(dead_code)] // Original associate has no admitted positive Transition producer yet.
    pub(super) fn associate(&self, token: Option<binder::SpIBinder>, consumer: Arc<MetricConsumer>) {
        let retired = {
            let mut rows = self.consumers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = rows.iter().position(|row| row.0 == token) {
                Some(std::mem::replace(&mut rows[index].1, consumer))
            } else { rows.push((token, consumer)); None }
        };
        drop(retired);
    }
    pub(super) fn report(&self, token: Option<&binder::SpIBinder>, start: i64) -> Result<(), CallbackFailure> {
        let consumer = {
            let mut rows = self.consumers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if rows.is_empty() { return Ok(()); }
            rows.iter().position(|row| row.0.as_ref() == token).map(|index| rows.remove(index).1)
        };
        if let Some(consumer) = consumer { consumer(start)?; }
        Ok(())
    }
}

/// The original WindowOrganizerController creates task, display-area and task-fragment
/// organizer owners before TransitionController. They remain distinct owner identities.
#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct WindowOrganizerController {
    self_reference: Weak<Self>,
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    global_lock: Arc<ActivityTaskGlobal>,
    task_organizer: Arc<crate::native_activity_task_manager::task_organizer::TaskOrganizerController>,
    display_area_organizer: Arc<ActivityTaskDisplayAreaOrganizerController>,
    task_fragment_organizer: Arc<ActivityTaskFragmentOrganizerController>,
    transition_controller: Mutex<Option<Arc<ActivityTaskTransitionController>>>,
    binder: Mutex<Option<binder::SpIBinder>>,
    transaction_callbacks: Mutex<BTreeMap<i32, Option<Arc<
        native_framework::native_activity_task_manager_framework::window_transaction_callback::TransactionCallbackReference>>>>,
}

impl WindowOrganizerController {
    pub(super) fn binder(self: &Arc<Self>) -> binder::SpIBinder {
        let mut binder = self.binder.lock().unwrap_or_else(|e| e.into_inner());
        binder.get_or_insert_with(|| super::organizer_binder::window_binder(Arc::downgrade(self))).clone()
    }

    pub(super) fn reference(self: &Arc<Self>)
        -> native_framework::native_activity_task_manager_framework::window_organizer::WindowOrganizerControllerReference {
        native_framework::native_activity_task_manager_framework::window_organizer::WindowOrganizerControllerReference::local(
            self.binder(), self.clone())
    }
    pub(in crate::native_activity_task_manager) fn dispatch_task_pending_events(&self) -> Result<(), CallbackFailure> {
        self.task_organizer.dispatch_pending_events()
    }

    pub(in crate::native_activity_task_manager) fn dispatch_task_fragment_pending_events(&self) -> Result<(), String> {
        let pending = self.task_fragment_organizer.pending_events.lock()
            .map_err(|_| "TaskFragmentOrganizer pending-event lock poisoned".to_owned())?;
        if pending.values().all(Vec::is_empty) { Ok(()) } else {
            Err("TaskFragmentOrganizer pending-event dispatch is unpaired".to_owned())
        }
    }

    pub(in crate::native_activity_task_manager) fn construct(global_lock: Arc<ActivityTaskGlobal>) -> Result<Arc<Self>, String> {
        let controller = Arc::new_cyclic(|self_ref: &Weak<Self>| Self {
            self_reference: self_ref.clone(),
            service: Mutex::new(Weak::new()),
            global_lock: Arc::clone(&global_lock),
            task_organizer: crate::native_activity_task_manager::task_organizer::TaskOrganizerController::new(
                global_lock.clone(), self_ref.clone()),
            display_area_organizer: ActivityTaskDisplayAreaOrganizerController::new(
                global_lock.clone(), self_ref.clone()),
            task_fragment_organizer: Arc::new_cyclic(|fragment_ref| ActivityTaskFragmentOrganizerController {
                global_lock: Arc::clone(&global_lock),
                window_organizer: self_ref.clone(),
                self_ref: fragment_ref.clone(),
                binder: Mutex::new(None),
                organizer_states: Mutex::new(BTreeMap::new()),
                pending_events: Mutex::new(BTreeMap::new()),
            }),
            transition_controller: Mutex::new(None),
            binder: Mutex::new(None),
            transaction_callbacks: Mutex::new(BTreeMap::new()),
        });
        let transition = ActivityTaskTransitionController::construct(global_lock)?;
        *controller
            .transition_controller
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(transition);
        Ok(controller)
    }

    pub(in crate::native_activity_task_manager) fn transition_controller(&self) -> Arc<ActivityTaskTransitionController> {
        Arc::clone(
            self.transition_controller
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_ref()
                .expect("WindowOrganizerController constructor publishes TransitionController"),
        )
    }

    pub(in crate::native_activity_task_manager) fn display_area_organizer_controller(
        &self,
    ) -> Arc<ActivityTaskDisplayAreaOrganizerController> {
        Arc::clone(&self.display_area_organizer)
    }

    pub(in crate::native_activity_task_manager) fn task_fragment_organizer_controller(
        &self,
    ) -> Arc<ActivityTaskFragmentOrganizerController> {
        Arc::clone(&self.task_fragment_organizer)
    }

    pub(in crate::native_activity_task_manager) fn task_organizer(&self)
        -> Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerReference> {
        self.task_organizer.current_organizer()
    }

    pub(in crate::native_activity_task_manager) fn task_organizer_controller(&self) -> &Arc<crate::native_activity_task_manager::task_organizer::TaskOrganizerController> {
        &self.task_organizer
    }

    pub(in crate::native_activity_task_manager) fn service_for_organizer(&self) -> Result<Arc<ActivityTaskManagerAuthority>, CallbackFailure> {
        self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade()
            .ok_or_else(owner_retired)
    }

    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service.clone();
        self.transition_controller().bind_service(service);
    }
}

impl native_framework::native_activity_task_manager_framework::window_organizer::LocalWindowOrganizerController
    for WindowOrganizerController {
    fn apply_transaction(
        &self, transaction: Option<Arc<native_framework::native_window_container_transaction::WindowContainerTransaction>>,
    ) -> Result<(), CallbackFailure> {
        self.apply_original(transaction)
    }

    fn apply_sync_transaction(&self,
        transaction: Option<Arc<native_framework::native_window_container_transaction::WindowContainerTransaction>>,
        callback: Option<&binder::SpIBinder>) -> Result<i32, CallbackFailure> {
        self.apply_sync_original(transaction, callback)
    }
    fn register_transition_player(&self, player: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        let service = self.service_for_organizer()?;
        service.enforce_task_permission("registerTransitionPlayer()")?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let pid = caller.calling_pid();
        let uid = caller.calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let process = service.process_controller_for_launch_pid_uid(pid, uid)?;
        self.transition_controller().register_player(player, process)
    }
    fn transition_metrics_reporter(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        Ok(Some(self.transition_controller().metrics.binder()))
    }
    fn apply_token(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        self.service_for_organizer()?.enforce_task_permission("getApplyToken()")?;
        Ok(native_framework::native_surface_control_client::Transaction::default_apply_token())
    }
    fn display_area_controller(&self)
        -> Result<Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerControllerReference>, CallbackFailure> {
        Ok(Some(self.display_area_organizer.reference()))
    }
    fn task_controller(&self)
        -> Result<Option<native_framework::native_activity_task_manager_framework::task_organizer::TaskOrganizerControllerReference>,
            CallbackFailure> {
        Ok(Some(self.task_organizer.reference()))
    }
    fn task_fragment_controller(&self)
        -> Result<Option<native_framework::native_activity_task_manager_framework::window_organizer::TaskFragmentOrganizerControllerReference>,
            CallbackFailure> {
        let controller = &self.task_fragment_organizer;
        Ok(Some(native_framework::native_activity_task_manager_framework::window_organizer::TaskFragmentOrganizerControllerReference::local(
            controller.binder(), controller.clone())))
    }
}

impl ActivityTaskManagerAuthority {
    /// Original WallpaperController timeout forwards to this same back-navigation owner.
    pub fn start_back_animation_after_wallpaper_timeout(&self) -> Result<(), CallbackFailure> {
        self.back_navigation_controller.start_animation_after_wallpaper_timeout()
    }

    /// Root.performSurfacePlacementNoTrace's TaskOrganizer dispatch, even for empty Home.
    pub fn dispatch_task_organizer_pending_events(&self)
        -> Result<(), CallbackFailure> {
        let _monitor = self.global_lock.monitor.enter();
        let wm = self.lock_state().map_err(CallbackFailure::new)?.window_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if wm.is_layout_deferred_for_launch()? {
            return Ok(());
        }
        self.window_organizer_controller.dispatch_task_pending_events()
    }

    /// Root.performSurfacePlacementNoTrace's TaskFragmentOrganizer dispatch.
    pub fn dispatch_task_fragment_organizer_pending_events(&self)
        -> Result<(), ActivityTaskManagerError> {
        let _monitor = self.global_lock.monitor.enter();
        let wm = self.lock_state()?.window_manager.clone().ok_or(
            ActivityTaskManagerError::DependencyUnavailable("ATMS.mWindowManager"))?;
        if wm.is_layout_deferred().map_err(ActivityTaskManagerError::ExternalEffect)? {
            return Ok(());
        }
        self.window_organizer_controller.dispatch_task_fragment_pending_events()
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }

    /// Root.performSurfacePlacementNoTrace's BackNavigation readiness tail.
    pub fn on_back_navigation_focus_changed(&self,
        window: Option<&dyn native_framework::native_window_container_token_client::WindowContainerIdentity>)
        -> Result<(), CallbackFailure> {
        self.back_navigation_controller.on_focus_changed(window)
    }
    /// Same BackNavigationController and its original composed/showWallpaper guards.
    pub fn back_navigation_wallpaper_visible(&self) -> Result<bool, CallbackFailure> {
        self.back_navigation_controller.is_wallpaper_visible()
    }

    /// Root.performSurfacePlacementNoTrace's BackNavigation readiness tail.
    pub fn check_back_animation_ready(&self) -> Result<(), ActivityTaskManagerError> {
        let _monitor = self.global_lock.monitor.enter();
        self.back_navigation_controller.check_animation_ready()
            .map_err(ActivityTaskManagerError::ExternalEffect)
    }
}
