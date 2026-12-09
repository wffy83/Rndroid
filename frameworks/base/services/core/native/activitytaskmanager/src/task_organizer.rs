// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ATMS TaskOrganizerController. Task state and surfaces remain in WMS;
//! this owner retains the registered ITaskOrganizer, its original task list and event queue.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::{ActivityTaskGlobal, ActivityTaskManagerAuthority, TaskDescriptionInfo};
use crate::native_activity_task_manager::window_organizer::WindowOrganizerController;
use binder::SpIBinder;
use native_framework::native_activity_task_manager_framework::task_organizer::{
    LocalTaskOrganizerController, StartingWindowInfo, StartingWindowRemovalInfo, TaskAppearedInfo,
    TaskOrganizerControllerReference, TaskOrganizerReference};
use native_framework::native_binder_death::{self as death, BinderDeathRecipient};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::SurfaceControl;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
const ROOT_UNKNOWN_DISPLAY_LOG: i32 = 1396893178;
const ROOT_CREATE_LOG: i32 = -1939861963;

/// Inward projection of the actual WMS Task, not an ATMS task model or copied hierarchy.
pub trait OrganizedTask: Send + Sync {
    /// Original getWindowingMode from this same WMS Task at the dump visit.
    fn windowing_mode_for_anr(&self)->Result<i32,CallbackFailure>;
    /// Original Task.toString, not an ID or cloned TaskInfo substitute.
    fn object_to_string_for_anr(&self)->Result<Vec<u16>,CallbackFailure>;

    /// Original mTaskId, used only for pending-event matching and intercepted back presses.
    fn task_id(&self) -> i32;
    /// Original mCreatedByOrganizer.
    fn created_by_organizer(&self) -> bool;
    /// Original retained nullable ITaskOrganizer.
    fn organizer(&self) -> Option<TaskOrganizerReference>;
    /// Original updateTaskOrganizerState; surface/eligibility/creator guards live in Task.
    fn update_organizer(&self, skip_appeared: bool) -> Result<bool, CallbackFailure>;
    /// Original taskAppearedReady, evaluated at add and again at pending-event dispatch.
    fn appeared_ready(&self) -> bool;
    /// Original mTaskAppearedSent, not a consumer's inferred visibility.
    fn appeared_sent(&self) -> bool;
    /// Original mutable appeared marker.
    fn set_appeared_sent(&self, sent: bool);
    /// Original getTaskInfo snapshot from this same Task and ActivityRecord.info.
    fn task_info(&self) -> Result<Arc<TaskDescriptionInfo>, CallbackFailure>;
    /// Original new SurfaceControl(task.getSurfaceControl(), reason).
    fn prepare_leash(&self, reason: &str) -> Result<Arc<SurfaceControl>, CallbackFailure>;
    /// Original nullable-surface check and migrateToNewSurfaceControl(pendingTransaction).
    fn migrate_surface_if_present(&self) -> Result<(), CallbackFailure>;
    /// Original mRemoveWithTaskOrganizer.
    fn remove_with_organizer(&self) -> bool;
    /// Original mService.removeTask(id), not a second TaskHierarchy removal.
    fn remove_from_system(&self) -> Result<(), CallbackFailure>;
    /// Original organizer-created task removal during dispose.
    fn remove_immediately(&self) -> Result<(), CallbackFailure>;
    /// Original syncTransaction.show when a replacement organizer remains after dispose.
    fn show_organized_surface_if_present(&self) -> Result<(), CallbackFailure>;
}

/// Inward operation on the same actual WMS TaskDisplayArea; this owner creates no task model.
pub trait OrganizerTaskDisplayArea: Send + Sync {
    /// Original Task.Builder hierarchy/configuration completion before setDeferTaskAppear(false).
    fn create_root_task(self: Arc<Self>, windowing_mode: i32, cookie: Option<SpIBinder>,
        remove_with_organizer: bool) -> Result<(), CallbackFailure>;
}

pub(in crate::native_activity_task_manager) struct TaskOrganizerController {
    global: Arc<ActivityTaskGlobal>,
    enclosing: Weak<WindowOrganizerController>,
    self_ref: Weak<Self>,
    binder: Mutex<Option<SpIBinder>>,
    organizers: Mutex<Vec<TaskOrganizerReference>>,
    // ArrayMap's signed hash order, retaining insertion order within collisions. A state
    // retains its Binder, so a key is never reconstructed from an expired native address.
    states: Mutex<Vec<(i32, Arc<OrganizerState>)>>,
    intercepted_back: Mutex<std::collections::BTreeSet<i32>>,
}
struct OrganizerState {
    organizer: TaskOrganizerReference,
    death: BinderDeathRecipient,
    _uid: i32,
    tasks: Mutex<Vec<Arc<dyn OrganizedTask>>>,
    events: Mutex<Vec<Arc<PendingEvent>>>,
    last_infos: Mutex<Vec<(Weak<dyn OrganizedTask>, Arc<TaskDescriptionInfo>)>>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum EventKind { Appeared, Vanished, InfoChanged, RootBackPressed }
struct PendingEvent {
    task: Arc<dyn OrganizedTask>,
    // mTaskId is immutable in the same WMS Task. Capture it before short field guards;
    // event matching must not invoke a foreign owner while holding a Rust mutex.
    task_id: i32,
    _organizer: TaskOrganizerReference,
    kind: EventKind,
    force: AtomicBool,
}
// Only the real remote death registration holds this outward graph. The recipient closure
// has an inward Weak; successful unlink/obituary clearReference releases this root, rather
// than making Controller -> State -> recipient -> Controller an unreclaimable strong cycle.
struct RegistrationRoot {
    _controller: Arc<TaskOrganizerController>,
    _window_organizer: Arc<WindowOrganizerController>,
    _service: Arc<ActivityTaskManagerAuthority>,
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
        "TaskOrganizerController original ATMS owner retired"))
}
fn same_task(a: &Arc<dyn OrganizedTask>, b: &Arc<dyn OrganizedTask>) -> bool {
    std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())
}
fn weak_same_task(a: &Weak<dyn OrganizedTask>, b: &Arc<dyn OrganizedTask>) -> bool {
    std::ptr::eq(a.as_ptr() as *const (), Arc::as_ptr(b) as *const ())
}
impl TaskOrganizerController {
    pub(in crate::native_activity_task_manager) fn new(global: Arc<ActivityTaskGlobal>, enclosing: Weak<WindowOrganizerController>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { global, enclosing, self_ref: same.clone(),
            binder: Mutex::new(None), organizers: Mutex::new(Vec::new()), states: Mutex::new(Vec::new()),
            intercepted_back: Mutex::new(std::collections::BTreeSet::new()) })
    }
    pub(in crate::native_activity_task_manager) fn binder(self: &Arc<Self>) -> SpIBinder {
        lock(&self.binder).get_or_insert_with(|| crate::native_activity_task_manager::organizer_binder::task_binder(
            Arc::downgrade(self))).clone()
    }
    pub(in crate::native_activity_task_manager) fn reference(self: &Arc<Self>) -> TaskOrganizerControllerReference {
        TaskOrganizerControllerReference::local(self.binder(), self.clone())
    }
    fn enclosing(&self) -> Result<Arc<WindowOrganizerController>, CallbackFailure> {
        self.enclosing.upgrade().ok_or_else(retired)
    }
    fn service(&self) -> Result<Arc<ActivityTaskManagerAuthority>, CallbackFailure> {
        self.enclosing()?.service_for_organizer()
    }
    fn state(&self, binder: &SpIBinder) -> Option<Arc<OrganizerState>> {
        lock(&self.states).iter().find(|(_, state)| state.organizer.binder() == binder)
            .map(|(_, state)| state.clone())
    }
    /// Original addStartingWindow after its never-null getRootTask and caller-checked
    /// mStartingData preconditions; `info` is the WMS Task.getStartingWindowInfo producer.
    pub(in crate::native_activity_task_manager) fn add_starting_window(&self,
        info: &mut dyn FnMut() -> Result<StartingWindowInfo, CallbackFailure>,
        launch_theme: i32, app_token: SpIBinder) -> Result<bool, CallbackFailure> {
        let Some(organizer) = self.current_organizer() else { return Ok(false); };
        let mut info = info()?;
        if launch_theme != 0 { info.splash_screen_theme_res_id = launch_theme; }
        info.app_token = Some(app_token);
        match organizer.add_starting_window(info) {
            Err(error) if death::is_remote_callback_failure(&error) => {
                slog(6, "Exception sending onTaskStart callback", Some(&error))?;
                Ok(false)
            }
            result => result.map(|()| true),
        }
    }
    /// Original removeStartingWindow; `info` builds the WMS-owned removal fields.
    pub(in crate::native_activity_task_manager) fn remove_starting_window(&self,
        info: &mut dyn FnMut() -> Result<StartingWindowRemovalInfo, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let Some(organizer) = self.current_organizer() else { return Ok(()); };
        let info = info()?;
        catch_remote(organizer.remove_starting_window(info), "Exception sending onStartTaskFinished callback")
    }
    pub(in crate::native_activity_task_manager) fn current_organizer(&self) -> Option<TaskOrganizerReference> {
        let _monitor = self.global.enter_monitor();
        lock(&self.organizers).last().cloned()
    }
    fn insert_state(&self, state: Arc<OrganizerState>) {
        let hash = state.organizer.identity_hash_code();
        let mut states = lock(&self.states);
        let at = states.iter().position(|(previous, _)| *previous > hash).unwrap_or(states.len());
        states.insert(at, (hash, state));
    }
    fn new_state(&self, organizer: &TaskOrganizerReference, uid: i32) -> Result<Arc<OrganizerState>, CallbackFailure> {
        let same = self.self_ref.upgrade().ok_or_else(retired)?;
        let enclosing = self.enclosing()?;
        let service = enclosing.service_for_organizer()?;
        let owner = self.self_ref.clone();
        let original = organizer.clone();
        let death = BinderDeathRecipient::new_fallible(move |_| {
            let owner = owner.upgrade().ok_or_else(retired)?;
            let _monitor = owner.global.enter_monitor();
            if let Some(state) = owner.state(original.binder()) { owner.dispose(&state)?; }
            Ok(())
        });
        let root = Arc::new(RegistrationRoot { _controller: same, _window_organizer: enclosing, _service: service });
        if let Err(error) = death.link_rooted(organizer.binder(), &root) {
            if error.is_remote_failure() {
                slog(6, "TaskOrganizer failed to register death recipient", None)?;
            } else { return Err(death::failure::status_to_callback_failure(error.original_link_exception_status())); }
        }
        // The original caught RemoteException does not roll back the preceding deque append,
        // nor prevent the state insertion. The uid is assigned after the link/catch.
        Ok(Arc::new(OrganizerState { organizer: organizer.clone(), death, _uid: uid,
            tasks: Mutex::new(Vec::new()), events: Mutex::new(Vec::new()), last_infos: Mutex::new(Vec::new()) }))
    }
    fn add_without_callback(&self, state: &OrganizerState, task: Arc<dyn OrganizedTask>, reason: &str)
        -> Result<Arc<SurfaceControl>, CallbackFailure> {
        task.set_appeared_sent(true);
        let mut tasks = lock(&state.tasks);
        if !tasks.iter().any(|old| same_task(old, &task)) { tasks.push(task.clone()); }
        drop(tasks);
        task.prepare_leash(reason)
    }
    fn remove_task(&self, state: &OrganizerState, task: &Arc<dyn OrganizedTask>, remove: bool)
        -> Result<bool, CallbackFailure> {
        let removed = { let mut tasks = lock(&state.tasks);
            tasks.iter().position(|old| same_task(old, task)).map(|at| tasks.remove(at)) };
        drop(removed);
        let task_id = task.task_id();
        lock(&self.intercepted_back).remove(&task_id);
        let sent = task.appeared_sent();
        if sent { task.migrate_surface_if_present()?; task.set_appeared_sent(false); }
        if remove { task.remove_from_system()?; }
        Ok(sent)
    }
    fn dispose(&self, state: &Arc<OrganizerState>) -> Result<(), CallbackFailure> {
        let removed = { let mut organizers = lock(&self.organizers);
            organizers.iter().position(|old| old.binder() == state.organizer.binder())
                .map(|at| organizers.remove(at)) };
        drop(removed);
        loop {
            let Some(task) = lock(&state.tasks).first().cloned() else { break; };
            if task.created_by_organizer() { task.remove_immediately()?; }
            else { task.update_organizer(false)?; }
            let still_present = lock(&state.tasks).iter().any(|old| same_task(old, &task));
            if still_present && self.remove_task(state, &task, task.remove_with_organizer())? {
                self.vanished_internal(state, task.clone());
            }
            if self.enclosing()?.transition_controller().is_shell_transitions_enabled() {
                task.show_organized_surface_if_present()?;
            }
        }
        let events = std::mem::take(&mut *lock(&state.events)); drop(events);
        let removed = { let mut states = lock(&self.states);
            states.iter().position(|(_, old)| old.organizer.binder() == state.organizer.binder())
                .map(|at| states.remove(at)) };
        drop(removed);
        Ok(())
    }
    pub(in crate::native_activity_task_manager) fn on_appeared(&self, organizer: &TaskOrganizerReference, task: Arc<dyn OrganizedTask>) {
        let Some(state) = self.state(organizer.binder()) else { return; };
        if task.appeared_sent() { return; }
        let mut tasks = lock(&state.tasks);
        if !tasks.iter().any(|old| same_task(old, &task)) { tasks.push(task.clone()); }
        drop(tasks);
        if !task.appeared_ready() { return; }
        task.set_appeared_sent(true);
        let task_id = task.task_id();
        let mut events = lock(&state.events);
        if !events.iter().rev().any(|old| old.task_id == task_id && old.kind == EventKind::Appeared) {
            events.push(Arc::new(PendingEvent { task, task_id, _organizer: organizer.clone(),
                kind: EventKind::Appeared, force: AtomicBool::new(false) }));
        }
    }
    pub(in crate::native_activity_task_manager) fn on_vanished(&self, organizer: &TaskOrganizerReference, task: Arc<dyn OrganizedTask>)
        -> Result<(), CallbackFailure> {
        if let Some(state) = self.state(organizer.binder()) {
            if self.remove_task(&state, &task, task.remove_with_organizer())? {
                self.vanished_internal(&state, task);
            }
        }
        Ok(())
    }
    fn vanished_internal(&self, state: &OrganizerState, task: Arc<dyn OrganizedTask>) {
        let task_id = task.task_id();
        let mut events = lock(&state.events);
        let appeared = events.iter().any(|old| old.task_id == task_id && old.kind == EventKind::Appeared);
        let mut removed = Vec::new();
        for at in (0..events.len()).rev() {
            if events[at].task_id == task_id { removed.push(events.remove(at)); }
        }
        if !appeared { events.push(Arc::new(PendingEvent { task, task_id, _organizer: state.organizer.clone(),
            kind: EventKind::Vanished, force: AtomicBool::new(false) })); }
        drop(events); drop(removed);
    }
    pub(in crate::native_activity_task_manager) fn on_info_changed(&self, task: Arc<dyn OrganizedTask>, force: bool) -> Result<(), CallbackFailure> {
        if !task.appeared_sent() { return Ok(()); }
        let organizer = task.organizer().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = self.state(organizer.binder()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let no_pending_events = lock(&state.events).is_empty();
        if force && no_pending_events { return self.dispatch_info(&state, task, true); }
        let task_id = task.task_id();
        let mut events = lock(&state.events);
        let pending = events.iter().rposition(|old| old.task_id == task_id
            && old.kind != EventKind::RootBackPressed);
        let event = match pending {
            Some(at) => {
                if events[at].kind != EventKind::InfoChanged { return Ok(()); }
                events.remove(at)
            }
            None => Arc::new(PendingEvent { task, task_id, _organizer: organizer, kind: EventKind::InfoChanged,
                force: AtomicBool::new(false) }),
        };
        event.force.fetch_or(force, Ordering::Relaxed);
        events.push(event);
        Ok(())
    }
    pub(in crate::native_activity_task_manager) fn handle_root_back_pressed(&self, task: Option<Arc<dyn OrganizedTask>>) -> Result<bool, CallbackFailure> {
        let Some(task) = task else { return Ok(false); };
        let Some(organizer) = task.organizer() else { return Ok(false); };
        let task_id = task.task_id();
        if !lock(&self.intercepted_back).contains(&task_id) { return Ok(false); }
        let state = self.state(organizer.binder()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let pending = {
            let mut events = lock(&state.events);
            if events.iter().any(|event| event.task_id == task_id && event.kind == EventKind::Vanished) { return Ok(false); }
            let pending = events.iter().rposition(|event| event.task_id == task_id && event.kind == EventKind::RootBackPressed)
                .map(|index| events.remove(index));
            pending.unwrap_or_else(|| Arc::new(PendingEvent { task, task_id, _organizer: organizer,
                kind: EventKind::RootBackPressed, force: AtomicBool::new(false) }))
        };
        lock(&state.events).push(pending);
        self.service()?.request_task_organizer_traversal()?;
        Ok(true)
    }
    fn dispatch_info(&self, state: &OrganizerState, task: Arc<dyn OrganizedTask>, force: bool)
        -> Result<(), CallbackFailure> {
        let new_info = task.task_info()?;
        let old = lock(&state.last_infos).iter().find(|(old, _)| weak_same_task(old, &task))
            .map(|(_, info)| info.clone());
        let changed = match old.as_ref() {
            None => true,
            Some(old) => !new_info.equals_for_task_organizer(old)
                || !configurations_equal(&new_info.configuration.snapshot(), &old.configuration.snapshot()),
        };
        if !(changed || force) { return Ok(()); }
        let old = {
            let mut infos = lock(&state.last_infos);
            let mut removed = Vec::new();
            for at in (0..infos.len()).rev() {
                if infos[at].0.strong_count() == 0 || weak_same_task(&infos[at].0, &task) { removed.push(infos.remove(at)); }
            }
            infos.push((Arc::downgrade(&task), new_info.clone()));
            removed
        }; drop(old);
        if task.organizer().is_some() {
            if !task.appeared_sent() { return Ok(()); }
            task_log(302969511, task.task_id())?;
            if task.organizer().is_none() { return Ok(()); }
            catch_remote(state.organizer.on_info_changed(new_info), "Exception sending onTaskInfoChanged callback")?;
        }
        Ok(())
    }
    pub(in crate::native_activity_task_manager) fn dispatch_pending_events(&self) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let Some(state) = lock(&self.states).get(index).map(|(_, state)| state.clone()) else { break; };
            index += 1;
            let count = lock(&state.events).len();
            for at in 0..count {
                let event = lock(&state.events).get(at).cloned().ok_or_else(||
                    native_throwable_sdk::index_out_of_bounds_message(None))?;
                match event.kind {
                    EventKind::Appeared => if event.task.appeared_ready() {
                        task_log(1918448345, event.task.task_id())?;
                        let info = event.task.task_info()?;
                        // prepareLeash is inside the original RemoteException catch, after info.
                        let result = (|| state.organizer.on_appeared(info,
                            event.task.prepare_leash("TaskOrganizerController.onTaskAppeared")?))();
                        catch_remote(result, "Exception sending onTaskAppeared callback")?;
                    },
                    EventKind::Vanished => {
                        task_log(-1364754753, event.task.task_id())?;
                        let info = event.task.task_info()?;
                        catch_remote(state.organizer.on_vanished(info), "Exception sending onTaskVanished callback")?;
                        let removed = {
                            let mut infos = lock(&state.last_infos); let mut removed = Vec::new();
                            for at in (0..infos.len()).rev() {
                                if infos[at].0.strong_count() == 0 || weak_same_task(&infos[at].0, &event.task) {
                                    removed.push(infos.remove(at));
                                }
                            }
                            removed
                        }; drop(removed);
                    }
                    EventKind::InfoChanged => self.dispatch_info(&state, event.task.clone(),
                        event.force.load(Ordering::Relaxed))?,
                    EventKind::RootBackPressed => {
                        task_log(-2049725903, event.task.task_id())?;
                        if !event.task.appeared_sent() || event.task.organizer().is_none() { continue; }
                        let result = (|| state.organizer.on_root_back_pressed(event.task.task_info()?))();
                        // This callback alone catches Exception, not just RemoteException.
                        match result {
                            Err(error) if is_exception(&error) =>
                                slog(6, "Exception sending onBackPressedOnTaskRoot callback", Some(&error))?,
                            value => value?,
                        }
                    }
                }
            }
            let old = std::mem::take(&mut *lock(&state.events)); drop(old);
        }
        Ok(())
    }
}
impl LocalTaskOrganizerController for TaskOrganizerController {
    fn create_root_task(&self, display_id: i32, windowing_mode: i32, cookie: Option<&SpIBinder>,
        remove_with_organizer: bool) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        service.enforce_task_permission("createRootTask()")?;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global.enter_monitor();
        let area = service.root_for_task_organizer()?.display_area_for_root_task_creation(display_id)?;
        if native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() {
            let display = display_id.to_string().to_utf16_vec();
            if area.is_none() {
                native_framework::native_protolog_owner::error_wm_debug_window_organizer_strings(
                    ROOT_UNKNOWN_DISPLAY_LOG, &[Some(&display)])?;
            } else {
                let mode = windowing_mode.to_string().to_utf16_vec();
                native_framework::native_protolog_owner::verbose_wm_debug_window_organizer_strings(
                    ROOT_CREATE_LOG, &[Some(&display), Some(&mode)])?;
            }
        }
        let Some(area) = area else { return Ok(()); };
        area.create_root_task(windowing_mode, cookie.cloned(), remove_with_organizer)
    }
    fn register(&self, organizer: Option<&TaskOrganizerReference>) -> Result<Vec<Arc<TaskAppearedInfo>>, CallbackFailure> {
        let service = self.service()?;
        service.enforce_task_permission("registerTaskOrganizer()")?;
        let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let mut result = Vec::new();
        let mut operation = || {
            let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            registration_log(-1792633344, organizer, uid)?;
            if self.state(organizer.binder()).is_none() {
                lock(&self.organizers).push(organizer.clone());
                self.insert_state(self.new_state(organizer, uid)?);
            }
            let state = self.state(organizer.binder()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.root_for_task_organizer()?.for_all_tasks_for_organizer(&mut |task| {
                let return_task = !task.created_by_organizer();
                task.update_organizer(return_task)?;
                if task.organizer().is_some() && return_task {
                    let leash = self.add_without_callback(&state, task.clone(),
                        "TaskOrganizerController.registerTaskOrganizer")?;
                    result.push(Arc::new(TaskAppearedInfo { info: Some(task.task_info()?), leash: Some(leash) }));
                }
                Ok(())
            })
        };
        let transition = self.enclosing()?.transition_controller();
        if transition.is_shell_transitions_enabled() { transition.run_when_idle(1000, operation)?; }
        else { let _monitor = self.global.enter_monitor(); operation()?; }
        Ok(result)
    }
    fn unregister(&self, organizer: Option<&TaskOrganizerReference>) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        service.enforce_task_permission("unregisterTaskOrganizer()")?;
        let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let operation = || {
            let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let Some(state) = self.state(organizer.binder()) else { return Ok(()); };
            registration_log(-951939129, organizer, uid)?;
            state.death.unlink(organizer.binder()).map_err(|error|
                death::failure::status_to_callback_failure(error.unlink_exception_status()))?;
            self.dispose(&state)
        };
        let transition = self.enclosing()?.transition_controller();
        if transition.is_shell_transitions_enabled() { transition.run_when_idle(1000, operation) }
        else { let _monitor = self.global.enter_monitor(); operation() }
    }
}
fn task_log(hash: i32, id: i32) -> Result<(), CallbackFailure> {
    if !native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() { return Ok(()); }
    let text: Vec<u16> = i64::from(id).to_string().to_utf16_vec();
    native_framework::native_protolog_owner::verbose_wm_debug_window_organizer_strings(hash, &[Some(&text)])
}
fn registration_log(hash: i32, organizer: &TaskOrganizerReference, uid: i32) -> Result<(), CallbackFailure> {
    if !native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() { return Ok(()); }
    let organizer = organizer.object_to_string()?;
    let uid: Vec<u16> = i64::from(uid).to_string().to_utf16_vec();
    native_framework::native_protolog_owner::verbose_wm_debug_window_organizer_strings(hash, &[Some(&organizer), Some(&uid)])
}
fn configurations_equal(new: &native_framework::native_configuration::Configuration,
    old: &native_framework::native_configuration::Configuration) -> bool {
    let mut changes = new.diff(old);
    let window_changes = if changes & 0x2000_0000 != 0 { new.window.diff(&old.window, true) } else { 0 };
    if window_changes & 3 == 0 { changes &= !0x2000_0000; }
    changes & (0x2000_0000 | 0x0800 | 0x0400 | 0x2000 | 0x1000) == 0
}
fn catch_remote(result: Result<(), CallbackFailure>, message: &str) -> Result<(), CallbackFailure> {
    match result {
        Err(error) if death::is_remote_callback_failure(&error) => slog(6, message, Some(&error)),
        value => value,
    }
}
fn is_exception(error: &CallbackFailure) -> bool {
    if death::is_remote_callback_failure(error) { return true; }
    let Some(readout) = native_throwable_sdk::borrowed_readout(error) else { return false; };
    let facts = readout.operations;
    !facts.java_error && !facts.thread_death && (facts.runtime_exception || facts.unknown_host
        || facts.dead_system || matches!(native_throwable_sdk::catch_membership(error),
            Some(native_throwable_sdk::CatchMembership::Security
                | native_throwable_sdk::CatchMembership::IllegalArgument
                | native_throwable_sdk::CatchMembership::MissingResource
                | native_throwable_sdk::CatchMembership::NullPointer)))
}
fn slog(priority: i32, message: &str, error: Option<&CallbackFailure>) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = "TaskOrganizerController".to_utf16_vec();
    let message: Vec<u16> = message.to_utf16_vec();
    match error {
        Some(error) => {
            let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, priority, &tag, &message, readout) }
                .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
        }
        None => {
            let mut written = 0;
            let failure = unsafe { native_framework::native_log_output::native_slog_sdk_error(
                tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), &mut written) };
            if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
        }
    }
}

impl TaskOrganizerController {
    pub(in crate::native_activity_task_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        use super::anr_diagnostics::{prefixed,print,line};
        prefixed(writer,prefix,"TaskOrganizerController:")?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);
        let count=lock(&self.states).len();
        for index in 0..count {
            let state=lock(&self.states)[index].1.clone();
            let mut indent=inner.clone();indent.extend([32,32]);print(writer,&indent)?;
            let binder=state.organizer.binder();
            let text=death::binder_proxy_object_to_string_utf16(binder).ok_or_else(||CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,"TaskOrganizer actual local Binder virtual toString is not paired")))?;
            print(writer,&text)?;line(writer,&format!(" uid={}:",state._uid).to_utf16_vec())?;
            let tasks=lock(&state.tasks).len();
            for index in 0..tasks {
                let task=lock(&state.tasks)[index].clone();
                // Original println concatenation evaluates mode and Task text BEFORE output.
                let mode=task.windowing_mode_for_anr()?;
                let mode=native_framework::WindowConfiguration::windowing_mode_to_string(mode);
                let task_text=task.object_to_string_for_anr()?;
                let mut row=inner.clone();row.extend(format!("    ({mode}) ").encode_utf16());row.extend(task_text);
                line(writer,&row)?;
            }
        }
        line(writer,&[])
    }
}
