// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/windowdecor/CaptionWindowDecorViewModel.java
// Copyright (C) 2023 The Android Open Source Project

//! Original CaptionWindowDecorViewModel constructor and current Fullscreen Task callbacks.
//! A positive decoration allocation remains an explicit unpaired UI entry, never false/None.
use crate::{display_controller::DisplayController, fullscreen_task_listener::WindowDecor,
    shell_task_organizer::ShellTaskOrganizer, sync_transaction_queue::SyncTransactionQueue,
    task_operations::{FreeformTaskTransitionStarter, TaskOperations}, transition_class};
use native_application_client::InwardApplicationContext;
use native_choreographer_client::Choreographer;
use native_handler_runtime::{CallbackFailure, Handler};
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_task_organizer_sdk::TaskInfo;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, Weak}};

// Only the actual CaptionWindowDecoration can populate this original map.
// This reached-owner interface is not a fabricated decoration implementation.
trait CaptionWindowDecoration: Send + Sync {
    fn close(&self) -> Result<(), CallbackFailure>;
}
/// Original six component dependencies, TaskOperations nullable field and SparseArray.
/// Inward organizer breaks only the original organizer->listener->view-model backedge.
pub struct CaptionWindowDecorViewModel {
    #[allow(dead_code)]
    context: InwardApplicationContext,
    #[allow(dead_code)]
    main_handler: Handler,
    #[allow(dead_code)]
    main_choreographer: Choreographer,
    #[allow(dead_code)]
    organizer: Weak<ShellTaskOrganizer>,
    #[allow(dead_code)]
    display: Arc<DisplayController>,
    sync: Arc<SyncTransactionQueue>,
    operations: Mutex<Option<TaskOperations>>,
    decorations: Mutex<BTreeMap<i32, Arc<dyn CaptionWindowDecoration>>>,
}
impl CaptionWindowDecorViewModel {
    /// Original constructor, plus Transitions class-cohort metadata.
    /// Providers must be the original same GlobalRoot/WMRoot values, not reconstructed owners.
    pub fn new(context: InwardApplicationContext, main_handler: Handler,
        main_choreographer: Choreographer, organizer: &Arc<ShellTaskOrganizer>,
        display: Arc<DisplayController>, sync: Arc<SyncTransactionQueue>,
        transitions: &transition_class::ClassFields)
        -> Result<Arc<Self>, CallbackFailure> {
        // Original field initializer precedes constructor-body assignments and flag read.
        let value = Arc::new(Self { context, main_handler, main_choreographer,
            organizer: Arc::downgrade(organizer), display, sync,
            operations: Mutex::new(None), decorations: Mutex::new(BTreeMap::new()) });
        if !transitions.enabled()? {
            *lock(&value.operations) = Some(TaskOperations::new(None,
                value.context.clone(), value.sync.clone()));
        }
        Ok(value)
    }
    /// Original setter creates another TaskOperations with the actual supplied starter.
    /// It performs no task mutation, feature query or extra transaction at construction.
    pub fn set_freeform_task_transition_starter(&self, starter: Option<Arc<dyn FreeformTaskTransitionStarter>>) {
        let retired = lock(&self.operations).replace(TaskOperations::new(starter,
            self.context.clone(), self.sync.clone()));
        drop(retired);
    }
    fn should_show_window_decor(info: &TaskInfo) -> bool {
        info.windowing_mode() == 5 || (info.activity_type() == 1 && info.display_windowing_mode() == 5)
    }
    fn create_window_decoration(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let old = lock(&self.decorations).get(&info.task_id()).cloned();
        if let Some(old) = old { old.close()?; }
        // Original next operation is new CaptionWindowDecoration with these same
        // eight owners/arguments. Its UI/relayout/drag graph is not implemented;
        // never acknowledge the positive predicate or insert a bare decoration.
        Err(unpaired("CaptionWindowDecoration constructor/relayout/drag UI is not paired"))
    }
}
impl WindowDecor for CaptionWindowDecorViewModel {
    fn on_task_opening(&self, info: &TaskInfo, _leash: Option<&SurfaceControl>,
        _start: &Transaction, _finish: &Transaction) -> Result<bool, CallbackFailure> {
        if !Self::should_show_window_decor(info) { return Ok(false); }
        self.create_window_decoration(info)?;
        Ok(true)
    }
    fn on_task_info_changed(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let decoration = lock(&self.decorations).get(&info.task_id()).cloned();
        let Some(_decoration) = decoration else { return Ok(()); };
        Err(unpaired("CaptionWindowDecoration relayout and original caption-color read are not paired"))
    }
    fn destroy_window_decoration(&self, info: &TaskInfo) -> Result<(), CallbackFailure> {
        let decoration = lock(&self.decorations).remove(&info.task_id());
        if let Some(decoration) = decoration { decoration.close()?; }
        Ok(())
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
