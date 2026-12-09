// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CacheDataUpdatedTask OP_CACHE_UPDATE and BaseModelUpdateTask binding.
//! It receives the same updated-package set and the same WorkspaceItemInfo rows.
use super::{all_apps_list::AllAppsList,data::item_info_ref::ItemInfoRef};
use crate::{icons::icon_cache_update_handler::UpdatedPackages,launcher_model::LauncherModel};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub(crate) struct CacheDataUpdatedTask{pub(crate) user:i32,pub(crate) packages:UpdatedPackages}
impl CacheDataUpdatedTask{
    pub(crate) fn execute(&self,model:&Arc<LauncherModel>)->Result<(),CallbackFailure>{
        let app=model.original_app()?;
        let data=model.data_model();
        let cache=app.icon_cache();
        let mut updated=Vec::new();
        {
            let _monitor=data.monitor.enter();
            data.for_all_workspace_item_infos(self.user,|item|{
                let row=ItemInfoRef::Workspace(item.clone());
                let component=row.target_component()?;
                if row.read(|item|item.item_type)==crate::launcher_settings::ITEM_TYPE_APPLICATION{
                    if let Some(component)=component{
                        let package=component.package_name()?;
                        if self.packages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&package){
                            let bitmap=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.bitmap.clone();
                            let low_res=bitmap.is_low_res()?;
                            cache.get_title_and_icon(&row,low_res)?;
                            updated.push(row);
                        }
                    }
                }
                Ok(())
            })?;
            AllAppsList::update_icons_and_labels(model.all_apps(),&self.packages,self.user)?;
        }
        let workspace=updated.iter().filter(|item|item.id()!=super::data::item_info::NO_ID)
            .cloned().collect::<Vec<_>>();
        if !workspace.is_empty(){
            model.schedule_callback_task(Arc::new(move|callback|callback.bind_workspace_items_changed(&workspace)))?;
        }
        let mut containers=Vec::new();
        for item in &updated{
            let container=item.read(|item|item.container);
            if !containers.contains(&container){containers.push(container);}
        }
        for container in containers{
            let extra=data.state().extra_items.get(&container).cloned();
            if let Some(extra)=extra{
                model.schedule_callback_task(Arc::new(move|callback|callback.bind_extra_container_items(&extra)))?;
            }
        }
        bind_applications_if_needed(model)
    }
}
pub(crate) fn bind_applications_if_needed(model:&Arc<LauncherModel>)->Result<(),CallbackFailure>{
    let changed=model.all_apps().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_and_reset_change_flag();
    if !changed{return Ok(());}
    let rows:super::bg_data_model::AppInfoArray=AllAppsList::copy_data(model.all_apps())?.into();
    let flags=model.all_apps().lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags();
    let packages=super::bg_data_model::collect_app_uids(&rows)?;
    model.schedule_callback_task(Arc::new(move|callback|callback.bind_all_applications(&rows,flags,&packages)))
}
