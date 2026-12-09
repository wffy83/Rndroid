// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SplitToWorkspaceController's unconditional cold constructor.
//! Drag/drop and split launch remain separate, unreached operations.
use super::split_select_state_controller::SplitSelectStateController;
use crate::{device_profile::DeviceProfile, launcher::Launcher};
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use native_view_client::View;
use std::{rc::{Rc, Weak}, sync::Arc};

pub struct SplitToWorkspaceController {
    launcher: Weak<Launcher>,
    launcher_source: ActivitySource,
    device_profile: Arc<DeviceProfile>,
    controller: Rc<SplitSelectStateController>,
    half_divider_size: i32,
}
impl SplitToWorkspaceController {
    pub fn new(launcher: &Rc<Launcher>, controller: &Rc<SplitSelectStateController>)
        -> Result<Rc<Self>, CallbackFailure> {
        // Original stores mLauncher, then reads that same Launcher's current DP,
        // stores mController, and only then evaluates its Resources expression.
        let launcher_source = launcher.activity_source()?;
        let device_profile = launcher.device_profile()?;
        let controller = controller.clone();
        let half_divider_size = launcher.resources()?.dimension(
            crate::r::DIMEN_MULTI_WINDOW_TASK_DIVIDER_SIZE)
            .map_err(|error|error.into_callback_failure())? / 2;
        Ok(Rc::new(Self { launcher: Rc::downgrade(launcher), launcher_source,
            device_profile, controller, half_divider_size }))
    }

    pub(crate) unsafe fn handle_second_app_selection(&self, view: &View)
        -> Result<bool, CallbackFailure> {
        use crate::config::feature_flags::FeatureFlags;
        use crate::model::data::item_info_ref::ItemInfoRef;

        let _activity_source = self.launcher_source.rooted()?;
        let launcher = self.launcher.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = launcher.application_context();
        if (!FeatureFlags::enable_split_from_fullscreen_shortcut(context)?
            && !FeatureFlags::enable_split_from_workspace_to_workspace(context)?)
            || !self.controller.is_split_select_active()? {
            return Ok(false);
        }
        let Some(tag) = view.tag()? else { return Ok(false); };
        match crate::model_item_tag::read(&tag) {
            Some(ItemInfoRef::Workspace(_) | ItemInfoRef::App(_)) => {
                Err(crate::boundary("Active split selection needs the second app's confirmation animation"))
            }
            _ => Ok(false),
        }
    }
}
