// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/splitscreen/SplitScreenController.java
// Copyright (C) 2020 The Android Open Source Project

//! Original SplitScreenController constructor and onInit's real Stage producer.
//! Owns the original stage graph and the external Shell split interface.
use crate::{display_controller::DisplayController, display_ime_controller::DisplayImeController,
    display_insets_controller::DisplayInsetsController, handler_executor::{HandlerExecutor, Runnable},
    recent_tasks_controller::RecentTasksController, root_task_display_area_organizer::RootTaskDisplayAreaOrganizer,
    shell_command_handler::{CommandAction, ShellCommandHandler},
    shell_controller::{KeyguardChangeListener, ShellController}, shell_init::ShellInit,
    shell_task_organizer::ShellTaskOrganizer, split_layout, split_screen_external::SplitScreenExternal,
    stage_coordinator::StageCoordinator,
    sync_transaction_queue::SyncTransactionQueue, transaction_pool::TransactionPool,
    transition_class, transitions::Transitions};
use native_application_abi::SourceBinding;
use native_application_client::InwardApplicationContext;
use native_application_abi::Reference;
use native_array_map::ArrayMap;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_iconloader_base_sysui::IconProvider;
use native_print_writer_output_sdk::PrintWriter;
use native_surface_control_sdk::SurfaceControl;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
mod ids { include!(concat!(env!("OUT_DIR"), "/split_screen_controller_resource_ids.rs")); }

/// Original optional DragAndDropController's selected registration virtual.
/// The allocating controller supplies this facet, not a second drag authority.
pub trait DragAndDropRegistration: Send + Sync {
    /// Original post-Stage-construction setSplitScreenController on the same owner.
    fn set_split_screen_controller(&self, controller: &Arc<SplitScreenController>)
        -> Result<(), CallbackFailure>;
}

struct SplitScreenImpl {
    // Retain the original listener and Executor objects for this Shell map.
    _executors: ArrayMap<native_application_abi::SharedReference, native_application_abi::SharedReference>,
    _listener: Arc<SplitListener>,
}
struct SplitListener { _controller: Weak<SplitScreenController> }
struct SplitCommand { controller: Weak<SplitScreenController> }
struct RegisteredCommand { command: Arc<SplitCommand>, _controller: Arc<SplitScreenController> }
impl CommandAction for RegisteredCommand {
    fn on_shell_command(&self, _args: &[Vec<u16>], _writer: &PrintWriter)
        -> Result<bool, CallbackFailure> {
        self.command.controller.upgrade().ok_or_else(retired)?;
        Err(unfinished("SplitScreenShellCommandHandler selected startup does not implement split commands"))
    }
    fn print_help(&self, _writer: &PrintWriter, _prefix: &str) -> Result<(), CallbackFailure> {
        Err(unfinished("SplitScreenShellCommandHandler help remains outside startup registration"))
    }
}

/// Same original SplitScreenImpl instance outward to the WMComponent getter.
/// Controller's resident backedge is weak; this outward getter retains its owner.
pub struct SplitScreen {
    implementation: Arc<SplitScreenImpl>, controller: Arc<SplitScreenController>,
}
impl SplitScreen {
    /// Original same-instance identity, not the getter wrapper's allocation.
    pub fn identity(&self) -> usize { Arc::as_ptr(&self.implementation) as usize }
    /// Same original enclosing controller for the selected platform graph.
    pub fn controller(&self) -> &Arc<SplitScreenController> { &self.controller }
}

/// Original controller fields; dependencies remain in the same WM singleton graph.
pub struct SplitScreenController {
    commands: Weak<ShellCommandHandler>, shell: Weak<ShellController>, organizer: Weak<ShellTaskOrganizer>,
    sync: Weak<SyncTransactionQueue>, context: InwardApplicationContext,
    _root_tda: Weak<RootTaskDisplayAreaOrganizer>, executor: Arc<HandlerExecutor>,
    implementation: Arc<SplitScreenImpl>, outward: Mutex<Weak<SplitScreen>>,
    display: Weak<DisplayController>, ime: Weak<DisplayImeController>, insets: Weak<DisplayInsetsController>,
    drag: Option<Weak<dyn DragAndDropRegistration>>, transitions: Weak<Transitions>, pool: Weak<TransactionPool>,
    icons: Arc<IconProvider>, recent: Option<Weak<RecentTasksController>>, command: Arc<SplitCommand>,
    apps: Mutex<Option<Vec<Option<String>>>>, stage: Mutex<Option<Arc<StageCoordinator>>>,
    _going_to_recents_tasks_layer: Option<SurfaceControl>, _starting_split_tasks_layer: Option<SurfaceControl>,
    classes: Arc<transition_class::ClassFields>, layout_classes: Arc<split_layout::ClassFields>,
    source: SourceBinding,
}
impl SplitScreenController {
    /// Original constructor: SplitScreenImpl/ArrayMap field initializers, dependencies,
    /// command receiver, support predicate/addInitCallback, then Resources String[].
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: InwardApplicationContext, init: &Arc<ShellInit>, commands: &Arc<ShellCommandHandler>,
        shell: &Arc<ShellController>, organizer: &Arc<ShellTaskOrganizer>, sync: &Arc<SyncTransactionQueue>,
        root_tda: &Arc<RootTaskDisplayAreaOrganizer>, display: &Arc<DisplayController>, ime: &Arc<DisplayImeController>,
        insets: &Arc<DisplayInsetsController>, drag: Option<&Arc<dyn DragAndDropRegistration>>,
        transitions: &Arc<Transitions>, pool: &Arc<TransactionPool>, icons: Arc<IconProvider>,
        recent: Option<&Arc<RecentTasksController>>, executor: Arc<HandlerExecutor>,
        classes: Arc<transition_class::ClassFields>, layout_classes: Arc<split_layout::ClassFields>,
        source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let executors = ArrayMap::new();
        let owner = Arc::new_cyclic(|same| Self {
            commands: Arc::downgrade(commands), shell: Arc::downgrade(shell), organizer: Arc::downgrade(organizer),
            sync: Arc::downgrade(sync), context, _root_tda: Arc::downgrade(root_tda), executor,
            implementation: Arc::new(SplitScreenImpl { _executors: executors,
                _listener: Arc::new(SplitListener { _controller: same.clone() }) }),
            outward: Mutex::new(Weak::new()), display: Arc::downgrade(display), ime: Arc::downgrade(ime),
            insets: Arc::downgrade(insets), drag: drag.map(Arc::downgrade), transitions: Arc::downgrade(transitions),
            pool: Arc::downgrade(pool), icons, recent: recent.map(Arc::downgrade),
            command: Arc::new(SplitCommand { controller: same.clone() }), apps: Mutex::new(None), stage: Mutex::new(None),
            _going_to_recents_tasks_layer: None, _starting_split_tasks_layer: None,
            classes, layout_classes, source,
        });
        let context = owner.context()?;
        if native_activity_task_manager_sdk::supports_split_screen_multi_window(context.as_abi())? {
            let body = owner.clone();
            init.add_init_callback(Runnable::new(move || body.on_init()), "SplitScreenController")?;
        }
        // This is after addInitCallback; read failures keep that original registration.
        let resources = context.context_resources().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let apps = resources.string_array_classified(ids::CONFIG_APPSSUPPORTMULTIINSTANCESSPLIT)
            .map_err(|failure| failure.into_callback_failure())?;
        *lock(&owner.apps) = Some(apps);
        Ok(owner)
    }
    fn context(&self) -> Result<Context, CallbackFailure> {
        let context = self.context.rooted()?; Ok(Context::from_borrowed(context.as_abi()))
    }
    pub(crate) fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(retired)
    }
    pub(crate) fn executor(&self) -> &Arc<HandlerExecutor> {
        &self.executor
    }
    pub(crate) fn stage(&self) -> Result<Arc<StageCoordinator>, CallbackFailure> {
        lock(&self.stage).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn enforce_remote_call(&self, operation: &str) -> Result<(), CallbackFailure> {
        self.context()?.enforce_calling_permission("android.permission.MANAGE_ACTIVITY_TASKS", Some(operation))
            .map_err(native_context_sdk::Error::into_callback_failure)
    }
    /// Same cached concrete implementation returned by the original asSplitScreen.
    pub fn as_split_screen(self: &Arc<Self>) -> Arc<SplitScreen> {
        let mut outward = lock(&self.outward);
        if let Some(existing) = outward.upgrade() { return existing; }
        let value = Arc::new(SplitScreen { implementation: self.implementation.clone(), controller: self.clone() });
        *outward = Arc::downgrade(&value); value
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(retired)?;
        let commands = self.commands.upgrade().ok_or_else(retired)?;
        let owner = self.clone();
        commands.add_dump_callback(Arc::new(move |writer, prefix| owner.dump(writer, prefix)),
            "SplitScreenController")?;
        commands.add_command_callback("splitscreen".into(), Arc::new(RegisteredCommand {
            command: self.command.clone(), _controller: self.clone() }), "SplitScreenController")?;
        let shell = self.shell.upgrade().ok_or_else(retired)?;
        shell.add_keyguard_change_listener(Arc::new(KeyguardListener { controller: self.clone() }));
        let owner = self.clone();
        shell.add_external_interface("extra_shell_split_screen",
            Arc::new(move || Ok(SplitScreenExternal::new(owner.clone()))), "SplitScreenController")?;
        if lock(&self.stage).is_none() {
            let organizer = self.organizer.upgrade().ok_or_else(retired)?;
            let sync = self.sync.upgrade().ok_or_else(retired)?;
            let display = self.display.upgrade().ok_or_else(retired)?;
            let ime = self.ime.upgrade().ok_or_else(retired)?;
            let insets = self.insets.upgrade().ok_or_else(retired)?;
            let transitions = self.transitions.upgrade().ok_or_else(retired)?;
            let pool = self.pool.upgrade().ok_or_else(retired)?;
            let recent = match &self.recent {
                Some(recent) => Some(recent.upgrade().ok_or_else(retired)?), None => None,
            };
            let stage = StageCoordinator::new(self.context.clone(), 0, &sync, &organizer, &display, &ime,
                &insets, &transitions, &pool, self.icons.clone(), &self.executor, recent.as_ref(),
                self.classes.clone(), self.layout_classes.clone(), self.source.clone())?;
            *lock(&self.stage) = Some(stage);
        }
        if let Some(drag) = &self.drag { drag.upgrade().ok_or_else(retired)?.set_split_screen_controller(self)?; }
        Ok(())
    }
    fn dump(&self, writer: &PrintWriter, prefix: &str) -> Result<(), CallbackFailure> {
        writer.println(Some(&format!("{prefix}SplitScreenController").encode_utf16().collect::<Vec<_>>()))?;
        if lock(&self.stage).is_some() { return Err(unfinished("StageCoordinator full dump is not paired")); }
        Ok(())
    }
}
struct KeyguardListener { controller: Arc<SplitScreenController> }
impl KeyguardChangeListener for KeyguardListener {
    fn on_keyguard_visibility_changed(&self, visible: bool, _occluded: bool, _animating_dismiss: bool)
        -> Result<(), CallbackFailure> {
        let stage = lock(&self.controller.stage).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        stage.on_keyguard_visibility_changed(visible)
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn retired() -> CallbackFailure { unfinished("SplitScreenController original graph has retired") }
fn unfinished(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
