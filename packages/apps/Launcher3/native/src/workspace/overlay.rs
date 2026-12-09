// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherOverlayCallbacks and the original live indexed dispatch.
//! The Launcher taskbar overlay is owned by the list. A DragLayer callback is an
//! ancestor of this Workspace: the original strong edge (closed by GC in Java)
//! would keep DragLayer's fields and everything they reach alive, so that entry
//! holds the DragLayer class weakly and is skipped once DragLayer is released.
use super::Workspace;
use crate::{dragndrop::drag_layer::DragLayer, launcher::TaskbarOverlay};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewResult, ViewWeak};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
enum OverlayCallback {
    Taskbar(Rc<TaskbarOverlay>),
    DragLayer(ViewWeak<DragLayer>),
}

pub(super) struct OverlayCallbacks {
    values: RefCell<Vec<OverlayCallback>>,
}

impl OverlayCallbacks {
    pub fn new() -> Self { Self { values: RefCell::new(Vec::new()) } }

    fn add(&self, value: OverlayCallback) -> Result<(), CallbackFailure> {
        let mut entries = self.values.borrow_mut();
        entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        entries.push(value);
        Ok(())
    }

    fn remove_drag_layer(&self, actual: usize) -> Result<(), CallbackFailure> {
        let removed = {
            let mut entries = self.values.borrow_mut();
            entries.iter().position(|entry| matches!(entry, OverlayCallback::DragLayer(callback)
                if callback.identity() == actual))
                .map(|index| entries.remove(index))
        };
        drop(removed);
        Ok(())
    }

    fn dispatch(value: OverlayCallback, progress: f32) -> Result<(), CallbackFailure> {
        match value {
            OverlayCallback::Taskbar(callback) => callback.progress(progress),
            OverlayCallback::DragLayer(callback) => {
                if !callback.is_alive() { return Ok(()); }
                let view = callback.rooted()?;
                let declared = crate::dragndrop::drag_layer::CLASS.borrow(&view)?
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                declared.fields().on_overlay_scroll_changed(declared.view(), progress)
            }
        }
    }

    fn notify(&self, progress: impl Fn() -> f32) -> Result<(), CallbackFailure> {
        let count = self.values.borrow().len();
        for index in 0..count {
            let (entry, size) = {
                let entries = self.values.borrow();
                (entries.get(index).cloned(), entries.len())
            };
            let callback = entry.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index {index} out of bounds for length {size}")
                    .encode_utf16().collect::<Vec<_>>(),
            )))?;
            Self::dispatch(callback, progress())?;
        }
        Ok(())
    }
}
impl Workspace{
    pub(crate) fn add_taskbar_overlay_callback(&self, callback: &Rc<TaskbarOverlay>) -> Result<(), CallbackFailure> {
        self.overlay_callbacks()?.add(OverlayCallback::Taskbar(callback.clone()))?;
        callback.progress(self.overlay_progress.get())
    }
    pub(crate) fn is_overlay_shown(&self)->bool{self.overlay_shown.get()}
    fn overlay_callbacks(&self)->Result<Rc<OverlayCallbacks>,CallbackFailure>{
        self.overlay_callbacks.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Adds the actual DragLayer and delivers the original immediate callback.
    pub(crate) fn add_overlay_callback(&self,callback:&ViewResult)->Result<(),CallbackFailure>{
        let callbacks=self.overlay_callbacks()?;
        let declared = crate::dragndrop::drag_layer::CLASS.borrow(callback)?
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        callbacks.add(OverlayCallback::DragLayer(declared.downgrade()?))?;
        declared.fields().on_overlay_scroll_changed(declared.view(), self.overlay_progress.get())
    }
    pub(crate) fn remove_overlay_callback(&self,callback:&ViewResult)->Result<(),CallbackFailure>{
        let callbacks=self.overlay_callbacks()?;
        let declared = crate::dragndrop::drag_layer::CLASS.borrow(callback)?
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        callbacks.remove_drag_layer(declared.member().identity())
    }
    pub(crate) fn notify_overlay_scroll_changed(&self)->Result<(),CallbackFailure>{
        self.overlay_callbacks()?.notify(||self.overlay_progress.get())
    }
}
