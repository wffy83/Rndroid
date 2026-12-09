// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RootTaskInfo's producer on the actual WMS Task, not an ATMS/PiP shadow.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_activity_task_manager_framework::root_task_info::RootTaskInfo;
impl Task{
    pub(in crate::window_manager) fn root_info(self:&Arc<Self>)->Result<Arc<RootTaskInfo>,CallbackFailure>{
        let mut base=self.get_task_info()?;
        let position=match self.display_content_for_info().map_err(task_boundary)?{
            None=>-1,Some(display)=>display.root_tasks_top_down()?.into_iter().rev().position(|task|Arc::ptr_eq(&task,self))
                .map_or(-1,|position|position as i32),
        };
        let visible=self.get_visibility(None)?!=TaskFragmentVisibility::Invisible;
        let bounds=self.bounds_for_metrics()?;
        fn count(task:&Arc<Task>)->Result<usize,CallbackFailure>{
            let children=task.task_children_top_down().map_err(task_boundary)?;
            if children.is_empty(){Ok(1)}else{let mut total=0usize;for child in children{total=total.checked_add(count(&child)?).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;}Ok(total)}
        }
        let n=count(self)?;
        fn reserved<T>(n:usize)->Result<Vec<T>,CallbackFailure>{let mut array=Vec::new();array.try_reserve_exact(n).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;Ok(array)}
        let mut ids=reserved(n)?;let mut names=reserved(n)?;let mut rectangles=reserved(n)?;let mut users=reserved(n)?;
        fn visit(task:&Arc<Task>,ids:&mut Vec<i32>,names:&mut Vec<Option<Vec<u16>>>,rects:&mut Vec<Option<native_framework::native_rect::Rect>>,users:&mut Vec<i32>)
            ->Result<(),CallbackFailure>{
            let children=task.task_children_top_down().map_err(task_boundary)?;
            if !children.is_empty(){for child in children.into_iter().rev(){visit(&child,ids,names,rects,users)?;}return Ok(());}
            let (id,user,orig,real)={let fields=task.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let fields=fields.as_ref().ok_or_else(||task_boundary("leaf Task fields not assigned"))?;
                (fields.id,fields.user_id,fields.orig_activity.clone(),fields.real_activity.clone())};
            ids.push(id);
            let name=match orig.or(real){Some(component)=>component.flatten_to_string(),None=>match task.top_non_finishing_activity()?{
                Some(activity)=>activity.component_for_info().map_err(task_boundary)?.package_name().to_owned(),None=>"unknown".to_owned()}};
            names.push(Some(name.to_utf16_vec()));
            // Same attached task found by original anyTaskForId. Permission is
            // still rechecked and identity/global-monitor nesting is preserved.
            let atm=task.atm.upgrade().ok_or_else(||task_boundary("leaf Task ATMS released"))?;
            atm.enforce_task_permission("getTaskBounds()")?;
            let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
            let rectangle=atm.window_manager_global_lock().with_lock(||{
                if task.parent_for_ordering().is_some(){task.bounds_for_metrics()}else{
                    Ok(task.last_non_fullscreen_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or_default())}
            })?;
            rects.push(Some(rectangle));users.push(user);Ok(())
        }
        visit(self,&mut ids,&mut names,&mut rectangles,&mut users)?;
        let top=self.top_running_activity_for_launch(false)?.map(|activity|
            activity.intent_component()).transpose()?;
        Arc::get_mut(&mut base).ok_or_else(||task_boundary("new TaskInfo unexpectedly escaped before RootTaskInfo fill"))?.top_activity=top.flatten();
        Ok(Arc::new(RootTaskInfo{base,bounds,child_task_ids:ids,child_task_names:names,child_task_bounds:rectangles,
            child_task_user_ids:users,visible,position}))
    }
}
