// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SearchTransitionController cold object. Keeping its real nullable
//! animator and progress is essential to the original no-transition short circuit.
use super::launcher_all_apps_container_view::LauncherAllAppsContainerView;
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewWeak;
use std::cell::{Cell, RefCell};
pub struct SearchTransitionController {
    _all_apps: ViewWeak<LauncherAllAppsContainerView>,
    animator: RefCell<Option<native_value_animator_client::ObjectAnimator>>,
    progress: Cell<f32>, skip_next: Cell<bool>,
}
impl SearchTransitionController {
    pub fn new(all_apps: ViewWeak<LauncherAllAppsContainerView>) -> Self {
        Self { _all_apps: all_apps, animator: RefCell::new(None), progress: Cell::new(1.0), skip_next: Cell::new(false) }
    }
    pub fn is_running(&self) -> bool { self.animator.borrow().is_some() }
    pub fn search_to_az_progress(&self) -> f32 { self.progress.get() }
    pub fn set_skip_next_animation_within_all_apps(&self) { self.skip_next.set(true); }
    pub fn require_active_transition(&self) -> Result<(), CallbackFailure> {
        Err(crate::boundary("positive AllApps search transition is outside first cold normal state"))
    }
}
