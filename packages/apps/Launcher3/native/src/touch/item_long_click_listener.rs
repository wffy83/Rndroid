// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Workspace and All Apps entry points for starting a shortcut drag.
use crate::{launcher::Launcher, launcher_state::LauncherState, launcher_settings::ITEM_TYPE_APPLICATION,
    model::data::{item_info_ref::ItemInfoRef, workspace_item_info::WorkspaceItemInfo}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{LongClickAction, ScopedViewResult};
use std::{rc::Rc, sync::{Arc, Mutex, PoisonError}};

pub struct ItemLongClickListener {
    workspace: bool,
}

impl ItemLongClickListener {
    pub fn new_workspace() -> Arc<Self> { Arc::new(Self { workspace: true }) }
    pub fn new_all_apps() -> Arc<Self> { Arc::new(Self { workspace: false }) }

}

impl LongClickAction for ItemLongClickListener {
    fn long_click(&self, view: &ScopedViewResult<'_>) -> Result<bool, CallbackFailure> {
        let Some(activity) = Launcher::created_activity()? else { return Ok(false); };
        unsafe { activity.with_activity(|launcher| {
            let owner = launcher.same_instance()?;
            let context = view.view().context()?;
            let launcher = crate::views::activity_context::lookup_launcher(Some(&context), &Rc::downgrade(&owner))?;
            let controller = launcher.drag_controller()?;
            let state = launcher.state_manager()?.state();
            if launcher.is_workspace_loading() || controller.is_dragging()
                || launcher.workspace()?.acquire(&view.view().owner())?.fields().is_switching_state()
                || (self.workspace && state != LauncherState::Normal)
                || (!self.workspace && state != LauncherState::AllApps)
            {
                return Ok(false);
            }
            let Some(tag) = view.view().tag()? else { return Ok(false); };
            let item = match crate::model_item_tag::read(&tag) {
                Some(ItemInfoRef::Workspace(item)) if self.workspace => item,
                Some(ItemInfoRef::App(app)) if !self.workspace => {
                    let app = app.lock().unwrap_or_else(PoisonError::into_inner);
                    Arc::new(Mutex::new(WorkspaceItemInfo::from_app(&app)?))
                }
                _ => return Ok(false),
            };
            {
                let info = item.lock().unwrap_or_else(PoisonError::into_inner);
                if info.icon_info.info.item_type != ITEM_TYPE_APPLICATION
                    || info.icon_info.info.span_x != 1 || info.icon_info.info.span_y != 1
                {
                    return Ok(false);
                }
            }
            controller.begin_shortcut_drag(view, item, !self.workspace)
        }) }
    }
}
