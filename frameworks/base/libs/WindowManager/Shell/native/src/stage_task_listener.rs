// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/splitscreen/StageTaskListener.java
// Copyright (C) 2020 The Android Open Source Project

//! Original StageTaskListener/MainStage/SideStage task and Surface callbacks.
use crate::{shell_task_organizer::{ShellTaskOrganizer, TaskListener},
    split_decor_manager::SplitDecorManager, stage_coordinator::SplitStageListener,
    sync_transaction_queue::{SyncTransactionQueue, TransactionRunnable}, transition_class};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_iconloader_base_sysui::IconProvider;
use native_shell_split_screen_wire::StageEvent;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_surface_session_sdk::SurfaceSession;
use native_task_organizer_sdk::TaskInfo;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};
/// Same original StageListenerImpl receiver methods selected by root lifecycle.
pub trait StageListenerCallbacks: Send + Sync {
    /// Sets that listener's root flag before coordinating all three roots.
    fn on_root_task_appeared(&self) -> Result<(), CallbackFailure>;
    /// Original visible/has-children partial field commits and inactive guards.
    fn on_status_changed(&self, visible: bool, has_children: bool) -> Result<(), CallbackFailure>;
    /// Resets listener flags before coordinating root loss.
    fn on_root_task_vanished(&self) -> Result<(), CallbackFailure>;
    /// One child changed membership or visibility.
    fn on_child_task_status_changed(&self, task_id: i32, present: bool, visible: bool)
        -> Result<(), CallbackFailure>;
    /// Legacy stage transition after the child surface is prepared.
    fn on_child_task_appeared(&self, task_id: i32) -> Result<(), CallbackFailure>;
    /// Original split exit trigger for a child that no longer qualifies.
    fn on_no_longer_support_multi_window(&self) -> Result<(), CallbackFailure>;
}
type RootFactory = dyn Fn() -> Result<Reference, CallbackFailure> + Send + Sync;
struct Fields {
    root: Option<TaskInfo>, leash: Option<SurfaceControl>, dim: Option<SurfaceControl>,
    children: BTreeMap<i32, TaskInfo>, child_leashes: BTreeMap<i32, Option<SurfaceControl>>,
    decor: Option<Arc<SplitDecorManager>>,
}
/// The common original superclass allocation with the actual concrete subclass
/// name. Same class-object hash is stable across its outward callback facets.
pub struct StageTaskListener {
    _context: InwardApplicationContext, callbacks: Arc<dyn StageListenerCallbacks>, sync: Weak<SyncTransactionQueue>,
    session: SurfaceSession, icons: Arc<IconProvider>, fields: Mutex<Fields>,
    classes: Arc<transition_class::ClassFields>, class_name: &'static str, root: Arc<RootFactory>, same: Weak<Self>,
}
// An organizer-map edge is an ordinary reference to the original listener and
// its Stage enclosing object. The resident listener/callback backedge stays
// inward. The Application/source lease belongs to the existing Frame organizer
// Binder boundary, not to an Application -> task-map -> Application Arc ring.
struct Outward { listener: Arc<StageTaskListener>, _enclosing: native_application_abi::SharedReference }
#[derive(Clone, Copy)]
enum SyncOperation { MakeDim, ReleaseRoot, ReleaseDecor }
struct SyncBody { listener: Weak<StageTaskListener>, operation: SyncOperation }
struct ChildSurfaceUpdate {
    leash: Option<SurfaceControl>,
    position: native_graphics_point_sdk::Point,
    task_id: i32,
    first: bool,
}
impl TransactionRunnable for ChildSurfaceUpdate {
    fn run_with_transaction(&self, transaction: &Transaction) -> Result<(), CallbackFailure> {
        let leash = self.leash.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !leash.is_valid()? {
            native_log_output::warning(native_log_output::SYSTEM, "StageTaskListener",
                &format!("Skip updating invalid child task surface of task#{}", self.task_id));
            return Ok(());
        }
        // An empty Rect has the same SurfaceControl transaction effect for both crop APIs.
        transaction.set_window_crop(Some(leash), None)?;
        transaction.set_position(Some(leash), self.position.x() as f32, self.position.y() as f32)?;
        if self.first {
            transaction.set_alpha(Some(leash), 1.0)?;
            transaction.set_matrix(Some(leash), 1.0, 0.0, 0.0, 1.0)?;
            transaction.show(Some(leash))?;
        }
        Ok(())
    }
}
impl TransactionRunnable for SyncBody {
    fn run_with_transaction(&self, transaction: &Transaction) -> Result<(), CallbackFailure> {
        let owner = self.listener.upgrade().ok_or_else(retired)?;
        match self.operation {
            SyncOperation::MakeDim => {
                // Root leash is a LIVE field read when the accepted runnable executes.
                let leash = lock(&owner.fields).leash.clone();
                let layer = SurfaceControl::new_color_layer(&owner.session, leash.as_ref(), "Dim layer",
                    "SurfaceUtils.makeColorLayer")?;
                transaction.set_layer(Some(&layer), i32::MAX)?;
                transaction.set_color(Some(&layer), [0.0; 3])?;
                let retired = lock(&owner.fields).dim.replace(layer); drop(retired); Ok(())
            }
            SyncOperation::ReleaseRoot => {
                let dim = lock(&owner.fields).dim.clone();
                transaction.remove(dim.as_ref())?;
                // Original mDimLayer is NOT cleared here. release(t) is called
                // on the CURRENT mSplitDecorManager after that remove succeeds.
                let decor = lock(&owner.fields).decor.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                decor.release(transaction)
            }
            SyncOperation::ReleaseDecor => {
                let decor = lock(&owner.fields).decor.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                decor.release(transaction)
            }
        }
    }
    fn escaping_root(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        let owner = self.listener.upgrade().ok_or_else(retired)?; (owner.root)().map(|root| Some(unsafe { SharedReference::from_owned(root) }))
    }
}
impl StageTaskListener {
    /// Superclass assignments followed by the original createRootTask call.
    /// The enclosing root factory owns no permanent strong backedge to Stage.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: InwardApplicationContext, organizer: &ShellTaskOrganizer, display_id: i32,
        callbacks: Arc<dyn StageListenerCallbacks>, sync: Arc<SyncTransactionQueue>, session: SurfaceSession,
        icons: Arc<IconProvider>, classes: Arc<transition_class::ClassFields>, class_name: &'static str,
        root: Arc<RootFactory>) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same| Self { _context: context, callbacks, sync: Arc::downgrade(&sync), session, icons,
            fields: Mutex::new(Fields { root: None, leash: None, dim: None, children: BTreeMap::new(),
                child_leashes: BTreeMap::new(), decor: None }), classes, class_name, root, same: same.clone() });
        let listener: Arc<dyn TaskListener> = Arc::new(Outward { listener: owner.clone(), _enclosing: unsafe { native_application_abi::SharedReference::from_owned((owner.root)()?) } });
        organizer.create_root_task(display_id, 6, listener, false)?; Ok(owner)
    }
    /// Same current root snapshot, read only at the original caller expression.
    pub fn root_info(&self) -> Option<TaskInfo> { lock(&self.fields).root.clone() }
    /// Same current root leash, not captured at constructor or queue submission.
    pub fn root_leash(&self) -> Option<SurfaceControl> { lock(&self.fields).leash.clone() }
    pub(crate) fn top_visible_child(&self) -> Option<i32> {
        lock(&self.fields).children.values().rev()
            .find(|child| child.is_visible() && child.is_visible_requested())
            .map(TaskInfo::task_id)
    }
    pub(crate) fn replay_children(&self, stage: i32, listener: &Arc<dyn SplitStageListener>)
        -> Result<(), CallbackFailure> {
        let children = lock(&self.fields).children.values().rev().cloned().collect::<Vec<_>>();
        for child in children {
            listener.on_event(StageEvent::Task {
                task_id: child.task_id(),
                stage,
                visible: child.is_visible(),
            })?;
        }
        Ok(())
    }
    fn update_child_surface(&self, info: &TaskInfo, leash: Option<SurfaceControl>, first: bool)
        -> Result<(), CallbackFailure> {
        let update = ChildSurfaceUpdate {
            leash,
            position: info.position_in_parent(),
            task_id: info.task_id(),
            first,
        };
        self.sync.upgrade().ok_or_else(retired)?.run_in_sync(Arc::new(update))
    }
    fn run_in_sync(&self, operation: SyncOperation) -> Result<(), CallbackFailure> {
        self.sync.upgrade().ok_or_else(retired)?.run_in_sync(Arc::new(SyncBody { listener: self.same.clone(), operation }))
    }
    fn appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        let old = lock(&self.fields).root.clone();
        if old.is_none() {
            let retired = std::mem::replace(&mut lock(&self.fields).leash, leash.cloned()); drop(retired);
            lock(&self.fields).root = Some(info.clone());
            let current = self.root_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let decor = SplitDecorManager::new(&current.configuration(), self.icons.clone(), self.session.clone())?;
            let retired = lock(&self.fields).decor.replace(decor); drop(retired);
            self.callbacks.on_root_task_appeared()?;
            self.send_status_changed()?;
            self.run_in_sync(SyncOperation::MakeDim)
        } else if info.parent_task_id() == old.as_ref().expect("nonnull original root").task_id() {
            let id = info.task_id();
            let retired = {
                let mut fields = lock(&self.fields);
                let retired_leash = fields.child_leashes.insert(id, leash.cloned());
                (retired_leash, fields.children.insert(id, info.clone()))
            };
            drop(retired);
            self.callbacks.on_child_task_status_changed(id, true,
                info.is_visible() && info.is_visible_requested())?;
            if self.classes.enabled()? {
                return Ok(());
            }
            self.update_child_surface(info, leash.cloned(), true)?;
            self.callbacks.on_child_task_appeared(id)?;
            self.send_status_changed()
        } else { self.unknown(info) }
    }
    fn changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let old = self.root_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if old.task_id() == info.task_id() {
            if !self.classes.enabled()? && old.is_visible() != info.is_visible() {
                if info.is_visible() { return Err(unfinished("SplitDecorManager visible-root inflate")); }
                self.run_in_sync(SyncOperation::ReleaseDecor)?;
            }
            let retired = lock(&self.fields).root.replace(info.clone()); drop(retired);
        } else if info.parent_task_id() == old.task_id() {
            const ACTIVITY_TYPE_STANDARD: i32 = 1;
            const WINDOWING_MODE_UNDEFINED: i32 = 0;
            const WINDOWING_MODE_FULLSCREEN: i32 = 1;
            const WINDOWING_MODE_MULTI_WINDOW: i32 = 6;
            if !info.supports_multi_window()
                || info.activity_type() != ACTIVITY_TYPE_STANDARD
                || !matches!(info.windowing_mode(),
                    WINDOWING_MODE_UNDEFINED | WINDOWING_MODE_FULLSCREEN | WINDOWING_MODE_MULTI_WINDOW)
            {
                return self.callbacks.on_no_longer_support_multi_window();
            }
            let id = info.task_id();
            let retired = lock(&self.fields).children.insert(id, info.clone());
            drop(retired);
            self.callbacks.on_child_task_status_changed(id, true,
                info.is_visible() && info.is_visible_requested())?;
            if !self.classes.enabled()? {
                let leash = lock(&self.fields).child_leashes.get(&id).cloned().flatten();
                self.update_child_surface(info, leash, false)?;
            }
        } else { return self.unknown(info); }
        if self.classes.enabled()? { return Ok(()); }
        self.send_status_changed()
    }
    fn vanished(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let id = info.task_id();
        let old = self.root_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if old.task_id() == id {
            self.callbacks.on_root_task_vanished()?;
            let (root, leash) = { let mut fields = lock(&self.fields); (fields.root.take(), fields.leash.take()) };
            drop(root); drop(leash);
            self.run_in_sync(SyncOperation::ReleaseRoot)
        } else {
            let retired = {
                let mut fields = lock(&self.fields);
                fields.children.remove(&id).map(|child| (child, fields.child_leashes.remove(&id)))
            };
            if retired.is_none() {
                return self.unknown(info);
            }
            drop(retired);
            self.callbacks.on_child_task_status_changed(id, false, info.is_visible())?;
            if self.classes.enabled()? {
                return Ok(());
            }
            self.send_status_changed()
        }
    }
    fn send_status_changed(&self) -> Result<(), CallbackFailure> {
        let root = self.root_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let visible = root.is_visible(); let has_children = !lock(&self.fields).children.is_empty();
        self.callbacks.on_status_changed(visible, has_children)
    }
    fn object_string(&self) -> Vec<u16> {
        // Identity hash generation is a removed VM mechanism. This hash is of
        // the stable SAME original listener allocation, not a clone/vtable/peer.
        let hash = ((self as *const Self as usize >> 3) & 0x7fff_ffff) as u32;
        format!("{}@{hash:x}", self.class_name).encode_utf16().collect()
    }
    fn unknown(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let mut message = self.object_string();
        message.extend("\n Unknown task: ".encode_utf16());
        message.extend(info.java_to_string()?);
        message.extend("\n mRootTaskInfo: ".encode_utf16());
        match self.root_info() {
            Some(root) => message.extend(root.java_to_string()?),
            None => message.extend("null".encode_utf16()),
        }
        Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
    }
}
impl TaskListener for Outward {
    fn on_task_appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> { self.listener.appeared(info, leash) }
    fn on_task_info_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.listener.changed(info) }
    fn on_task_vanished(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.listener.vanished(info) }
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> { Ok(self.listener.object_string()) }
}
/// Original MainStage's mIsActive, initially false after super-construction.
pub struct MainStage { base: Arc<StageTaskListener>, active: std::sync::atomic::AtomicBool }
impl MainStage {
    /// Same superclass constructor and actual MainStage declaring class.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: InwardApplicationContext, organizer: &ShellTaskOrganizer, display: i32, callbacks: Arc<dyn StageListenerCallbacks>,
        sync: Arc<SyncTransactionQueue>, session: SurfaceSession, icons: Arc<IconProvider>,
        classes: Arc<transition_class::ClassFields>, root: Arc<RootFactory>) -> Result<Arc<Self>, CallbackFailure> {
        let base = StageTaskListener::new(context, organizer, display, callbacks, sync, session, icons, classes,
            "com.android.wm.shell.splitscreen.MainStage", root)?;
        Ok(Arc::new(Self { base, active: std::sync::atomic::AtomicBool::new(false) }))
    }
    /// Original same field, never inferred from root presence or visibility.
    pub fn is_active(&self) -> bool { self.active.load(std::sync::atomic::Ordering::Relaxed) }
    /// Same superclass fields for the original Coordinator's producer reads.
    pub fn base(&self) -> &Arc<StageTaskListener> { &self.base }
}
/// Original SideStage has no eager positive child/predicate state.
pub struct SideStage { base: Arc<StageTaskListener> }
impl SideStage {
    /// Same superclass constructor and actual SideStage declaring class.
    #[allow(clippy::too_many_arguments)]
    pub fn new(context: InwardApplicationContext, organizer: &ShellTaskOrganizer, display: i32, callbacks: Arc<dyn StageListenerCallbacks>,
        sync: Arc<SyncTransactionQueue>, session: SurfaceSession, icons: Arc<IconProvider>,
        classes: Arc<transition_class::ClassFields>, root: Arc<RootFactory>) -> Result<Arc<Self>, CallbackFailure> {
        let base = StageTaskListener::new(context, organizer, display, callbacks, sync, session, icons, classes,
            "com.android.wm.shell.splitscreen.SideStage", root)?; Ok(Arc::new(Self { base }))
    }
    /// Same superclass root fields.
    pub fn base(&self) -> &Arc<StageTaskListener> { &self.base }
}
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> { fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn retired() -> CallbackFailure { unfinished("Stage root listener lost its accepted enclosing allocation") }
fn unfinished(path: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: unimplemented original {path}")))
}
