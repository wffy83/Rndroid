// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original FreeformTaskListener construction and guarded registration.
use crate::{
    desktop_mode_status,
    fullscreen_task_listener::WindowDecor,
    handler_executor::Runnable,
    recent_tasks_controller::DesktopModeTaskRepository,
    shell_init::ShellInit,
    shell_task_organizer::{FocusListener, ShellTaskOrganizer, TaskListener},
};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::SurfaceControl;
use native_task_organizer_sdk::TaskInfo;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
};

const TAG: &str = "FreeformTaskListener";
const FREEFORM: i32 = -3;
struct State {
    _info: TaskInfo,
    _leash: Option<SurfaceControl>,
}
/// Actual original listener and initial empty task map, not a successful
/// replacement for future Freeform task/decoration operations.
pub struct FreeformTaskListener {
    organizer: Weak<ShellTaskOrganizer>,
    _desktop_repository: Option<Arc<dyn DesktopModeTaskRepository>>,
    _window_decor: Arc<dyn WindowDecor>,
    _tasks: Mutex<BTreeMap<i32, State>>,
    desktop_classes: Arc<desktop_mode_status::ClassFields>,
}
impl FreeformTaskListener {
    /// Original optional ShellInit controls callback registration, not the
    /// existence of this object. Desktop Optional comes from the actual provider.
    pub fn new(
        shell_init: Option<&ShellInit>,
        organizer: &Arc<ShellTaskOrganizer>,
        desktop_repository: Option<Arc<dyn DesktopModeTaskRepository>>,
        window_decor: Arc<dyn WindowDecor>,
        desktop_classes: Arc<desktop_mode_status::ClassFields>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            organizer: Arc::downgrade(organizer),
            _desktop_repository: desktop_repository,
            _window_decor: window_decor,
            _tasks: Mutex::new(BTreeMap::new()),
            desktop_classes,
        });
        if let Some(shell_init) = shell_init {
            let same = owner.clone();
            shell_init.add_init_callback(Runnable::new(move || same.on_init()), TAG)?;
        }
        Ok(owner)
    }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let organizer = self.organizer.upgrade().ok_or_else(retired)?;
        organizer.add_listener_for_type(self.clone(), &[FREEFORM])?;
        if self.desktop_classes.is_any_enabled()? {
            organizer.add_focus_listener(self.clone())?;
        }
        Ok(())
    }
    fn future_task(&self) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "NativeDiagnostic: Freeform task/decoration lifecycle is not migrated",
        )))
    }
}
impl TaskListener for FreeformTaskListener {
    fn on_task_appeared(
        &self,
        _info: &TaskInfo,
        _leash: Option<&SurfaceControl>,
    ) -> Result<(), CallbackFailure> {
        self.future_task()
    }
    fn on_task_info_changed(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> {
        self.future_task()
    }
    fn on_task_vanished(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> {
        self.future_task()
    }
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(TAG.encode_utf16().collect())
    }
}
impl FocusListener for FreeformTaskListener {
    fn on_focus_changed(&self, _info: &TaskInfo) -> Result<(), CallbackFailure> {
        self.future_task()
    }
    // Native Object identity belongs to this actual stable Arc allocation,
    // not a trait vtable, Binder, transient outward view or product constant.
    fn identity_hash_code(&self) -> i32 {
        self as *const Self as usize as i32
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original Freeform listener graph was retired",
    ))
}
