// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Launcher callbacks used by BubbleTextView's real cache rebind.
use super::Launcher;
use crate::model::data::item_info_ref::ItemInfoRef;
use native_handler_runtime::CallbackFailure;
impl Launcher{
    pub(crate) unsafe fn update_notification_dots(&self,updated:&dyn Fn(&crate::model::bg_data_model::PackageUserKey)
        ->Result<bool,CallbackFailure>)->Result<(),CallbackFailure>{
        {
            let workspace = self.workspace()?.acquire_on_owner()?;
            unsafe { workspace.fields().update_notification_dots(workspace.view(), updated) }?;
        }
        self.apps_view()?.acquire_on_owner()?.fields().apps_store()?.update_notification_dots(updated)
    }
    pub(crate) fn invalidate_parent(&self,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        if info.read(|info|info.container)>=0{
            return Err(super::super::boundary("selected folder-preview parent invalidation is not paired"));
        }
        Ok(())
    }
}
