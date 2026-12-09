// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/DisplayArea.java
// Copyright (C) 2020 The Android Open Source Project

//! Original DisplayArea/TaskDisplayArea dump over their actual same fields.
use super::*;
use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line,line_prefix_str};
use native_framework::native_fast_print_writer::FastPrintWriter;
fn labelled_line(writer:&FastPrintWriter<'_>,prefix:&[u16],label:&str,value:&[u16])->Result<(),CallbackFailure>{
    let mut text=prefix.to_vec();text.extend(label.encode_utf16());text.extend_from_slice(value);line(writer,&text)
}
fn child_name(writer:&FastPrintWriter<'_>,prefix:&[u16],name:&[u16])->Result<(),CallbackFailure>{
    let mut text=prefix.to_vec();text.extend("* ".encode_utf16());text.extend_from_slice(name);print(writer,&text)
}
use crate::window_manager::root_window_container::configuration_container::{ConfigurationContainerFieldAccess,
    ConfigurationContainerMember,ConfigurationContainerMemberFields};

// Reuse the original owner's same finite short loans used by resolution.
type AreaSlot<'a>=super::DisplayAreaConfigurationFields<'a>;
fn dump_area(writer:&FastPrintWriter<'_>,prefix:&[u16],owner:&dyn ConfigurationContainerFieldAccess,
    slot:&AreaSlot<'_>,orientation:&mut dyn FnMut()->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    let animation = slot.read(|area| area.window_container.animator.for_dump())?;
    dump_window_container_base_anr(writer,prefix,animation,orientation,&mut||slot.read(|area|area.window_container.local_insets_sources.clone()))?;
    if slot.read(|area|area.set_ignore_orientation_request)?{line_prefix_str(writer,prefix,"mSetIgnoreOrientationRequest=true")?;}
    let mut has=false;owner.with_configuration_container_fields(&mut|fields|has=fields.has_requested_override())?;
    if has{
        let fields=ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Requested);
        labelled_line(writer,prefix,"overrideConfig=",&native_framework::native_configuration::diagnostic_text_from_fields(&fields)?)?;
    }Ok(())
}
pub(in crate::window_manager) fn dump_root_display_area_anr(owner:&crate::window_manager::display_content::DisplayContent,
    slot:&Mutex<Option<RootDisplayAreaState>>,writer:&FastPrintWriter<'_>,prefix:&[u16],
    orientation:&mut dyn FnMut()->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    dump_area(writer,prefix,owner,&AreaSlot::Root(slot),orientation)
}
pub(in crate::window_manager) fn dump_ime_display_area_anr(owner:&crate::window_manager::display_content::ImeContainer,
    slot:&Mutex<Option<ImeContainerState>>,writer:&FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
    dump_area(writer,prefix,owner,&AreaSlot::Ime(slot),&mut||Ok(()))
}
impl DisplayAreaNode{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],_dump_all:bool)->Result<(),CallbackFailure>{
        dump_area(writer,prefix,self,&AreaSlot::Area(&self.display_area),&mut||Ok(()))
    }
    pub(in crate::window_manager) fn dump_child_areas_for_anr(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        let slot=&AreaSlot::Area(&self.display_area);let count=slot.read(|area|area.children().len())?;
        dump_child_display_areas_anr(writer,prefix,dump_all,count,&mut|index|{
            slot.read(|area|area.children().get(index).cloned())?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
        })
    }
}
/// Original DisplayArea.dumpChildDisplayArea skips non-area children and prints
/// each current child before recursively dumping non-TaskDisplayArea contents.
pub(in crate::window_manager) fn dump_child_display_areas_anr(writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool,count:usize,
    child_at:&mut dyn FnMut(usize)->Result<Arc<dyn DisplayAreaObject>,CallbackFailure>)->Result<(),CallbackFailure>{
    let mut inner=prefix.to_vec();inner.extend([32,32]);
    for index in (0..count).rev(){let child=child_at(index)?;
        if let Some(area)=child.clone().as_task_display_area(){
            child_name(writer,prefix,&area.area_name())?;
            if AreaSlot::Area(&area.display_area).read(|state|state.organizer.is_some())?{print_str(writer," (organized)")?;}
            line(writer,&[])?;continue;
        }
        if let Some(area)=child.clone().as_display_area(){
            child_name(writer,prefix,&area.area_name())?;
            if AreaSlot::Area(&area.display_area).read(|state|state.organizer.is_some())?{print_str(writer," (organized)")?;}
            line(writer,&[])?;area.dump_anr(writer,&inner,dump_all)?;area.dump_child_areas_for_anr(writer,&inner,dump_all)?;
        }else if let Some(ime)=child.as_ime_container(){
            child_name(writer,prefix,&ime.area_name())?;
            if ime.is_organized_for_anr()?{print_str(writer," (organized)")?;}
            line(writer,&[])?;ime.dump_area_for_anr(writer,&inner,dump_all)?;ime.dump_child_areas_for_anr(writer,&inner,dump_all)?;
        }
    }Ok(())
}
impl TaskDisplayArea{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        let mut text=prefix.to_vec();text.extend("TaskDisplayArea ".encode_utf16());text.extend(self.area_name());line(writer,&text)?;
        let mut double=prefix.to_vec();double.extend([32,32]);
        dump_area(writer,&double,self,&AreaSlot::Area(&self.display_area),&mut||Ok(()))?;
        let preferred=self.preferred_top_focusable_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(task)=preferred{labelled_line(writer,&double,"mPreferredTopFocusableRootTask=",&task.original_object_to_string()?)?;}
        let last=self.last_focused_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(task)=last{labelled_line(writer,&double,"mLastFocusedRootTask=",&task.original_object_to_string()?)?;}
        let count=self.launch_root_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if count>0{line_prefix_str(writer,&double,"mLaunchRootTasks:")?;let mut triple=double.clone();triple.extend([32,32]);
            for index in (0..count).rev(){let row={let rows=self.launch_root_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                rows.get(index).map(|row|(row.activity_types.clone(),row.windowing_modes.clone(),row.task.clone()))};
                let row=row.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let mut text=triple.clone();text.extend(format!("{} {} task=",int_array_text(&row.0),int_array_text(&row.1)).encode_utf16());
                text.extend(row.2.object_to_string_for_remote_token()?);line(writer,&text)?;
            }
        }
        line_prefix_str(writer,&double,"Application tokens in top down Z order:")?;
        let slot=&AreaSlot::Area(&self.display_area);let count=slot.read(|area|area.children().len())?;
        for index in (0..count).rev(){let child=slot.read(|area|area.children().get(index).cloned())?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if let Some(area)=child.clone().as_task_display_area(){area.dump_anr(writer,&double,dump_all)?;continue;}
            let task=child.as_task().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            labelled_line(writer,&double,"* ",&task.full_string_for_anr()?)?;
            let mut triple=double.clone();triple.extend([32,32]);task.dump_anr_container(writer,&triple,dump_all)?;
        }Ok(())
    }
}
fn int_array_text(values:&[i32])->String{
    let mut text=String::from("[");for(index,value)in values.iter().enumerate(){if index!=0{text.push_str(", ");}text.push_str(&value.to_string());}text.push(']');text
}

fn child_at(slot:&AreaSlot<'_>,index:usize)->Result<Arc<dyn DisplayAreaObject>,CallbackFailure>{
    slot.read(|area|area.children().get(index).cloned())?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
}
// These are the two original hierarchy traversals, not a saved list of results.
// Each current child is retained only at getChildAt and no field guard crosses
// its callback. Only Task/TaskDisplayArea/ordinary areas can contain root tasks;
// Tokens/IME/window leaves have no TaskDisplayArea descendants.
fn visit_root_tasks(slot:&AreaSlot<'_>,visit:&mut dyn FnMut(Arc<Task>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
    let count=slot.read(|area|area.children().len())?;
    for index in (0..count).rev(){let child=child_at(slot,index)?;
        if let Some(task)=child.clone().as_task(){if visit(task)?{return Ok(true);}}
        else if let Some(area)=child.clone().as_task_display_area(){if visit_root_tasks(&AreaSlot::Area(&area.display_area),visit)?{return Ok(true);}}
        else if let Some(area)=child.as_display_area(){if visit_root_tasks(&AreaSlot::Area(&area.display_area),visit)?{return Ok(true);}}
    }Ok(false)
}
fn visit_task_display_areas(slot:&AreaSlot<'_>,visit:&mut dyn FnMut(Arc<TaskDisplayArea>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
    let count=slot.read(|area|area.children().len())?;
    for index in (0..count).rev(){let child=child_at(slot,index)?;
        if let Some(area)=child.clone().as_task_display_area(){
            if visit_task_display_areas(&AreaSlot::Area(&area.display_area),visit)?||visit(area)?{return Ok(true);}
        }else if let Some(area)=child.as_display_area(){if visit_task_display_areas(&AreaSlot::Area(&area.display_area),visit)?{return Ok(true);}}
    }Ok(false)
}
pub(in crate::window_manager) fn for_root_display_area_root_tasks_anr(slot:&Mutex<Option<RootDisplayAreaState>>,
    visit:&mut dyn FnMut(Arc<Task>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{visit_root_tasks(&AreaSlot::Root(slot),visit)}
pub(in crate::window_manager) fn for_root_display_area_task_areas(slot:&Mutex<Option<RootDisplayAreaState>>,
    visit:&mut dyn FnMut(Arc<TaskDisplayArea>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{visit_task_display_areas(&AreaSlot::Root(slot),visit)}
pub(in crate::window_manager) fn root_task_of_type_for_anr(area:&TaskDisplayArea,kind:i32)->Result<Option<Arc<Task>>,CallbackFailure>{
    let mut found=None;visit_root_tasks(&AreaSlot::Area(&area.display_area),&mut|task|{
        if task.activity_type_for_launch()==kind{found=Some(task);Ok(true)}else{Ok(false)}
    })?;Ok(found)
}
