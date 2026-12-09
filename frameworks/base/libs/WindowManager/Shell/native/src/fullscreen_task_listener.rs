// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/fullscreen/FullscreenTaskListener.java
// Copyright (C) 2020 The Android Open Source Project

//! Original FullscreenTaskListener constructor/init and Task lifecycle consumer.
use crate::{handler_executor::Runnable, shell_init::ShellInit,
    shell_protolog::ShellProtoLog, shell_task_organizer::{RecentTasks, ShellTaskOrganizer, TaskListener},
    sync_transaction_queue::SyncTransactionQueue, transition_class};
use native_application_abi::SourceBinding;
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_task_organizer_sdk::TaskInfo;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};
const TAG: &str = "FullscreenTaskListener";
const FULLSCREEN: i32 = -2;

/// Actual original WindowDecorViewModel provider, not an empty replacement.
pub trait WindowDecor: Send + Sync {
    /// Original onTaskOpening; both transaction arguments may be the same object.
    fn on_task_opening(&self, info: &TaskInfo, leash: Option<&SurfaceControl>,
        start: &Transaction, finish: &Transaction) -> Result<bool, CallbackFailure>;
    /// Original onTaskInfoChanged, called before committing State.mTaskInfo.
    fn on_task_info_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure>;
    /// Original decoration destruction on the same Task, after map removal.
    fn destroy_window_decoration(&self, info: &TaskInfo) -> Result<(), CallbackFailure>;
}
struct State { info: Mutex<TaskInfo>, leash: Option<SurfaceControl> }
/// Same original fullscreen task map and actual shared component dependencies.
pub struct FullscreenTaskListener {
    organizer: Option<Weak<ShellTaskOrganizer>>, tasks: Mutex<BTreeMap<i32, Arc<State>>>,
    sync: Arc<SyncTransactionQueue>, recent: Option<Arc<dyn RecentTasks>>,
    decor: Option<Arc<dyn WindowDecor>>, transitions: Arc<transition_class::ClassFields>,
    logging: Arc<ShellProtoLog>, source: SourceBinding, same: Weak<Self>,
}
impl FullscreenTaskListener {
    /// Original production ctor plus existing APK class/log/source metadata.
    /// Optionals come from actual original providers; no branch is forced empty.
    #[allow(clippy::too_many_arguments)] // Original ctor five owners plus native class/log/source metadata.
    pub fn new(init: Option<&Arc<ShellInit>>, organizer: Option<&Arc<ShellTaskOrganizer>>,
        sync: Arc<SyncTransactionQueue>, recent: Option<Arc<dyn RecentTasks>>,
        decor: Option<Arc<dyn WindowDecor>>, transitions: Arc<transition_class::ClassFields>,
        logging: Arc<ShellProtoLog>, source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new_cyclic(|same| Self { organizer: organizer.map(Arc::downgrade),
            tasks: Mutex::new(BTreeMap::new()), sync, recent, decor, transitions, logging, source,
            same: same.clone() });
        if let Some(init) = init {
            // Original callback retains this component even when the later
            // adding-callback log fails. It holds no ShellInit or Application
            // backedge; organizer is inward Weak, source remains SourceBinding.
            let same = value.clone();
            init.add_init_callback(Runnable::new(move || {
                same.on_init()
            }), TAG)?;
        }
        Ok(value)
    }
    fn on_init(&self) -> Result<(), CallbackFailure> {
        let organizer = self.organizer.as_ref().and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let same = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        organizer.add_listener_for_type(same, &[FULLSCREEN])
    }
    fn log(&self, appeared: bool, id: i32) -> Result<(), CallbackFailure> {
        if !self.logging.task_organizer_enabled()? { return Ok(()); }
        let text: Vec<u16> = id.to_string().encode_utf16().collect();
        self.logging.task_organizer_log(if appeared { 111706912 } else { -2117150342 },
            if appeared { "Fullscreen Task Appeared: #%d" } else { "Fullscreen Task Vanished: #%d" },
            &[Some(&text)])
    }
    fn update_recents(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        if let Some(recent) = &self.recent {
            if info.is_visible() { recent.remove_split_pair(info.task_id())?; }
        }
        Ok(())
    }
    fn appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        let id = info.task_id();
        if lock(&self.tasks).contains_key(&id) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("Task appeared more than once: #{id}").encode_utf16().collect::<Vec<_>>())));
        }
        self.log(true, id)?;
        let position = info.position_in_parent();
        let state = Arc::new(State { info: Mutex::new(info.clone()), leash: leash.cloned() });
        let retired = lock(&self.tasks).insert(id, state);
        drop(retired);
        if self.transitions.enabled()? { return Ok(()); }
        self.update_recents(info)?;
        let mut created = false;
        if let Some(decor) = &self.decor {
            let transaction = Transaction::new()?;
            created = decor.on_task_opening(info, leash, &transaction, &transaction)?;
            transaction.apply()?;
        }
        if !created {
            let info = info.clone();
            let leash = leash.cloned();
            self.sync.run_in_sync(Arc::new(move |transaction: &Transaction| {
                let leash = leash.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !leash.is_valid()? { return Ok(()); }
                transaction.set_window_crop(Some(leash), None)?;
                transaction.set_position(Some(leash), position.x() as f32, position.y() as f32)?;
                transaction.set_alpha(Some(leash), 1.0)?;
                transaction.set_matrix(Some(leash), 1.0, 0.0, 0.0, 1.0)?;
                if info.is_visible() { transaction.show(Some(leash))?; }
                Ok(())
            }))?;
        }
        Ok(())
    }
    fn changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let state = lock(&self.tasks).get(&info.task_id()).cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old = lock(&state.info).clone();
        let old_position = old.position_in_parent();
        let old_visible = old.is_visible();
        drop(old);
        if let Some(decor) = &self.decor { decor.on_task_info_changed(info)?; }
        let retired = std::mem::replace(&mut *lock(&state.info), info.clone());
        drop(retired);
        if self.transitions.enabled()? { return Ok(()); }
        self.update_recents(info)?;
        let current = lock(&state.info).clone();
        let position = current.position_in_parent();
        let changed = !old_position.equals(Some(&position));
        let became_visible = !old_visible && current.is_visible();
        drop(current);
        if became_visible || changed {
            self.sync.run_in_sync(Arc::new(move |transaction: &Transaction| {
                let leash = state.leash.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !leash.is_valid()? { return Ok(()); }
                if became_visible { transaction.show(Some(leash))?; }
                transaction.set_position(Some(leash), position.x() as f32, position.y() as f32)
            }))?;
        }
        Ok(())
    }
    fn vanished(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        self.log(false, info.task_id())?;
        let retired = lock(&self.tasks).remove(&info.task_id());
        drop(retired);
        if self.transitions.enabled()? { return Ok(()); }
        if let Some(decor) = &self.decor { decor.destroy_window_decoration(info)?; }
        Ok(())
    }
    fn invoke(&self, body: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let _source = self.source.rooted().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "FullscreenTaskListener source retired")))?;
        body()
    }
}
impl TaskListener for FullscreenTaskListener {
    fn on_task_appeared(&self, info: &TaskInfo, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        self.invoke(|| self.appeared(info, leash))
    }
    fn on_task_info_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.invoke(|| self.changed(info)) }
    fn on_task_vanished(&self, info: &TaskInfo) -> Result<(), CallbackFailure> { self.invoke(|| self.vanished(info)) }
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok("FullscreenTaskListener:TASK_LISTENER_TYPE_FULLSCREEN".encode_utf16().collect())
    }
    fn dump(&self, writer: &PrintWriter<'_>, prefix: &str) -> Result<(), CallbackFailure> {
        let mut first: Vec<u16> = prefix.encode_utf16().collect(); first.extend(self.object_to_string()?);
        writer.println(Some(&first))?;
        let count = lock(&self.tasks).len();
        writer.println(Some(&format!("{prefix}  {count} Tasks").encode_utf16().collect::<Vec<_>>()))
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
