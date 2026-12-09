// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/Task.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TaskFragment/Task text report for dumpAll, client=false, no package filter.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Task, TaskFields, TaskFragmentVisibility, TaskDisplayAreaTask, DisplayAreaObject,
    LockTaskAuth, CallbackFailure, task_boundary};
use crate::window_manager::wms_instance::anr_diagnostics::{print, print_str, line, line_str, line_prefix_str};
use native_framework::native_fast_print_writer::FastPrintWriter;
use native_framework::native_throwable_sdk;
use std::sync::{Arc, Mutex, Weak};

impl Task {
    fn anr_field<T>(&self, read: impl FnOnce(&TaskFields)->T)->Result<T,CallbackFailure>{
        let value={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(read)};
        value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn anr_present<T>(value:&Mutex<Option<T>>)->bool{
        value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    fn anr_this(&self)->Result<Arc<Self>,CallbackFailure>{
        self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn anr_child(&self,index:usize)->Result<Arc<dyn DisplayAreaObject>,CallbackFailure>{
        self.children_for_ordering()?.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
    /// Task.toFullString reads the same cached Task string then its current fields.
    pub(in crate::window_manager) fn full_string_for_anr(&self)->Result<Vec<u16>,CallbackFailure>{
        let source=self.anr_this()?;
        let mut text=self.original_object_to_string()?;
        text.pop();
        text.extend(format!(" U={}",self.anr_field(|f|f.user_id)?).encode_utf16());
        let root=source.root_task_for_launch_ticks().map_err(task_boundary)?;
        if !Arc::ptr_eq(&root,&source){text.extend(format!(" rootTaskId={}",root.task_id()).encode_utf16());}
        text.extend(format!(" visible={}",self.get_visibility(None)?!=TaskFragmentVisibility::Invisible).encode_utf16());
        text.extend(format!(" visibleRequested={}",self.visible_requested().map_err(task_boundary)?).encode_utf16());
        let mode=native_framework::WindowConfiguration::windowing_mode_to_string(self.windowing_mode_for_launch()?);
        text.extend(format!(" mode={mode}").encode_utf16());
        text.extend(format!(" translucent={}",self.is_translucent(None)?).encode_utf16());
        text.extend(format!(" sz={}}}",self.children_for_ordering()?.len()).encode_utf16());
        Ok(text)
    }
    /// TaskFragment.dump's selected no-package path always emits its actual header.
    pub(in crate::window_manager) fn dump_anr_activities(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],need_sep:bool)
        ->Result<bool,CallbackFailure>{
        let source=self.anr_this()?;
        if need_sep{line(writer,&[])?;}
        self.dump_anr_inner(writer,prefix,true)?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);
        let count=self.children_for_ordering()?.len();
        for index in (0..count).rev(){
            let child=self.anr_child(index)?;
            let call=if let Some(task)=child.clone().as_task(){
                task.dump_anr_activities(writer,&inner,need_sep).map(|_|())
            }else if let Some(activity)=child.clone().as_activity_record(){
                let task:Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>=source.clone();
                activity.dump_history_entry_for_anr(writer,&crate::native_activity_task_manager::ActivityHistoryDump{
                    index,prefix:&inner,label:&"Hist ".to_utf16_vec(),complete:true,brief:false,need_newline:false,header:None,last_task:Some(&task),
                }).map(|_|())
            }else{Err(task_boundary("TaskFragment report concrete child class is not paired"))};
            call?;
        }
        Ok(true)
    }
    fn dump_anr_inner(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        print(writer,prefix)?;print_str(writer,"* ")?;line(writer,&self.full_string_for_anr()?)?;
        let bounds={let fields=self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|f|f.requested_override_configuration().window.bounds)}
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !bounds.is_empty(){line_prefix_str(writer,prefix,&format!("  mBounds={}",bounds.to_string_native()))?;}
        let removal={let fields=self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|f|f.is_removal_requested)}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if removal{line_prefix_str(writer,prefix,"  mIsRemovalRequested=true")?;}
        if dump_all{
            let paused={let fields=self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.as_ref().map(|f|f.last_paused_activity.clone())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(paused)=paused{print(writer,prefix)?;print_str(writer,"  mLastPausedActivity: ")?;
                line_str(writer,&paused.diagnostic_string()?)?;}
        }
        if self.created_by_organizer()?{line_prefix_str(writer,prefix,"  mCreatedByOrganizer=true")?;}
        if Self::anr_present(&self.last_non_fullscreen_bounds){
            print(writer,prefix)?;print_str(writer,"  mLastNonFullscreenBounds=")?;
            let bounds=*self.last_non_fullscreen_bounds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            line_str(writer,&bounds.as_ref().map_or("null".to_owned(),native_framework::native_rect::Rect::to_string_native))?;
        }
        if self.task_children_top_down().map_err(task_boundary)?.is_empty(){
            line_prefix_str(writer,prefix,&format!("  isSleeping={}",self.should_sleep_activities_for_info().map_err(task_boundary)?))?;
            if let Some(activity)=self.top_pausing_activity()?{print(writer,prefix)?;print_str(writer,"  topPausingActivity=")?;line_str(writer,&activity.diagnostic_string()?)?;}
            if let Some(activity)=self.top_resumed_activity()?{print(writer,prefix)?;print_str(writer,"  topResumedActivity=")?;line_str(writer,&activity.diagnostic_string()?)?;}
            if self.anr_field(|f|f.min_width)?!=-1||self.anr_field(|f|f.min_height)?!=-1{
                print(writer,prefix)?;print_str(writer,"  mMinWidth=")?;print_str(writer,&self.anr_field(|f|f.min_width)?.to_string())?;
                print_str(writer," mMinHeight=")?;line_str(writer,&self.anr_field(|f|f.min_height)?.to_string())?;
            }
        }Ok(())
    }
    /// Task.dump(PrintWriter,prefix,bool): original WindowContainer/TaskFragment then registry.
    pub(in crate::window_manager) fn dump_anr_container(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        self.dump_anr_fragment_container(writer,prefix,dump_all)?;
        self.animating_activity_registry.dump_anr(writer,"AnimatingApps:",prefix)
    }
    fn dump_anr_fragment_container(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
            crate::window_manager::display_area::dump_token_container_anr(writer,prefix,&mut|visit|{
                let present={let mut fields=self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(fields)=fields.as_mut(){visit(fields);true}else{false}};
                if present{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
            })?;
            let bounds=self.bounds_for_metrics()?;
            line_prefix_str(writer,prefix,&format!("bounds={}",bounds.to_short_string_native()))?;
            let mut inner=prefix.to_vec();inner.extend([32,32]);
            let count=self.children_for_ordering()?.len();
            for index in (0..count).rev(){
                let child=self.anr_child(index)?;
                let result=(||{
                    let task=child.clone().as_task();
                    let text=if let Some(task)=task.as_ref(){task.full_string_for_anr()?
                    }else if let Some(activity)=child.clone().as_activity_record(){activity.diagnostic_string()?.to_utf16_vec()
                    }else{return Err(task_boundary("TaskFragment container report concrete child class is not paired"));};
                    // Original println(prefix + "* " + object): format before output.
                    let mut text_line=prefix.to_vec();text_line.extend([42,32]);text_line.extend(text);line(writer,&text_line)?;
                    if let Some(task)=task{task.dump_anr_container(writer,&inner,dump_all)?;}
                    Ok(())
                })();
                result?;
            }
            Ok(())
    }
    fn dump_anr_intent(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],affinity:bool)->Result<(),CallbackFailure>{
        let intent=self.anr_field(|f|if affinity{f.affinity_intent.clone()}else{f.base_intent.clone()})?;
        if let Some(intent)=intent{let text=intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_short_string_original();
            line_prefix_str(writer,prefix,&format!("{}={{{text}}}",if affinity{"affinityIntent"}else{"intent"}))?;}Ok(())
    }
    /// Original brief task-switch Intent line, read from this same Task at the call site.
    pub(in crate::window_manager) fn dump_anr_brief_intent(&self,writer:&FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        if self.anr_field(|f|f.base_intent.is_some())?{
            print(writer,prefix)?;print_str(writer,"  ")?;
            let intent=self.anr_field(|f|f.base_intent.clone())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let text=intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_insecure_string_original();
            line_str(writer,&text)?;
        }Ok(())
    }
    fn anr_affiliate(value:&Mutex<Option<Weak<Task>>>)->Result<Option<Arc<Task>>,CallbackFailure>{
        let weak=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        weak.map(|weak|weak.upgrade().ok_or_else(||task_boundary("Task affiliate original source expired"))).transpose()
    }
    /// Task.dump(PrintWriter,prefix), called at the original history task switch.
    pub(in crate::window_manager) fn dump_anr_details(&self,writer:&FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        let source=self.anr_this()?;
        macro_rules! f{($field:ident)=>{self.anr_field(|f|f.$field)?};}
        macro_rules! r{($field:ident)=>{self.anr_field(|f|f.$field.clone())?};}
        macro_rules! out{($value:expr)=>{print_str(writer,&$value.to_string())?};}
        macro_rules! first{($name:expr)=>{print(writer,prefix)?;print_str(writer,$name)?};}
        first!("userId=");out!(f!(user_id));print_str(writer," effectiveUid=")?;
        print_str(writer,&native_framework::native_user_handle::format_uid(f!(effective_uid)))?;
        print_str(writer," mCallingUid=")?;print_str(writer,&native_framework::native_user_handle::format_uid(f!(calling_uid)))?;
        print_str(writer," mUserSetupComplete=")?;out!(f!(user_setup_complete));print_str(writer," mCallingPackage=")?;
        print_str(writer,r!(calling_package).as_deref().unwrap_or("null"))?;print_str(writer," mCallingFeatureId=")?;
        line_str(writer,r!(calling_feature).as_deref().unwrap_or("null"))?;
        if self.anr_field(|f|f.affinity.is_some())?||self.anr_field(|f|f.root_affinity.is_some())?{
            first!("affinity=");print_str(writer,r!(affinity).as_deref().unwrap_or("null"))?;
            if self.anr_field(|f|f.affinity.is_none())?||r!(affinity)!=r!(root_affinity){print_str(writer," root=")?;line_str(writer,r!(root_affinity).as_deref().unwrap_or("null"))?;}else{line(writer,&[])?;}
        }
        if self.anr_field(|f|f.window_layout_affinity.is_some())?{first!("windowLayoutAffinity=");line_str(writer,r!(window_layout_affinity).as_deref().unwrap_or("null"))?;}
        if self.anr_field(|f|f.voice_session.is_some())?||self.anr_field(|f|f.voice_interactor.is_some())?{
            first!("VOICE: session=0x");
            if self.anr_field(|f|f.voice_session.is_some())?{return Err(task_boundary("Task original IVoiceSession Object hash capability is not paired"));}
            print_str(writer,"0 interactor=0x")?;
            if self.anr_field(|f|f.voice_interactor.is_some())?{return Err(task_boundary("Task original IVoiceInteractor Object hash capability is not paired"));}
            line_str(writer,"0")?;
        }
        self.dump_anr_intent(writer,prefix,false)?;self.dump_anr_intent(writer,prefix,true)?;
        if self.anr_field(|f|f.orig_activity.is_some())?{first!("origActivity=");let value=r!(orig_activity).ok_or_else(native_throwable_sdk::null_pointer_failure)?;line_str(writer,&value.flatten_to_short_string())?;}
        if self.anr_field(|f|f.real_activity.is_some())?{first!("mActivityComponent=");let value=r!(real_activity).ok_or_else(native_throwable_sdk::null_pointer_failure)?;line_str(writer,&value.flatten_to_short_string())?;}
        if f!(auto_remove_recents)||f!(is_persistable)||self.activity_type()!=1{
            first!("autoRemoveRecents=");out!(f!(auto_remove_recents));print_str(writer," isPersistable=")?;out!(f!(is_persistable));print_str(writer," activityType=")?;line_str(writer,&self.activity_type().to_string())?;
        }
        if f!(root_was_reset)||f!(never_relinquish_identity)||f!(reuse_task)||f!(lock_task_auth)!=LockTaskAuth::Pinnable{
            first!("rootWasReset=");out!(f!(root_was_reset));print_str(writer," mNeverRelinquishIdentity=")?;out!(f!(never_relinquish_identity));print_str(writer," mReuseTask=")?;out!(f!(reuse_task));print_str(writer," mLockTaskAuth=")?;
            line_str(writer,match f!(lock_task_auth){LockTaskAuth::DontLock=>"LOCK_TASK_AUTH_DONT_LOCK",LockTaskAuth::Pinnable=>"LOCK_TASK_AUTH_PINNABLE",LockTaskAuth::Launchable=>"LOCK_TASK_AUTH_LAUNCHABLE",LockTaskAuth::Allowlisted=>"LOCK_TASK_AUTH_ALLOWLISTED",LockTaskAuth::LaunchablePrivileged=>"LOCK_TASK_AUTH_LAUNCHABLE_PRIV"})?;
        }
        if f!(task_affiliation)!=f!(id)||f!(prev_affiliate_task_id)!=-1||Self::anr_present(&self.prev_affiliate)
            ||f!(next_affiliate_task_id)!=-1||Self::anr_present(&self.next_affiliate){
            first!("affiliation=");out!(f!(task_affiliation));print_str(writer," prevAffiliation=")?;out!(f!(prev_affiliate_task_id));print_str(writer," (")?;
            match Self::anr_affiliate(&self.prev_affiliate)?{Some(task)=>print_str(writer,&format!("{:x}",task.original_identity_hash_code()))?,None=>print_str(writer,"null")?,}
            print_str(writer,") nextAffiliation=")?;out!(f!(next_affiliate_task_id));print_str(writer," (")?;
            match Self::anr_affiliate(&self.next_affiliate)?{Some(task)=>print_str(writer,&format!("{:x}",task.original_identity_hash_code()))?,None=>print_str(writer,"null")?,}line_str(writer,")")?;
        }
        first!("Activities=");
        // println(mChildren) completes the original list.toString before writing any
        // of that String. Only the preceding prefix/Activities= prints have run on CF.
        let mut children_text=vec![91u16];
        let count=self.children_for_ordering()?.len();
        for i in 0..count{
            if i!=0{children_text.extend([44,32]);}
            let child=self.anr_child(i)?;
            let result=(||{if let Some(task)=child.clone().as_task(){task.original_object_to_string()
            }else if let Some(activity)=child.clone().as_activity_record(){Ok(activity.diagnostic_string()?.to_utf16_vec())
            }else{Err(task_boundary("Task child collection Object formatter is not paired"))}})();
            children_text.extend(result?);
        }
        children_text.push(93);line(writer,&children_text)?;
        if !f!(asked_compat_mode)||!f!(in_recents)||!f!(is_available){first!("askedCompatMode=");out!(f!(asked_compat_mode));print_str(writer," inRecents=")?;out!(f!(in_recents));print_str(writer," isAvailable=")?;line_str(writer,&f!(is_available).to_string())?;}
        if self.anr_field(|f|f.last_description.is_some())?{first!("lastDescription=");return Err(task_boundary("Task original CharSequence description readout is not paired"));}
        if Self::anr_present(&self.root_process){first!("mRootProcess=");
            let process=self.root_process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match process{Some(process)=>line(writer,&process.object_to_string_for_anr())?,None=>line_str(writer,"null")?,}
        }
        if Self::anr_present(&self.shared_starting_data){return Err(task_boundary("Task actual SharedStartingData Object readout is not paired"));}
        if f!(kill_processes_on_destroyed){line_prefix_str(writer,prefix,"mKillProcessesOnDestroyed=true")?;}
        print(writer,prefix)?;print_str(writer,&format!("taskId={}",f!(id)))?;
        let root_task_id=source.root_task_for_launch_ticks().map_err(task_boundary)?.task_id();
        line_str(writer,&format!(" rootTaskId={root_task_id}"))?;
        print(writer,prefix)?;line_str(writer,&format!("hasChildPipActivity={}",Self::anr_present(&self.child_pip_activity)))?;
        first!("mHasBeenVisible=");line_str(writer,&self.has_been_visible_for_drawn().to_string())?;
        first!("mResizeMode=");print_str(writer,&native_framework::native_activity_info_config::resize_mode_to_string(f!(resize_mode)))?;print_str(writer," mSupportsPictureInPicture=")?;out!(f!(supports_picture_in_picture));print_str(writer," isResizeable=")?;line_str(writer,&self.is_resizeable_for_info()?.to_string())?;
        first!("lastActiveTime=");out!(f!(touch_active_time));let elapsed=native_framework::native_system_clock_client::elapsed_realtime();let inactive=elapsed.wrapping_sub(f!(touch_active_time))/1000;line_str(writer,&format!(" (inactive for {inactive}s)"))
    }
}
