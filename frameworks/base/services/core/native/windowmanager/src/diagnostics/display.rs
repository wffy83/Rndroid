// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayContent.dump over this same display and inherited containers.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line,line_str,line_prefix_str};
use native_framework::native_fast_print_writer::FastPrintWriter;

fn text_line(writer:&FastPrintWriter<'_>,prefix:&[u16],label:&str,value:&[u16])->Result<(),CallbackFailure>{
    let mut text=prefix.to_vec();text.extend(label.encode_utf16());text.extend_from_slice(value);line(writer,&text)
}
fn window_text(value:Option<Arc<crate::window_manager::window_state::WindowState>>)->Vec<u16>{
    value.map_or_else(||"null".to_utf16_vec(),|value|value.diagnostic_string())
}
fn activity_text(value:Option<Arc<ActivityRecord>>)->Result<Vec<u16>,CallbackFailure>{
    value.map_or_else(||Ok("null".to_utf16_vec()),|value|Ok(value.diagnostic_string()?.to_utf16_vec()))
}
impl DisplayContent {
    fn anr_fields<T>(&self,read:impl FnOnce(&DisplayContentFieldPrefix)->T)->Result<T,CallbackFailure>{
        let value={let fields=self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.as_ref().map(read)};
        value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(super) fn display_object_text_for_anr(&self)->Result<Vec<u16>,CallbackFailure>{
        let id=self.display_id_for_root();
        let state=self.anr_fields(|fields|fields.display_info.state)?;
        let width=self.anr_fields(|fields|fields.display_info.logical_width)?;
        let height=self.anr_fields(|fields|fields.display_info.logical_height)?;
        let rotation=self.anr_fields(|fields|fields.display_info.rotation)?;
        Ok(format!("Display{{#{id} state={} size={width}x{height} {}}}",
            native_framework::native_display_client::state_to_string(state),
            native_framework::native_surface::Surface::rotation_to_string(rotation)).to_utf16_vec())
    }
    fn orientation_source_text_for_anr(&self,source:Option<crate::window_manager::display_area::ContainerOrientationSource>)->Result<Vec<u16>,CallbackFailure>{
        match source{
            None=>Ok("null".to_utf16_vec()),
            Some(crate::window_manager::display_area::ContainerOrientationSource::SelfContainer)=>self.display_object_text_for_anr(),
            Some(crate::window_manager::display_area::ContainerOrientationSource::Child(child))=>native_framework::native_window_container_token_client::WindowContainerIdentity::object_to_string_for_remote_token(child.as_ref()),
        }
    }
    fn dump_orientation_sources_for_anr(self:&Arc<Self>,writer:&FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        let source={let base=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);base.as_ref().map(|base|base.orientation_source())};
        let source=source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if source.is_some(){
            text_line(writer,prefix,"mLastOrientationSource=",&self.orientation_source_text_for_anr(source)?)?;
            text_line(writer,prefix,"deepestLastOrientationSource=",&self.orientation_source_text_for_anr(self.last_orientation_source()?)?)?;
        }Ok(())
    }
    /// This same Arc is retained by the original Root traversal through RETURN.
    pub(in crate::window_manager) fn dump_anr(self:&Arc<Self>,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        macro_rules! owned {($field:ident)=>{{let value=self.$field.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();value.ok_or_else(native_throwable_sdk::null_pointer_failure)?}};}
        macro_rules! scalar {($field:ident)=>{self.anr_fields(|fields|fields.display_info.$field)?};}
        let organized={let base=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);base.as_ref().map(|base|base.is_organized_for_anr())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        print(writer,prefix)?;line_str(writer,&format!("Display: mDisplayId={}{}",self.display_id_for_root(),if organized{" (organized)"}else{""}))?;
        let mut sub_prefix=vec![32,32];sub_prefix.extend_from_slice(prefix);
        // WMS holds mGlobalLock for the dump. Copy the scalar metrics once so
        // comparing the initial and base sizes cannot reacquire a live MutexGuard.
        let (initial, base) = {
            let info = self.base_display_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            ((info.initial_width, info.initial_height, info.initial_density),
             (info.base_width, info.base_height, info.base_density))
        };
        let (width, height, density) = initial;
        print(writer,&sub_prefix)?;print_str(writer,&format!("init={width}x{height} {density}dpi"))?;
        print_str(writer," mMinSizeOfResizeableTaskDp=")?;
        let min=*self.min_size_of_resizeable_task_dp.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        print_str(writer,&min.ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_string())?;
        if initial != base {
            let (width, height, density) = base;
            print_str(writer,&format!(" base={width}x{height} {density}dpi"))?;
        }
        if self.display_scaling_disabled.load(Ordering::Relaxed){line_str(writer," noscale")?;}
        print_str(writer," cur=")?;print_str(writer,&scalar!(logical_width).to_string())?;print_str(writer,"x")?;print_str(writer,&scalar!(logical_height).to_string())?;
        print_str(writer," app=")?;print_str(writer,&scalar!(app_width).to_string())?;print_str(writer,"x")?;print_str(writer,&scalar!(app_height).to_string())?;
        print_str(writer," rng=")?;print_str(writer,&scalar!(smallest_nominal_app_width).to_string())?;print_str(writer,"x")?;print_str(writer,&scalar!(smallest_nominal_app_height).to_string())?;
        print_str(writer,"-")?;print_str(writer,&scalar!(largest_nominal_app_width).to_string())?;print_str(writer,"x")?;line_str(writer,&scalar!(largest_nominal_app_height).to_string())?;
        let mut text=sub_prefix.clone();text.extend(format!("deferred={} mLayoutNeeded={}",self.deferred_removal.load(Ordering::Relaxed),self.layout_needed.load(Ordering::Relaxed)).encode_utf16());print(writer,&text)?;
        let region=self.anr_fields(|fields|fields.touch_exclude_region.clone())?;
        let text=region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).diagnostic_buffer();
        let text=text.into_units()?.unwrap_or_else(||"null".to_utf16_vec());
        text_line(writer,&[]," mTouchExcludeRegion=",&text)?;
        line(writer,&[])?;
        crate::window_manager::display_area::dump_root_display_area_anr(self.as_ref(),&self.base,writer,prefix,&mut||self.dump_orientation_sources_for_anr(writer,prefix))?;
        print(writer,prefix)?;print_str(writer,"mLayoutSeq=")?;line_str(writer,&self.layout_seq.load(Ordering::Relaxed).to_string())?;
        print_str(writer,"  mCurrentFocus=")?;let focus=self.current_focus.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();line(writer,&window_text(focus))?;
        print_str(writer,"  mFocusedApp=")?;let app=self.focused_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();line(writer,&activity_text(app)?)?;
        let fixed=self.fixed_rotation_launching_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if fixed.is_some(){let fixed={self.fixed_rotation_launching_app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};text_line(writer,&[],"  mFixedRotationLaunchingApp=",&activity_text(fixed)?)?;}
        line(writer,&[])?;
        let mut text=prefix.to_vec();text.extend("mHoldScreenWindow=".encode_utf16());print(writer,&text)?;print(writer,&window_text(self.anr_fields(|fields|fields.hold_screen_window.clone())?))?;line(writer,&[])?;
        let mut text=prefix.to_vec();text.extend("mObscuringWindow=".encode_utf16());print(writer,&text)?;print(writer,&window_text(self.anr_fields(|fields|fields.obscuring_window.clone())?))?;line(writer,&[])?;
        let mut text=prefix.to_vec();text.extend("mLastWakeLockHoldingWindow=".encode_utf16());print(writer,&text)?;print(writer,&window_text(self.anr_fields(|fields|fields.last_wake_lock_holding_window.clone())?))?;line(writer,&[])?;
        let mut text=prefix.to_vec();text.extend("mLastWakeLockObscuringWindow=".encode_utf16());print(writer,&text)?;line(writer,&window_text(self.anr_fields(|fields|fields.last_wake_lock_obscuring_window.clone())?))?;
        line(writer,&[])?;owned!(wallpaper_controller).dump_anr(writer,&[32,32])?;
        let listeners=self.anr_fields(|fields|fields.system_gesture_exclusion_listeners.clone())?;
        if listeners.registered_callback_count()>0{
            line(writer,&[])?;print_str(writer,"  mSystemGestureExclusion=")?;
            let region=self.anr_fields(|fields|fields.system_gesture_exclusion.clone())?;
            let buffer=region.lock().unwrap_or_else(std::sync::PoisonError::into_inner).diagnostic_buffer();
            line(writer,&buffer.into_units()?.unwrap_or_else(||"null".to_utf16_vec()))?;
        }
        let keep_clear=self.keep_clear_areas_for_anr()?;
        if !keep_clear.is_empty(){line(writer,&[])?;print_str(writer,"  keepClearAreas=")?;
            let mut text=vec![123];let count=keep_clear.len();for index in 0..count{if index!=0{text.extend([44,32]);}
                let rect=keep_clear.value_at(index as i32)?;
                match rect{Some(rect)=>text.extend(rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_string_native().encode_utf16()),None=>text.extend("null".encode_utf16())}}
            text.push(125);line(writer,&text)?;
        }
        line(writer,&[])?;line_prefix_str(writer,prefix,"Display areas in top down Z order:")?;
        let count={let base=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);base.as_ref().map(|base|base.children().len())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::window_manager::display_area::dump_child_display_areas_anr(writer,&sub_prefix,dump_all,count,&mut|index|{
            let child={let base=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);base.as_ref().map(|base|base.children().get(index).cloned())};
            child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
        })?;
        line(writer,&[])?;line_prefix_str(writer,prefix,"Task display areas in top down Z order:")?;
        let mut task_prefix=prefix.to_vec();task_prefix.extend([32,32]);
        self.for_all_task_display_areas(&mut|area|{area.dump_anr(writer,&task_prefix,dump_all)?;Ok(false)})?;
        line(writer,&[])?;
        let rotation=self.screen_rotation_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if rotation.is_some(){line_str(writer,"  mScreenRotationAnimation:")?;return Err(crate::window_manager::display_area::ordering_failure("Actual ScreenRotationAnimation.printTo is not paired"));}
        if dump_all{line_str(writer,"  no ScreenRotationAnimation ")?;}
        if let Some(controller)=self.async_rotation_controller_for_drawing()?{
            controller.dump(writer,prefix)?;
        }
        line(writer,&[])?;
        let area=self.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?;
        if let Some(task)=area.get_root_home_task(){text_line(writer,prefix,"rootHomeTask=",&task.area_name())?;}
        let area=self.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?;
        if let Some(task)=area.root_pinned_task_for_anr(){text_line(writer,prefix,"rootPinnedTask=",&task.area_name())?;}
        let area=self.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?;
        if let Some(task)=area.root_task_of_type_for_anr(3)?{text_line(writer,prefix,"rootRecentsTask=",&task.area_name())?;}
        let mut dream=None;self.for_all_root_tasks_anr(&mut|task|{if task.activity_type_for_launch()==5{dream=Some(task);Ok(true)}else{Ok(false)}})?;
        if let Some(task)=dream{text_line(writer,prefix,"rootDreamTask=",&task.area_name())?;}
        line(writer,&[])?;owned!(pinned_task_controller).dump_anr(writer,prefix)?;
        line(writer,&[])?;let frames=owned!(display_frames);let text=frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner).anr_dump_line(prefix);line(writer,&text)?;
        line(writer,&[])?;owned!(display_policy).dump_anr(writer,prefix)?;
        line(writer,&[])?;owned!(display_rotation).dump_anr(writer,prefix)?;
        line(writer,&[])?;owned!(input_monitor).dump_anr(writer,&[32,32])?;
        line(writer,&[])?;owned!(insets_state_controller).dump_anr(writer,prefix)?;
        owned!(display_window_policy_controller_helper).dump_anr(writer,prefix)?;line(writer,&[])
    }
}

impl DisplayContent{
    pub(in crate::window_manager) fn for_all_root_tasks_anr(&self,visit:&mut dyn FnMut(Arc<crate::window_manager::task::Task>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
        crate::window_manager::display_area::for_root_display_area_root_tasks_anr(&self.base,visit)
    }
    pub(in crate::window_manager) fn for_all_task_display_areas(&self,visit:&mut dyn FnMut(Arc<crate::window_manager::display_area::TaskDisplayArea>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
        crate::window_manager::display_area::for_root_display_area_task_areas(&self.base,visit)
    }
}
