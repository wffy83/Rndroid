// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Root reverse-z display/child-before-parent TDA query, stopping at first task.
use super::*;
use native_framework::native_activity_task_manager_framework::root_task_info::RootTaskInfo;
impl RootWindowContainer{
    pub(in crate::window_manager) fn query_root_task_info(&self,mode:i32,kind:i32)->Result<Option<Arc<RootTaskInfo>>,CallbackFailure>{
        fn visit(child:Arc<dyn crate::window_manager::display_area::DisplayAreaObject>,mode:i32,kind:i32)->Result<Option<Arc<crate::window_manager::task::Task>>,CallbackFailure>{
            // DisplayContent.getItemFromTaskDisplayAreas traverses TDAs, not
            // the Task subtrees (which would duplicate the parent cache).
            if child.clone().as_task().is_some(){return Ok(None);}
            let count=child.animation_children()?.len();
            for at in (0..count).rev(){
                let next=child.animation_children()?.get(at).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if let Some(task)=visit(next,mode,kind)?{return Ok(Some(task));}
            }
            if let Some(area)=child.as_task_display_area(){area.root_task_for_info(mode,kind)}else{Ok(None)}
        }
        let count=self.display_child_count_for_placement()?;
        for at in (0..count).rev(){
            let display=self.display_child_for_surface_recovery(at)?.display_content();
            let count=display.policy_area_child_snapshot().len();
            for index in (0..count).rev(){
                let child=display.policy_area_child_snapshot().get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                if let Some(task)=visit(child,mode,kind)?{return task.root_info().map(Some);}
            }
        }
        Ok(None)
    }
}
