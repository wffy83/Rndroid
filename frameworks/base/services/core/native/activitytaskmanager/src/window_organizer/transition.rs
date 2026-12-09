// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WMCore's collecting, started and playing display transitions.

use super::{owner_retired, ActivityTaskTransitionController, ActivityTaskSyncEngine, OrganizerStart,
    QueuedCollection};
use crate::native_activity_task_manager::{ActivityTaskSyncGroup, ActivityTaskSyncMember, ActivityTaskSyncTransactionListener};
use binder::{Interface, SpIBinder, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use native_framework::{
    native_activity_task_manager_framework::{
        task_organizer::RunningTaskInfo,
        transition_info::{Change, Root, TransitionInfo},
        transition_request_info::{DisplayChange, TransitionRequestInfo},
    },
    native_handler_runtime::CallbackFailure,
    native_rect::Rect,
    native_remote_transition::RemoteTransition,
    native_surface_control_client::{sdk_transaction::TransactionObject, SurfaceControl, Transaction},
    native_system_clock_client::elapsed_realtime_nanos,
    native_window_container_token_client::{WindowContainerIdentity, WindowContainerToken},
};
use std::sync::{Arc, Mutex, MutexGuard, Once, Weak};

mod transient_finish;

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const KEYGUARD_VISIBILITY_FLAGS: i32 = 0x3900;
const KEYGUARD_LOCKED: i32 = 1 << 6;
const CLOSE: i32 = 2;
const APP_CRASHED: i32 = 1 << 4;
const WAKE: i32 = 11;
const SLEEP: i32 = 12;
const CHANGE: i32 = 6;
const IS_DISPLAY: i32 = 1 << 5;
const IS_WALLPAPER: i32 = 1 << 1;
const INVISIBLE: i32 = 1 << 10;
const CHANGE_DISPLAY_POWER_REASON: i32 = 1 << 1;
const IS_RECENTS: i32 = 1 << 7;
const WINDOWING_MODE_PINNED: i32 = 2;

/// WMS facet of the original display used by Transition and its ReadyTracker.
pub trait ActivityTaskTransitionDisplay: WindowContainerIdentity {
    /// ID of this same DisplayContent.
    fn transition_display_id(&self) -> i32;
    /// Rechecks the same display's actual sleep condition before a deferred sleep signal.
    fn should_sleep_for_transition(&self) -> Result<bool>;
    /// Reads the selected display's KeyguardController state at transaction readiness.
    fn keyguard_locked_for_transition(&self) -> Result<bool>;
    /// Original visibility gate in collectVisibleChange.
    fn screen_drawn_for_transition(&self) -> Result<bool>;
    /// Captures the existing container Surface for a non-BLAST display-area change.
    fn freeze_display_area_for_transition(&self, area: &TransitionSurfaceState)
        -> Result<Option<Arc<SurfaceControl>>>;
    /// Creates an animation-root Surface beside the top actual participant.
    fn make_transition_root(&self, transaction: &mut Transaction, parent: &TransitionRootParent)
        -> Result<Arc<Root>>;
    /// Restores window ordering from this same display's live hierarchy.
    fn assign_transition_finish_layers(&self, transaction: &mut Transaction) -> Result;
    /// Merges a sync transaction for an aborted transition into pending placement.
    fn merge_aborted_transition(&self, start: &TransactionObject) -> Result;
    /// Applies the display's pending rotation inside the organizer start transaction.
    fn apply_rotation_configuration_for_transition(&self) -> Result;
    /// Stages the original AsyncRotationController's leashes in the Shell start transaction.
    fn setup_display_rotation_start(&self, transaction: &mut Transaction) -> Result;
    /// Completes eligible asynchronous token operations after Shell's transition ends.
    fn on_display_rotation_transition_finished(&self) -> Result;
    /// Releases the outgoing IME snapshot when this display's transition ends.
    fn remove_ime_screenshot_for_transition(&self) -> Result;
    /// Releases asynchronous token work when the collection has no playable start transaction.
    fn abort_display_rotation_transition(&self) -> Result;
    /// Original WMS.updateRotation(false, false) at display transition completion.
    fn recheck_rotation_after_transition(&self) -> Result;
}

/// WMS facet of an actual captured WindowContainer and its animatable parent.
pub trait ActivityTaskTransitionParticipant: WindowContainerIdentity {
    /// The original WindowContainer allocation used by the rest of WMS.
    fn transition_identity(&self) -> usize;
    /// Display from the participant's original parent chain.
    fn transition_display_id(&self) -> Result<i32>;
    /// Includes this container and its actual children.
    fn transition_contains(&self, identity: usize) -> Result<bool>;
    /// Anchor for promotion when an activity is the only visible child of its Task.
    fn transition_promotion_parent(&self) -> Result<Option<Arc<dyn ActivityTaskTransitionParticipant>>>;
    /// Snapshots requested visibility, bounds, and the same Surface operands.
    fn transition_surface_state(&self) -> Result<TransitionSurfaceState>;
    /// Same WMS WindowContainer sync member, except stable wallpaper.
    fn transition_sync_member(&self) -> Result<Option<Arc<dyn ActivityTaskSyncMember>>>;
    /// Visible activities commit before onTransitionReady and hidden ones at finish.
    fn commit_transition_visibility(&self, visible: bool) -> Result;
    /// Commits visible ActivityRecord windows into the actual start transaction.
    fn commit_transition_start(&self, _transaction: &mut Transaction) -> Result {
        self.commit_transition_visibility(true)
    }
    /// ActivityRecord records a closing task at the selected phase of this transition.
    fn record_closing_task_snapshot(&self, _sent_at_ns: Option<i64>) -> Result { Ok(()) }
    /// Determines whether a previously visible ActivityRecord may be hidden when the screen is off.
    fn commit_hidden_after_screen_off(&self) -> Result<bool> { Ok(false) }
    /// Whether the original container is an ActivityRecord eligible for a start-transaction show.
    fn is_activity_for_transition_show(&self) -> bool { false }
    /// Restores the visibility-policy flag on the original Home/Recents Task.
    fn set_transient_task_system_ui_flags(&self, _allowed: bool) -> Result {
        Err(unsupported("Only a Task can control transient-launch system bar appearance"))
    }
    /// Rechecks current requested visibility when a transient launch ends.
    fn transition_requested_visibility(&self) -> Result<bool> {
        Ok(self.transition_surface_state()?.visible)
    }
    /// The current Task, if any, of this transient ActivityRecord affects system UI.
    fn transient_activity_can_affect_system_ui(&self) -> Result<bool> { Ok(false) }
    /// Enumerates ActivityRecords in a collected transient-hide root Task.
    fn visit_transient_hide_activities(&self,
        _visit: &mut dyn FnMut(usize, Arc<dyn ActivityTaskTransitionParticipant>) -> Result) -> Result {
        Err(unsupported("Transient-hide activities must belong to a Task"))
    }
    /// Rechecks this activity's visibility when the last transition has ended.
    fn validate_transition_visibility(&self) -> Result {
        Err(unsupported("Only an ActivityRecord can validate committed app visibility"))
    }
    /// Records entry and resynchronizes focus if this transient launch is still visible.
    fn finish_transient_launch(&self) -> Result<bool> {
        Err(unsupported("Only an ActivityRecord can finish a transient launch"))
    }
    /// Refreshes a possibly stale visible start for a Task or ActivityRecord.
    fn committed_visibility_after_earlier_transition(&self) -> Result<Option<bool>> { Ok(None) }
    /// Eligible ActivityRecord token for the old app-transition listeners.
    fn legacy_transition_finish_token(&self) -> Option<&SpIBinder> { None }
    /// Refreshes the actual ActivityRecordInputSink after Shell releases the transition.
    fn finish_transition_input_sink(&self, _transaction: &mut Option<Transaction>) -> Result { Ok(()) }
    /// A WindowToken with a different display rotation presents its own animation leash.
    fn fixed_rotation_animation_surface(&self, _transaction: &mut Transaction)
        -> Result<Option<Arc<SurfaceControl>>> { Ok(None) }
    /// Activity geometry advertised to Shell when the rotation leash absorbs the difference.
    fn fixed_rotation_animation_layout(&self) -> Result<Option<(i32, Rect)>> { Ok(None) }
    /// Lets WMS continue a deferred display rotation once this participant is out of transition.
    fn finish_fixed_rotation_after_transition(&self) -> Result { Ok(()) }
}

/// The original WMS WindowState queued while its ActivityRecord is transitioning.
pub trait TransitionExitWindow: Send + Sync {
    /// The same WindowState allocation across relayout, exit and removal.
    fn exit_window_identity(&self) -> usize;
    /// Runs the original exit callback when no transition still owns the window.
    fn finish_exit_if_released(&self, controller: &ActivityTaskTransitionController) -> Result<bool>;
}

/// Captured ChangeInfo values for one participant and its existing parent.
#[derive(Clone)]
pub struct TransitionSurfaceState {
    /// The original organizer token, nullable on containers without a remote token.
    pub token: Option<Arc<WindowContainerToken>>,
    /// Current real Surface, before any Shell animation reparenting.
    pub surface: Option<Arc<SurfaceControl>>,
    /// Parent to which the participant's Surface is restored at finish.
    pub parent_surface: Option<Arc<SurfaceControl>>,
    /// Original ancestor surfaces, from the direct parent up toward the display.
    pub ancestors: Vec<TransitionRootParent>,
    /// Current absolute window bounds.
    pub bounds: Rect,
    /// Resolved TaskFragment crop at finish. Other targets drop their animation crop.
    pub finish_crop: Option<[i32; 2]>,
    /// Position recorded on the participant's actual Surface within its parent.
    pub position: (i32, i32),
    /// Layer order index from the original window tree.
    pub order: i32,
    /// Rotation of this container's configuration.
    pub rotation: i32,
    /// Windowing mode when this state was read, including PiP before collection.
    pub windowing_mode: i32,
    /// Current requested visibility.
    pub visible: bool,
    /// Applicable TransitionInfo.Change flags.
    pub flags: i32,
    /// Live Task metadata when this container is a Task.
    pub task_info: Option<Arc<RunningTaskInfo>>,
}

/// One original parent, with the animation root's position and child layer.
#[derive(Clone)]
pub struct TransitionRootParent {
    /// Exact parent Surface.
    pub surface: Arc<SurfaceControl>,
    /// Screen origin of this parent.
    pub offset: [i32; 2],
    /// Layer of the top participant's ancestor immediately below this parent.
    pub layer: i32,
}

fn identity(container: &dyn WindowContainerIdentity) -> usize {
    container as *const dyn WindowContainerIdentity as *const () as usize
}

struct Token;
impl Interface for Token {}
impl Remotable for Token {
    fn get_descriptor() -> &'static str { "com.android.server.wm.Transition$Token" }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr])
        -> std::result::Result<(), StatusCode> {
        Interface::dump(self, file, args)
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("Transition.Token Binder class") }
    }
    fn on_transact(&self, _: TransactionCode, _: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> std::result::Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

#[derive(Clone)]
struct Collected {
    participant: Arc<dyn ActivityTaskTransitionParticipant>,
    before: Arc<TransitionSurfaceState>,
    promote: Option<(Arc<dyn ActivityTaskTransitionParticipant>, Arc<TransitionSurfaceState>)>,
    existence: bool,
    known_config_changes: u32,
    snapshot: Option<Arc<SurfaceControl>>,
}

/// The ActivityRecord is the launch key. The Task references are the actual
/// leaf, its root and the root it must return behind on cancellation.
struct TransientLaunch {
    activity: Arc<dyn ActivityTaskTransitionParticipant>,
    task: Arc<dyn ActivityTaskTransitionParticipant>,
    root: Arc<dyn ActivityTaskTransitionParticipant>,
    restore_below: Option<Arc<dyn ActivityTaskTransitionParticipant>>,
}

struct Presentation {
    info: Arc<TransitionInfo>,
    start: Arc<TransactionObject>,
    finish: Arc<TransactionObject>,
    cleanup: Arc<TransactionObject>,
    visible_at_end: Vec<usize>,
    contains_display_change: bool,
}

struct ReportedParent {
    surface: Arc<SurfaceControl>,
    token: Arc<WindowContainerToken>,
}

impl ReportedParent {
    fn token_for_surface(parents: &[Self], surface: &SurfaceControl) -> Option<Arc<WindowContainerToken>> {
        parents.iter().find(|parent| parent.surface.is_same_surface(surface))
            .map(|parent| parent.token.clone())
    }

    fn end_token(parents: &[Self], state: &TransitionSurfaceState)
        -> Option<Arc<WindowContainerToken>> {
        state.ancestors.iter().find_map(|ancestor|
            Self::token_for_surface(parents, &ancestor.surface))
    }

    fn last_token(parents: &[Self], before: &TransitionSurfaceState, after: &TransitionSurfaceState)
        -> Option<Arc<WindowContainerToken>> {
        let start = before.parent_surface.as_ref()?;
        if after.parent_surface.as_ref().is_some_and(|end| start.is_same_surface(end)) {
            return None;
        }
        Self::token_for_surface(parents, start)
    }
}

enum Phase {
    Collecting,
    Started,
    Playing(Arc<Presentation>),
    Finished,
    Aborted,
}

struct Fields {
    group: Option<Arc<dyn ActivityTaskSyncGroup>>,
    phase: Phase,
    ready: bool,
    send_to_player: bool,
    sent_at_ns: i64,
    remote_animation_app: Option<SpIBinder>,
    prior_visibility_might_be_dirty: bool,
    status_bar_transition_delay: Option<i64>,
    flags: i32,
    participants: Vec<Collected>,
    transient_launches: Vec<TransientLaunch>,
    transient_hide_tasks: Vec<Arc<dyn ActivityTaskTransitionParticipant>>,
}

/// The same Transition is retained by the controller while collecting or playing.
pub struct Transition {
    controller: Weak<ActivityTaskTransitionController>,
    engine: Arc<dyn ActivityTaskSyncEngine>,
    pub(super) token: SpIBinder,
    pub(super) transit: i32,
    display: Arc<dyn ActivityTaskTransitionDisplay>,
    fields: Mutex<Fields>,
}

struct SyncListener(Weak<Transition>);
impl ActivityTaskSyncTransactionListener for SyncListener {
    fn on_transaction_ready(&self, id: i32, start: Arc<TransactionObject>) -> Result {
        if let Some(transition) = self.0.upgrade() {
            return transition.on_transaction_ready(id, start);
        }
        start.with_transaction(|transaction| transaction.apply());
        Ok(())
    }
    fn object_to_string(&self) -> Result<Vec<u16>> {
        let id = self.0.upgrade().map_or(-1, |transition| transition.sync_id());
        Ok(format!("Transition#{id}").encode_utf16().collect())
    }
}

struct StartBeforeDisplayEnabled {
    service: Arc<crate::native_activity_task_manager::ActivityTaskManagerAuthority>,
    transition: Arc<Transition>,
}

struct LocalStartDispatcher;

impl native_framework::native_handler_runtime::TypedEventDispatcher<StartBeforeDisplayEnabled>
    for LocalStartDispatcher {
    fn dispatch(&self, event: StartBeforeDisplayEnabled) {
        self.try_dispatch(event).expect("TransitionController local start failed");
    }

    fn try_dispatch(&self, event: StartBeforeDisplayEnabled) -> Result {
        event.service.window_manager_global_lock().with_lock(|| {
            let controller = event.service.get_transition_controller();
            if controller.is_current_collection(&event.transition) {
                event.transition.mark_started()?;
            }
            Ok(())
        })
    }
}

impl Transition {
    fn new(controller: &ActivityTaskTransitionController, engine: Arc<dyn ActivityTaskSyncEngine>,
        transit: i32, flags: i32, display: Arc<dyn ActivityTaskTransitionDisplay>) -> Arc<Self> {
        Arc::new(Self {
            controller: controller.self_reference.clone(), engine, token: Binder::new(Token).as_binder(),
            transit, display,
            fields: Mutex::new(Fields {
                group: None, phase: Phase::Collecting, ready: false, send_to_player: false,
                sent_at_ns: 0,
                remote_animation_app: None,
                prior_visibility_might_be_dirty: false,
                status_bar_transition_delay: None,
                flags, participants: Vec::new(),
                transient_launches: Vec::new(),
                transient_hide_tasks: Vec::new(),
            }),
        })
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn set_remote_animation_app(&self, app: Option<SpIBinder>) {
        self.fields().remote_animation_app = app;
    }

    pub(super) fn remote_animation_app(&self) -> Option<SpIBinder> {
        self.fields().remote_animation_app.clone()
    }

    fn sync_id(&self) -> i32 { self.fields().group.as_ref().map_or(-1, |group| group.sync_id()) }

    fn start_collecting(self: &Arc<Self>) -> Result {
        let listener = Arc::new(SyncListener(Arc::downgrade(self)));
        let group = self.engine.prepare_sync_set(listener, "Transition")?;
        let id = group.sync_id();
        self.fields().group = Some(group.clone());
        self.engine.start_sync_set(group)?;
        let controller = self.controller.upgrade().ok_or_else(owner_retired)?;
        self.engine.set_sync_method(id, i32::from(controller.blast_sync_method))
    }

    pub(super) fn handles_display(&self, display: i32) -> bool {
        self.display.transition_display_id() == display
    }

    fn same_display(&self, display: &dyn ActivityTaskTransitionDisplay) -> bool {
        identity(self.display.as_ref()) == identity(display)
    }

    pub(super) fn includes(&self, container: &dyn WindowContainerIdentity, descendants: bool) -> Result<bool> {
        self.includes_identity(identity(container), descendants)
    }

    pub(super) fn is_transient_launch(&self, identity: usize) -> bool {
        self.fields().transient_launches.iter().any(|launch|
            launch.activity.transition_identity() == identity)
    }

    pub(super) fn has_transient_launches(&self) -> bool {
        !self.fields().transient_launches.is_empty()
    }

    pub(super) fn can_apply_dim(&self, dim_host: Option<usize>) -> Result<bool> {
        let activities = self.fields().transient_launches.iter()
            .map(|launch| launch.activity.clone()).collect::<Vec<_>>();
        if activities.is_empty() {
            return Ok(true);
        }
        let Some(host) = dim_host else { return Ok(false); };
        if self.is_in_transient_hide(host)? {
            return Ok(true);
        }
        for activity in activities.iter().rev() {
            if activity.transient_activity_can_affect_system_ui()? { return Ok(false); }
        }
        Ok(true)
    }

    pub(super) fn is_in_transient_hide(&self, identity: usize) -> Result<bool> {
        let hidden = self.fields().transient_hide_tasks.clone();
        for task in hidden.iter().rev() {
            if task.transition_contains(identity)? { return Ok(true); }
        }
        Ok(false)
    }

    pub(super) fn transient_restore_target(&self, identity: usize)
        -> Result<Option<Arc<dyn ActivityTaskTransitionParticipant>>> {
        Ok(self.fields().transient_launches.iter().find(|launch| [
            launch.activity.transition_identity(), launch.task.transition_identity(),
            launch.root.transition_identity(),
        ].contains(&identity)).and_then(|launch| launch.restore_below.clone()))
    }

    pub(super) fn set_transient_launch(&self,
        activity: Arc<dyn ActivityTaskTransitionParticipant>,
        task: Arc<dyn ActivityTaskTransitionParticipant>,
        root: Arc<dyn ActivityTaskTransitionParticipant>,
        restore_below: Option<Arc<dyn ActivityTaskTransitionParticipant>>,
        hidden_roots: Vec<Arc<dyn ActivityTaskTransitionParticipant>>,
        visible_leaves: Vec<Arc<dyn ActivityTaskTransitionParticipant>>) -> Result {
        self.collect(activity.clone(), false)?;
        self.collect(task.clone(), false)?;
        self.collect(root.clone(), false)?;
        for leaf in visible_leaves {
            self.collect(leaf, false)?;
        }
        task.set_transient_task_system_ui_flags(false)?;
        let mut fields = self.fields();
        let entry = TransientLaunch { activity, task, root, restore_below };
        if let Some(current) = fields.transient_launches.iter_mut().find(|launch|
            launch.activity.transition_identity() == entry.activity.transition_identity()) {
            *current = entry;
        } else {
            fields.transient_launches.push(entry);
        }
        fields.transient_hide_tasks.extend(hidden_roots);
        fields.flags |= IS_RECENTS;
        Ok(())
    }

    fn restore_transient_task_policy(&self) -> Result {
        let controller = self.controller.upgrade().ok_or_else(owner_retired)?;
        let releases = {
            let fields = self.fields();
            fields.transient_launches.iter().map(|launch| launch.task.clone()).collect::<Vec<_>>()
        };
        if releases.is_empty() { return Ok(()); }
        let other_transitions = {
            let state = controller.fields_for_transition();
            state.collecting.iter().chain(state.playing.values())
                .filter(|transition| transition.token != self.token)
                .cloned().collect::<Vec<_>>()
        };
        let mut result = Ok(());
        for task in releases {
            let identity = task.transition_identity();
            if other_transitions.iter().any(|transition| transition.controls_task_system_ui(identity)) {
                continue;
            }
            result = result.and(task.set_transient_task_system_ui_flags(true));
        }
        result
    }

    fn controls_task_system_ui(&self, task_identity: usize) -> bool {
        let fields = self.fields();
        match fields.phase {
            Phase::Aborted | Phase::Finished => false,
            _ => fields.transient_launches.iter().any(|launch|
                launch.task.transition_identity() == task_identity),
        }
    }

    pub(super) fn includes_identity(&self, identity: usize, descendants: bool) -> Result<bool> {
        if identity == self.display.as_ref() as *const dyn ActivityTaskTransitionDisplay as *const () as usize {
            return Ok(true);
        }
        let members = self.fields().participants.clone();
        for member in members {
            if member.participant.transition_identity() == identity { return Ok(true); }
            if descendants && member.participant.transition_contains(identity)? { return Ok(true); }
            if let Some((parent, _)) = member.promote {
                if parent.transition_identity() == identity { return Ok(true); }
            }
        }
        Ok(false)
    }

    /// Exact collected membership, excluding ancestors captured only as ChangeInfo.
    pub fn has_participant(&self, identity: usize) -> bool {
        self.fields().participants.iter().any(|member| member.participant.transition_identity() == identity)
    }

    /// Adds a real visible descendant to this display-area change's collection.
    pub fn collect_display_area_descendant(&self, participant: Arc<dyn ActivityTaskTransitionParticipant>) -> Result {
        self.collect(participant, false)
    }

    pub(super) fn collect(&self, participant: Arc<dyn ActivityTaskTransitionParticipant>, existence: bool) -> Result {
        let display = participant.transition_display_id()?;
        // ActivityStarter collects the newly allocated record before Task.addChild.
        if display != -1 && !self.handles_display(display) {
            return Err(unsupported("Transition participants on a second display"));
        }
        let identity = participant.transition_identity();
        {
            let mut fields = self.fields();
            if let Some(existing) = fields.participants.iter_mut()
                .find(|existing| existing.participant.transition_identity() == identity) {
                existing.existence |= existence;
                return Ok(());
            }
        }

        let before = Arc::new(participant.transition_surface_state()?);
        let display_identity = Arc::as_ptr(&self.display).cast::<()>() as usize;
        let sync = before.flags & IS_WALLPAPER == 0 || self.has_participant(display_identity);
        let promote = participant.transition_promotion_parent()?.map(|parent| {
            Ok::<_, CallbackFailure>((parent.clone(), Arc::new(parent.transition_surface_state()?)))
        }).transpose()?;
        self.fields().participants.push(Collected {
            participant: participant.clone(), before, promote, existence,
            known_config_changes: 0, snapshot: None,
        });
        if sync {
            if let Some(member) = participant.transition_sync_member()? {
                self.engine.add_to_sync_set(self.sync_id(), member)?;
            }
        }
        Ok(())
    }

    fn capture_display_configuration(&self, participant: Arc<dyn ActivityTaskTransitionParticipant>,
        changes: u32) -> Result {
        let identity = participant.transition_identity();
        let was_collected = self.has_participant(identity);
        self.collect(participant, false)?;
        if was_collected { return Ok(()); }
        self.fields().participants.iter_mut()
            .find(|member| member.participant.transition_identity() == identity)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.known_config_changes = changes;
        self.collect_display_area_visible_change(identity)
    }

    pub(super) fn collect_display_area_visible_change(&self, identity: usize) -> Result {
        let area = {
            let fields = self.fields();
            let method = fields.group.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.sync_method();
            if method == 1 /* BLAST */ { return Ok(()); }
            fields.participants.iter()
                .find(|member| member.participant.transition_identity() == identity)
                .cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        if !self.display.screen_drawn_for_transition()? {
            self.fields().flags |= INVISIBLE;
            return Ok(());
        }
        if area.snapshot.is_none() && area.before.visible && area.participant.transition_requested_visibility()? {
            let screenshot = self.display.freeze_display_area_for_transition(&area.before)?;
            let mut fields = self.fields();
            let member = fields.participants.iter_mut()
                .find(|member| member.participant.transition_identity() == identity)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            member.snapshot = screenshot;
        }
        Ok(())
    }

    fn add_request(&self, flags: i32) -> Result {
        self.fields().flags |= flags & KEYGUARD_VISIBILITY_FLAGS;
        self.set_ready(false)
    }

    fn request_start(self: &Arc<Self>, player: &native_framework::native_activity_task_manager_framework::transition_player::TransitionPlayerReference,
        trigger_task: Option<Arc<RunningTaskInfo>>) -> Result {
        self.request_start_with_remote(player, trigger_task, None)
    }

    fn request_start_with_remote(self: &Arc<Self>, player: &native_framework::native_activity_task_manager_framework::transition_player::TransitionPlayerReference,
        trigger_task: Option<Arc<RunningTaskInfo>>, remote: Option<Arc<RemoteTransition>>) -> Result {
        if let Some(remote) = remote.as_ref() {
            self.set_remote_animation_app(remote.app_thread.clone());
        }
        self.request_start_with_display_info(player, trigger_task, remote, None)
    }

    fn request_start_with_display_info(self: &Arc<Self>, player: &native_framework::native_activity_task_manager_framework::transition_player::TransitionPlayerReference,
        trigger_task: Option<Arc<RunningTaskInfo>>, remote: Option<Arc<RemoteTransition>>,
        display_change: Option<DisplayChange>) -> Result {
        let controller = self.controller.upgrade().ok_or_else(owner_retired)?;
        let waiting = controller.fields_for_transition().waiting_for_display_enabled;
        self.fields().send_to_player = !waiting;
        if waiting {
            return controller.post_local_transition_start(self.clone());
        }
        let request = Arc::new(TransitionRequestInfo {
            transition_type: self.transit, trigger_task, remote, display_change,
        });
        if let Err(failure) = player.request_start_transition(Some(&self.token), Some(request)) {
            if !native_framework::native_binder_death::is_remote_callback_failure(&failure) {
                return Err(failure);
            }
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "Transition", &format!("Error requesting transition: {failure}"));
            self.mark_started()?;
        }
        Ok(())
    }

    pub(super) fn mark_started(&self) -> Result {
        let ready = {
            let mut fields = self.fields();
            if !matches!(fields.phase, Phase::Collecting) { return Ok(()); }
            fields.phase = Phase::Started;
            fields.ready
        };
        if ready { self.engine.set_sync_ready(self.sync_id())?; }
        Ok(())
    }

    pub(super) fn apply_display_change_if_needed(&self) -> Result {
        let collected_display = self.fields().participants.iter()
            .any(|participant| participant.before.flags & IS_DISPLAY != 0);
        if collected_display {
            self.display.apply_rotation_configuration_for_transition()?;
        }
        Ok(())
    }

    pub(super) fn set_ready(&self, ready: bool) -> Result {
        let started = {
            let mut fields = self.fields();
            fields.ready = ready;
            matches!(fields.phase, Phase::Started)
        };
        if started { self.engine.set_sync_ready_state(self.sync_id(), ready)?; }
        Ok(())
    }

    /// The synchronously committed close request releases readiness on this same collection.
    pub fn mark_close_ready(&self) -> Result {
        self.set_ready(true)
    }

    fn abort(&self) -> Result {
        self.fields().phase = Phase::Aborted;
        let aborted = self.engine.abort_sync_set(self.sync_id());
        let restored = self.restore_transient_task_policy();
        aborted.and(restored)?;
        self.controller.upgrade().ok_or_else(owner_retired)?
            .dispatch_legacy_app_transition_cancelled()
    }

    fn play_now(&self) -> Result {
        self.set_ready(true)?;
        self.mark_started()?;
        self.engine.process_ready_syncs()
    }

    fn presentation(&self, controller: &ActivityTaskTransitionController, start: Arc<TransactionObject>,
        members: &[Collected], flags: i32) -> Result<Arc<Presentation>> {
        let info = TransitionInfo::new(self.transit, flags);
        info.set_debug_id(self.sync_id());
        let mut changes = Vec::new();
        let mut visible_at_end = Vec::new();
        let mut activity_surfaces = Vec::new();
        let (transient, prior_visibility_might_be_dirty) = {
            let fields = self.fields();
            (!fields.transient_launches.is_empty(), fields.prior_visibility_might_be_dirty)
        };
        let transient_targets = self.fields().transient_launches.iter().flat_map(|launch| [
            launch.activity.transition_identity(), launch.task.transition_identity(),
            launch.root.transition_identity(),
        ]).collect::<Vec<_>>();
        for member in members {
            let after = member.participant.transition_surface_state()?;
            let id = member.participant.transition_identity();
            let hidden = transient && self.is_in_transient_hide(id)?;
            let is_launch = transient_targets.contains(&id);
            if after.visible {
                if !transient { visible_at_end.push(id); }
                if member.participant.is_activity_for_transition_show() {
                    activity_surfaces.push((after.surface.clone(), after.ancestors.clone()));
                }
            }
            let mut before = member.before.clone();
            if prior_visibility_might_be_dirty {
                before = transient_finish::refresh_prior_visibility(&before, member.participant.as_ref())?;
            }
            if !hidden && !is_launch && !surface_changed(&before, &after)
                && !(after.visible && member.known_config_changes != 0) { continue; }
            let mut target = after;
            let mut participant = member.participant.clone();
            let mut existence = member.existence;
            if let Some((parent, parent_before)) = &member.promote {
                if member.participant.transition_promotion_parent()?.is_some_and(|current|
                    current.transition_identity() == parent.transition_identity()) {
                    let parent_before = if prior_visibility_might_be_dirty {
                        transient_finish::refresh_prior_visibility(parent_before, parent.as_ref())?
                    } else {
                        parent_before.clone()
                    };
                    let parent_after = parent.transition_surface_state()?;
                    if (is_launch || parent_before.visible != parent_after.visible)
                        && parent_after.visible == target.visible {
                        before = parent_before;
                        target = parent_after;
                        participant = parent.clone();
                        existence = false;
                    }
                }
            }
            if target.surface.is_some() {
                changes.push((before, target, existence, member.snapshot.clone(), hidden, participant));
            }
        }
        changes.sort_by(|left, right| right.1.order.cmp(&left.1.order));
        // A Task collected directly may also be the sole-activity promotion target.
        changes.dedup_by(|left, right| match (&left.1.surface, &right.1.surface) {
            (Some(a), Some(b)) => a.is_same_surface(b),
            _ => false,
        });
        let contains_display_change = changes.iter().any(|(_, target, _, _, _, _)| target.flags & IS_DISPLAY != 0);

        // An older queued finish can hide the activity or an intermediate ancestor that this
        // transition shows again. Include the show in this start transaction even if the
        // corresponding surface has no Change of its own.
        start.with_transaction(|start| {
            for (activity, parents) in &activity_surfaces {
                if let Some(activity) = activity { start.show(activity)?; }
                for parent in parents {
                    if changes.iter().any(|(_, target, _, _, _, _)| target.surface.as_ref()
                        .is_some_and(|surface| surface.is_same_surface(&parent.surface))) {
                        break;
                    }
                    start.show(&parent.surface)?;
                }
            }
            Ok::<(), CallbackFailure>(())
        })?;
        if contains_display_change {
            start.with_transaction(|transaction| self.display.setup_display_rotation_start(transaction))?;
        }

        let mut finish = Transaction::new();
        let mut cleanup = Transaction::new();
        if let Some((_, top, _, _, _, _)) = changes.iter().find(|(_, target, _, _, _, _)| target.flags & IS_WALLPAPER == 0) {
            let root_parent = top.ancestors.iter().find(|parent|
                changes.iter().filter(|(_, target, _, _, _, _)| target.flags & IS_WALLPAPER == 0)
                    .all(|(_, target, _, _, _, _)| target.ancestors.iter()
                        .any(|ancestor| ancestor.surface.is_same_surface(&parent.surface))))
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = start.with_transaction(|start| self.display.make_transition_root(start, root_parent))?;
            let display = self.display.transition_display_id();
            // Report the same participating Task ancestor so Shell can separate
            // its organized root from the actual leaf that gets a Recents leash.
            let reported_parents = changes.iter().filter_map(|(_, target, _, _, _, _)| {
                (target.task_info.is_some() || target.flags & IS_DISPLAY != 0).then_some(())?;
                Some(ReportedParent { token: target.token.clone()?, surface: target.surface.clone()? })
            }).collect::<Vec<_>>();
            for (before, after, existence, snapshot, hidden, participant) in changes {
                let fixed_leash = if controller.use_shell_transitions_rotation() { None } else {
                    start.with_transaction(|transaction| participant.fixed_rotation_animation_surface(transaction))?
                };
                let fixed_layout = if fixed_leash.is_some() {
                    participant.fixed_rotation_animation_layout()?
                } else { None };
                let surface = fixed_leash.as_ref().or(after.surface.as_ref())
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let end_parent = ReportedParent::end_token(&reported_parents, &after);
                let last_parent = ReportedParent::last_token(&reported_parents, &before, &after);
                let change = Change::new(after.token, SurfaceControl::copy_of(surface, "TransitionInfo.Change")?);
                {
                    let mut fields = change.fields();
                    fields.mode = if hidden { if existence { 2 } else { 4 } } // CLOSE / TO_BACK
                        else if before.visible == after.visible { 6 } // CHANGE
                        else if after.visible { if existence { 1 } else { 3 } } // OPEN / TO_FRONT
                        else if existence { 2 } else { 4 }; // CLOSE / TO_BACK
                    fields.flags = after.flags | (before.flags & 1); // FLAG_SHOW_WALLPAPER from either state
                    fields.parent = end_parent;
                    fields.last_parent = last_parent;
                    if after.visible && before.visible && before.order < after.order
                        && before.bounds == after.bounds && before.position == after.position
                        && before.rotation == after.rotation && fields.last_parent.is_none() {
                        fields.flags |= 1 << 20; // FLAG_MOVED_TO_TOP
                    }
                    fields.start_bounds = before.bounds;
                    let (end_rotation, end_bounds) = fixed_layout.unwrap_or((after.rotation, after.bounds));
                    fields.end_bounds = end_bounds;
                    fields.end_offset = [after.position.0, after.position.1];
                    fields.start_display = display;
                    fields.end_display = display;
                    fields.start_rotation = before.rotation;
                    fields.end_rotation = end_rotation;
                    fields.task = after.task_info;
                    fields.snapshot = snapshot.as_ref().map(|snapshot|
                        SurfaceControl::copy_of(snapshot, "TransitionInfo.Snapshot")).transpose()?;
                }
                if after.flags & IS_DISPLAY != 0 && before.rotation != after.rotation {
                    // Shell animates the windowing layer. The fixed buffer
                    // hint was set on its parent, the actual display Surface.
                    let display_surface = after.parent_surface.as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    cleanup.unset_fixed_transform_hint(display_surface)?;
                }
                info.add_change(change);
                finish.reparent_nullable(surface, after.parent_surface.as_deref())?;
                finish.set_position(surface, after.position.0 as f32, after.position.1 as f32)?;
                if after.parent_surface.is_some() {
                    if let Some([width, height]) = after.finish_crop {
                        finish.set_window_crop(surface, width, height)?;
                    } else {
                        finish.set_crop(surface, None)?;
                    }
                }
                finish.set_matrix(surface, 1.0, 0.0, 0.0, 1.0)?;
                finish.set_alpha(surface, 1.0)?;
                finish.set_corner_radius(surface, 0.0)?;
                if after.visible { finish.show(surface)?; } else { finish.hide(surface)?; }
            }
            controller.with_finish_layers(|| self.display.assign_transition_finish_layers(&mut finish))?;
            finish.reparent_nullable(&root.leash, None)?;
            cleanup.reparent_nullable(&root.leash, None)?;
            info.add_root(root);
        }
        for snapshot in members.iter().filter_map(|member| member.snapshot.as_ref()) {
            cleanup.reparent_nullable(snapshot, None)?;
        }
        Ok(Arc::new(Presentation {
            info, start, finish: TransactionObject::new(finish), cleanup: TransactionObject::new(cleanup),
            visible_at_end, contains_display_change,
        }))
    }

    fn on_transaction_ready(&self, id: i32, start: Arc<TransactionObject>) -> Result {
        if id != self.sync_id() { return self.display.merge_aborted_transition(&start); }
        let controller = self.controller.upgrade().ok_or_else(owner_retired)?;
        let (aborted, transient, flags, members, send_to_player, status_bar_delay) = {
            let fields = self.fields();
            (matches!(fields.phase, Phase::Aborted), !fields.transient_launches.is_empty(), fields.flags,
                fields.participants.clone(), fields.send_to_player, fields.status_bar_transition_delay)
        };
        let collected_display = members.iter().any(|member| member.before.flags & IS_DISPLAY != 0);
        let prepare = (|| {
            start.with_transaction(|transaction| {
                for snapshot in members.iter().filter_map(|member| member.snapshot.as_ref()) {
                    transaction.reparent_nullable(snapshot, None)?;
                }
                for member in members.iter().rev() {
                    member.participant.commit_transition_start(transaction)?;
                }
                Ok::<(), CallbackFailure>(())
            })?;
            if aborted { return Ok(None); }
            if !transient {
                // Capture closing tasks before Shell applies the animation transaction.
                for member in members.iter().rev() {
                    if member.before.windowing_mode != WINDOWING_MODE_PINNED {
                        member.participant.record_closing_task_snapshot(None)?;
                    }
                }
            }
            let flags = if self.display.keyguard_locked_for_transition()? {
                flags | KEYGUARD_LOCKED
            } else {
                flags
            };
            self.presentation(&controller, start.clone(), &members, flags).map(Some)
        })();
        let presentation = match prepare {
            Ok(Some(presentation)) => presentation,
            Ok(None) => {
                controller.remove_collected(&self.token);
                let committed = self.display.merge_aborted_transition(&start)
                    .and(self.restore_transient_task_policy())
                    .and(Self::finish_fixed_rotation(&members));
                return if collected_display { committed.and(self.display.abort_display_rotation_transition()) }
                else { committed };
            }
            Err(failure) => {
                controller.remove_collected(&self.token);
                let merged = self.display.merge_aborted_transition(&start);
                let rotation = if collected_display { self.display.abort_display_rotation_transition() } else { Ok(()) };
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "Transition", &format!("Could not prepare transition {id}: {failure}"));
                let restored = self.restore_transient_task_policy().and(Self::finish_fixed_rotation(&members));
                return if self.transit == CHANGE {
                    merged.and(rotation).and(restored).and(controller.finish_display_change_power_mode())
                } else { merged.and(rotation).and(restored) };
            }
        };
        self.fields().phase = Phase::Playing(presentation.clone());
        let Some(transition) = controller.remove_collected(&self.token) else {
            return self.finish(&controller, true);
        };
        controller.fields_for_transition().playing.insert(self.token.clone(), transition);
        let player = controller.fields_for_transition().transition_player.clone();
        if let Some(player) = player.filter(|_| send_to_player) {
            let updated = controller.update_remote_transition_processes(self.remote_animation_app().as_ref(), true);
            if updated.is_err() {
                return updated.and(controller.finish_live_transition(&self.token, true));
            }
            let sent = status_bar_delay.map_or(Ok(()), |delay| controller.dispatch_legacy_app_transition_starting(delay))
                .and_then(|()| {
                    self.fields().sent_at_ns = elapsed_realtime_nanos();
                    player.on_transition_ready(Some(&self.token), Some(presentation.info.clone()),
                        Some(presentation.start.clone()), Some(presentation.finish.clone()))
                });
            if sent.is_ok() { return Ok(()); }
            if let Err(error) = sent {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                    "Transition", &format!("Could not deliver transition {id}: {error}"));
            }
        }
        controller.finish_live_transition(&self.token, true)
    }

    fn finish(&self, controller: &ActivityTaskTransitionController, apply_transactions: bool) -> Result {
        let (presentation, members, sent_at_ns) = {
            let mut fields = self.fields();
            let previous = std::mem::replace(&mut fields.phase, Phase::Aborted);
            let Phase::Playing(presentation) = previous else { return Ok(()); };
            (presentation, std::mem::take(&mut fields.participants), fields.sent_at_ns)
        };
        if apply_transactions {
            presentation.start.with_transaction(|transaction| transaction.apply());
            presentation.finish.with_transaction(|transaction| transaction.apply());
        }
        presentation.cleanup.with_transaction(|transaction| transaction.apply());
        let mut result = self.restore_transient_task_policy();
        let transient = !self.fields().transient_launches.is_empty();
        let mut additional_activities = Vec::new();
        if transient {
            result = result.and(self.finish_transient_visibility(controller, &presentation, &members,
                sent_at_ns, &mut additional_activities));
        } else {
            let mut committed_invisible = false;
            for member in members.iter().rev() {
                let participant = &member.participant;
                let commit = (|| {
                    if !presentation.visible_at_end.contains(&participant.transition_identity())
                        || participant.commit_hidden_after_screen_off()? {
                        let changes_visibility = participant.is_activity_for_transition_show()
                            && !participant.transition_requested_visibility()?
                            && participant.committed_visibility_after_earlier_transition()? == Some(true);
                        participant.commit_transition_visibility(false)?;
                        committed_invisible |= changes_visibility;
                    }
                    Ok(())
                })();
                result = result.and(commit);
            }
            if committed_invisible {
                controller.note_committed_invisibility();
            }
        }
        let activities = members.iter().rev().map(|member| member.participant.as_ref())
            .chain(additional_activities.iter().map(Arc::as_ref));
        result = result.and(Self::finish_activity_callbacks(controller, activities));
        result = result.and(self.display.remove_ime_screenshot_for_transition());
        let retired = {
            let mut fields = self.fields();
            fields.phase = Phase::Finished;
            (std::mem::take(&mut fields.transient_launches), std::mem::take(&mut fields.transient_hide_tasks))
        };
        drop(retired);
        if presentation.contains_display_change {
            result = result.and(self.display.on_display_rotation_transition_finished());
        }
        let display_identity = identity(self.display.as_ref());
        let participated_display = members.iter().any(|member|
            member.participant.transition_identity() == display_identity);
        if participated_display {
            result = result.and_then(|()| {
                let controller = self.controller.upgrade().ok_or_else(owner_retired)?;
                if controller.use_shell_transitions_rotation() { return Ok(()); }
                // A user rotation can be deferred while the display participates in the
                // playing transition. The controller has now removed it from that set.
                self.display.recheck_rotation_after_transition()
            });
        }
        result.and(presentation.info.release_all_surfaces())
    }

    fn finish_activity_callbacks<'a>(controller: &ActivityTaskTransitionController,
        activities: impl Iterator<Item = &'a dyn ActivityTaskTransitionParticipant> + Clone) -> Result {
        let mut callbacks = Ok(());
        for activity in activities.clone() {
            if let Some(token) = activity.legacy_transition_finish_token() {
                callbacks = callbacks.and(controller.dispatch_legacy_app_transition_finished(token));
            }
        }
        let mut input = None;
        for activity in activities {
            callbacks = callbacks.and(activity.finish_transition_input_sink(&mut input));
        }
        if let Some(mut transaction) = input { transaction.apply(); }
        let stopping = controller.service_for_transition().and_then(|service|
            service.schedule_process_stopping_and_finishing_for_visible());
        callbacks.and(stopping)
    }

    fn finish_fixed_rotation(members: &[Collected]) -> Result {
        members.iter().rev().fold(Ok(()), |result, member|
            result.and(member.participant.finish_fixed_rotation_after_transition()))
    }
}

fn surface_changed(before: &TransitionSurfaceState, after: &TransitionSurfaceState) -> bool {
    before.visible != after.visible || (after.visible &&
        (before.bounds != after.bounds || before.position != after.position ||
            before.rotation != after.rotation || before.order != after.order))
}

fn unsupported(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

impl ActivityTaskTransitionController {
    pub(super) fn fields_for_transition(&self) -> MutexGuard<'_, super::TransitionState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn note_committed_invisibility(&self) {
        let collecting = self.fields_for_transition().collecting.clone();
        if let Some(collecting) = collecting {
            collecting.fields().prior_visibility_might_be_dirty = true;
        }
    }

    /// Collects an activity change when its fixed rotation is cancelled before the display rotates.
    pub fn request_fixed_rotation_cancel(&self, activity: Arc<dyn ActivityTaskTransitionParticipant>,
        display: Arc<dyn ActivityTaskTransitionDisplay>) -> Result {
        self.request_display_transition(CHANGE, 0, Some(activity), display)
    }

    pub(super) fn request_display_transition(&self, transit: i32, flags: i32,
        trigger: Option<Arc<dyn ActivityTaskTransitionParticipant>>,
        display: Arc<dyn ActivityTaskTransitionDisplay>) -> Result {
        let (player, engine, collecting) = {
            let state = self.fields_for_transition();
            (state.transition_player.clone(), state.sync_engine.clone(),
                state.collecting.clone())
        };
        let Some(player) = player else { return Ok(()); };
        let app_crash = transit == CLOSE && flags == APP_CRASHED && trigger.is_none();
        let fixed_rotation_cancel = transit == CHANGE && flags == 0
            && trigger.as_ref().is_some_and(|activity| activity.is_activity_for_transition_show());
        if transit != WAKE && flags & KEYGUARD_VISIBILITY_FLAGS == 0 && !app_crash && !fixed_rotation_cancel {
            return Err(unsupported("Live display transition initiation is not paired"));
        }
        if let Some(current) = collecting {
            if !current.same_display(display.as_ref()) {
                return Err(unsupported("Transition readiness for a second display"));
            }
            current.add_request(flags)?;
            if let Some(trigger) = trigger { current.collect(trigger, false)?; }
            return Ok(());
        }
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let task = trigger.as_ref().map(|task| task.transition_surface_state().map(|state| state.task_info))
            .transpose()?.flatten();
        let transition = Transition::new(self, engine, transit, flags, display);
        self.start_collecting_transition(&transition)?;
        let setup = (|| {
            if let Some(trigger) = trigger { transition.collect(trigger, false)?; }
            transition.request_start(&player, task)
        })();
        if let Err(failure) = setup {
            let cleanup = self.abort_collected_transition(&transition);
            if let Err(cleanup) = cleanup {
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "Transition", &format!("Transition collection cleanup failed: {cleanup}"));
            }
            return Err(failure);
        }
        Ok(())
    }

    pub(super) fn start_collecting_transition(&self, transition: &Arc<Transition>) -> Result {
        self.fields_for_transition().collecting = Some(transition.clone());
        if let Err(failure) = transition.start_collecting() {
            self.abort_collected_transition(transition)?;
            return Err(failure);
        }
        Ok(())
    }

    fn is_current_collection(&self, transition: &Arc<Transition>) -> bool {
        self.fields_for_transition().collecting.as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, transition))
    }

    pub(super) fn start_organizer_transition(&self, transit: i32,
        display: Arc<dyn ActivityTaskTransitionDisplay>, apply: OrganizerStart) -> Result<SpIBinder> {
        let (engine, queued) = {
            let fields = self.fields_for_transition();
            (fields.sync_engine.clone(), fields.collecting.is_some() || !fields.queued.is_empty())
        };
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let defer = queued || engine.has_active_sync();
        let transition = Transition::new(self, engine, transit, 0, display);
        let token = transition.token.clone();
        if defer {
            self.fields_for_transition().queued.push(QueuedCollection::Organizer { transition, apply });
        } else {
            self.start_collecting_transition(&transition)?;
            self.apply_organizer_start(&transition, &apply, false)?;
        }
        Ok(token)
    }

    pub(super) fn apply_organizer_start(&self, transition: &Arc<Transition>, apply: &OrganizerStart,
        deferred: bool) -> Result {
        if !self.is_current_collection(transition) { return Ok(()); }
        transition.fields().send_to_player = true;
        let result = transition.mark_started().and_then(|()| apply(transition, deferred));
        if result.is_err() { self.abort_collected_transition(transition)?; }
        result
    }

    fn post_local_transition_start(&self, transition: Arc<Transition>) -> Result {
        use native_framework::native_handler_runtime::{HandlerError, MessageOptions};
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(owner_retired)?;
        let posted = service.task_handler.typed(Arc::new(LocalStartDispatcher))
            .send(StartBeforeDisplayEnabled { service: service.clone(), transition }, MessageOptions::default());
        match posted {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Original display wake request issued before resuming its tasks.
    pub fn request_wake_transition(&self, display: Arc<dyn ActivityTaskTransitionDisplay>) -> Result {
        self.request_display_transition(WAKE, 0, None, display)
    }

    /// Task crash recovery requests CLOSE without a trigger before finishing actual activities.
    pub fn request_app_crash_transition(&self, display: Arc<dyn ActivityTaskTransitionDisplay>) -> Result {
        self.request_display_transition(CLOSE, APP_CRASHED, None, display)
    }

    pub(in crate::native_activity_task_manager) fn mark_wake_ready(&self, display: &dyn ActivityTaskTransitionDisplay) -> Result {
        let current = self.fields_for_transition().collecting.clone();
        if let Some(current) = current.filter(|current| current.transit == WAKE && current.same_display(display)) {
            current.set_ready(true)?;
        }
        Ok(())
    }

    /// Sends the original no-participant sleep signal. Collection already in
    /// progress keeps the signal in the controller's existing queue.
    pub fn request_sleep_transition(&self, display: Arc<dyn ActivityTaskTransitionDisplay>) -> Result {
        let (engine, collecting) = {
            let fields = self.fields_for_transition();
            if fields.transition_player.is_none() { return Ok(()); }
            (fields.sync_engine.clone(), fields.collecting.is_some())
        };
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transition = Transition::new(self, engine, SLEEP, 0, display);
        if collecting {
            self.fields_for_transition().queued.push(QueuedCollection::Sleep(transition));
            return Ok(());
        }
        self.start_collecting_transition(&transition)?;
        self.play_sleep_transition(&transition, false)
    }

    pub(super) fn play_sleep_transition(&self, transition: &Arc<Transition>, deferred: bool) -> Result {
        if !self.is_current_collection(transition) { return Ok(()); }
        let result = (|| {
            if deferred && !transition.display.should_sleep_for_transition()? {
                return self.abort_collected_transition(transition);
            }
            let player = self.fields_for_transition().transition_player.clone();
            let Some(player) = player else { return self.abort_collected_transition(transition); };
            transition.request_start(&player, None)?;
            transition.play_now()
        })();
        if result.is_err() { self.abort_collected_transition(transition)?; }
        result
    }

    /// ActivityStarter starts collection before changing the activity hierarchy.
    /// When the existing sync owns collection, the start joins that transition.
    pub(in crate::native_activity_task_manager) fn begin_home_start(&self, display: Arc<dyn ActivityTaskTransitionDisplay>)
        -> Result<Option<Arc<Transition>>> {
        self.begin_activity_transition(1 /* TRANSIT_OPEN */, display)
    }

    fn begin_activity_transition(&self, transit: i32, display: Arc<dyn ActivityTaskTransitionDisplay>)
        -> Result<Option<Arc<Transition>>> {
        let engine = {
            let fields = self.fields_for_transition();
            if fields.transition_player.is_none() || fields.collecting.is_some() || !fields.queued.is_empty() {
                return Ok(None);
            }
            fields.sync_engine.clone()
        };
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if engine.has_active_sync() { return Ok(None); }
        let transition = Transition::new(self, engine, transit, 0, display);
        self.start_collecting_transition(&transition)?;
        Ok(Some(transition))
    }

    pub(in crate::native_activity_task_manager) fn start_collected_home(&self, transition: &Arc<Transition>,
        task: Option<Arc<RunningTaskInfo>>) -> Result {
        let player = self.fields_for_transition().transition_player.clone();
        if let Some(player) = player {
            transition.request_start(&player, task)
        } else {
            self.abort_collected_transition(transition)
        }
    }

    /// Original TaskSupervisor.findTaskToMoveToFront starts a collection before reorder.
    pub fn begin_task_to_front(&self, display: Arc<dyn ActivityTaskTransitionDisplay>,
        task: Arc<dyn ActivityTaskTransitionParticipant>) -> Result<Option<Arc<Transition>>> {
        let owned = self.begin_activity_transition(3 /* TRANSIT_TO_FRONT */, display)?;
        if let Err(failure) = self.collect_transition_participant(task, false) {
            if let Some(owned) = &owned { self.abort_collected_transition(owned)?; }
            return Err(failure);
        }
        Ok(owned)
    }

    /// Original Task.moveTaskToBack's TRANSIT_TO_BACK collection of the moved Task.
    pub fn begin_task_to_back(&self, display: Arc<dyn ActivityTaskTransitionDisplay>,
        task: Arc<dyn ActivityTaskTransitionParticipant>) -> Result<Option<Arc<Transition>>> {
        let owned = self.begin_activity_transition(4 /* TRANSIT_TO_BACK */, display)?;
        if let Some(owned) = &owned {
            if let Err(failure) = owned.collect(task, false) {
                self.abort_collected_transition(owned)?;
                return Err(failure);
            }
        }
        Ok(owned)
    }

    /// Sends the task-switch request after resuming and adding any starting window.
    pub fn start_collected_task_to_front(&self, transition: &Arc<Transition>,
        task: Arc<dyn ActivityTaskTransitionParticipant>, remote: Option<Arc<RemoteTransition>>) -> Result {
        let result = (|| {
            let info = task.transition_surface_state()?.task_info;
            let player = self.fields_for_transition().transition_player.clone();
            match player {
                Some(player) => transition.request_start_with_remote(&player, info, remote),
                None => self.abort_collected_transition(transition),
            }
        })();
        if result.is_err() { self.abort_collected_transition(transition)?; }
        result
    }

    /// Original adapter delay applies only to the transition currently collecting.
    pub fn set_status_bar_transition_delay(&self, delay: i64) {
        let transition = self.fields_for_transition().collecting.clone();
        if let Some(transition) = transition {
            transition.fields().status_bar_transition_delay = Some(delay);
        }
    }

    /// Only a visible activity or task creates an independent close transition.
    pub fn request_close_transition_for_start(&self, participant: Arc<dyn ActivityTaskTransitionParticipant>)
        -> Result<Option<Arc<Transition>>> {
        if !self.is_shell_transitions_enabled() { return Ok(None); }
        let before = participant.transition_surface_state()?;
        if !before.visible || self.is_collecting() {
            self.collect_transition_participant(participant, before.visible)?;
            return Ok(None);
        }
        let id = participant.transition_display_id()?;
        if id < 0 { return Ok(None); }
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(owner_retired)?;
        let display = service.root_for_task_organizer()?.display_for_activity_start_transition(id)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owned = self.begin_activity_transition(2 /* TRANSIT_CLOSE */, display)?;
        let Some(transition) = owned else { return Ok(None); };
        let result = transition.collect(participant, true).and_then(|()|
            self.start_collected_home(&transition, before.task_info));
        if let Err(failure) = result {
            self.abort_collected_transition(&transition)?;
            return Err(failure);
        }
        Ok(Some(transition))
    }

    /// Aborts the original collection after a failed selected launch or organizer operation.
    pub fn abort_collected_transition(&self, transition: &Arc<Transition>) -> Result {
        if !self.is_current_collection(transition) { return Ok(()); }
        let result = if transition.sync_id() != -1 { transition.abort() } else { Ok(()) };
        self.remove_collected(&transition.token);
        result.and(self.finish_exit_windows())
    }

    /// Collects the actual container before WMS changes its requested visibility.
    pub fn collect_transition_participant(&self, participant: Arc<dyn ActivityTaskTransitionParticipant>,
        existence: bool) -> Result {
        let transition = self.fields_for_transition().collecting.clone();
        transition.map_or(Ok(()), |transition| transition.collect(participant, existence))
    }

    /// Original requestChangeTransitionIfNeeded for the display's configuration,
    /// including Insets changes before any physical rotation is necessary.
    pub fn collect_display_configuration(&self, display: Arc<dyn ActivityTaskTransitionDisplay>,
        participant: Arc<dyn ActivityTaskTransitionParticipant>, changes: u32)
        -> Result<Option<Arc<Transition>>> {
        self.collect_display_change(display, participant, changes, None)
    }

    /// Requests the rotating display's real Shell transition before publishing the new config.
    pub fn collect_display_rotation(&self, display: Arc<dyn ActivityTaskTransitionDisplay>,
        participant: Arc<dyn ActivityTaskTransitionParticipant>, start_rotation: i32, end_rotation: i32)
        -> Result<Option<Arc<Transition>>> {
        let change = (!self.is_collecting()).then(|| DisplayChange {
            start_rotation, end_rotation, ..DisplayChange::new(display.transition_display_id())
        });
        self.collect_display_change(display, participant, 1 << 29, change)
    }

    fn collect_display_change(&self, display: Arc<dyn ActivityTaskTransitionDisplay>,
        participant: Arc<dyn ActivityTaskTransitionParticipant>, changes: u32,
        display_change: Option<DisplayChange>) -> Result<Option<Arc<Transition>>> {
        let (current, player, engine) = {
            let fields = self.fields_for_transition();
            (fields.collecting.clone(), fields.transition_player.clone(), fields.sync_engine.clone())
        };
        if let Some(current) = current {
            if !current.handles_display(participant.transition_display_id()?) {
                return Err(unsupported("Display configuration across two transition displays"));
            }
            current.capture_display_configuration(participant, 0)?;
            return Ok(None);
        }
        let Some(player) = player else { return Ok(None); };
        let engine = engine.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transition = Transition::new(self, engine, CHANGE, 0, display);
        self.start_collecting_transition(&transition)?;
        let result = (|| {
            transition.request_start_with_display_info(&player, None, None, display_change)?;
            transition.capture_display_configuration(participant, changes)?;
            let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .upgrade().ok_or_else(owner_retired)?;
            service.start_launch_power_mode(CHANGE_DISPLAY_POWER_REASON)
        })();
        if let Err(failure) = result {
            self.abort_collected_transition(&transition)?;
            return Err(failure);
        }
        Ok(Some(transition))
    }

    /// Releases the ready gate after propagation finishes under the WMS lock.
    pub fn complete_display_configuration(&self, transition: &Arc<Transition>, configured: bool) -> Result {
        if !self.is_current_collection(transition) { return Ok(()); }
        if configured {
            transition.set_ready(true)
        } else {
            let abort = self.abort_collected_transition(transition);
            abort.and(self.finish_display_change_power_mode())
        }
    }

    fn finish_display_change_power_mode(&self) -> Result {
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        service.map_or(Ok(()), |service|
            service.end_launch_power_mode(CHANGE_DISPLAY_POWER_REASON))
    }

    pub(super) fn remove_collected(&self, token: &SpIBinder) -> Option<Arc<Transition>> {
        let mut state = self.fields_for_transition();
        if state.collecting.as_ref().is_some_and(|current| &current.token == token) {
            state.collecting.take()
        } else {
            None
        }
    }

    pub(super) fn finish_live_transition(&self, token: &SpIBinder, apply_transactions: bool) -> Result {
        let transition = self.fields_for_transition().playing.remove(token);
        let Some(transition) = transition else { return Ok(()); };
        let processes = self.update_remote_transition_processes(transition.remote_animation_app().as_ref(), false);
        self.fields_for_transition().finishing = Some(transition.clone());
        let result = transition.finish(self, apply_transactions);
        let power = self.finish_display_change_power_mode();
        let retired = self.fields_for_transition().finishing.take();
        drop(retired);
        let exits = self.finish_exit_windows();
        self.notify_transition_idle_waiters();
        processes.and(result).and(power).and(exits).and(self.validate_idle_states())
    }

    /// Retains the real WindowState for the controller's exit-animation cleanup.
    pub fn add_animating_exit_window(&self, window: Arc<dyn TransitionExitWindow>) {
        let mut fields = self.fields_for_transition();
        let identity = window.exit_window_identity();
        if !fields.animating_exit_windows.iter().any(|entry| entry.exit_window_identity() == identity) {
            fields.animating_exit_windows.push(window);
        }
    }

    /// Immediate window removal retires an exit entry even during another transition.
    pub fn remove_animating_exit_window(&self, identity: usize) {
        let retired = {
            let mut fields = self.fields_for_transition();
            fields.animating_exit_windows.iter().position(|entry| entry.exit_window_identity() == identity)
                .map(|index| fields.animating_exit_windows.remove(index))
        };
        drop(retired);
    }

    fn finish_exit_windows(&self) -> Result {
        let windows = self.fields_for_transition().animating_exit_windows.clone();
        for window in windows.iter().rev() {
            if window.finish_exit_if_released(self)? {
                self.remove_animating_exit_window(window.exit_window_identity());
            }
        }
        Ok(())
    }

    pub(super) fn retire_transitions(&self) -> Result {
        let (collecting, playing) = {
            let state = self.fields_for_transition();
            (state.collecting.clone(), state.playing.keys().cloned().collect::<Vec<_>>())
        };
        let mut result = Ok(());
        if let Some(transition) = collecting {
            result = transition.abort();
            self.remove_collected(&transition.token);
        }
        for token in playing {
            result = result.and(self.finish_live_transition(&token, true));
        }
        result.and(self.finish_exit_windows())
    }

    fn with_finish_layers(&self, operation: impl FnOnce() -> Result) -> Result {
        self.fields_for_transition().building_finish_layers = true;
        let result = operation();
        self.fields_for_transition().building_finish_layers = false;
        result
    }
}
