// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original keyboard split controller's construction and explicit onDestroy.
//! Native lifetime difference: retire this controller's DeviceState registrations
//! after the original observer cleanup; AOSP14 omits this explicit destroy.
use super::split_select_state_controller::SplitSelectStateController;
use crate::{launcher::Launcher, quickstep::{overview_component_observer::OverviewComponentObserver,
    recents_animation_device_state::RecentsAnimationDeviceState}};
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use std::{rc::{Rc, Weak}, sync::Arc};

pub struct SplitWithKeyboardShortcutController {
    launcher: Weak<Launcher>,
    launcher_source: ActivitySource,
    controller: Rc<SplitSelectStateController>,
    observer: Arc<OverviewComponentObserver>,
    split_placeholder_size: i32,
    split_placeholder_inset: i32,
}
impl SplitWithKeyboardShortcutController {
    pub fn new(launcher: &Rc<Launcher>, controller: &Rc<SplitSelectStateController>)
        -> Result<Rc<Self>, CallbackFailure> {
        let launcher_source = launcher.activity_source()?;
        let controller = controller.clone();
        // These are two original virtual getApplicationContext call sites, not
        // a value synthesized from the first result or a cached getter bypass.
        let application = launcher.base.application_context()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = application.into_inward(&crate::image::class_fields()?.application_source_binding()?)?;
        let device_state = RecentsAnimationDeviceState::new(context, false)?;
        let application = launcher.base.application_context()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = application.into_inward(&crate::image::class_fields()?.application_source_binding()?)?;
        let observer = OverviewComponentObserver::new(context, device_state.clone())?;
        let split_placeholder_size = launcher.resources()?.dimension(crate::r::DIMEN_SPLIT_PLACEHOLDER_SIZE)
            .map_err(|error|error.into_callback_failure())?;
        let split_placeholder_inset = launcher.resources()?.dimension(crate::r::DIMEN_SPLIT_PLACEHOLDER_INSET)
            .map_err(|error|error.into_callback_failure())?;
        let this = Rc::new(Self { launcher: Rc::downgrade(launcher), launcher_source,
            controller, observer, split_placeholder_size, split_placeholder_inset });
        drop(device_state);
        Ok(this)
    }
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.observer.on_destroy()?;
        self.observer.device_state().destroy()
    }
}
