// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ATMS saveANRState text. WMS has already committed/reposted H38.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_fast_print_writer::{FastPrintWriter,StringWriter,CallResult};
fn output(value:CallResult)->Result<(),CallbackFailure>{match value{CallResult::Complete=>Ok(()),
    error=>Err(native_framework::native_throwable_sdk::callback_failure_from_print_completion(error))}}
pub(in crate::native_activity_task_manager) fn print(writer:&FastPrintWriter<'_>,units:&[u16])->Result<(),CallbackFailure>{
    output(native_framework::native_fast_print_writer::write_units(writer, units))
}
pub(in crate::native_activity_task_manager) fn line(writer:&FastPrintWriter<'_>,units:&[u16])->Result<(),CallbackFailure>{
    output(native_framework::native_fast_print_writer::write_line(writer, units))
}
impl ActivityTaskManagerAuthority {
    /// Called after the WMS capture, under the same original Global lock.
    pub fn save_anr_state(&self,reason:Option<&[u16]>)->Result<(),CallbackFailure>{
        let string=StringWriter::new().ok_or_else(native_framework::native_throwable_sdk::out_of_memory_failure)?;
        let writer=FastPrintWriter::new(&string,false,1024).map_err(native_framework::native_throwable_sdk::callback_failure_from_print_completion)?;
        let mut date=native_core_oj::native_simple_date_format_numeric::PatternFormat::default_date_time()?;
        let now=native_system_time::current_time_millis();let date=date.format(now)?;
        print(&writer,&"  ANR time: ".to_utf16_vec())?;line(&writer,&date)?;
        if let Some(reason)=reason{print(&writer,&"  Reason: ".to_utf16_vec())?;line(&writer,reason)?;}
        let dumped: Result<(), CallbackFailure> = (|| {
            line(&writer,&[])?;self.activity_start_controller.dump_anr(&writer,&"  ".to_utf16_vec())?;
            line(&writer,&[])?;line(&writer,&"-------------------------------------------------------------------------------".to_utf16_vec())?;
            self.dump_anr_activities_locked(&writer)?;
            line(&writer,&[])
        })();
        if let Err(failure) = &dumped {
            line(&writer, &format!("  ActivityTaskManager ANR dump incomplete: {failure}").to_utf16_vec())?;
        }
        // Original close() on this concrete FPW flushes its buffer then invokes
        // StringWriter.close(), which is a no-op; neither owner has a closed bit.
        output(writer.flush())?;
        let snapshot=Arc::new(string.snapshot().ok_or_else(native_framework::native_throwable_sdk::out_of_memory_failure)?);
        let retired=std::mem::replace(&mut *self.last_anr_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner),Some(snapshot));drop(retired);
        dumped
    }
    /// H38 calls this after clearing WMS text under the same Global lock, without a new timer/epoch.
    pub fn reset_anr_state_locked(&self){
        let retired=self.last_anr_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();drop(retired);
    }
}

pub(in crate::native_activity_task_manager) fn prefixed(writer:&FastPrintWriter<'_>,prefix:&[u16],text:&str)->Result<(),CallbackFailure>{
    print(writer,prefix)?;line(writer,&text.to_utf16_vec())
}
pub(in crate::native_activity_task_manager) fn record_string(record:&Arc<dyn ActivityTaskStarterRecord>)->Result<Vec<u16>,CallbackFailure>{
    record.top_resumed_record_string().map(|text|text.to_utf16_vec())
}
impl ActivityTaskManagerAuthority {
    fn dump_anr_activities_locked(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        // Actual selected arguments: header="", dumpAll=true, dumpClient=false,
        // package=null, display=-1. The same Global monitor already covers this call.
        line(writer,&[])?;
        let root=self.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let mut need_sep=root.dump_anr_activities(writer)?;
        if let Some(activity)=root.top_resumed_activity_for_sleep()? {
            if need_sep{line(writer,&[])?;}
            print(writer,&"  ResumedActivity: ".to_utf16_vec())?;
            line(writer,&record_string(&activity)?)?;
            need_sep=false;
        }
        if need_sep{line(writer,&[])?;}
        self.supervisor.dump_anr(writer,&"  ".to_utf16_vec())?;
        self.window_organizer_controller.task_organizer_controller().dump_anr(writer,&"  ".to_utf16_vec())?;
        self.visible_activity_process_tracker.dump_anr(writer,&"  ".to_utf16_vec())?;
        self.active_uids.dump_anr(writer,&"  ".to_utf16_vec())?;
        let demote=self.lock_state().map_err(CallbackFailure::new)?.demote_top_app_reasons;
        if demote!=0{prefixed(writer,&"  ".to_utf16_vec(),&format!("mDemoteTopAppReasons={demote}"))?;}
        // dumpPackage is actually null, so original printedAnything is true here.
        Ok(())
    }
}

impl ActivityTaskManagerAuthority {
    pub(in crate::native_activity_task_manager) fn dump_anr_lock_task(&self,writer:&FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        prefixed(writer,prefix,"LockTaskController:")?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);
        let mode=match self.lock_task_mode_state(){LockTaskModeState::Locked=>"LOCKED",LockTaskModeState::Pinned=>"PINNED",LockTaskModeState::None=>"NONE"};
        prefixed(writer,&inner,&format!("mLockTaskModeState={mode}"))?;
        prefixed(writer,&inner,"mLockTaskModeTasks=")?;
        let count=self.lock_state().map_err(CallbackFailure::new)?.lock_task.len();
        if count!=0 {
            // Current nonempty membership is still only a legacy TaskHandle, with
            // no same-WMS Task root. Preserve that explicit pre-existing positive
            // boundary rather than inventing a Task identity or looking up an ID.
            let mut row=inner.clone();row.extend("  #0 ".encode_utf16());print(writer,&row)?;
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "LockTaskController live Task.toString membership is not paired")));
        }
        prefixed(writer,&inner,"mLockTaskPackages (userId:packages)=")?;
        let count=self.lock_state().map_err(CallbackFailure::new)?.lock_task.anr_package_count();
        for index in 0..count {
            let text=self.lock_state().map_err(CallbackFailure::new)?.lock_task.anr_package_line(index);
            prefixed(writer,&inner,&text)?;
        }
        line(writer,&[])
    }
}

pub(in crate::native_activity_task_manager) fn native_error(message:String)->CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message))
}
