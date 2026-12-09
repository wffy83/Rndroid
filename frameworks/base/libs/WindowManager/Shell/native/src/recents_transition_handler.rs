// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Shell's Recents player on the original MAIN executor.

use crate::sorted_map::TransitionMap;
use crate::{
    handler_executor::{HandlerExecutor, Runnable},
    recent_tasks_controller::RecentTasksController,
    shell_init::ShellInit,
    transition_surfaces::{change, closing, opening, order_only, CHANGE, OPEN, SLEEP, TO_FRONT, TRANSFER_STARTING},
    transitions::{TransitionFinish, TransitionHandler, Transitions},
};
use binder::{
    binder_impl::{BorrowedParcel, Parcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY},
    BinderFeatures, SpIBinder, StatusCode,
};
use native_application_abi::SourceBinding;
use native_binder_constructor_sdk::{BinderImplementation, TransactionMetadata};
use native_binder_death::BinderDeathRecipient;
use native_binder_failure_sdk::{enforce_no_data_avail, status_to_callback_failure, write_int};
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_task_organizer_sdk::WindowContainerToken;
use native_transition_player_sdk::{Change, TransitionInfo, TransitionRequestInfo};
use std::{sync::{Arc, Mutex, MutexGuard, Weak}};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

const TAG: &str = "RecentsTransitionHandler";
const CONTROLLER: &str = "android.view.IRecentsAnimationController";
const RUNNER: &str = "android.view.IRecentsAnimationRunner";
const IS_WALLPAPER: i32 = 1 << 1;
const IS_DISPLAY: i32 = 1 << 5;
const KEYGUARD_LOCKED: i32 = 1 << 6;
const IS_DIVIDER_BAR: i32 = 1 << 22;
const HOME: i32 = 2;
const RECENTS: i32 = 3;

const SCREENSHOT_TASK: u32 = FIRST_CALL_TRANSACTION;
const SET_FINISH_TASK_TRANSACTION: u32 = FIRST_CALL_TRANSACTION + 1;
const FINISH: u32 = FIRST_CALL_TRANSACTION + 2;
const INPUT_CONSUMER_ENABLED: u32 = FIRST_CALL_TRANSACTION + 3;
const BEHIND_SYSTEM_BARS: u32 = FIRST_CALL_TRANSACTION + 4;
const CLEANUP_SCREENSHOT: u32 = FIRST_CALL_TRANSACTION + 5;
const DEFER_CANCEL: u32 = FIRST_CALL_TRANSACTION + 6;
const WILL_FINISH_TO_HOME: u32 = FIRST_CALL_TRANSACTION + 7;
const REMOVE_TASK: u32 = FIRST_CALL_TRANSACTION + 8;
const DETACH_NAVIGATION_BAR: u32 = FIRST_CALL_TRANSACTION + 9;
const ANIMATE_NAVIGATION_BAR: u32 = FIRST_CALL_TRANSACTION + 10;

#[derive(Clone)]
struct TaskState {
    id: i32,
    token: WindowContainerToken,
    surface: SurfaceControl,
    kind: i32,
    leash: Option<SurfaceControl>,
}

struct Playing {
    transaction: Transaction,
    finish: TransitionFinish,
    info: TransitionInfo,
    recents: Option<WindowContainerToken>,
    pausing: Vec<TaskState>,
    opening: Vec<TaskState>,
    auxiliary: Vec<SurfaceControl>,
    keyguard_locked: bool,
    display_id: i32,
    opening_separate_home: bool,
    switching: bool,
    pending_cancel_snapshots: Option<CancelSnapshots>,
}

struct CancelSnapshots {
    task_ids: Vec<i32>,
    snapshots: Parcel,
}

impl CancelSnapshots {
    fn capture(mut task_ids: Vec<i32>) -> Result<Self> {
        let length = i32::try_from(task_ids.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut snapshots = Parcel::new();
        write_int(&mut snapshots.borrowed(), length)?;
        for &id in &task_ids {
            if let Err(error) = crate::recents_atms::capture_task_snapshot(id, &mut snapshots.borrowed()) {
                if native_binder_death::is_remote_callback_failure(&error) {
                    let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                        &format!("Failed to capture pausing task {id} for Recents cancellation: {error}"));
                    task_ids.clear();
                    return Ok(Self { task_ids, snapshots: Parcel::new() });
                }
                return Err(error);
            }
        }
        Ok(Self { task_ids, snapshots })
    }

    fn write_to(&self, output: &mut BorrowedParcel<'_>) -> Result {
        if self.task_ids.is_empty() {
            write_int(output, -1)?;
            return write_int(output, -1);
        }
        // The typed snapshot array contains its real Binder FD objects.
        write_int(output, self.task_ids.len() as i32)?;
        for &id in &self.task_ids {
            write_int(output, id)?;
        }
        output.append_all_from(&self.snapshots).map_err(|status| status_to_callback_failure(status.into()))
    }
}

impl Playing {
    fn pausing_task_ids(&self) -> Vec<i32> {
        self.pausing.iter().map(|task| task.id).collect()
    }
}

struct Controller {
    runner: SpIBinder,
    animation_app: Option<SpIBinder>,
    death: Option<BinderDeathRecipient>,
    playing: Option<Playing>,
    will_finish_to_home: bool,
}

struct Target {
    index: usize,
    order: i32,
    surface: SurfaceControl,
    divider: bool,
}

/// Owns the pending and playing Recents controller objects keyed by the original WOC token.
pub struct RecentsTransitionHandler {
    same: Weak<Self>,
    transitions: Weak<Transitions>,
    executor: Arc<HandlerExecutor>,
    source: SourceBinding,
    controllers: Mutex<TransitionMap<Controller>>,
}

impl RecentsTransitionHandler {
    /// Original optional Recents provider and ShellInit registration order.
    pub fn new(init: &Arc<ShellInit>, transitions: &Arc<Transitions>,
        recent_tasks: &Arc<RecentTasksController>, executor: Arc<HandlerExecutor>,
        source: SourceBinding) -> Result<Arc<Self>> {
        let handler = Arc::new_cyclic(|same| Self {
            same: same.clone(), transitions: Arc::downgrade(transitions), executor, source,
            controllers: Mutex::new(TransitionMap::default()),
        });
        let weak_tasks = Arc::downgrade(recent_tasks);
        let registration = handler.clone();
        init.add_init_callback(Runnable::new(move || {
            let tasks = weak_tasks.upgrade().ok_or_else(retired)?;
            let transitions = registration.transitions.upgrade().ok_or_else(retired)?;
            tasks.set_transition_handler(&registration);
            transitions.add_handler(registration.clone(), TAG)
        }), TAG)?;
        Ok(handler)
    }

    fn controllers(&self) -> MutexGuard<'_, TransitionMap<Controller>> {
        self.controllers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Starts the real TRANSIT_TO_FRONT operation through WOC on the same Shell executor.
    pub(crate) fn start(&self, transaction: &WindowContainerTransaction,
        app_thread: Option<&SpIBinder>, runner: SpIBinder) -> Result {
        let transitions = self.transitions.upgrade().ok_or_else(retired)?;
        let handler = self.same.upgrade().ok_or_else(retired)?;
        let started = transitions.start_transition(TO_FRONT, transaction, Some(handler));
        if started.is_err() {
            let _ = send_cancel(&runner, None);
        }
        let Some(token) = started? else {
            let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                "WindowOrganizer returned no transition token for Recents");
            return send_cancel(&runner, None);
        };
        let controller_token = token.clone();
        let owner = self.same.clone();
        let death = BinderDeathRecipient::new_fallible(move |_| {
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            let token = controller_token.clone();
            owner.post(move |owner| {
                let finish_to_home = owner.controllers().get(&token)
                    .is_some_and(|controller| controller.will_finish_to_home);
                owner.finish(&token, finish_to_home, false)
            })
        });
        let source = Arc::new(self.source.weak_owner().clone());
        let linked = match death.link_rooted(&runner, &source) {
            Ok(()) => Some(death),
            Err(failure) if failure.is_remote_failure() => None,
            Err(failure) => return Err(status_to_callback_failure(failure.original_link_exception_status())),
        };
        self.controllers().insert(token, Controller {
            runner, animation_app: app_thread.cloned(), death: linked, playing: None,
            will_finish_to_home: false,
        });
        Ok(())
    }

    fn post(&self, operation: impl Fn(&Self) -> Result + Send + Sync + 'static) -> Result {
        let owner = self.same.clone();
        self.executor.execute(Runnable::new(move || {
            if let Some(owner) = owner.upgrade() { operation(&owner)?; }
            Ok(())
        }))
    }

    fn controller_binder(&self, token: &SpIBinder) -> Result<SpIBinder> {
        let methods = [
            "screenshotTask", "setFinishTaskTransaction", "finish", "setInputConsumerEnabled",
            "setAnimationTargetsBehindSystemBars", "cleanupScreenshot", "setDeferCancelUntilNextTransition",
            "setWillFinishToHome", "removeTask", "detachNavigationBarFromApp", "animateNavigationBarToApp",
        ];
        let traces = [
            "AIDL::java::IRecentsAnimationController::screenshotTask::server",
            "AIDL::java::IRecentsAnimationController::setFinishTaskTransaction::server",
            "AIDL::java::IRecentsAnimationController::finish::server",
            "AIDL::java::IRecentsAnimationController::setInputConsumerEnabled::server",
            "AIDL::java::IRecentsAnimationController::setAnimationTargetsBehindSystemBars::server",
            "AIDL::java::IRecentsAnimationController::cleanupScreenshot::server",
            "AIDL::java::IRecentsAnimationController::setDeferCancelUntilNextTransition::server",
            "AIDL::java::IRecentsAnimationController::setWillFinishToHome::server",
            "AIDL::java::IRecentsAnimationController::removeTask::server",
            "AIDL::java::IRecentsAnimationController::detachNavigationBarFromApp::server",
            "AIDL::java::IRecentsAnimationController::animateNavigationBarToApp::server",
        ];
        let metadata: Vec<_> = methods.iter().zip(traces).enumerate().map(|(index, (method_name, trace_name))|
            TransactionMetadata { code: FIRST_CALL_TRANSACTION + index as u32, method_name, trace_name }).collect();
        let source = self.source.rooted().ok_or_else(retired)?;
        native_binder_constructor_sdk::new_attached_rooted(
            ControllerBinder { owner: self.same.clone(), token: token.clone() },
            BinderFeatures::default(), &source, CONTROLLER,
            "com.android.wm.shell.recents.RecentsTransitionHandler$RecentsController", &metadata)
    }

    fn unlink(controller: &mut Controller) -> Result {
        if let Some(death) = controller.death.take() {
            death.unlink(&controller.runner).map_err(|error| status_to_callback_failure(error.unlink_exception_status()))?;
        }
        Ok(())
    }

    fn finish(&self, token: &SpIBinder, to_home: bool, user_leave: bool) -> Result {
        let Some(mut controller) = self.controllers().remove(token) else { return Ok(()); };
        let unlinked = Self::unlink(&mut controller);
        let Some(playing) = controller.playing.take() else { return unlinked; };
        let finish = playing.finish.clone();
        let result = Self::prepare_finish(&playing, to_home, user_leave, controller.will_finish_to_home);
        let released = Self::release_leashes(&playing);
        match result {
            Ok(wct) => unlinked.and(released).and(finish(wct, None)),
            Err(original) => {
                let _ = finish(None, None);
                Err(original)
            }
        }
    }

    fn prepare_finish(playing: &Playing, to_home: bool, _user_leave: bool,
        will_finish_to_home: bool) -> Result<Option<WindowContainerTransaction>> {
        let wct = WindowContainerTransaction::new()?;
        let transaction = &playing.transaction;
        if playing.keyguard_locked {
            if let Some(recents) = playing.recents.as_ref() {
                if to_home { wct.reorder(recents, true)?; }
                else { wct.restore_transient_order(recents)?; }
            }
        }
        let pausing_separate_home = playing.pausing.iter().any(|task| task.kind == HOME);
        if !to_home && (!will_finish_to_home || pausing_separate_home) && !playing.switching {
            for task in playing.pausing.iter().rev() {
                wct.reorder(&task.token, true)?;
                transaction.show(Some(&task.surface))?;
            }
            if !playing.keyguard_locked {
                if let Some(recents) = playing.recents.as_ref() { wct.restore_transient_order(recents)?; }
            }
        } else {
            for task in &playing.opening {
                if to_home && playing.opening_separate_home && task.kind == HOME {
                    wct.reorder(&task.token, true)?;
                }
                transaction.show(Some(&task.surface))?;
            }
            for task in &playing.pausing {
                transaction.hide(Some(&task.surface))?;
            }
            if to_home && playing.opening_separate_home && !playing.keyguard_locked {
                if let Some(recents) = playing.recents.as_ref() { wct.restore_transient_order(recents)?; }
            }
        }
        Ok(if wct.is_empty()? { None } else { Some(wct) })
    }

    fn release_leashes(playing: &Playing) -> Result {
        let mut result = Ok(());
        for surface in &playing.auxiliary {
            result = result.and(playing.transaction.remove(Some(surface)));
        }
        result
    }

    fn cancel(&self, token: &SpIBinder, to_home: bool, with_snapshots: bool) -> Result {
        self.notify_canceled(token, with_snapshots).and(self.finish(token, to_home, false))
    }

    fn notify_canceled(&self, token: &SpIBinder, with_snapshots: bool) -> Result {
        let (runner, captured, task_ids) = {
            let mut controllers = self.controllers();
            let Some(controller) = controllers.get_mut(token) else { return Ok(()); };
            let (captured, task_ids) = if let Some(playing) = controller.playing.as_mut().filter(|_| with_snapshots) {
                let cached = playing.pending_cancel_snapshots.take();
                let ids = if cached.is_some() { Vec::new() } else { playing.pausing_task_ids() };
                (cached, ids)
            } else { (None, Vec::new()) };
            (controller.runner.clone(), captured, task_ids)
        };
        if !with_snapshots { return send_cancel(&runner, None); }
        let snapshots = match captured {
            Some(captured) => captured,
            None => CancelSnapshots::capture(task_ids)?,
        };
        send_cancel(&runner, Some(&snapshots))
    }
}

impl TransitionHandler for RecentsTransitionHandler {
    fn set_animation_scale(&self, _scale: f32) -> Result { Ok(()) }

    fn handle_request(&self, _token: &SpIBinder, request: &TransitionRequestInfo)
        -> Result<Option<WindowContainerTransaction>> {
        let request = request.fields()?;
        if request.transition_type != CHANGE || !request.display_change.as_ref()
            .is_some_and(|display| display.start_rotation != display.end_rotation) {
            return Ok(None);
        }
        let playing = self.controllers().iter().find_map(|(token, controller)|
            controller.playing.as_ref().map(|playing| (token.clone(), playing.pausing_task_ids())));
        if let Some((token, ids)) = playing {
            let captured = CancelSnapshots::capture(ids)?;
            if let Some(playing) = self.controllers().get_mut(&token).and_then(|controller| controller.playing.as_mut()) {
                playing.pending_cancel_snapshots = Some(captured);
            }
        }
        Ok(None)
    }

    fn start_animation(&self, token: &SpIBinder, info: &TransitionInfo,
        start: &Transaction, finish: &Transaction, finished: TransitionFinish) -> Result<bool> {
        let played = self.play_recents(token, info, start, finish, finished.clone());
        if played.is_err() {
            let accepted = self.controllers().get(token).map(|controller| controller.playing.is_some());
            let ended = match accepted {
                Some(true) => self.cancel(token, false, false),
                Some(false) => self.cancel(token, false, false).and(finished(None, None)),
                None => Ok(()),
            };
            if let Err(error) = ended {
                let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                    &format!("Failed to end Recents after animation setup error: {error}"));
            }
        }
        played
    }

    fn merge_animation(&self, _token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        playing: &SpIBinder, finished: TransitionFinish) -> Result {
        self.merge_recents(info, start, playing, finished)
    }

    fn consumed(&self, _token: &SpIBinder, _aborted: bool, _finish: Option<&Transaction>) -> Result {
        let tokens: Vec<_> = self.controllers().keys().cloned().rev().collect();
        let mut result = Ok(());
        for token in tokens { result = result.and(self.cancel(&token, true, false)); }
        result
    }
}

impl RecentsTransitionHandler {
    fn play_recents(&self, token: &SpIBinder, info: &TransitionInfo,
        start: &Transaction, finish: &Transaction, finished: TransitionFinish) -> Result<bool> {
        let receiver = self.controllers().get_mut(token).and_then(|controller|
            controller.death.as_ref().map(|_| (controller.runner.clone(), controller.animation_app.take())));
        let Some((runner, animation_app)) = receiver else {
            self.finish(token, true, false)?;
            return Ok(false);
        };
        if let Some(app) = animation_app {
            crate::recents_atms::report_running_recents_animation(&app)?;
        }
        let fields = info.fields()?;
        let changes = (0..fields.change_count).map(|index| change(info, index))
            .collect::<Result<Vec<_>>>()?;
        let mut recents = None;
        let mut has_pausing = false;
        for change in &changes {
            if change.flags & IS_WALLPAPER != 0 { continue; }
            if closing(change.mode) {
                has_pausing = true;
            } else if let Some(task) = &change.task {
                if matches!(task.top_activity_type(), RECENTS | HOME) { recents = Some(task.token()); }
            }
        }
        if recents.is_none() && !has_pausing {
            let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                "Tried to start Recents without a launching or pausing task");
            self.cancel(token, true, false)?;
            return Ok(false);
        }
        let peer = self.controller_binder(token)?;
        let mut state = Playing {
            transaction: finish.clone(), finish: finished, info: info.clone(), recents, pausing: Vec::new(),
            opening: Vec::new(), auxiliary: Vec::new(), keyguard_locked: fields.flags & KEYGUARD_LOCKED != 0,
            display_id: info.root(0)?.map_or(0, |root| root.display_id),
            opening_separate_home: false, switching: false, pending_cancel_snapshots: None,
        };
        let targets = Self::prepare_targets(info, start, &changes, &mut state);
        if let Some(controller) = self.controllers().get_mut(token) { controller.playing = Some(state); }
        let (apps, wallpapers) = targets?;
        start.apply()?;
        if let Err(error) = call_runner(&runner, 2, |parcel| {
            native_binder_failure_sdk::write_strong_binder(parcel, Some(&peer))?;
            write_targets(info, &apps, parcel)?;
            write_targets(info, &wallpapers, parcel)?;
            for _ in 0..2 {
                for field in [1, 0, 0, 0, 0] { write_int(parcel, field)?; }
            }
            Ok(())
        }) {
            if !error.remote_exception { return Err(error.failure); }
            let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                &format!("Failed to start Recents listener: {}", error.failure));
            self.cancel(token, true, false)?;
        }
        Ok(true)
    }

    fn prepare_targets(info: &TransitionInfo, start: &Transaction, changes: &[Change], state: &mut Playing)
        -> Result<(Vec<Target>, Vec<Target>)> {
        let (mut apps, mut wallpapers) = (Vec::new(), Vec::new());
        let count = changes.len() as i32;
        for (index, change) in changes.iter().enumerate() {
            let below = count - index as i32;
            if is_divider_bar(change) {
                apps.push(make_target(info, start, change, index, below, &mut state.auxiliary)?);
            } else if change.flags & IS_WALLPAPER != 0 {
                let target = make_target(info, start, change, index, below, &mut state.auxiliary)?;
                start.set_alpha(Some(&target.surface), 1.0)?;
                wallpapers.push(target);
            } else if let Some(task) = &change.task {
                let leaf = is_leaf(change, changes)?;
                if !leaf && !info.is_independent(index)? { continue; }
                let kind = task.top_activity_type();
                let layer = if closing(change.mode) && (!leaf || kind != HOME) { 3 * count - index as i32 }
                    else if leaf && kind == RECENTS { 2 * count - index as i32 }
                    else { below };
                let leash = if leaf {
                    let target = make_target(info, start, change, index, below, &mut state.auxiliary)?;
                    if closing(change.mode) && kind != HOME || kind == RECENTS {
                        start.set_layer(Some(&target.surface), layer)?;
                    }
                    let leash = target.surface.clone();
                    apps.push(target);
                    Some(leash)
                } else {
                    start.set_layer(Some(&change.leash), layer)?;
                    None
                };
                let task_state = TaskState { id: task.task_id(), token: task.token(),
                    surface: change.leash.clone(), kind, leash };
                if closing(change.mode) { state.pausing.push(task_state); }
                else if opening(change.mode) && (!leaf || !matches!(kind, HOME | RECENTS)) {
                    state.opening.push(task_state);
                }
            }
        }
        Ok((apps, wallpapers))
    }

    fn merge_recents(&self, info: &TransitionInfo, start: &Transaction,
        playing: &SpIBinder, finished: TransitionFinish) -> Result {
        let fields = info.fields()?;
        let changes = (0..fields.change_count).map(|index| change(info, index))
            .collect::<Result<Vec<_>>>()?;
        let cancel_to_home = self.controllers().get(playing).and_then(|entry|
            entry.playing.as_ref().map(|_| entry.will_finish_to_home));
        let Some(cancel_to_home) = cancel_to_home else { return Ok(()); };
        if fields.transition_type == SLEEP {
            return self.cancel(playing, true, false);
        }
        if changes.iter().any(|change| change.mode == CHANGE && change.flags & IS_DISPLAY != 0) {
            return self.cancel(playing, cancel_to_home, true);
        }
        let Some((runner, mut active)) = self.controllers().get_mut(playing)
            .and_then(|controller| controller.playing.take().map(|state| (controller.runner.clone(), state)))
        else { return Ok(()); };
        let mut auxiliary = Vec::new();
        let prepared = prepare_merge(&active, info, &changes, start, &mut auxiliary);
        // Even a transaction that could not be applied can have allocated real
        // containers. Return those to the original controller for cleanup.
        active.auxiliary.extend(auxiliary);
        let outcome = match prepared {
            Ok(MergeOutcome::Accept(tasks)) => start.apply().map(|()| {
                let MergedTasks { pausing, opening, appeared, opening_separate_home, switching } = tasks;
                active.pausing = pausing;
                active.opening = opening;
                active.opening_separate_home = opening_separate_home;
                active.switching = switching;
                appeared
            }),
            Ok(other) => {
                if matches!(other, MergeOutcome::Cancel) { active.switching = false; }
                if let Some(controller) = self.controllers().get_mut(playing) { controller.playing = Some(active); }
                return self.complete_unmerged(playing, other);
            }
            Err(failure) => Err(failure),
        };
        if let Some(controller) = self.controllers().get_mut(playing) { controller.playing = Some(active); }
        let appeared = match outcome {
            Ok(appeared) => appeared,
            Err(failure) => return Err::<(), _>(failure).and(self.cancel(playing, false, false)),
        };
        let released = info.release_animation_surfaces();
        let dispatched = if appeared.is_empty() { Ok(()) }
            else { call_runner(&runner, 3, |parcel| write_targets(info, &appeared, parcel)) };
        let acknowledged = finished(None, None);
        match dispatched {
            Ok(()) => released.and(acknowledged),
            Err(error) => {
                let _ = native_log_output::warning(native_log_output::SYSTEM, TAG,
                    &format!("Error sending appeared tasks: {}", error.failure));
                let settled = self.cancel(playing, false, false);
                let cleanup = released.and(acknowledged).and(settled);
                if error.remote_exception { cleanup } else { Err::<(), _>(error.failure).and(cleanup) }
            }
        }
    }

    fn complete_unmerged(&self, playing: &SpIBinder, outcome: MergeOutcome) -> Result {
        match outcome {
            MergeOutcome::Cancel => self.cancel(playing, false, false),
            MergeOutcome::CancelForChangingTask => {
                // Let the incoming handler animate the resizing task. Finish on the
                // next turn after the cancellation snapshot reaches the listener.
                let notified = self.notify_canceled(playing, true);
                let owner = self.same.clone();
                let token = playing.clone();
                notified.and(self.executor.execute_delayed(Runnable::new(move || {
                    owner.upgrade().map_or(Ok(()), |owner| owner.finish(&token, true, false))
                }), 0))
            }
            MergeOutcome::Decline => Ok(()),
            MergeOutcome::Accept(_) => unreachable!("applied Recents merge handled at submission"),
        }
    }
}

enum MergeOutcome {
    Accept(MergedTasks),
    Decline,
    Cancel,
    CancelForChangingTask,
}

struct MergedTasks {
    pausing: Vec<TaskState>,
    opening: Vec<TaskState>,
    appeared: Vec<Target>,
    opening_separate_home: bool,
    switching: bool,
}

fn task_at(tasks: &[TaskState], token: &WindowContainerToken) -> Result<Option<usize>> {
    for (index, state) in tasks.iter().enumerate() {
        if token.equals(Some(&state.token))? { return Ok(Some(index)); }
    }
    Ok(None)
}

fn prepare_merge(active: &Playing, info: &TransitionInfo, changes: &[Change],
    transaction: &Transaction, auxiliary: &mut Vec<SurfaceControl>) -> Result<MergeOutcome> {
    let mut openings = Vec::new();
    let mut closings = Vec::new();
    let mut closing_recents = false;
    let mut opening_recents = None;
    let mut changing_app = false;
    let mut changes_root_task = false;
    let mut opening_separate_home = false;
    for (index, change) in changes.iter().enumerate() {
        let Some(task) = change.task.as_ref() else { continue; };
        let independent = info.is_independent(index)?;
        changes_root_task |= independent;
        let leaf = is_leaf(change, changes)?;
        let token = task.token();
        if token.equals(active.recents.as_ref())? {
            if opening(change.mode) {
                opening_recents = Some(change);
            } else if closing(change.mode) {
                closing_recents = true;
            }
        } else if independent || leaf {
            if opening(change.mode) {
                opening_separate_home |= leaf && task.top_activity_type() == HOME;
                openings.push((index, change, token, leaf));
            } else if closing(change.mode) {
                closings.push(token);
            } else if change.mode == CHANGE && leaf {
                if !order_only(change)? {
                    changing_app = true;
                } else if task.top_activity_type() == HOME {
                    openings.push((index, change, token, true));
                }
            }
        }
    }
    if changing_app && closing_recents {
        return Ok(MergeOutcome::CancelForChangingTask);
    }
    let mut pausing = active.pausing.clone();
    let mut opening_tasks = active.opening.clone();
    let mut switching = active.switching;
    if let Some(change) = opening_recents {
        transaction.show(Some(&change.leash))?;
        transaction.set_alpha(Some(&change.leash), 1.0)?;
        switching = false;
    }
    let mut recognized = false;
    for token in closings {
        if let Some(index) = task_at(&pausing, &token)? {
            pausing.remove(index);
            recognized = true;
        } else if let Some(index) = task_at(&opening_tasks, &token)? {
            pausing.push(opening_tasks.remove(index));
            recognized = true;
        }
    }
    let mut appeared = Vec::new();
    if !openings.is_empty() {
        let layer = (active.info.fields()?.change_count as i32) * 3;
        for (index, change, token, leaf) in openings {
            if let Some(at) = task_at(&pausing, &token)? {
                let task = pausing.remove(at);
                if leaf {
                    let surface = task.leash.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    appeared.push(Target { index, order: layer, surface, divider: false });
                }
                opening_tasks.push(task);
                transaction.show(Some(&change.leash))?;
                transaction.set_alpha(Some(&change.leash), 1.0)?;
            } else {
                let kind = change.task.as_ref().map_or(0, |task| task.top_activity_type());
                let leash = if leaf {
                    let target = make_target(info, transaction, change, index, layer, auxiliary)?;
                    let root = display_root(&active.info, change)?;
                    transaction.reparent(&target.surface, Some(&root.leash))?;
                    transaction.set_layer(Some(&target.surface), layer)?;
                    transaction.hide(Some(&target.surface))?;
                    let surface = target.surface.clone();
                    appeared.push(target);
                    Some(surface)
                } else {
                    transaction.set_layer(Some(&change.leash), layer)?;
                    transaction.show(Some(&change.leash))?;
                    None
                };
                let task = change.task.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                opening_tasks.push(TaskState { id: task.task_id(), token,
                    surface: change.leash.clone(), kind, leash });
            }
        }
        recognized = true;
        switching = true;
    }
    if !changes_root_task {
        for change in changes {
            if opening(change.mode) {
                transaction.show(Some(&change.leash))?;
                transaction.set_alpha(Some(&change.leash), 1.0)?;
            } else if closing(change.mode) {
                transaction.hide(Some(&change.leash))?;
            }
        }
    } else if !recognized {
        if closing_recents {
            return Ok(MergeOutcome::Cancel);
        }
        return Ok(MergeOutcome::Decline);
    }
    Ok(MergeOutcome::Accept(MergedTasks {
        pausing, opening: opening_tasks, appeared, opening_separate_home, switching,
    }))
}

fn is_leaf(change: &Change, changes: &[Change]) -> Result<bool> {
    if let Some(token) = change.container.as_ref() {
        for candidate in changes.iter().filter(|candidate| candidate.task.is_some()) {
            if candidate.parent.is_some() && token.equals(candidate.parent.as_ref())? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn is_divider_bar(change: &Change) -> bool {
    // A divider is a system window within the split-screen decor hierarchy.
    change.task.is_none() && change.flags & (IS_WALLPAPER | (1 << 9)) == 0
        && change.flags & IS_DIVIDER_BAR != 0
}

fn display_root(info: &TransitionInfo, change: &Change) -> Result<native_transition_player_sdk::Root> {
    let count = info.fields()?.root_count;
    for display in [change.end_display, change.start_display] {
        for index in 0..count {
            if let Some(root) = info.root(index)? {
                if root.display_id == display { return Ok(root); }
            }
        }
    }
    info.root(0)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn make_target(info: &TransitionInfo, start: &Transaction, change: &Change,
    index: usize, order: i32, temporary: &mut Vec<SurfaceControl>) -> Result<Target> {
    let divider = is_divider_bar(change);
    if change.parent.is_some() && change.flags & IS_WALLPAPER != 0 {
        return Ok(Target { index, order, surface: change.leash.clone(), divider });
    }
    let root = display_root(info, change)?;
    let mut name = change.leash.object_to_string()?;
    name.extend("_transition-leash".encode_utf16());
    let surface = SurfaceControl::new_visible_container_layer(&root.leash, &name)?;
    temporary.push(surface.clone());
    let absolute = if change.mode == OPEN { change.end } else { change.start };
    let [root_x, root_y] = root.offset;
    start.set_position(Some(&surface), absolute[0].wrapping_sub(root_x) as f32,
        absolute[1].wrapping_sub(root_y) as f32)?;
    let count = info.fields()?.change_count as i32;
    let opening_transition = opening(info.fields()?.transition_type);
    let layer = if divider {
        if opening(change.mode) { start.set_alpha(Some(&surface), 0.0)?; }
        start.set_position(Some(&surface), 0.0, 0.0)?;
        i32::MAX
    } else if change.flags & IS_WALLPAPER != 0 {
        if opening(change.mode) { order - count } else { order - 2 * count }
    } else if opening(change.mode) && opening_transition {
        if change.flags & TRANSFER_STARTING == 0 { start.set_alpha(Some(&surface), 0.0)?; }
        count + order
    } else if opening(change.mode) || (closing(change.mode) && opening_transition) {
        order
    } else {
        count + order
    };
    start.set_layer(Some(&surface), layer)?;
    start.reparent(&change.leash, Some(&surface))?;
    start.set_alpha(Some(&change.leash), 1.0)?;
    start.show(Some(&change.leash))?;
    if !divider { start.set_position(Some(&change.leash), 0.0, 0.0)?; }
    start.set_layer(Some(&change.leash), 0)?;
    Ok(Target { index, order, surface, divider })
}

fn write_targets(info: &TransitionInfo, targets: &[Target], parcel: &mut BorrowedParcel<'_>) -> Result {
    let length = i32::try_from(targets.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    write_int(parcel, length)?;
    for target in targets {
        write_int(parcel, 1)?;
        info.write_recents_target(target.index, &target.surface, target.order, target.divider, parcel)?;
    }
    Ok(())
}

fn call_runner(runner: &SpIBinder, method: u32,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result)
    -> std::result::Result<(), native_binder_failure_sdk::BinderTransactionFailure> {
    let descriptor: Vec<_> = RUNNER.encode_utf16().collect();
    native_binder_failure_sdk::transact_with_descriptor(runner, &descriptor,
        FIRST_CALL_TRANSACTION + method, FLAG_ONEWAY, false, |mut parcel| write(&mut parcel)).map(|_| ())
}

fn send_cancel(runner: &SpIBinder, snapshots: Option<&CancelSnapshots>) -> Result {
    match call_runner(runner, 1, |parcel| {
        if let Some(snapshots) = snapshots { return snapshots.write_to(parcel); }
        write_int(parcel, -1)?; // nullable task IDs
        write_int(parcel, -1) // nullable snapshot array
    }) {
        Ok(()) => Ok(()),
        Err(error) if error.remote_exception => Ok(()),
        Err(error) => Err(error.failure),
    }
}

pub(crate) fn cancel_pending_recents(runner: &SpIBinder) -> Result {
    send_cancel(runner, None)
}

struct ControllerBinder {
    owner: Weak<RecentsTransitionHandler>,
    token: SpIBinder,
}

impl BinderImplementation for ControllerBinder {
    fn on_transact(&self, code: u32, input: &BorrowedParcel<'_>,
        output: &mut BorrowedParcel<'_>) -> Result<std::result::Result<(), StatusCode>> {
        let read_int = || input.read::<i32>().map_err(|status| status_to_callback_failure(status.into()));
        let read_bool = || read_int().map(|value| value != 0);
        match code {
            FINISH => {
                let home = read_bool()?;
                let user_leave = read_bool()?;
                enforce_no_data_avail(input)?;
                if let Some(owner) = self.owner.upgrade() {
                    let token = self.token.clone();
                    owner.post(move |owner| owner.finish(&token, home, user_leave))?;
                }
            }
            WILL_FINISH_TO_HOME => {
                let home = read_bool()?;
                enforce_no_data_avail(input)?;
                if let Some(owner) = self.owner.upgrade() {
                    let token = self.token.clone();
                    owner.post(move |owner| {
                        if let Some(controller) = owner.controllers().get_mut(&token) {
                            controller.will_finish_to_home = home;
                        }
                        Ok(())
                    })?;
                }
            }
            REMOVE_TASK => {
                read_int()?;
                enforce_no_data_avail(input)?;
                write_int(output, 0)?; // writeNoException
                write_int(output, 0)?;
                return Ok(Ok(()));
            }
            BEHIND_SYSTEM_BARS => {
                read_bool()?;
                enforce_no_data_avail(input)?;
            }
            DEFER_CANCEL => {
                read_bool()?;
                read_bool()?;
                enforce_no_data_avail(input)?;
            }
            ANIMATE_NAVIGATION_BAR => {
                input.read::<i64>().map_err(|status| status_to_callback_failure(status.into()))?;
                enforce_no_data_avail(input)?;
            }
            CLEANUP_SCREENSHOT => {}
            INPUT_CONSUMER_ENABLED => {
                let enabled = read_bool()?;
                enforce_no_data_avail(input)?;
                if enabled {
                    if let Some(owner) = self.owner.upgrade() {
                        let token = self.token.clone();
                        owner.post(move |owner| {
                            let display = owner.controllers().get(&token)
                                .and_then(|controller| controller.playing.as_ref().map(|playing| playing.display_id));
                            if let Some(display) = display { crate::recents_atms::focus_top_task(display)?; }
                            Ok(())
                        })?;
                    }
                }
            }
            SCREENSHOT_TASK => {
                let id = read_int()?;
                enforce_no_data_avail(input)?;
                // Serialize the real result into a temporary Parcel before committing the
                // response header, so a returned failure leaves the original reply clean.
                let mut snapshot = binder::binder_impl::Parcel::new();
                crate::recents_atms::screenshot_task(id, &mut snapshot.borrowed())?;
                write_int(output, 0)?;
                output.append_all_from(&snapshot).map_err(|status| status_to_callback_failure(status.into()))?;
                return Ok(Ok(()));
            }
            DETACH_NAVIGATION_BAR => {
                read_bool()?;
                enforce_no_data_avail(input)?;
                if let Some(owner) = self.owner.upgrade() {
                    let token = self.token.clone();
                    owner.post(move |owner| {
                        if owner.controllers().contains_key(&token) { crate::recents_atms::detach_navigation_bar(&token)?; }
                        Ok(())
                    })?;
                }
            }
            // The selected Recents surface policy defers the PiP transition.
            SET_FINISH_TASK_TRANSACTION => return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)),
            _ => return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)),
        }
        write_int(output, 0)?;
        Ok(Ok(()))
    }
}

fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected, "Recents Shell owner retired"))
}
