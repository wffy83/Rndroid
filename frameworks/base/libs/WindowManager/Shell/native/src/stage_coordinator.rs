// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/splitscreen/StageCoordinator.java
// Copyright (C) 2020 The Android Open Source Project

//! Original three-root StageCoordinator constructor and inactive root lifecycle.
//! The selected initial WCT is a real producer for the shared BLAST sync chain.
//! Active split UI/animation remain explicitly unimplemented here.
use crate::{display_change_controller::OnDisplayChangingListener,
    display_controller::{DisplayController, OnDisplaysChangedListener},
    display_ime_controller::DisplayImeController, display_insets_controller::DisplayInsetsController,
    handler_executor::{HandlerExecutor, Runnable}, recent_tasks_controller::RecentTasksController,
    shell_task_organizer::{ShellTaskOrganizer, TaskListener}, split_layout::{self, SplitLayout},
    split_screen_transitions::SplitScreenTransitions, splitscreen_event_logger::SplitscreenEventLogger,
    stage_task_listener::{MainStage, SideStage, StageListenerCallbacks},
    sync_transaction_queue::{SyncTransactionQueue, TransactionRunnable},
    transaction_pool::TransactionPool, transition_class, transitions::{TransitionHandler, Transitions}};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::{Context, Error, FoldStateConsumer, FoldStateListener};
use native_display_change_sdk::{DisplayAreaInfo, WindowContainerTransaction};
use native_handler_runtime::CallbackFailure;
use native_iconloader_base_sysui::IconProvider;
use native_shell_recent_tasks_wire::SplitBounds;
use native_shell_split_screen_wire::{self as split, StageEvent};
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_surface_session_sdk::SurfaceSession;
use native_task_organizer_sdk::TaskInfo;
use native_toast_sdk::Toast;
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, Weak}};
mod ids { include!(concat!(env!("OUT_DIR"), "/stage_coordinator_resource_ids.rs")); }
type Layout = SplitLayout<StageCoordinator, ParentContainerCallbacks>;
struct Fields {
    root: Option<TaskInfo>, leash: Option<SurfaceControl>, layout: Option<Arc<Layout>>,
    temp_rect1: [i32; 4], _temp_rect2: [i32; 4], side_position: i32,
    remote_listeners: Vec<Arc<dyn SplitStageListener>>, pausing_tasks: Vec<i32>,
    _divider_fade_in: Option<native_value_animator_client::ValueAnimator>,
    _divider_visible: bool, _keyguard_showing: bool, _show_decor_immediately: bool,
    should_update_recents: bool, _exit_on_hide: bool, _divider_remote_animating: bool,
    _drop_entering: bool, is_exiting: bool, root_translucent: bool,
    _mixed_handler: Option<native_application_abi::LocalFieldValue>,
    _split_request: Option<native_application_abi::LocalFieldValue>,
}
struct ListenerFields { has_root: bool, visible: bool, has_children: bool }
struct StageListener { enclosing: Weak<StageCoordinator>, fields: Mutex<ListenerFields> }
impl StageListener {
    fn new(enclosing: Weak<StageCoordinator>) -> Arc<Self> {
        Arc::new(Self { enclosing, fields: Mutex::new(ListenerFields { has_root: false,
            visible: false, has_children: false }) })
    }
    fn owner(&self) -> Result<Arc<StageCoordinator>, CallbackFailure> { self.enclosing.upgrade().ok_or_else(retired) }
    fn has_root(&self) -> bool { lock(&self.fields).has_root }
}
impl StageListenerCallbacks for StageListener {
    fn on_root_task_appeared(&self) -> Result<(), CallbackFailure> {
        lock(&self.fields).has_root = true;
        self.owner()?.on_roots_appeared()
    }
    fn on_status_changed(&self, visible: bool, has_children: bool) -> Result<(), CallbackFailure> {
        if !lock(&self.fields).has_root { return Ok(()); }
        if lock(&self.fields).has_children != has_children {
            lock(&self.fields).has_children = has_children;
            // MainStage never activates on the selected empty-root constructor path.
            // Original child activation/dismissal remains a distinct UI branch.
            return Err(unfinished("StageCoordinator onStageHasChildrenChanged split UI"));
        }
        if lock(&self.fields).visible != visible {
            lock(&self.fields).visible = visible;
            let owner = self.owner()?;
            if !owner.main()?.is_active() { return Ok(()); }
            return Err(unfinished("StageCoordinator active stage visibility"));
        }
        Ok(())
    }
    fn on_root_task_vanished(&self) -> Result<(), CallbackFailure> {
        { let mut fields = lock(&self.fields); fields.has_root = false; fields.visible = false;
            fields.has_children = false; }
        self.owner()?.on_root_vanished()
    }
    fn on_child_task_status_changed(&self, task_id: i32, present: bool, visible: bool)
        -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        let stage = if !present {
            split::STAGE_UNDEFINED
        } else if std::ptr::eq(self, owner.side_listener.as_ref()) {
            split::STAGE_SIDE
        } else {
            split::STAGE_MAIN
        };
        if present {
            owner.update_recent_split_pair()?;
        }
        owner.publish_task_stage_changed(task_id, stage, visible)
    }
    fn on_child_task_appeared(&self, _task_id: i32) -> Result<(), CallbackFailure> {
        // Only the legacy split path creates its enter animation here.
        Err(unfinished("StageCoordinator legacy split child enter animation"))
    }
    fn on_no_longer_support_multi_window(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        if !owner.main()?.is_active() {
            return Ok(());
        }
        Err(unfinished("StageCoordinator split exit for unsupported child"))
    }
}
pub(crate) trait SplitStageListener: Send + Sync {
    fn on_event(&self, event: StageEvent) -> Result<(), CallbackFailure>;
}
/// Original parent callback identity; its inward edge never pins the whole APP.
pub struct ParentContainerCallbacks { _enclosing: Weak<StageCoordinator> }
struct OutwardTaskListener { enclosing: Arc<StageCoordinator> }
// These callbacks escape into the original registering owners. Unlike the
// resident stage listeners, their Java enclosing reference is a live root even
// when a later constructor step throws before the controller stores this stage.
struct DisplayListener { enclosing: Arc<StageCoordinator> }
struct DisplayChangingListener { enclosing: Arc<StageCoordinator> }
struct StageTransitionHandler { _enclosing: Arc<StageCoordinator> }
struct FoldConsumer { enclosing: Arc<StageCoordinator> }
struct SidePositionRunnable { enclosing: Weak<StageCoordinator> }
impl TransactionRunnable for SidePositionRunnable {
    fn run_with_transaction(&self, transaction: &Transaction) -> Result<(), CallbackFailure> {
        let owner = self.enclosing.upgrade().ok_or_else(retired)?;
        // Java lambda reads BOTH live fields when the accepted transaction runs.
        let leash = owner.side()?.base().root_leash();
        let rect = lock(&owner.fields).temp_rect1;
        transaction.set_position(leash.as_ref(), rect[0] as f32, rect[1] as f32)
    }
    fn escaping_root(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        self.enclosing.upgrade().ok_or_else(retired).map(|owner| Some(unsafe { SharedReference::from_owned(owner.as_reference()) }))
    }
}
impl FoldStateConsumer for FoldConsumer {
    fn accept_folded(&self, folded: bool) -> Result<(), CallbackFailure> {
        if !folded { return Ok(()); }
        let owner = &self.enclosing;
        if !owner.main()?.is_active() { return Ok(()); }
        Err(unfinished("StageCoordinator active folded dismissal"))
    }
}
impl TransitionHandler for StageTransitionHandler {
    // StageCoordinator inherits the original default no-op scale method.
    fn set_animation_scale(&self, _scale: f32) -> Result<(), CallbackFailure> { Ok(()) }
}
impl OnDisplaysChangedListener for DisplayListener {
    fn on_display_added(&self, id: i32) -> Result<(), CallbackFailure> {
        if id != 0 { return Ok(()); }
        let owner = &self.enclosing;
        owner.display()?.add_display_changing_controller(Arc::new(DisplayChangingListener {
            enclosing: owner.clone() }));
        Ok(())
    }
    fn on_display_configuration_changed(&self, id: i32, configuration: Option<&Configuration>)
        -> Result<(), CallbackFailure> {
        if id != 0 { return Ok(()); }
        let owner = &self.enclosing;
        let layout = lock(&owner.fields).layout.clone();
        if let Some(layout) = layout {
            let config = configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if layout.density_changed(config.density_dpi()?) && owner.main()?.is_active()
                && layout.update_configuration(config)? && owner.classes.enabled()? {
                return Err(unfinished("StageCoordinator active display configuration UI"));
            }
        }
        Ok(())
    }
}
impl OnDisplayChangingListener for DisplayChangingListener {
    fn on_display_change(&self, id: i32, _from: i32, _to: i32, _info: Option<&DisplayAreaInfo>,
        _transaction: &WindowContainerTransaction) -> Result<(), CallbackFailure> {
        if id != 0 { return Ok(()); }
        let owner = &self.enclosing;
        if !owner.main()?.is_active() { return Ok(()); }
        Err(unfinished("StageCoordinator active rotation layout/transaction"))
    }
}
/// Same original StageCoordinator allocation. Provider/enclosing backedges are
/// inward; actual Binder/queued/fold callback boundaries retain the original root.
pub struct StageCoordinator {
    context: InwardApplicationContext, display_id: i32, sync: Weak<SyncTransactionQueue>,
    organizer: Weak<ShellTaskOrganizer>, _logger: SplitscreenEventLogger,
    _main_executor: Weak<HandlerExecutor>, recent: Option<Weak<RecentTasksController>>,
    session: SurfaceSession, main: OnceCell<Arc<MainStage>>, side: OnceCell<Arc<SideStage>>,
    main_listener: Arc<StageListener>, side_listener: Arc<StageListener>,
    display: OnceCell<Weak<DisplayController>>, ime: OnceCell<Weak<DisplayImeController>>,
    insets: OnceCell<Weak<DisplayInsetsController>>, _pool: OnceCell<Weak<TransactionPool>>,
    _split_transitions: OnceCell<Arc<SplitScreenTransitions>>, _toast: OnceCell<Toast>,
    parent: Arc<ParentContainerCallbacks>, fields: Mutex<Fields>,
    classes: Arc<transition_class::ClassFields>, layout_classes: Arc<split_layout::ClassFields>,
    source: SourceBinding, same: Weak<Self>,
}
impl StageCoordinator {
    /// Original constructor order: fullscreen root, MainStage/SideStage roots,
    /// provider assignments, actual Fold registration, transitions, display replay,
    /// handler addition, Toast constructor, final declaring-class flag read.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: InwardApplicationContext, display_id: i32, sync: &Arc<SyncTransactionQueue>,
        organizer: &Arc<ShellTaskOrganizer>, display: &Arc<DisplayController>,
        ime: &Arc<DisplayImeController>, insets: &Arc<DisplayInsetsController>,
        transitions: &Arc<Transitions>, pool: &Arc<TransactionPool>, icons: Arc<IconProvider>,
        main_executor: &Arc<HandlerExecutor>, recent: Option<&Arc<RecentTasksController>>,
        classes: Arc<transition_class::ClassFields>, layout_classes: Arc<split_layout::ClassFields>,
        source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        // Original Java field initializer precedes the constructor body and logger.
        let session = SurfaceSession::new()?;
        let owner = Arc::new_cyclic(|same| Self { context, display_id, sync: Arc::downgrade(sync),
            organizer: Arc::downgrade(organizer), _logger: SplitscreenEventLogger::new(),
            _main_executor: Arc::downgrade(main_executor), recent: recent.map(Arc::downgrade), session,
            main: OnceCell::new(), side: OnceCell::new(), main_listener: StageListener::new(same.clone()),
            side_listener: StageListener::new(same.clone()), display: OnceCell::new(), ime: OnceCell::new(),
            insets: OnceCell::new(), _pool: OnceCell::new(), _split_transitions: OnceCell::new(),
            _toast: OnceCell::new(), parent: Arc::new(ParentContainerCallbacks { _enclosing: same.clone() }),
            fields: Mutex::new(Fields { root: None, leash: None, layout: None, temp_rect1: [0; 4], _temp_rect2: [0; 4],
                side_position: split::BOTTOM_OR_RIGHT, remote_listeners: Vec::new(),
                pausing_tasks: Vec::new(), _divider_fade_in: None,
                _divider_visible: false, _keyguard_showing: false, _show_decor_immediately: false,
                should_update_recents: false, _exit_on_hide: false, _divider_remote_animating: false,
                _drop_entering: false, is_exiting: false, root_translucent: false,
                _mixed_handler: None, _split_request: None }), classes, layout_classes, source, same: same.clone() });
        organizer.create_root_task(display_id, 1, Arc::new(OutwardTaskListener { enclosing: owner.clone() }), false)?;
        let weak = owner.same.clone();
        let root: Arc<dyn Fn() -> Result<Reference, CallbackFailure> + Send + Sync> = Arc::new(move || {
            weak.upgrade().ok_or_else(retired).map(|owner| owner.as_reference()) });
        let main = MainStage::new(owner.context.clone(), organizer, display_id, owner.main_listener.clone(),
            sync.clone(), owner.session.clone(), icons.clone(), owner.classes.clone(), root.clone())?;
        assert!(owner.main.set(main).is_ok(), "original final MainStage once");
        let side = SideStage::new(owner.context.clone(), organizer, display_id, owner.side_listener.clone(),
            sync.clone(), owner.session.clone(), icons, owner.classes.clone(), root)?;
        assert!(owner.side.set(side).is_ok(), "original final SideStage once");
        assert!(owner.display.set(Arc::downgrade(display)).is_ok(), "original final DisplayController once");
        assert!(owner.ime.set(Arc::downgrade(ime)).is_ok(), "original final DisplayImeController once");
        assert!(owner.insets.set(Arc::downgrade(insets)).is_ok(), "original final DisplayInsetsController once");
        assert!(owner._pool.set(Arc::downgrade(pool)).is_ok(), "original final TransactionPool once");
        let context = owner.context()?;
        let device = context.device_state_manager().map_err(Error::into_callback_failure)?;
        let source = owner.source.rooted().ok_or_else(retired)?;
        let fold = FoldStateListener::new(&context, Arc::new(FoldConsumer { enclosing: owner.clone() }), &source)?;
        device.register_fold_callback(organizer.executor(), &fold, &source)?;
        let body_owner = owner.same.clone(); let root_owner = owner.same.clone();
        let on_finish = Runnable::new_inward(move || body_owner.upgrade().ok_or_else(retired)?.on_animation_complete(),
            move || root_owner.upgrade().ok_or_else(retired).map(|owner|
                unsafe { SharedReference::from_owned(owner.as_reference()) }));
        assert!(owner._split_transitions.set(SplitScreenTransitions::new(pool, transitions, on_finish, owner.same.clone())).is_ok(),
            "original final SplitScreenTransitions once");
        display.add_display_window_listener(Arc::new(DisplayListener { enclosing: owner.clone() }))?;
        transitions.add_handler(Arc::new(StageTransitionHandler { _enclosing: owner.clone() }), "StageCoordinator")?;
        let toast = Toast::make_text_resource(Some(&context), ids::DOCK_NON_RESIZEBLE_FAILED_TO_DOCK_TEXT, 0)?;
        assert!(owner._toast.set(toast).is_ok(), "original final Toast once");
        lock(&owner.fields).should_update_recents = owner.classes.enabled()?;
        Ok(owner)
    }
    fn context(&self) -> Result<Context, CallbackFailure> {
        let context = self.context.rooted()?; Ok(Context::from_borrowed(context.as_abi()))
    }
    fn main(&self) -> Result<&Arc<MainStage>, CallbackFailure> { self.main.get().ok_or_else(native_throwable_sdk::null_pointer_failure) }
    fn side(&self) -> Result<&Arc<SideStage>, CallbackFailure> { self.side.get().ok_or_else(native_throwable_sdk::null_pointer_failure) }
    pub(crate) fn register_remote_listener(&self, listener: Arc<dyn SplitStageListener>)
        -> Result<(), CallbackFailure> {
        let side_position = {
            let mut fields = lock(&self.fields);
            if fields.remote_listeners.iter().any(|registered| Arc::ptr_eq(registered, &listener)) {
                return Ok(());
            }
            fields.remote_listeners.push(listener.clone());
            fields.side_position
        };
        let main_position = if side_position == split::TOP_OR_LEFT {
            split::BOTTOM_OR_RIGHT
        } else {
            split::TOP_OR_LEFT
        };
        listener.on_event(StageEvent::Position { stage: split::STAGE_MAIN, position: main_position })?;
        listener.on_event(StageEvent::Position { stage: split::STAGE_SIDE, position: side_position })?;
        // The external AIDL forwards only position and task status from the original replay.
        self.side()?.base().replay_children(split::STAGE_SIDE, &listener)?;
        self.main()?.base().replay_children(split::STAGE_MAIN, &listener)
    }
    pub(crate) fn unregister_remote_listener(&self, listener: &Arc<dyn SplitStageListener>) {
        let retired = {
            let mut fields = lock(&self.fields);
            fields.remote_listeners.iter().position(|registered| Arc::ptr_eq(registered, listener))
                .map(|index| fields.remote_listeners.remove(index))
        };
        drop(retired);
    }
    fn publish_task_stage_changed(&self, task_id: i32, stage: i32, visible: bool)
        -> Result<(), CallbackFailure> {
        let listeners = lock(&self.fields).remote_listeners.clone();
        for listener in listeners.iter().rev() {
            listener.on_event(StageEvent::Task { task_id, stage, visible })?;
        }
        Ok(())
    }
    fn update_recent_split_pair(&self) -> Result<(), CallbackFailure> {
        let (layout, side_position) = {
            let fields = lock(&self.fields);
            if !fields.should_update_recents || !fields.pausing_tasks.is_empty() {
                return Ok(());
            }
            (fields.layout.clone(), fields.side_position)
        };
        let Some(recent) = &self.recent else { return Ok(()); };
        let recent = recent.upgrade().ok_or_else(retired)?;
        let layout = layout.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (first, second) = layout.stage_bounds();
        let main = self.main()?.base().top_visible_child();
        let side = self.side()?.base().top_visible_child();
        let (Some(main), Some(side)) = (main, side) else { return Ok(()); };
        let (left, right) = if side_position == split::TOP_OR_LEFT { (side, main) } else { (main, side) };
        recent.add_split_pair(main, side, SplitBounds::from_stages(first, second, left, right))
    }
    fn display(&self) -> Result<Arc<DisplayController>, CallbackFailure> {
        self.display.get().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original keyguard field commit before the inactive-stage early return.
    pub fn on_keyguard_visibility_changed(&self, showing: bool) -> Result<(), CallbackFailure> {
        lock(&self.fields)._keyguard_showing = showing;
        if !self.main()?.is_active() { return Ok(()); }
        Err(unfinished("StageCoordinator active keyguard divider visibility"))
    }
    fn on_roots_appeared(&self) -> Result<(), CallbackFailure> {
        let root = lock(&self.fields).root.clone();
        if root.is_none() || !self.main_listener.has_root() || !self.side_listener.has_root() { return Ok(()); }
        let wct = WindowContainerTransaction::new()?;
        let root = root.expect("original nonnull root guard").token();
        let main = self.main()?.base().root_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?.token();
        wct.reparent(&main, Some(&root), true)?;
        let side = self.side()?.base().root_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?.token();
        wct.reparent(&side, Some(&root), true)?;
        wct.set_adjacent_roots(&main, &side)?;
        wct.set_launch_adjacent_flag_root(&side)?;
        self.force_translucent(true, &wct)?;
        let layout = lock(&self.fields).layout.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rect = layout.invisible_bounds(); lock(&self.fields).temp_rect1 = rect;
        wct.set_bounds(&side, rect[0], rect[1], rect[2], rect[3])?;
        let sync = self.sync.upgrade().ok_or_else(retired)?;
        sync.queue(&wct)?;
        sync.run_in_sync(Arc::new(SidePositionRunnable { enclosing: self.same.clone() }))
    }
    fn force_translucent(&self, translucent: bool, wct: &WindowContainerTransaction) -> Result<(), CallbackFailure> {
        if lock(&self.fields).root_translucent == translucent { return Ok(()); }
        lock(&self.fields).root_translucent = translucent;
        let root = lock(&self.fields).root.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        wct.set_force_translucent(&root.token(), translucent)?; Ok(())
    }
    fn appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        if lock(&self.fields).root.is_some() || info.has_parent_task() { return self.unknown("appeared", info); }
        lock(&self.fields).root = Some(info.clone()); lock(&self.fields).leash = leash.cloned();
        if lock(&self.fields).layout.is_none() {
            let display = self.display()?;
            let ime = self.ime.get().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let organizer = self.organizer.upgrade().ok_or_else(retired)?;
            let layout = SplitLayout::new("StageCoordinatorSplitDivider", &self.context()?, &info.configuration(),
                self.same.clone(), self.parent.clone(), &display, &ime, &organizer, 2, self.layout_classes.clone())?;
            lock(&self.fields).layout = Some(layout.clone());
            self.insets.get().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add_insets_changed_listener(self.display_id, layout);
        }
        self.on_roots_appeared()
    }
    fn changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let current = lock(&self.fields).root.clone();
        if current.as_ref().map(TaskInfo::task_id) != Some(info.task_id()) { return self.unknown("info changed", info); }
        let retired = lock(&self.fields).root.replace(info.clone()); drop(retired);
        let layout = lock(&self.fields).layout.clone();
        if let Some(layout) = layout {
            if layout.update_configuration(&info.configuration())? && self.main()?.is_active() && !self.classes.enabled()? {
                lock(&self.fields)._divider_remote_animating = false;
                return Err(unfinished("StageCoordinator active root configuration divider UI"));
            }
        }
        Ok(())
    }
    fn on_root_vanished(&self) -> Result<(), CallbackFailure> {
        let wct = WindowContainerTransaction::new()?;
        let root = lock(&self.fields).root.clone();
        if let Some(root) = root { wct.clear_launch_adjacent_flag_root(&root.token())?; }
        // Exact applyExitSplitScreen entry guard: inactive roots do not apply
        // this local WCT or change positive split state.
        if self.main()?.is_active() && !lock(&self.fields).is_exiting {
            return Err(unfinished("StageCoordinator active root-vanished exit"));
        }
        let layout = lock(&self.fields).layout.clone();
        if let Some(layout) = layout {
            let listener: Arc<dyn crate::display_insets_controller::OnInsetsChangedListener> = layout;
            self.insets.get().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_insets_changed_listener(self.display_id, &listener);
        }
        Ok(())
    }
    fn vanished(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        if lock(&self.fields).root.is_none() { return self.unknown("vanished", info); }
        self.on_root_vanished()?;
        let layout = lock(&self.fields).layout.clone();
        if let Some(layout) = layout { layout.release()?; let retired = lock(&self.fields).layout.take(); drop(retired); }
        let (root, leash) = { let mut fields = lock(&self.fields); fields.root_translucent = false;
            (fields.root.take(), fields.leash.take()) }; drop(root); drop(leash); Ok(())
    }
    fn on_animation_complete(&self) -> Result<(), CallbackFailure> { Err(unfinished("StageCoordinator positive animation completion")) }
    fn unknown(&self, kind: &str, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let hash = ((self as *const Self as usize >> 3) & 0x7fff_ffff) as u32;
        let mut message = format!("com.android.wm.shell.splitscreen.StageCoordinator@{hash:x}\n Unknown task {kind}: ")
            .encode_utf16().collect::<Vec<_>>();
        message.extend(info.java_to_string()?);
        Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
    }
    fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(), retain_stage, release_stage) }
    }
}
impl TaskListener for OutwardTaskListener {
    fn on_task_appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> { self.enclosing.appeared(info, leash) }
    fn on_task_info_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.enclosing.changed(info) }
    fn on_task_vanished(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.enclosing.vanished(info) }
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let hash = ((Arc::as_ptr(&self.enclosing) as usize >> 3) & 0x7fff_ffff) as u32;
        Ok(format!("com.android.wm.shell.splitscreen.StageCoordinator@{hash:x}").encode_utf16().collect())
    }
}
// API: M:android.window.TaskOrganizer#createRootTask(int,int,android.os.IBinder,boolean)
unsafe extern "C" fn retain_stage(data: *const c_void) { Arc::increment_strong_count(data.cast::<StageCoordinator>()); }
// API: M:android.window.TaskOrganizer#createRootTask(int,int,android.os.IBinder,boolean)
unsafe extern "C" fn release_stage(data: *const c_void) { drop(Arc::from_raw(data.cast::<StageCoordinator>())); }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn retired() -> CallbackFailure { unfinished("StageCoordinator accepted root allocation retired") }
fn unfinished(path: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: unimplemented original {path}")))
}
