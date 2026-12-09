// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/ShellTaskOrganizer.java
// Copyright (C) 2020 The Android Open Source Project

//! Original ShellTaskOrganizer registration and task lifecycle consumer.
//! ATMS owns organization; this component owns only its original observed-task maps,
//! listener selection and Executor callbacks. Required consumers are explicit inputs.
use crate::{handler_executor::{HandlerExecutor, Runnable}, shell_command_handler::ShellCommandHandler,
    shell_init::ShellInit, shell_protolog::ShellProtoLog, transition_class};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_print_writer_output_sdk::PrintWriter;
use native_surface_control_sdk::SurfaceControl;
use native_task_organizer_sdk::{Callbacks, Cookie, Locus, StartingWindowInfo, StartingWindowRemovalInfo,
    TaskAppearedInfo, TaskInfo, TaskInfoLoan, TaskList, TaskOrganizer};
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};
const TAG: &str = "ShellTaskOrganizer";
const ROOT_CREATE_LOG: i32 = -1312360667;

/// Original TaskListener defaults; concrete child-surface consumers remain in their owners.
pub trait TaskListener: Send + Sync {
    /// Original default empty virtual.
    fn on_task_appeared(&self, _info: &TaskInfo, _leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default empty virtual.
    fn on_task_info_changed(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default empty virtual.
    fn on_task_vanished(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default empty virtual.
    fn on_root_back_pressed(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default true; PiP's actual listener overrides it.
    fn supports_compat_ui(&self) -> bool { true }
    /// Actual original virtual Object.toString, not a guessed trait-object/vtable address.
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original default empty dump.
    fn dump(&self, _writer: &PrintWriter<'_>, _prefix: &str) -> Result<(), CallbackFailure> { Ok(()) }
}
/// Same required CompatUIController; its real owner supplies both operations.
pub trait CompatUI: Send + Sync {
    /// Original setCompatUICallback; inward receiver is this same organizer component.
    fn set_callback(&self, organizer: Weak<ShellTaskOrganizer>);
    /// Original task info/nullable listener call, including removal branches.
    fn on_info_changed(&self, info: &TaskInfo, listener: Option<Arc<dyn TaskListener>>) -> Result<(), CallbackFailure>;
}
/// Original optional UnfoldAnimationController's actual reached methods.
pub trait UnfoldAnimation: Send + Sync {
    /// Original appeared notification.
    fn on_appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure>;
    /// Original info notification.
    fn on_info_changed(&self, info: Option<&TaskInfo>) -> Result<(), CallbackFailure>;
    /// Original vanished notification.
    fn on_vanished(&self, info: Option<&TaskInfo>) -> Result<(), CallbackFailure>;
}
/// Original optional RecentTasksController; no locally supplied default/no-op owner.
pub trait RecentTasks: Send + Sync {
    /// Original task addition.
    fn on_added(&self, info: &TaskInfo) -> Result<(), CallbackFailure>;
    /// Original task removal.
    fn on_removed(&self, info: &TaskInfo) -> Result<(), CallbackFailure>;
    /// Original windowing-mode change.
    fn on_windowing_mode_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure>;
    /// Original FullscreenTaskListener removes persisted visible-task split pairing.
    fn remove_split_pair(&self, task_id: i32) -> Result<(), CallbackFailure>;
}
/// Same actual StartingWindowController installed by the original later init call.
pub trait StartingWindows: Send + Sync {
    /// Original unregisterOrganizer cleanup, not an empty replacement.
    fn clear_all_windows(&self) -> Result<(), CallbackFailure>;
    /// Original addStartingWindow, queued on the splash-screen executor.
    fn add_starting_window(&self, info: StartingWindowInfo) -> Result<(), CallbackFailure>;
    /// Original removeStartingWindow, queued on the splash-screen executor.
    fn remove_starting_window(&self, info: StartingWindowRemovalInfo) -> Result<(), CallbackFailure>;
}
/// Original LocusId visibility callback.
pub trait LocusListener: Send + Sync {
    /// Same immutable value contents; null remains distinct from empty.
    fn on_visibility_changed(&self, task_id: i32, locus: Option<&Locus>, visible: bool) -> Result<(), CallbackFailure>;
    /// Original Object.hashCode for ArraySet's signed hash ordering.
    fn identity_hash_code(&self) -> i32;
}
/// Original focused task callback.
pub trait FocusListener: Send + Sync {
    /// Same retained TaskInfo, not a field snapshot.
    fn on_focus_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure>;
    /// Original Object.hashCode for ArraySet's signed hash ordering.
    fn identity_hash_code(&self) -> i32;
}
struct Fields {
    task_listeners: BTreeMap<i32, Arc<dyn TaskListener>>,
    tasks: BTreeMap<i32, TaskAppearedInfo>,
    launch_cookies: Vec<(i32, Cookie, Arc<dyn TaskListener>)>,
    visible_loci: BTreeMap<i32, Option<Locus>>,
    locus_listeners: Vec<(i32, Arc<dyn LocusListener>)>,
    focus_listeners: Vec<(i32, Arc<dyn FocusListener>)>,
    last_focused: Option<TaskInfo>,
    starting_windows: Option<Arc<dyn StartingWindows>>,
}
/// The real Shell component. Fields have short Rust guards; Android reentrant
/// synchronization remains the original distinct mLock monitor.
pub struct ShellTaskOrganizer {
    monitor: Monitor, fields: Mutex<Fields>, base: Mutex<Option<TaskOrganizer>>,
    command: Arc<ShellCommandHandler>, compat: Option<Arc<dyn CompatUI>>,
    unfold: Option<Arc<dyn UnfoldAnimation>>, recent: Option<Arc<dyn RecentTasks>>,
    executor: Arc<HandlerExecutor>, logging: Arc<ShellProtoLog>, source: SourceBinding,
    transitions_class: Arc<transition_class::ClassFields>, same: Weak<Self>,
}
struct Overrides { enclosing: Weak<ShellTaskOrganizer> }
impl ShellTaskOrganizer {
    /// Same original TaskOrganizer.getExecutor object supplied by its constructor.
    pub fn executor(&self) -> Arc<HandlerExecutor> { self.executor.clone() }
    /// Original production assignments and init registration. Optional values
    /// are supplied by the actual Dagger provider branches, not manufactured here.
    // Six original constructor inputs plus original source/logger/class-cohort metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn new(shell_init: Option<&ShellInit>, command: Arc<ShellCommandHandler>,
        compat: Option<Arc<dyn CompatUI>>, unfold: Option<Arc<dyn UnfoldAnimation>>,
        recent: Option<Arc<dyn RecentTasks>>, executor: Arc<HandlerExecutor>, logging: Arc<ShellProtoLog>,
        source: SourceBinding, transitions_class: Arc<transition_class::ClassFields>) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same| Self { monitor: Monitor::new(), fields: Mutex::new(Fields {
            task_listeners: BTreeMap::new(), tasks: BTreeMap::new(), launch_cookies: Vec::new(), visible_loci: BTreeMap::new(),
            locus_listeners: Vec::new(), focus_listeners: Vec::new(), last_focused: None, starting_windows: None }),
            base: Mutex::new(None), command, compat, unfold, recent, executor, logging, source,
            transitions_class, same: same.clone() });
        let overrides = Arc::new(Overrides { enclosing: owner.same.clone() });
        let base = unsafe { TaskOrganizer::new(Callbacks {
            object: SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(overrides).cast(), retain_overrides, release_overrides)),
            root: root_overrides, appeared, vanished, info_changed, root_back_pressed,
            add_starting_window, remove_starting_window }, &owner.source) }?;
        *lock(&owner.base) = Some(base);
        if let Some(init) = shell_init {
            let same = owner.clone(); init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?;
        }
        Ok(owner)
    }
    fn base(&self) -> Result<TaskOrganizer, CallbackFailure> { lock(&self.base).clone().ok_or_else(native_throwable_sdk::null_pointer_failure) }

    // WindowOrganizer's superclass methods use the shared Framework controller
    // and default transaction queue. Their SDK projection has no instance data.
    pub(crate) fn share_transaction_queue(&self) -> Result<bool, CallbackFailure> {
        native_transition_player_sdk::WindowOrganizer::new().share_transaction_queue()
    }

    pub(crate) fn register_transition_player(
        &self, player: &native_transition_player_sdk::TransitionPlayer,
    ) -> Result<(), CallbackFailure> {
        native_transition_player_sdk::WindowOrganizer::new().register_player(player)
    }
    fn on_init(&self) -> Result<(), CallbackFailure> {
        let same = self.same.clone();
        self.command.add_dump_callback(Arc::new(move |writer, prefix| same.upgrade().ok_or_else(retired)?.dump(writer, prefix)), TAG)?;
        if let Some(compat) = &self.compat { compat.set_callback(self.same.clone()); }
        self.register().map(|_| ())
    }
    /// Original synchronized registerOrganizer, with actual existing task iteration.
    pub fn register(&self) -> Result<TaskList, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.logging.task_organizer_enabled()? { self.logging.task_organizer_log(580605218, "Registering organizer", &[])?; }
        let tasks = self.base()?.register()?;
        let mut index = 0;
        while index < tasks.len() {
            let appeared = tasks.get(index)?;
            if self.logging.task_organizer_enabled()? {
                let info = required_info(&appeared)?;
                let id = number(info.task_id()); let component = required_info(&appeared)?.base_intent_string();
                self.logging.task_organizer_log(-1683614271, "Existing task: id=%d component=%s", &[Some(&id), Some(&component)])?;
            }
            self.appeared_info(appeared)?;
            index += 1;
        }
        Ok(tasks)
    }
    /// Original super unregister before starting-window cleanup; neither map is faked clear.
    pub fn unregister(&self) -> Result<(), CallbackFailure> {
        self.base()?.unregister()?;
        let starting = lock(&self.fields).starting_windows.clone();
        if let Some(starting) = starting { starting.clear_all_windows()?; }
        Ok(())
    }
    /// Original addStartingWindow override: forward to the installed controller.
    fn add_starting_window(&self, info: Option<StartingWindowInfo>) -> Result<(), CallbackFailure> {
        let starting = lock(&self.fields).starting_windows.clone();
        if let Some(starting) = starting {
            starting.add_starting_window(info.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        }
        Ok(())
    }
    /// Original removeStartingWindow override: forward to the installed controller.
    fn remove_starting_window(&self, info: Option<StartingWindowRemovalInfo>) -> Result<(), CallbackFailure> {
        let starting = lock(&self.fields).starting_windows.clone();
        if let Some(starting) = starting {
            starting.remove_starting_window(info.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        }
        Ok(())
    }
    /// Same original later assignment, without constructing a new starting-window owner.
    pub fn init_starting_windows(&self, starting: Arc<dyn StartingWindows>) {
        let retired = lock(&self.fields).starting_windows.replace(starting); drop(retired);
    }
    /// Original task-specific listener checks, commit and appeared/vanished handoff.
    pub fn add_listener_for_task_id(&self, listener: Arc<dyn TaskListener>, id: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.logging.task_organizer_enabled()? {
            self.logging.task_organizer_log(481673835, "addListenerForTaskId taskId=%s", &[Some(&number(id))])?;
        }
        if lock(&self.fields).task_listeners.contains_key(&id) {
            return Err(argument(&format!("Listener for taskId={id} already exists")));
        }
        let appeared = lock(&self.fields).tasks.get(&id).cloned()
            .ok_or_else(|| argument(&format!("addListenerForTaskId unknown taskId={id}")))?;
        let old = self.task_listener(&required_info(&appeared)?, false)?;
        let retired = lock(&self.fields).task_listeners.insert(id, listener.clone()); drop(retired);
        self.update_listener(&required_info(&appeared)?, appeared.leash().as_ref(), old.as_ref(), Some(&listener)).map(|_| ())
    }
    /// Original multi-type put order (partial commits survive a later duplicate),
    /// then live reverse traversal/replay of this same observed-task map.
    pub fn add_listener_for_type(&self, listener: Arc<dyn TaskListener>, kinds: &[i32]) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.logging.task_organizer_enabled()? {
            let kinds = format!("{kinds:?}").encode_utf16().collect::<Vec<_>>();
            let text = listener.object_to_string()?;
            self.logging.task_organizer_log(1990759023, "addListenerForType types=%s listener=%s", &[Some(&kinds), Some(&text)])?;
        }
        for &kind in kinds {
            if lock(&self.fields).task_listeners.contains_key(&kind) {
                return Err(argument(&format!("Listener for listenerType={kind} already exists")));
            }
            let retired = lock(&self.fields).task_listeners.insert(kind, listener.clone()); drop(retired);
        }
        let count = lock(&self.fields).tasks.len();
        for index in (0..count).rev() {
            let appeared = lock(&self.fields).tasks.values().nth(index).cloned()
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            let selected = self.task_listener(&required_info(&appeared)?, false)?;
            if !same_listener(selected.as_ref(), Some(&listener)) { continue; }
            listener.on_task_appeared(&required_info(&appeared)?, appeared.leash().as_ref())?;
        }
        Ok(())
    }
    /// Original remove all listener occurrences and reassociate only its collected tasks.
    pub fn remove_listener(&self, listener: &Arc<dyn TaskListener>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.logging.task_organizer_enabled()? {
            let text = listener.object_to_string()?;
            self.logging.task_organizer_log(-1340279385, "Remove listener=%s", &[Some(&text)])?;
        }
        if !lock(&self.fields).task_listeners.values().any(|value| same_listener(Some(value), Some(listener))) {
            native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                Some(&"No registered listener found".encode_utf16().collect::<Vec<_>>()))?;
            return Ok(());
        }
        let mut tasks = Vec::new(); let count = lock(&self.fields).tasks.len();
        for index in (0..count).rev() {
            let appeared = lock(&self.fields).tasks.values().nth(index).cloned()
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            if same_listener(self.task_listener(&required_info(&appeared)?, false)?.as_ref(), Some(listener)) { tasks.push(appeared); }
        }
        let count = lock(&self.fields).task_listeners.len();
        for index in (0..count).rev() {
            let entry = lock(&self.fields).task_listeners.iter().nth(index).map(|(key, value)| (*key, value.clone()))
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            if same_listener(Some(&entry.1), Some(listener)) {
                let removed = lock(&self.fields).task_listeners.remove(&entry.0); drop(removed);
            }
        }
        for appeared in tasks.iter().rev() {
            self.update_listener(&required_info(appeared)?, appeared.leash().as_ref(), None,
                self.task_listener(&required_info(appeared)?, false)?.as_ref())?;
        }
        Ok(())
    }
    /// Original createRootTask: log/listener.toString, new Binder, pending-map put,
    /// then Framework/ATMS call. Failure preserves that already committed map entry.
    pub fn create_root_task(&self, display_id: i32, mode: i32, listener: Arc<dyn TaskListener>,
        remove_with_organizer: bool) -> Result<(), CallbackFailure> {
        if self.logging.task_organizer_enabled()? {
            let display = number(display_id); let mode_text = number(mode);
            let text = listener.object_to_string()?;
            self.logging.task_organizer_log(ROOT_CREATE_LOG,
                "createRootTask() displayId=%d winMode=%d listener=%s",
                &[Some(&display), Some(&mode_text), Some(&text)])?;
        }
        let cookie = Cookie::new_plain()?;
        self.set_pending_launch_cookie_listener(cookie.clone(), listener)?;
        self.base()?.create_root_task(display_id, mode, Some(&cookie), remove_with_organizer)
    }
    /// Original ArrayMap put for a supplied actual Binder cookie. Signed hash
    /// order and Binder equality remain distinct; no new cookie is fabricated.
    pub fn set_pending_launch_cookie_listener(&self, cookie: Cookie, listener: Arc<dyn TaskListener>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter(); let hash = cookie.hash_code(); let mut index = 0;
        loop {
            let previous = lock(&self.fields).launch_cookies.get(index).cloned();
            let Some((_, previous, _)) = previous else { break; };
            if cookie.same_object(&previous)? {
                let retired = std::mem::replace(&mut lock(&self.fields).launch_cookies[index], (hash, cookie, listener));
                drop(retired); return Ok(());
            }
            index += 1;
        }
        let at = { let fields = lock(&self.fields);
            fields.launch_cookies.iter().position(|(previous, _, _)| *previous > hash).unwrap_or(fields.launch_cookies.len()) };
        lock(&self.fields).launch_cookies.insert(at, (hash, cookie, listener)); Ok(())
    }
    /// Original add first, then live SparseArray replay even for an existing listener.
    pub fn add_locus_listener(&self, listener: Arc<dyn LocusListener>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter(); let hash = listener.identity_hash_code();
        let present = lock(&self.fields).locus_listeners.iter().any(|(_, value)|
            std::ptr::eq(Arc::as_ptr(value) as *const (), Arc::as_ptr(&listener) as *const ()));
        if !present {
            let at = lock(&self.fields).locus_listeners.iter().position(|(previous, _)| *previous > hash);
            let at = at.unwrap_or_else(|| lock(&self.fields).locus_listeners.len());
            lock(&self.fields).locus_listeners.insert(at, (hash, listener.clone()));
        }
        let mut index = 0;
        loop {
            let entry = lock(&self.fields).visible_loci.iter().nth(index).map(|(id, locus)| (*id, locus.clone()));
            let Some((id, locus)) = entry else { return Ok(()); }; index += 1;
            listener.on_visibility_changed(id, locus.as_ref(), true)?;
        }
    }
    /// Original ArraySet remove, without replay or clearing other listeners.
    pub fn remove_locus_listener(&self, listener: &Arc<dyn LocusListener>) {
        let _monitor = self.monitor.enter();
        let removed = { let mut fields = lock(&self.fields);
            fields.locus_listeners.iter().position(|(_, value)| std::ptr::eq(Arc::as_ptr(value) as *const (), Arc::as_ptr(listener) as *const ()))
                .map(|at| fields.locus_listeners.remove(at)) }; drop(removed);
    }
    /// Original ArraySet add then replay of the actual last focused task.
    pub fn add_focus_listener(&self, listener: Arc<dyn FocusListener>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter(); let hash = listener.identity_hash_code();
        let present = lock(&self.fields).focus_listeners.iter().any(|(_, value)|
            std::ptr::eq(Arc::as_ptr(value) as *const (), Arc::as_ptr(&listener) as *const ()));
        if !present {
            let at = lock(&self.fields).focus_listeners.iter().position(|(previous, _)| *previous > hash);
            let at = at.unwrap_or_else(|| lock(&self.fields).focus_listeners.len());
            lock(&self.fields).focus_listeners.insert(at, (hash, listener.clone()));
        }
        let focused = lock(&self.fields).last_focused.clone();
        if let Some(info) = focused { listener.on_focus_changed(&info)?; }
        Ok(())
    }
    /// Original ArraySet remove, leaving the cached last focused task unchanged.
    pub fn remove_focus_listener(&self, listener: &Arc<dyn FocusListener>) {
        let _monitor = self.monitor.enter();
        let removed = { let mut fields = lock(&self.fields);
            fields.focus_listeners.iter().position(|(_, value)| std::ptr::eq(Arc::as_ptr(value) as *const (), Arc::as_ptr(listener) as *const ()))
                .map(|at| fields.focus_listeners.remove(at)) }; drop(removed);
    }
    fn on_appeared(&self, info: Option<TaskInfo>, leash: Option<SurfaceControl>) -> Result<(), CallbackFailure> {
        if let Some(leash) = &leash { leash.set_unreleased_warning_call_site("ShellTaskOrganizer.onTaskAppeared")?; }
        let _monitor = self.monitor.enter();
        self.appeared_info(TaskAppearedInfo::new(info.as_ref(), leash.as_ref())?)
    }
    fn appeared_info(&self, appeared: TaskAppearedInfo) -> Result<(), CallbackFailure> {
        let id = required_info(&appeared)?.task_id();
        let retired = lock(&self.fields).tasks.insert(id, appeared.clone()); drop(retired);
        let listener = self.task_listener(&required_info(&appeared)?, true)?;
        if self.logging.task_organizer_enabled()? {
            let id = number(id); let listener = listener_text(listener.as_ref())?;
            self.logging.task_organizer_log(-1325223370, "Task appeared taskId=%d listener=%s", &[Some(&id), Some(&listener)])?;
        }
        if let Some(listener) = &listener { listener.on_task_appeared(&required_info(&appeared)?, appeared.leash().as_ref())?; }
        if let Some(unfold) = &self.unfold { unfold.on_appeared(&required_info(&appeared)?, appeared.leash().as_ref())?; }
        self.notify_locus(&required_info(&appeared)?)?;
        self.notify_compat(&required_info(&appeared)?, listener)?;
        if let Some(recent) = &self.recent { recent.on_added(&required_info(&appeared)?)?; }
        Ok(())
    }
    fn on_info_changed(&self, info: Option<TaskInfo>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.log_info(157713005, "Task info changed taskId=%d", info.as_ref())?;
        if let Some(unfold) = &self.unfold { unfold.on_info_changed(info.as_ref())?; }
        let info = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = info.task_id();
        let old = lock(&self.fields).tasks.get(&id).cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old_listener = self.task_listener(&required_info(&old)?, false)?;
        let new_listener = self.task_listener(info, false)?;
        let next = TaskAppearedInfo::new(Some(info), old.leash().as_ref())?;
        let retired = lock(&self.fields).tasks.insert(id, next); drop(retired);
        let updated = self.update_listener(info, old.leash().as_ref(), old_listener.as_ref(), new_listener.as_ref())?;
        if !updated { if let Some(listener) = &new_listener { listener.on_task_info_changed(info)?; } }
        self.notify_locus(info)?;
        if updated || !info.equals_for_compat_ui(Some(&required_info(&old)?))? { self.notify_compat(info, new_listener)?; }
        if required_info(&old)?.windowing_mode() != info.windowing_mode() {
            if let Some(recent) = &self.recent { recent.on_windowing_mode_changed(info)?; }
        }
        let focused_or_home = info.is_focused() || (info.top_activity_type() == 2 && info.is_visible());
        let last = lock(&self.fields).last_focused.clone();
        let focus_changed = (last.as_ref().map_or(true, |last| last.task_id() != info.task_id()
            || last.windowing_mode() != info.windowing_mode())) && focused_or_home;
        if focus_changed {
            let mut index = 0;
            loop {
                let listener = lock(&self.fields).focus_listeners.get(index).map(|(_, listener)| listener.clone());
                let Some(listener) = listener else { break; }; index += 1; listener.on_focus_changed(info)?;
            }
            let retired = lock(&self.fields).last_focused.replace(info.clone()); drop(retired);
        }
        Ok(())
    }
    fn on_root_back_pressed(&self, info: Option<TaskInfo>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.log_info(980952660, "Task root back pressed taskId=%d", info.as_ref())?;
        let info = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(listener) = self.task_listener(info, false)? { listener.on_root_back_pressed(info)?; }
        Ok(())
    }
    fn on_vanished(&self, info: Option<TaskInfo>) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        self.log_info(-880817403, "Task vanished taskId=%d", info.as_ref())?;
        if let Some(unfold) = &self.unfold { unfold.on_vanished(info.as_ref())?; }
        let info = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = info.task_id();
        let appeared = lock(&self.fields).tasks.get(&id).cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let listener = self.task_listener(&required_info(&appeared)?, false)?;
        let removed = lock(&self.fields).tasks.remove(&id); drop(removed);
        if let Some(listener) = listener { listener.on_task_vanished(info)?; }
        self.notify_locus(info)?; self.notify_compat(info, None)?;
        if let Some(recent) = &self.recent { recent.on_removed(info)?; }
        if !self.transitions_class.enabled()? { if let Some(leash) = appeared.leash() { leash.release()?; } }
        Ok(())
    }
    fn task_listener(&self, info: &TaskInfo, remove_cookie: bool) -> Result<Option<Arc<dyn TaskListener>>, CallbackFailure> {
        let task_id = info.task_id();
        for index in (0..info.cookie_count()).rev() {
            let cookie = info.cookie(index)?;
            let mut cursor = 0;
            loop {
                let entry = lock(&self.fields).launch_cookies.get(cursor).cloned();
                let Some((_, candidate, listener)) = entry else { break; };
                if cookie.same_object(&candidate)? {
                    if remove_cookie {
                        let removed = lock(&self.fields).launch_cookies.remove(cursor); drop(removed);
                        let retired = lock(&self.fields).task_listeners.insert(task_id, listener.clone()); drop(retired);
                    }
                    return Ok(Some(listener));
                }
                cursor += 1;
            }
        }
        if let Some(listener) = lock(&self.fields).task_listeners.get(&task_id).cloned() { return Ok(Some(listener)); }
        if info.has_parent_task() {
            let parent_id = info.parent_task_id();
            if let Some(listener) = lock(&self.fields).task_listeners.get(&parent_id).cloned() { return Ok(Some(listener)); }
        }
        let kind = match info.windowing_mode() { 1 => -2, 6 => -3, 2 => -4, 5 => -5, _ => -1 };
        Ok(lock(&self.fields).task_listeners.get(&kind).cloned())
    }
    fn update_listener(&self, info: &TaskInfo, leash: Option<&SurfaceControl>,
        old: Option<&Arc<dyn TaskListener>>, new: Option<&Arc<dyn TaskListener>>) -> Result<bool, CallbackFailure> {
        if same_listener(old, new) { return Ok(false); }
        if let Some(old) = old { old.on_task_vanished(info)?; }
        if let Some(new) = new { new.on_task_appeared(info, leash)?; }
        Ok(true)
    }
    fn notify_compat(&self, info: &TaskInfo, listener: Option<Arc<dyn TaskListener>>) -> Result<(), CallbackFailure> {
        let Some(compat) = &self.compat else { return Ok(()); };
        if listener.as_ref().map_or(true, |listener| !listener.supports_compat_ui()) || !info.has_compat_ui() || !info.is_visible() {
            return compat.on_info_changed(info, None);
        }
        compat.on_info_changed(info, listener)
    }
    fn notify_locus(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let id = info.task_id(); let previous = lock(&self.fields).visible_loci.get(&id).cloned().flatten();
        let same_locus = previous == info.locus();
        if previous.is_none() {
            if info.locus().is_some() && info.is_visible() {
                let retired = lock(&self.fields).visible_loci.insert(id, info.locus()); drop(retired);
                self.notify_locus_change(id, info.locus().as_ref(), true)?;
            }
        } else if same_locus && !info.is_visible() {
            let retired = lock(&self.fields).visible_loci.remove(&id); drop(retired);
            self.notify_locus_change(id, info.locus().as_ref(), false)?;
        } else if !same_locus {
            if info.is_visible() {
                let retired = lock(&self.fields).visible_loci.insert(id, info.locus()); drop(retired);
                self.notify_locus_change(id, previous.as_ref(), false)?;
                self.notify_locus_change(id, info.locus().as_ref(), true)?;
            } else {
                let retired = lock(&self.fields).visible_loci.remove(&id); drop(retired);
                self.notify_locus_change(id, previous.as_ref(), false)?;
            }
        }
        Ok(())
    }
    fn notify_locus_change(&self, id: i32, locus: Option<&Locus>, visible: bool) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let listener = lock(&self.fields).locus_listeners.get(index).map(|(_, listener)| listener.clone());
            let Some(listener) = listener else { return Ok(()); }; index += 1;
            listener.on_visibility_changed(id, locus, visible)?;
        }
    }
    fn log_info(&self, hash: i32, message: &str, info: Option<&TaskInfo>) -> Result<(), CallbackFailure> {
        if self.logging.task_organizer_enabled()? {
            let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.logging.task_organizer_log(hash, message, &[Some(&number(info.task_id()))])?;
        }
        Ok(())
    }
    /// Actual observed info from this Shell map; the original lock is retained.
    pub fn running_task_info(&self, id: i32) -> Option<TaskInfo> {
        let _monitor = self.monitor.enter();
        let appeared = lock(&self.fields).tasks.get(&id).cloned();
        appeared.and_then(|appeared| appeared.info())
    }
    /// Original display filter over the actual live observed task map.
    pub fn running_tasks(&self, display: i32) -> Result<Vec<TaskInfo>, CallbackFailure> {
        let mut result = Vec::new(); let mut index = 0;
        loop {
            let appeared = lock(&self.fields).tasks.values().nth(index).cloned();
            let Some(appeared) = appeared else { return Ok(result); }; index += 1;
            let info = required_info(&appeared)?; if info.display_id() == display { result.push(info); }
        }
    }
    /// Original dump registration's reached body, using the supplied Writer.
    pub fn dump(&self, writer: &PrintWriter<'_>, prefix: &str) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter(); let inner = format!("{prefix}  "); let child = format!("{inner}  ");
        print_line(writer, &format!("{prefix}{TAG}"))?;
        let count = lock(&self.fields).task_listeners.len();
        print_line(writer, &format!("{inner}{count} Listeners"))?;
        for index in (0..count).rev() {
            let (key, listener) = lock(&self.fields).task_listeners.iter().nth(index).map(|(key, listener)| (*key, listener.clone()))
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            print_line(writer, &format!("{inner}#{index} {}", listener_type_string(key)))?; listener.dump(writer, &child)?;
        }
        print_line(writer, "")?;
        let count = lock(&self.fields).tasks.len();
        print_line(writer, &format!("{inner}{count} Tasks"))?;
        for index in (0..count).rev() {
            let (key, appeared) = lock(&self.fields).tasks.iter().nth(index).map(|(key, info)| (*key, info.clone()))
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            let info = required_info(&appeared)?; let listener = self.task_listener(&info, false)?;
            let windowing = required_info(&appeared)?.windowing_mode();
            let package = required_info(&appeared)?.base_package().unwrap_or_default();
            let bounds = required_info(&appeared)?.bounds_string();
            let running = required_info(&appeared)?.is_running(); let visible = required_info(&appeared)?.is_visible();
            let focused = required_info(&appeared)?.is_focused();
            let mut text: Vec<u16> = format!("{inner}#{index} task={key} listener=").encode_utf16().collect();
            text.extend(listener_text(listener.as_ref())?); text.extend(format!(" wmMode={windowing} pkg=").encode_utf16());
            text.extend(package); text.extend(" bounds=".encode_utf16()); text.extend(bounds);
            text.extend(format!(" running={running} visible={visible} focused={focused}").encode_utf16()); writer.println(Some(&text))?;
        }
        print_line(writer, "")?;
        let count = lock(&self.fields).launch_cookies.len();
        print_line(writer, &format!("{inner}{count} Launch Cookies"))?;
        for index in (0..count).rev() {
            let (_, cookie, listener) = lock(&self.fields).launch_cookies.get(index).cloned()
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            let mut text: Vec<u16> = format!("{inner}#{index} cookie=").encode_utf16().collect();
            text.extend(cookie.object_to_string()?); text.extend(" listener=".encode_utf16()); text.extend(listener.object_to_string()?);
            writer.println(Some(&text))?;
        }
        Ok(())
    }
}
#[derive(Clone)]
enum Event { Appeared(Option<TaskInfo>, Option<SurfaceControl>), Vanished(Option<TaskInfo>),
    Info(Option<TaskInfo>), Back(Option<TaskInfo>), AddStarting(Option<StartingWindowInfo>),
    RemoveStarting(Option<StartingWindowRemovalInfo>) }
unsafe fn enqueue(object: *const c_void, event: Event) -> Result<(), CallbackFailure> {
    let owner = (*object.cast::<Overrides>()).enclosing.upgrade().ok_or_else(retired)?;
    let executor = owner.executor.clone();
    executor.execute(Runnable::new(move || match &event {
        Event::Appeared(info, leash) => owner.on_appeared(info.clone(), leash.clone()),
        Event::Vanished(info) => owner.on_vanished(info.clone()), Event::Info(info) => owner.on_info_changed(info.clone()),
        Event::Back(info) => owner.on_root_back_pressed(info.clone()),
        Event::AddStarting(info) => owner.add_starting_window(info.clone()),
        Event::RemoveStarting(info) => owner.remove_starting_window(info.clone()),
    }))
}
// API: C:android.window.TaskOrganizer#<init>(android.window.ITaskOrganizerController,java.util.concurrent.Executor)
unsafe extern "C" fn retain_overrides(object: *const c_void) { Arc::increment_strong_count(object.cast::<Overrides>()); }
// API: C:android.window.TaskOrganizer#<init>(android.window.ITaskOrganizerController,java.util.concurrent.Executor)
unsafe extern "C" fn release_overrides(object: *const c_void) { drop(Arc::from_raw(object.cast::<Overrides>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(object: *const c_void) { Arc::increment_strong_count(object.cast::<ShellTaskOrganizer>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(object: *const c_void) { drop(Arc::from_raw(object.cast::<ShellTaskOrganizer>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_overrides(object: *const c_void, output: *mut Reference) -> *mut c_void {
    finished((|| { let owner = (*object.cast::<Overrides>()).enclosing.upgrade().ok_or_else(retired)?;
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain_root, release_root) }); Ok(()) })())
}
// API: M:android.window.TaskOrganizer#onTaskAppeared(android.app.ActivityManager.RunningTaskInfo,android.view.SurfaceControl)
unsafe extern "C" fn appeared(object: *const c_void, info: *const TaskInfoLoan, leash: *const Reference) -> *mut c_void {
    finished(enqueue(object, Event::Appeared(info.as_ref().map(|value| TaskInfo::from_borrowed_loan(value)),
        leash.as_ref().map(|value|SurfaceControl::from_reference(value)))))
}
// API: M:android.window.TaskOrganizer#onTaskVanished(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn vanished(object: *const c_void, info: *const TaskInfoLoan) -> *mut c_void {
    finished(enqueue(object, Event::Vanished(info.as_ref().map(|value| TaskInfo::from_borrowed_loan(value)))))
}
// API: M:android.window.TaskOrganizer#onTaskInfoChanged(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn info_changed(object: *const c_void, info: *const TaskInfoLoan) -> *mut c_void {
    finished(enqueue(object, Event::Info(info.as_ref().map(|value| TaskInfo::from_borrowed_loan(value)))))
}
// API: M:android.window.TaskOrganizer#onBackPressedOnTaskRoot(android.app.ActivityManager.RunningTaskInfo)
unsafe extern "C" fn root_back_pressed(object: *const c_void, info: *const TaskInfoLoan) -> *mut c_void {
    finished(enqueue(object, Event::Back(info.as_ref().map(|value| TaskInfo::from_borrowed_loan(value)))))
}
// API: M:android.window.TaskOrganizer#addStartingWindow(android.window.StartingWindowInfo)
unsafe extern "C" fn add_starting_window(object: *const c_void, info: *const Reference) -> *mut c_void {
    finished(enqueue(object, Event::AddStarting(info.as_ref().map(|value| StartingWindowInfo::from_borrowed_reference(value)))))
}
// API: M:android.window.TaskOrganizer#removeStartingWindow(android.window.StartingWindowRemovalInfo)
unsafe extern "C" fn remove_starting_window(object: *const c_void, info: *const Reference) -> *mut c_void {
    finished(enqueue(object, Event::RemoveStarting(info.as_ref().map(|value| StartingWindowRemovalInfo::from_borrowed_reference(value)))))
}
fn required_info(value: &TaskAppearedInfo) -> Result<TaskInfo, CallbackFailure> { value.info().ok_or_else(native_throwable_sdk::null_pointer_failure) }
fn same_listener(left: Option<&Arc<dyn TaskListener>>, right: Option<&Arc<dyn TaskListener>>) -> bool {
    match (left, right) { (None, None) => true,
        (Some(left), Some(right)) => std::ptr::eq(Arc::as_ptr(left) as *const (), Arc::as_ptr(right) as *const ()), _ => false }
}
fn listener_text(listener: Option<&Arc<dyn TaskListener>>) -> Result<Vec<u16>, CallbackFailure> {
    match listener { Some(listener) => listener.object_to_string(), None => Ok("null".encode_utf16().collect()) }
}
fn listener_type_string(kind: i32) -> String {
    match kind { -1 => "TASK_LISTENER_TYPE_UNDEFINED".to_owned(), -2 => "TASK_LISTENER_TYPE_FULLSCREEN".to_owned(),
        -3 => "TASK_LISTENER_TYPE_MULTI_WINDOW".to_owned(), -4 => "TASK_LISTENER_TYPE_PIP".to_owned(),
        -5 => "TASK_LISTENER_TYPE_FREEFORM".to_owned(), other => format!("taskId#{other}") }
}
fn number(value: i32) -> Vec<u16> { i64::from(value).to_string().encode_utf16().collect() }
fn argument(value: &str) -> CallbackFailure { native_throwable_sdk::illegal_argument_message(Some(&value.encode_utf16().collect::<Vec<_>>())) }
fn print_line(writer: &PrintWriter<'_>, value: &str) -> Result<(), CallbackFailure> { writer.println(Some(&value.encode_utf16().collect::<Vec<_>>())) }
fn finished(value: Result<(), CallbackFailure>) -> *mut c_void { value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "ShellTaskOrganizer original enclosing component retired")) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
