// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskAnimationManager properties, Binder runner, and MAIN-owned Recents lifecycle.
use native_handler_runtime::CallbackFailure;
#[derive(Clone, Copy)]
struct ShellFields {
    _enabled: bool,
    rotation: bool,
}
pub struct TaskAnimationManagerClassFields {
    fields: once_cell::sync::OnceCell<Result<ShellFields>>,
}
impl TaskAnimationManagerClassFields {
    pub fn new() -> Self {
        Self {
            fields: once_cell::sync::OnceCell::new(),
        }
    }
    pub fn shell_transitions_rotation(&self) -> Result<bool> {
        self.initialize().map(|fields| fields.rotation)
    }
    pub fn shell_transitions_enabled(&self) -> Result<bool> {
        self.initialize().map(|fields| fields._enabled)
    }
    fn initialize(&self) -> Result<ShellFields> {
        self.fields
            .get_or_init(|| {
                let enabled = native_system_properties_read_sdk::get_boolean(
                    "persist.wm.debug.shell_transit",
                    true,
                )?;
                let rotation = enabled
                    && native_system_properties_read_sdk::get_boolean(
                        "persist.wm.debug.shell_transit_rotate",
                        false,
                    )?;
                Ok(ShellFields {
                    _enabled: enabled,
                    rotation,
                })
            })
            .clone()
    }
}

use super::system_ui_proxy::SystemUiProxy;
use crate::util::looper_executor::{LooperExecutor, Runnable};
use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION}, BinderFeatures, IBinder, SpIBinder, StatusCode};
use native_application_client::InwardApplicationContext;
use native_binder_constructor_sdk::{new_attached_rooted, BinderImplementation, TransactionMetadata};
use native_binder_failure_sdk::{enforce_no_data_avail, read_exception, status_to_callback_failure, write_int,
    BinderTransactionFailure};
use native_bundle_object_client::Bundle;
use native_intent_sdk::Intent;
use native_task_snapshot_sdk::TaskSnapshot;
use native_transition_player_sdk::RemoteAnimationTarget;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const RUNNER: &str = "android.view.IRecentsAnimationRunner";
const CONTROLLER: &str = "android.view.IRecentsAnimationController";
const CANCELED: u32 = FIRST_CALL_TRANSACTION + 1;
const STARTED: u32 = FIRST_CALL_TRANSACTION + 2;
const APPEARED: u32 = FIRST_CALL_TRANSACTION + 3;
const METHODS: [TransactionMetadata; 3] = [
    TransactionMetadata {
        code: CANCELED, method_name: "onAnimationCanceled",
        trace_name: "AIDL::java::IRecentsAnimationRunner::onAnimationCanceled::server",
    },
    TransactionMetadata {
        code: STARTED, method_name: "onAnimationStart",
        trace_name: "AIDL::java::IRecentsAnimationRunner::onAnimationStart::server",
    },
    TransactionMetadata {
        code: APPEARED, method_name: "onTasksAppeared",
        trace_name: "AIDL::java::IRecentsAnimationRunner::onTasksAppeared::server",
    },
];

pub(crate) struct RecentsAnimationController {
    connection: SpIBinder,
    state: Mutex<ControllerState>,
    manager: Weak<TaskAnimationManager>,
}

#[derive(Default)]
struct ControllerState {
    finished: bool,
    consumer: u64,
}

impl RecentsAnimationController {
    fn set_consumer(&self, consumer: u64) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).consumer = consumer;
    }

    fn transact<T>(&self, method: u32, write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result,
        read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T>) -> Result<Option<T>> {
        let descriptor: Vec<_> = CONTROLLER.encode_utf16().collect();
        let result = (|| {
            let reply = native_binder_failure_sdk::transact_with_descriptor(&self.connection, &descriptor,
                FIRST_CALL_TRANSACTION + method, 0, true, |mut parcel| write(&mut parcel))?;
            let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
                remote_exception: false, failure: native_throwable_sdk::null_pointer_failure(),
            })?.borrowed_ref();
            read_exception(parcel)?;
            read(parcel).map_err(|failure| BinderTransactionFailure { remote_exception: false, failure })
        })();
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.remote_exception => {
                native_log_output::warning(native_log_output::MAIN, "RecentsAnimationControllerCompat",
                    &format!("Recents controller Binder failed: {}", error.failure));
                Ok(None)
            }
            Err(error) => Err(error.failure),
        }
    }

    pub(crate) fn finish(&self, to_home: bool, send_user_leave_hint: bool) -> Result {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.finished { return Ok(()); }
        // Finish has the final destination. A threshold hint from an earlier
        // gesture frame must not change where a canceled swipe returns.
        let hint = self.set_will_finish_to_home(to_home);
        let result = self.transact(2, |parcel| {
            write_int(parcel, i32::from(to_home))?;
            write_int(parcel, i32::from(send_user_leave_hint))
        }, |_| Ok(()));
        state.finished = result.is_ok();
        hint.and(result.map(|_| ()))
    }

    pub(crate) fn finish_from_view(self: &Arc<Self>, to_home: bool, user_leave: bool) -> Result {
        if let Some(animation) = self.manager.upgrade().and_then(|manager| manager.take_controller(self)) {
            let notified = (animation.listener)(&RecentsAnimationEvent::Finished);
            return notified.and(animation.finish(to_home, user_leave));
        }
        self.finish(to_home, user_leave)
    }

    pub(crate) fn screenshot_task(&self, task: i32) -> Result<Option<TaskSnapshot>> {
        self.transact(0, |parcel| write_int(parcel, task), TaskSnapshot::read_typed)
            .map(Option::flatten)
    }

    pub(crate) fn cleanup_screenshot(&self) -> Result {
        self.transact(5, |_| Ok(()), |_| Ok(())).map(|_| ())
    }

    pub(crate) fn update_swipe_policy(self: &Arc<Self>, consumer: u64,
        enable_input: bool, finish_to_home: Option<bool>) -> Result {
        let Some(manager) = self.manager.upgrade() else { return Ok(()); };
        let source = manager.context.rooted()?.shared_application_reference();
        let helper = &crate::image::class_fields()?.executors(&manager.context)?.ui_helper;
        let controller = Arc::downgrade(self);
        helper.execute(Runnable::new(move || {
            let Some(controller) = controller.upgrade() else { return Ok(()); };
            let state = controller.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.finished || state.consumer != consumer { return Ok(()); }
            if enable_input {
                controller.transact(3, |parcel| write_int(parcel, 1), |_| Ok(()))?;
            }
            if let Some(home) = finish_to_home {
                controller.set_will_finish_to_home(home)?;
            }
            Ok(())
        }), &source)
    }

    fn set_will_finish_to_home(&self, home: bool) -> Result {
        self.transact(7, |parcel| write_int(parcel, i32::from(home)), |_| Ok(())).map(|_| ())
    }
}

pub(crate) struct RecentsAnimationTargets {
    pub(crate) apps: Vec<RemoteAnimationTarget>,
    pub(crate) wallpapers: Vec<RemoteAnimationTarget>,
    pub(crate) home_content_insets: Option<[i32; 4]>,
    pub(crate) minimized_home_bounds: Option<[i32; 4]>,
}

impl RecentsAnimationTargets {
    pub(crate) fn closing_task(&self, foreground: Option<i32>) -> Option<&RemoteAnimationTarget> {
        let candidates = || self.apps.iter().filter(|target|
            target.mode == 1 && !matches!(target.activity_type, 2 | 3 | 5));
        foreground.and_then(|id| candidates().find(|target| target.task_id == id))
            .or_else(|| candidates().max_by_key(|target| target.order))
    }

    pub(crate) fn release(&self) -> Result {
        let mut result = Ok(());
        for target in self.apps.iter().chain(self.wallpapers.iter()) {
            if let Some(leash) = &target.leash { result = result.and(leash.release()); }
            if let Some(leash) = &target.start_leash { result = result.and(leash.release()); }
        }
        result
    }
}

pub(crate) enum RecentsAnimationEvent {
    Started(Arc<RecentsAnimationController>, Arc<RecentsAnimationTargets>),
    Canceled(Vec<(i32, TaskSnapshot)>),
    TasksAppeared(Arc<Vec<RemoteAnimationTarget>>),
    ConsumerSwitched,
    Finished,
}

impl RecentsAnimationEvent {
    fn finish_undelivered(&self) -> Result {
        if let Self::Started(controller, targets) = self {
            let finished = controller.finish(false, false);
            return finished.and(targets.release());
        }
        Ok(())
    }
}

type Listener = Arc<dyn Fn(&RecentsAnimationEvent) -> Result + Send + Sync>;

pub(crate) struct RecentsAnimationStart {
    pub(crate) consumer: u64,
    pub(crate) running: Option<(Arc<RecentsAnimationController>, Arc<RecentsAnimationTargets>)>,
}

struct ActiveAnimation {
    generation: u64,
    consumer: u64,
    listener: Listener,
    controller: Option<Arc<RecentsAnimationController>>,
    targets: Option<Arc<RecentsAnimationTargets>>,
    death: Option<binder::DeathRecipient>,
    shell: SpIBinder,
    shell_death: Option<binder::DeathRecipient>,
}

#[derive(Default)]
struct AnimationState {
    last_consumer: u64,
    active: Option<ActiveAnimation>,
}

/// Quickstep's service-owned Recents animation state. Only MAIN mutates it.
/// Binder callbacks hold a weak owner and the original Application code source.
pub(crate) struct TaskAnimationManager {
    context: InwardApplicationContext,
    main: LooperExecutor,
    state: Mutex<AnimationState>,
}

impl TaskAnimationManager {
    pub(crate) fn new(context: InwardApplicationContext, main: LooperExecutor) -> Arc<Self> {
        Arc::new(Self { context, main, state: Mutex::new(AnimationState::default()) })
    }

    fn state(&self) -> MutexGuard<'_, AnimationState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn preload(&self, intent: Intent) -> Result {
        let root = self.context.rooted()?.shared_application_reference();
        let helper = &crate::image::class_fields()?.executors(&self.context)?.ui_helper;
        helper.execute(Runnable::new(move || {
            use native_binder_failure_sdk as wire;
            let service = binder::get_service("activity_task")
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let descriptor: Vec<_> = "android.app.IActivityTaskManager".encode_utf16().collect();
            let call = (|| {
                let reply = wire::transact_with_descriptor(&service, &descriptor,
                    FIRST_CALL_TRANSACTION + 12, 0, true, |mut parcel| {
                        wire::write_int(&mut parcel, 1)?;
                        intent.write_to_parcel(&mut parcel)?;
                        wire::write_long(&mut parcel, 0)?;
                        parcel.write(&None::<SpIBinder>).map_err(|error| status_to_callback_failure(error.into()))
                    })?;
                let reply = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
                    remote_exception: false, failure: native_throwable_sdk::null_pointer_failure(),
                })?;
                wire::read_exception(reply.borrowed_ref())
            })();
            match call {
                Ok(()) => Ok(()),
                Err(error) if error.remote_exception => {
                    native_log_output::warning_record(native_log_output::MAIN, "ActivityManagerWrapper",
                        &format!("Error starting recents preload: {}", error.failure));
                    Ok(())
                }
                Err(error) => Err(error.failure),
            }
        }), &root)
    }

    pub(crate) fn start_or_continue(self: &Arc<Self>, proxy: &SystemUiProxy, intent: &Intent,
        transient: bool, listener: Listener) -> Result<Option<RecentsAnimationStart>> {
        let Some(mut shell) = proxy.recents_animation_remote() else {
            return Ok(None);
        };
        let consumer = {
            let mut state = self.state();
            state.last_consumer = state.last_consumer.wrapping_add(1);
            state.last_consumer
        };
        // A new gesture or atomic Overview command can take over a running
        // transition. Its Binder runner and leashes remain owned by the manager.
        let continued = {
            let mut state = self.state();
            state.active.as_mut().filter(|active| active.shell == shell).and_then(|active| {
                let controller = active.controller.as_ref()?.clone();
                let targets = active.targets.as_ref()?.clone();
                active.consumer = consumer;
                let previous = std::mem::replace(&mut active.listener, listener.clone());
                Some((controller, targets, previous))
            })
        };
        if let Some((controller, targets, previous)) = continued {
            controller.set_consumer(consumer);
            if let Err(failure) = previous(&RecentsAnimationEvent::ConsumerSwitched) {
                let _ = self.finish_consumer(consumer, false, false);
                return Err(failure);
            }
            return Ok(Some(RecentsAnimationStart { consumer, running: Some((controller, targets)) }));
        }
        self.finish_running(false, false)?;
        let options = Bundle::new();
        if transient { options.put_boolean(Some("android.activity.transientLaunch"), true)?; }
        let generation = consumer;
        let source = self.context.rooted()?.shared_application_reference();
        let runner = new_attached_rooted(Runner {
            owner: Arc::downgrade(self), main: self.main.clone(), source: source.clone(), generation,
        }, BinderFeatures::default(), source.as_reference(), RUNNER,
            "com.android.quickstep.SystemUiProxy$RecentsAnimationRunner", &METHODS)?;
        // SystemUI can die before giving us a controller. Watch the same Shell
        // Binder that accepts this request and cancel only this generation.
        let shell_death = if shell.is_remote() {
            let mut death = self.recents_death_recipient(generation);
            match shell.link_to_death(&mut death) {
                Ok(()) => Some(death),
                Err(StatusCode::DEAD_OBJECT) => return Ok(None),
                Err(status) => return Err(status_to_callback_failure(status.into())),
            }
        } else { None };
        // The receiver posts every callback to MAIN, so it cannot see a half-published launch.
        self.state().active = Some(ActiveAnimation { generation, consumer, listener, controller: None,
            targets: None, death: None, shell: shell.clone(), shell_death });
        match proxy.start_recents_activity(&shell, intent, &options, &runner) {
            Ok(true) => Ok(Some(RecentsAnimationStart { consumer, running: None })),
            outcome => {
                let retired = self.take_animation(generation);
                let released = retired.map_or(Ok(()), ActiveAnimation::release_targets);
                outcome.and(released.map(|()| None))
            }
        }
    }

    fn recents_death_recipient(self: &Arc<Self>, generation: u64) -> binder::DeathRecipient {
        let owner = Arc::downgrade(self);
        let main = self.main.clone();
        let source = self.context.clone();
        binder::DeathRecipient::new(move || {
            let owner = owner.clone();
            let operation = Runnable::new(move || if let Some(owner) = owner.upgrade() {
                owner.dispatch(generation, &RecentsAnimationEvent::Canceled(Vec::new()))
            } else { Ok(()) });
            let posted = source.rooted().and_then(|source| main.post(operation, &source.shared_application_reference()));
            if let Err(failure) = posted {
                native_log_output::warning(native_log_output::MAIN, "TaskAnimationManager",
                    &format!("Could not dispatch Recents Binder death: {failure}"));
            }
        })
    }

    pub(crate) fn is_pending(&self, consumer: u64) -> bool {
        self.state().active.as_ref()
            .is_some_and(|animation| animation.consumer == consumer && animation.controller.is_none())
    }

    pub(crate) fn is_running(&self) -> bool {
        self.state().active.as_ref().is_some_and(|active| active.controller.is_some())
    }

    pub(crate) fn finish_consumer(&self, consumer: u64, to_home: bool, user_leave: bool) -> Result {
        let animation = {
            let mut state = self.state();
            if state.active.as_ref().is_some_and(|active| active.consumer == consumer) {
                state.active.take()
            } else {
                None
            }
        };
        animation.map_or(Ok(()), |animation| animation.finish(to_home, user_leave))
    }

    pub(crate) fn is_current(&self, consumer: u64, controller: &Arc<RecentsAnimationController>) -> bool {
        self.state().active.as_ref().is_some_and(|animation|
            animation.consumer == consumer && animation.owns_controller(controller))
    }

    fn take_controller(&self, controller: &Arc<RecentsAnimationController>) -> Option<ActiveAnimation> {
        let mut state = self.state();
        if state.active.as_ref().is_some_and(|animation| animation.owns_controller(controller)) {
            state.active.take()
        } else {
            None
        }
    }

    fn take_animation(&self, generation: u64) -> Option<ActiveAnimation> {
        let mut state = self.state();
        if state.active.as_ref().is_some_and(|item| item.generation == generation) {
            state.active.take()
        } else {
            None
        }
    }

    pub(crate) fn finish_running(&self, to_home: bool, user_leave: bool) -> Result {
        let animation = self.state().active.take();
        let Some(animation) = animation else { return Ok(()); };
        self.retire_running(animation, to_home, user_leave)
    }

    pub(crate) fn cancel_for_replaced_shell(&self, shell: Option<&SpIBinder>) -> Result {
        let retired = {
            let mut state = self.state();
            match state.active.as_ref() {
                Some(active) if Some(&active.shell) != shell => state.active.take(),
                _ => None,
            }
        };
        retired.map_or(Ok(()), |animation| self.retire_running(animation, false, false))
    }

    fn retire_running(&self, animation: ActiveAnimation, to_home: bool, user_leave: bool) -> Result {
        // Detach the MAIN consumer's frame callbacks before releasing the Shell leashes.
        let notified = (animation.listener)(&RecentsAnimationEvent::Canceled(Vec::new()));
        notified.and(animation.finish(to_home, user_leave))
    }

    fn dispatch(self: &Arc<Self>, generation: u64, event: &RecentsAnimationEvent) -> Result {
        let listener = self.state().active.as_ref().filter(|animation| animation.generation == generation)
            .map(|animation| (animation.consumer, animation.listener.clone()));
        let Some((consumer, listener)) = listener else {
            return event.finish_undelivered();
        };
        match event {
            RecentsAnimationEvent::Started(controller, targets) => {
                let existing = self.state().active.as_ref().and_then(|animation| animation.controller.clone());
                if let Some(existing) = existing {
                    let finished = if existing.connection == controller.connection { Ok(()) }
                        else { controller.finish(false, false) };
                    return finished.and(targets.release());
                }
                let mut death = self.recents_death_recipient(generation);
                let mut connection = controller.connection.clone();
                match binder::IBinder::link_to_death(&mut connection, &mut death) {
                    Ok(()) => {
                        let mut state = self.state();
                        let animation = state.active.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        controller.set_consumer(animation.consumer);
                        animation.controller = Some(controller.clone());
                        animation.targets = Some(targets.clone());
                        animation.death = Some(death);
                    }
                    Err(StatusCode::DEAD_OBJECT) => {
                        let released = self.take_animation(generation).map_or(Ok(()), ActiveAnimation::release_targets);
                        return released.and(targets.release())
                            .and(listener(&RecentsAnimationEvent::Canceled(Vec::new())));
                    }
                    Err(status) => {
                        let released = self.take_animation(generation).map_or(Ok(()), ActiveAnimation::release_targets);
                        return Err::<(), _>(status_to_callback_failure(status.into()))
                            .and(controller.finish(false, false)).and(released)
                            .and(targets.release())
                            .and(listener(&RecentsAnimationEvent::Canceled(Vec::new())));
                    }
                }
                let result = listener(event);
                if result.is_err() {
                    result.and(self.finish_consumer(consumer, false, false))
                } else { result }
            }
            RecentsAnimationEvent::Canceled(snapshots) => {
                let animation = self.take_animation(generation);
                let result = listener(event);
                if let Some(animation) = animation {
                    let cleanup = if snapshots.is_empty() { Ok(()) } else {
                        animation.controller.as_ref().map_or(Ok(()), |controller| controller.cleanup_screenshot())
                    };
                    result.and(cleanup).and(animation.release_targets())
                } else { result }
            }
            RecentsAnimationEvent::TasksAppeared(_) => {
                let result = listener(event);
                if result.is_err() {
                    if let Some(animation) = self.take_animation(generation) {
                        return result.and(self.retire_running(animation, false, false));
                    }
                }
                result
            }
            RecentsAnimationEvent::ConsumerSwitched | RecentsAnimationEvent::Finished => Ok(()),
        }
    }
}

impl ActiveAnimation {
    fn owns_controller(&self, expected: &Arc<RecentsAnimationController>) -> bool {
        self.controller.as_ref().is_some_and(|controller| Arc::ptr_eq(controller, expected))
    }

    fn finish(self, to_home: bool, user_leave: bool) -> Result {
        let finished = self.controller.as_ref().map_or(Ok(()), |controller| controller.finish(to_home, user_leave));
        finished.and(self.release_targets())
    }

    fn release_targets(mut self) -> Result {
        if let Some(death) = &mut self.shell_death {
            let _ = self.shell.unlink_to_death(death);
        }
        if let (Some(death), Some(controller)) = (&mut self.death, &self.controller) {
            let mut connection = controller.connection.clone();
            let _ = binder::IBinder::unlink_to_death(&mut connection, death);
        }
        self.targets.as_ref().map_or(Ok(()), |targets| targets.release())
    }
}

struct Runner {
    owner: Weak<TaskAnimationManager>,
    main: LooperExecutor,
    source: native_application_abi::SharedReference,
    generation: u64,
}

impl BinderImplementation for Runner {
    fn on_transact(&self, method: u32, input: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> Result<std::result::Result<(), StatusCode>> {
        let event = match method {
            STARTED => {
                let connection = native_shell_recent_tasks_wire::read_listener_binder(input)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let apps = read_targets(input)?;
                let wallpapers = read_targets(input)?;
                let home_content_insets = read_rect(input)?;
                let minimized_home_bounds = read_rect(input)?;
                RecentsAnimationEvent::Started(Arc::new(RecentsAnimationController {
                    connection, state: Mutex::new(ControllerState::default()), manager: self.owner.clone(),
                }), Arc::new(RecentsAnimationTargets { apps, wallpapers, home_content_insets, minimized_home_bounds }))
            }
            CANCELED => RecentsAnimationEvent::Canceled(read_canceled_snapshots(input)?),
            APPEARED => RecentsAnimationEvent::TasksAppeared(Arc::new(read_targets(input)?)),
            _ => return Ok(Err(StatusCode::UNKNOWN_TRANSACTION)),
        };
        enforce_no_data_avail(input)?;
        let event = Arc::new(event);
        let dispatched = Arc::clone(&event);
        let owner = self.owner.clone();
        let generation = self.generation;
        let operation = Runnable::new(move || {
            match owner.upgrade() {
                Some(owner) => owner.dispatch(generation, &dispatched),
                None => dispatched.finish_undelivered(),
            }
        });
        match operation.try_post_to(self.main.handler(), &self.source) {
            Ok(true) => (),
            Ok(false) => event.finish_undelivered()?,
            Err(failure) => {
                let _ = event.finish_undelivered();
                return Err(failure);
            }
        }
        Ok(Ok(()))
    }
}

fn parcel_int(parcel: &BorrowedParcel<'_>) -> Result<i32> {
    parcel.read().map_err(|status| status_to_callback_failure(status.into()))
}

fn read_array<T>(parcel: &BorrowedParcel<'_>, read: impl Fn(&BorrowedParcel<'_>) -> Result<T>)
    -> Result<Vec<T>> {
    let length = parcel_int(parcel)?;
    let mut entries = Vec::new();
    if length == -1 { return Ok(entries); }
    let length = usize::try_from(length).map_err(|_| status_to_callback_failure(StatusCode::BAD_VALUE.into()))?;
    entries.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..length { entries.push(read(parcel)?); }
    Ok(entries)
}

fn read_targets(parcel: &BorrowedParcel<'_>) -> Result<Vec<RemoteAnimationTarget>> {
    read_array(parcel, |parcel| {
        if parcel_int(parcel)? == 0 { return Err(native_throwable_sdk::null_pointer_failure()); }
        RemoteAnimationTarget::read_from_parcel(parcel)
    })
}

fn read_rect(parcel: &BorrowedParcel<'_>) -> Result<Option<[i32; 4]>> {
    if parcel_int(parcel)? == 0 { return Ok(None); }
    Ok(Some([parcel_int(parcel)?, parcel_int(parcel)?, parcel_int(parcel)?, parcel_int(parcel)?]))
}

fn read_canceled_snapshots(parcel: &BorrowedParcel<'_>) -> Result<Vec<(i32, TaskSnapshot)>> {
    let tasks = read_array(parcel, parcel_int)?;
    let snapshots = read_array(parcel, TaskSnapshot::read_typed)?;
    if tasks.len() != snapshots.len() { return Ok(Vec::new()); }
    Ok(tasks.into_iter().zip(snapshots).filter_map(|(id, snapshot)| snapshot.map(|snapshot| (id, snapshot))).collect())
}
