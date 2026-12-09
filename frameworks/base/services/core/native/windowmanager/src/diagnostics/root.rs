// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Root diagnostic traversal; source state and ordering stay at Root.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line,line_str};
use native_framework::native_fast_print_writer::FastPrintWriter;
impl RootWindowContainer {
    fn anr_child_count(&self)->Result<usize,CallbackFailure>{
        let count={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);storage.as_ref().map(|base|base.children.len())};
        count.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn anr_child(&self,index:usize)->Result<Arc<dyn RootDisplayChild>,CallbackFailure>{
        let child={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);storage.as_ref().map(|base|base.children.get(index).cloned())};
        child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
    pub(in crate::window_manager) fn global_configuration_reference_for_anr(&self)->Result<native_framework::native_configuration::ConfigurationReference,CallbackFailure>{
        let value={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);storage.as_ref().map(|base|base.configuration.full_reference())};
        value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn dump_window_rows_for_anr(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        self.dump_selected_window_rows(writer, |_| Ok(true)).map(|_| ())
    }
    pub(in crate::window_manager) fn dump_selected_window_rows(&self, writer: &FastPrintWriter<'_>,
        mut matches: impl FnMut(&crate::window_manager::window_state::WindowStateReference) -> Result<bool, CallbackFailure>)
        -> Result<usize, CallbackFailure> {
        let mut index = 0;
        for child in (0..self.anr_child_count()?).rev() {
            self.anr_child(child)?.for_all_windows_top_to_bottom(&mut |window| {
                let window = window.retained_window_reference();
                if matches(&window)? {
                    let mut text = format!("  Window #{index} ").to_utf16_vec();
                    text.extend(window.window.diagnostic_string());
                    text.push(58);
                    line(writer, &text)?;
                    window.window.dump_anr(writer, &[32, 32, 32, 32], true)?;
                    index += 1;
                }
                Ok(false)
            })?;
        }
        Ok(index)
    }
    pub(in crate::window_manager) fn dump_display_contents_for_anr(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        line_str(writer,"WINDOW MANAGER DISPLAY CONTENTS (dumpsys window displays)")?;
        let service=self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if service.display_ready_for_display_content(){let count=self.anr_child_count()?;
            for index in 0..count{self.anr_child(index)?.display_content().dump_anr(writer,&[32,32],true)?;}
        }else{line_str(writer,"  NO DISPLAY")?;}Ok(())
    }
    pub(in crate::window_manager) fn dump_top_focused_display_for_anr(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        print_str(writer,"  mTopFocusedDisplayId=")?;
        let id=*self.top_focused_display_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);line_str(writer,&id.to_string())
    }
    pub(in crate::window_manager) fn dump_layout_needed_displays_for_anr(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        if !self.is_layout_needed()?{return Ok(());}
        print_str(writer,"  mLayoutNeeded on displays=")?;let count=self.anr_child_count()?;
        for index in 0..count{let display=self.anr_child(index)?.display_content();if display.is_layout_needed_for_placement(){print_str(writer,&display.display_id_for_root().to_string())?;}}
        line(writer,&[])
    }
    pub(super) fn dump_state_for_anr(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        let animation = {
            let storage = self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let animator = &storage.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_animator;
            animator.animation.clone().map(|adapter| crate::window_manager::display_area::SurfaceAnimationDump {
                leash: animator.leash.clone(), adapter, animation_type: animator.animation_type,
                start_delayed: animator.animation_start_delayed,
            })
        };
        // Root is never its DisplayContent. The original equality-guarded
        // orientation lines cannot execute on this concrete receiver.
        crate::window_manager::display_area::dump_window_container_base_anr(writer,prefix,animation,&mut||Ok(()),&mut||{
            let sources={let storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);storage.as_ref().map(|base|base.local_insets_sources.clone())};
            sources.ok_or_else(native_throwable_sdk::null_pointer_failure)
        })?;
        print(writer,prefix)?;
        let mut text="topDisplayFocusedRootTask=".to_utf16_vec();
        match self.top_focused_root_task_for_launch()?{Some(task)=>text.extend(task.original_object_to_string()?),None=>text.extend("null".encode_utf16()),}
        line(writer,&text)?;
        let count=self.anr_child_count()?;for index in (0..count).rev(){self.anr_child(index)?.display_content().dump_anr(writer,prefix,dump_all)?;}Ok(())
    }
    pub(super) fn dump_activity_tree_for_anr(&self,writer:&FastPrintWriter<'_>)->Result<bool,CallbackFailure>{
        let mut printed=false;let mut need_sep=false;let count=self.anr_child_count()?;
        for index in (0..count).rev(){let display=self.anr_child(index)?.display_content();
            if printed{line(writer,&[])?;}
            line_str(writer,&format!("Display #{} (activities from top to bottom):",display.display_id_for_root()))?;
            display.for_all_root_tasks_anr(&mut|task|{
                if need_sep{line(writer,&[])?;}
                need_sep=task.dump_anr_activities(writer,&[32,32],false)?;printed|=need_sep;Ok(false)
            })?;
            display.for_all_task_display_areas(&mut|area|{
                if let Some(activity)=area.focused_activity()?{
                    if need_sep{line(writer,&[])?;}
                    line_str(writer,"  Resumed activities in task display areas (from top to bottom):")?;
                    print_str(writer,"    Resumed: ")?;line_str(writer,&activity.diagnostic_string()?)?;printed=true;
                }Ok(false)
            })?;
        }
        let atm={self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(Weak::upgrade)};
        let atm=atm.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        printed|=atm.dump_anr_pending_activity_history(writer)?;Ok(printed)
    }
}

impl RootWindowContainer{
    pub(in crate::window_manager) fn for_all_displays_anr(&self,visit:&mut dyn FnMut(Arc<crate::window_manager::display_content::DisplayContent>)->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
        let count=self.anr_child_count()?;for index in (0..count).rev(){visit(self.anr_child(index)?.display_content())?;}Ok(())
    }
    pub(in crate::window_manager) fn current_input_method_window_for_anr(&self)->Result<Option<crate::window_manager::window_state::WindowStateReference>,CallbackFailure>{
        let count=self.anr_child_count()?;for index in (0..count).rev(){if let Some(window)=self.anr_child(index)?.display_content().input_method_window_for_insets(){return Ok(Some(window));}}Ok(None)
    }
}
