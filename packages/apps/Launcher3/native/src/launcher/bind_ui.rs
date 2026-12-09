// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Real model→Launcher bind calls. Nothing here produces a substitute model,
//! marks an unbound workspace loaded, or executes deferred binds before draw.
use super::Launcher;
use crate::{model::{bg_data_model::{FixedContainerItems,PackageUserToUidMap},
    string_cache::StringCache},
    util::{int_set::IntSet,trace_helper},workspace::pages::screen_pair};
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::Ordering;

impl Launcher {
    pub fn start_binding(&self)->Result<(),CallbackFailure>{
        trace_helper::begin_section("startBinding",0);
        self.close_open_floating_views(true,
            crate::abstract_floating_view::TYPE_ALL&!crate::abstract_floating_view::TYPE_REBIND_SAFE)?;
        self.binding_fields.workspace_loading.store(true,Ordering::SeqCst);
        self.drag_controller()?.cancel_drag()?;
        unsafe{
            {
                let workspace = self.workspace()?.acquire_on_owner()?;
                workspace.fields().clear_drop_targets(workspace.view())?;
            }
            {
                let workspace = self.workspace()?.acquire_on_owner()?;
                workspace.fields().remove_all_workspace_screens(workspace.view())?;
            }
            self.app_widget_holder()?.clear_views()?;
            if let Some(hotseat)=self.hotseat(){
                let vertical=self.device_profile()?.is_vertical_bar_layout();
                let hotseat = hotseat.acquire_on_owner()?;
                hotseat.fields().reset_layout(hotseat.view(), vertical)?;
            }
        }
        // The original has no finally here. Failure above does not end this
        // section, restore screens, or clear the workspace-loading field.
        trace_helper::end_section();Ok(())
    }

    pub fn bind_screens(&self,ordered:&[i32])->Result<(),CallbackFailure>{
        let mut ordered=ordered.to_vec();
        // This product's original src_build_config QSB_ON_FIRST_SCREEN=true;
        // it is not a DeviceConfig release flag or a guessed runtime grid.
        if ordered.first().copied()!=Some(0){
            if let Some(index)=ordered.iter().position(|id|*id==0){ordered.remove(index);}
            ordered.insert(0,0);
        }
        self.bind_add_screens(&ordered)?;
        let workspace = self.workspace()?.acquire_on_owner()?;
        workspace.fields().unlock_wallpaper_from_default_page_on_next_layout(workspace.view())
    }
    fn bind_add_screens(&self,ordered:&[i32])->Result<(),CallbackFailure>{
        let ordered=if self.device_profile()?.is_two_panels{
            let mut ids=IntSet::new();
            for id in ordered{ids.add(*id);}
            for id in ordered{ids.add(screen_pair(*id));}
            ids.values().to_vec()
        }else{ordered.to_vec()};
        for id in ordered{
            // QSB's pinned page was created by setupViews and is retained by
            // removeAllWorkspaceScreens, at its original creation call site.
            if id==0{continue;}
            let workspace = self.workspace()?.acquire_on_owner()?;
            unsafe { workspace.fields().insert_new_workspace_screen_before_empty_screen(workspace.view(), id) }?;
        }
        Ok(())
    }

    pub fn finish_binding_items(&self,pages:&IntSet)->Result<(),CallbackFailure>{
        trace_helper::begin_section("finishBindingItems",0);
        {
            let workspace = self.workspace()?.acquire_on_owner()?;
            workspace.fields().restore_instance_state_for_remaining_pages(workspace.view())?;
        }
        self.binding_fields.workspace_loading.store(false,Ordering::SeqCst);
        let pending=self.pending_activity_result.borrow().clone();
        if let Some(pending)=pending{
            self.handle_activity_result(pending.request_code,pending.result_code,pending.data.as_ref())?;
            let retired=self.pending_activity_result.borrow_mut().take();drop(retired);
        }
        let current=if let Some(first)=pages.values().first(){
            self.workspace()?.acquire_on_owner()?.fields().page_index_for_screen_id(*first)?
        }else{-1};
        {
            let workspace = self.workspace()?.acquire_on_owner()?;
            workspace.fields().set_current_page(workspace.view(), current, current)?;
        }
        *self.binding_fields.pages_to_bind_synchronously.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)=IntSet::new();
        let grid=self.device_profile()?.invariant_profile()?.fields();
        self.view_cache.set_cache_size(crate::r::LAYOUT_FOLDER_APPLICATION,
            grid.num_folder_columns.wrapping_mul(grid.num_folder_rows))?;
        self.view_cache.set_cache_size(crate::r::LAYOUT_FOLDER_PAGE,2)?;
        trace_helper::end_section();
        unsafe{
            {
                let workspace = self.workspace()?.acquire_on_owner()?;
                workspace.fields().remove_extra_empty_screen(workspace.view(), true)?;
            }
            let _same_instance=crate::model::wellbeing_model::WellbeingModel::get(&self.base.constructor_context()?)?;
        }Ok(())
    }

    pub fn bind_all_applications(&self,apps:&crate::model::bg_data_model::AppInfoArray,flags:i32,
        uids:&PackageUserToUidMap)->Result<(),CallbackFailure>{
        // Preconditions.assertUIThread is guarded by the actual original
        // IS_STUDIO_BUILD=false product constant. Its method performs no work.
        self.apps_view()?.acquire_on_owner()?.fields().apps_store()?.set_apps(apps, flags, uids)?;
        self.dismiss_invalid_popup()?;
        native_trace_client::async_trace_end(1<<12,Some("DisplayAllApps"),0);
        Ok(())
    }
    pub fn bind_string_cache(&self,cache:StringCache)->Result<(),CallbackFailure>{
        self.binding_fields.bind_string_cache(cache);Ok(())
    }
    pub fn bind_all_widgets(&self,widgets:&crate::model::widgets_model::WidgetsList)->Result<(),CallbackFailure>{
        self.popup_data_provider()?.set_all_widgets(widgets)
    }
    pub fn bind_deep_shortcut_map(&self,shortcuts:&crate::model::bg_data_model::DeepShortcutMap)->Result<(),CallbackFailure>{
        self.popup_data_provider()?.set_deep_shortcut_map(shortcuts)
    }
    pub fn bind_extra_container_items(&self,item:&FixedContainerItems)->Result<(),CallbackFailure>{
        match item.container_id{
            -102=>{
                let retired=self.all_apps_predictions.replace(Some(item.clone()));drop(retired);
                let apps = self.apps_view()?.acquire_on_owner()?;
                let row = apps.fields().prediction_row(apps.view())?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.acquire(&apps.view().owner())?;
                unsafe { row.fields().set_predicted_apps(&item.items) }?;
            },
            // The original MAIN bind callback retains this same Launcher/source;
            // the controller's declaring fields cover its inherited View operations.
            -103=>self.hotseat_prediction_controller()?.set_predicted_items(item)?,
            -111=>self.popup_data_provider()?.set_recommended_widgets(&item.items)?,
            _=>{},
        }
        Ok(())
    }
}
