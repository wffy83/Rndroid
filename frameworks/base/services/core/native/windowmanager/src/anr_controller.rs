// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WMS InputDispatcher ANR routing and matching focus recovery.
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::{activity_record::ActivityRecord,window_state::WindowStateReference,wms_instance::WindowManagerService};
use binder::SpIBinder;
use native_framework::{native_handler_runtime::CallbackFailure,native_timeout_record::TimeoutRecord,
    native_input_application_handle::InputApplicationHandle,native_sparse_array::SparseArray};
use std::sync::{Arc,Mutex,Weak,atomic::{AtomicI64,Ordering}};

pub(in crate::window_manager) struct AnrController {
    last_pre_dump_time_ms:AtomicI64,
    unresponsive_app_by_display:Mutex<SparseArray<Arc<ActivityRecord>>>,
    service:Weak<WindowManagerService>,
}
fn lock<T>(value:&Mutex<T>)->std::sync::MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn log_units(priority:i32,message:&[u16])->Result<(),CallbackFailure>{
    use native_framework::native_log_output as log;
    let tag="WindowManager".to_utf16_vec();
    match priority {
        3=>log::debug_nullable(log::SYSTEM,Some(&tag),Some(message)),
        4=>log::info_nullable(log::SYSTEM,Some(&tag),Some(message)),
        5=>log::warning_nullable(log::SYSTEM,Some(&tag),Some(message)),
        _=>log::error_nullable(log::SYSTEM,Some(&tag),Some(message)),
    }.map(|_|())
}
fn log(priority:i32,message:&str)->Result<(),CallbackFailure>{log_units(priority,&message.to_utf16_vec())}
impl AnrController {
    pub(in crate::window_manager) fn new(service:&Arc<WindowManagerService>)->Arc<Self>{
        Arc::new(Self{last_pre_dump_time_ms:AtomicI64::new(0),
            unresponsive_app_by_display:Mutex::new(SparseArray::new()),service:Arc::downgrade(service)})
    }
    fn service(&self)->Result<Arc<WindowManagerService>,CallbackFailure>{
        self.service.upgrade().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"AnrController lost its original enclosing WMS source")))
    }
    pub(in crate::window_manager) fn notify_app_unresponsive(&self,application:Option<Arc<InputApplicationHandle>>,timeout:Arc<TimeoutRecord>)
        ->Result<(),CallbackFailure>{
        let latency=timeout.latency();
        let result:Result<(),CallbackFailure>=(||{
            latency.notify_app_unresponsive_started();
            latency.pre_dump_if_lock_too_slow_started();
            self.pre_dump_if_lock_too_slow()?;
            latency.pre_dump_if_lock_too_slow_ended();
            let service=self.service()?;
            latency.waiting_on_global_lock_started();
            let selected=service.global_lock_for_animator()?.with_lock(||{
                latency.waiting_on_global_lock_ended();
                // Original expired InputApplicationHandle is null at THIS dereference,
                // after latency/preDump and Global acquisition, not dropped in C++.
                let application=application.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let record=crate::native_activity_task_manager::activity_record_for_token_locked(application.token.as_ref())?;
                let activity=record.map(|record|record.starter_record().into_wms_activity_record().downcast::<ActivityRecord>()
                    .map_err(|_record|native_throwable_sdk::class_cast_message(None))).transpose()?;
                let Some(activity)=activity else{
                    let mut text="Unknown app appToken:".to_utf16_vec();
                    text.extend(application.name.as_deref().unwrap_or(&[110,117,108,108]));
                    text.extend(". Dropping notifyNoFocusedWindowAnr request".encode_utf16());log_units(6,&text)?;return Ok(None);
                };
                if activity.is_app_stopped_for_window(){
                    let mut text="App is in stopped state:".to_utf16_vec();
                    text.extend(application.name.as_deref().unwrap_or(&[110,117,108,108]));
                    text.extend(". Dropping notifyNoFocusedWindowAnr request".encode_utf16());log_units(3,&text)?;return Ok(None);
                }
                let display=service.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?
                    .display_content_for_window(activity.display_id_for_launch_power()?)?;
                let mut focus_token=None;
                if let Some(display)=display.as_ref(){focus_token=display.input_monitor_for_activity()
                    .map_err(crate::window_manager::display_area::ordering_failure)?.input_focus_for_anr();}
                let target=service.input_focus_target(focus_token.as_ref())?;
                let mut blame=false;
                if let Some(target)=target.as_ref(){
                    let elapsed=(native_framework::native_handler_runtime::uptime_millis() as i64).wrapping_sub(
                        display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?.input_focus_request_time_for_anr());
                    blame=elapsed>=crate::native_activity_task_manager::input_dispatching_timeout_millis_for_record(
                        target.token.as_activity_record().map(|activity|activity.as_ref() as &dyn crate::native_activity_task_manager::ActivityTaskStarterRecord))?;
                }
                if !blame{
                    let mut message=format!("ANR in {}.  Reason: ",activity.diagnostic_string()?).to_utf16_vec();
                    message.extend_from_slice(timeout.reason_units());log_units(4,&message)?;
                    let display_id=activity.display_id_for_launch_power()?;
                    let retired=lock(&self.unresponsive_app_by_display).put(display_id,activity.clone())?;
                    drop(retired);
                }
                Ok::<_,CallbackFailure>(Some((activity,focus_token,target,blame)))
            })?;
            let Some((activity,focus_token,target,blame))=selected else{return Ok(());};
            if blame&&self.notify_window_token_unresponsive(focus_token.as_ref(),timeout.clone())?{
                let mut message="Blamed ".to_utf16_vec();
                message.extend(target.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.name());
                message.extend(format!(" using pending focus request. Focused activity: {}",activity.diagnostic_string()?).encode_utf16());
                log_units(4,&message)?;
            }else{activity.input_dispatching_timed_out(timeout.clone(),-1)?;}
            if !blame{self.dump_anr_state_async(Some(activity),None,timeout.reason_units().to_vec())?;}
            Ok(())
        })();
        latency.notify_app_unresponsive_ended();
        result
    }
    pub(in crate::window_manager) fn notify_window_unresponsive(&self,token:Option<&SpIBinder>,pid:Option<i32>,timeout:Arc<TimeoutRecord>)
        ->Result<(),CallbackFailure>{
        let latency=timeout.latency();
        let result:Result<(),CallbackFailure>=(||{
            latency.notify_window_unresponsive_started();
            if self.notify_window_token_unresponsive(token,timeout.clone())?{return Ok(());}
            let Some(pid)=pid else{return log(5,&format!("Failed to notify that window token={token:?} was unresponsive."));};
            let mut message=format!("ANR in input window owned by pid={pid}. Reason: ").to_utf16_vec();
            message.extend_from_slice(timeout.reason_units());log_units(4,&message)?;
            self.service()?.activity_manager_internal_for_policy().map_err(CallbackFailure::new)?
                .input_dispatching_timed_out_pid(pid,true,timeout.clone())?;
            self.dump_anr_state_async(None,None,timeout.reason_units().to_vec())
        })();
        latency.notify_window_unresponsive_ended();
        result
    }
    fn notify_window_token_unresponsive(&self,input_token:Option<&SpIBinder>,timeout:Arc<TimeoutRecord>)
        ->Result<bool,CallbackFailure>{
        timeout.latency().pre_dump_if_lock_too_slow_started();
        self.pre_dump_if_lock_too_slow()?;
        timeout.latency().pre_dump_if_lock_too_slow_ended();
        let service=self.service()?;
        timeout.latency().waiting_on_global_lock_started();
        let selected=service.global_lock_for_animator()?.with_lock(||{
            timeout.latency().waiting_on_global_lock_ended();
            let Some(window)=service.input_focus_target(input_token)? else{return Ok(None);};
            let pid=window.session.pid;
            let activity=if window.input_channel_token().as_ref()==input_token{window.token.as_activity_record().cloned()}else{None};
            let mut message="ANR in ".to_utf16_vec();message.extend(window.description_utf16());
            message.extend(". Reason:".encode_utf16());message.extend_from_slice(timeout.reason_units());log_units(4,&message)?;
            let above=window.is_above_system_for_anr();
            Ok::<_,CallbackFailure>(Some((window,pid,activity,above)))
        })?;
        let Some((window,pid,activity,above))=selected else{return Ok(false);};
        let roots=Arc::new((service.clone(),window.clone(),activity.clone(),timeout.clone()));
        if let Some(activity)=activity.as_ref(){activity.input_dispatching_timed_out(timeout,pid)?;}
        else{service.activity_manager_internal_for_policy().map_err(CallbackFailure::new)?
            .input_dispatching_timed_out_pid(pid,above,timeout.clone())?;}
        self.dump_anr_state_async(activity,Some(window),roots.3.reason_units().to_vec())?;
        Ok(true)
    }
    pub(in crate::window_manager) fn notify_window_responsive(&self,token:Option<&SpIBinder>,pid:Option<i32>)->Result<(),CallbackFailure>{
        let service=self.service()?;
        let target=service.global_lock_for_animator()?.with_lock(||{
            Ok::<_,CallbackFailure>(service.input_focus_target(token)?.map(|window|(window.session.pid,window)))
        })?;
        if let Some((pid,_window))=target{
            service.activity_manager_internal_for_policy().map_err(CallbackFailure::new)?.input_dispatching_resumed(pid)?;
            return Ok(());
        }
        let Some(pid)=pid else{return log(5,&format!("Failed to notify that window token={token:?} was responsive."));};
        service.activity_manager_internal_for_policy().map_err(CallbackFailure::new)?.input_dispatching_resumed(pid)
    }
    pub(in crate::window_manager) fn on_input_focus_changed(&self,window:&WindowStateReference)->Result<(),CallbackFailure>{
        let service=self.service()?;
        let app=service.global_lock_for_animator()?.with_lock(||{
            let id=window.display()?.map_or(-1,|display|display.display_id_for_root());
            let app=lock(&self.unresponsive_app_by_display).get(id);
            Ok::<_,CallbackFailure>(match(app,window.token.as_activity_record()){
                (Some(app),Some(current)) if Arc::ptr_eq(&app,current)=>Some(app),_=>None})
        })?;
        let Some(app)=app else{return Ok(());};
        service.activity_manager_internal_for_policy().map_err(CallbackFailure::new)?.input_dispatching_resumed(app.pid_for_input_anr())?;
        // Original uses a fresh newFocus.displayId AFTER successful AMS dismissal.
        let id=window.display()?.map_or(-1,|display|display.display_id_for_root());
        let retired=lock(&self.unresponsive_app_by_display).delete(id);drop(retired);
        Ok(())
    }
    fn dump_anr_state_async(&self,activity:Option<Arc<ActivityRecord>>,window:Option<WindowStateReference>,reason:Vec<u16>)
        ->Result<(),CallbackFailure>{
        let service=self.service()?;
        crate::native_fg_thread::FgThread::process_shared().map_err(CallbackFailure::new)?.executor().execute_fallible_original(move||{
            native_framework::native_trace_client::trace_begin(1<<6,Some("dumpAnrStateLocked()"));
            let result = service.global_lock_for_animator().map(|global| global.with_lock(|| {
                let windows = service.save_anr_state_locked(activity.as_ref(), window.as_ref(), Some(&reason));
                let activities = service.activity_task_manager_for_display_window_settings()
                    .map_err(CallbackFailure::new).and_then(|manager| manager.save_anr_state(Some(&reason)));
                (windows, activities)
            }));
            native_framework::native_trace_client::trace_end(1<<6);
            // Collect both owners' diagnostics even if one dump is partial.
            // Input timeout delivery has already run on its original path.
            match result {
                Ok((windows, activities)) => {
                    for (owner, result) in [("WindowManager", windows), ("ActivityTaskManager", activities)] {
                        if let Err(failure) = result {
                            let _ = log(6, &format!("{owner} ANR dump failed: {failure}"));
                        }
                    }
                }
                Err(failure) => { let _ = log(6, &format!("ANR dump could not acquire WindowManager state: {failure}")); }
            }
            Ok(())
        })
    }
}

#[derive(Clone)]
enum PreDumpTarget {
    Window(Arc<WindowManagerService>),
    Activity(ActivityManagerInternal),
}
struct PreDumpMonitor {
    // Original anonymous Thread's enclosing AnrController/WMS source, also
    // retained by the AM-only monitor until run AND callback release return.
    _service:Arc<WindowManagerService>,
    target:PreDumpTarget,
    name:String,
    latch:Arc<CountDownLatch>,
    dump_sf:Arc<std::sync::atomic::AtomicBool>,
    start:i64,
}
impl PreDumpMonitor {
    fn run(&self)->Result<(),CallbackFailure>{
        match &self.target {PreDumpTarget::Window(service)=>crate::native_watchdog::Monitor::monitor(service.as_ref())?,
            PreDumpTarget::Activity(am)=>am.monitor()?}
        self.latch.count_down();
        let elapsed=(native_framework::native_handler_runtime::uptime_millis() as i64).wrapping_sub(self.start);
        if elapsed>1000{log(4,&format!("Pre-dump acquired {} in {elapsed}ms",self.name))?;}
        else if self.name=="WindowManager"{self.dump_sf.store(false,Ordering::Relaxed);}
        Ok(())
    }
}
#[cfg(native_services_image)]
impl native_thread_abi::RustRun for PreDumpMonitor {
    unsafe fn run(&self, _: *const std::ffi::c_void) -> native_thread_client::UncaughtFailure {
        pre_dump_body(self)
    }
}

fn pre_dump_body(monitor: &PreDumpMonitor) -> native_thread_client::UncaughtFailure {
    match monitor.run() {
        Ok(()) => native_thread_client::UncaughtFailure::success(),
        Err(failure) => thread_failure(failure),
    }
}

// Original anonymous Thread.run override; the existing Thread Run carrier calls this body.
// API: M:java.lang.Thread#run()
#[cfg(not(native_services_image))]
unsafe extern "C" fn pre_dump_run(context:*mut std::ffi::c_void,_:*const std::ffi::c_void)->native_thread_client::UncaughtFailure{
    pre_dump_body(&*context.cast::<Arc<PreDumpMonitor>>())
}
// Release half of that SAME Thread.run target carrier, including constructor rejection.
// API: M:java.lang.Thread#run()
#[cfg(not(native_services_image))]
unsafe extern "C" fn pre_dump_release(context:*mut std::ffi::c_void){drop(Box::from_raw(context.cast::<Arc<PreDumpMonitor>>()));}
fn thread_failure(failure:CallbackFailure)->native_thread_client::UncaughtFailure{
    failure.uncaught().unwrap_or_else(||native_thread_client::UncaughtFailure{
        error:native_thread_client::Failure{payload:Box::into_raw(Box::new(failure)).cast(),
            destroy:Some(release_thread_failure),describe:Some(describe_thread_failure)},
        thread_death:false,print_stack:None,readout:native_throwable_print_abi::BorrowedException::UNAVAILABLE})
}
// Owned failure returned by that SAME Thread.run; retire its original CF/source once.
// API: M:java.lang.Thread#run()
unsafe extern "C" fn release_thread_failure(context:*mut std::ffi::c_void){drop(Box::from_raw(context.cast::<CallbackFailure>()));}
// Description half of the SAME Thread.run failure carrier, not Throwable readout or a new owner RPC.
// API: M:java.lang.Thread#run()
unsafe extern "C" fn describe_thread_failure(context:*const std::ffi::c_void,output:*mut std::ffi::c_void,
    emit:unsafe extern "C" fn(*mut std::ffi::c_void,*const u8,usize)){
    let text=(*context.cast::<CallbackFailure>()).to_string();emit(output,text.as_ptr(),text.len());
}
#[derive(Debug)]
struct PreDumpStartFailure(native_thread_client::StartResult);
impl std::fmt::Display for PreDumpStartFailure{
    fn fmt(&self,formatter:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        write!(formatter,"Pre-dump monitor Thread.start failed without original Throwable readout: code={}, native_error={}",
            self.0.code,self.0.native_error)
    }
}
impl std::error::Error for PreDumpStartFailure{}
impl AnrController {
    fn pre_dump_if_lock_too_slow(&self)->Result<(),CallbackFailure>{
        if !native_framework::native_build_time::is_debuggable().map_err(CallbackFailure::new)?{return Ok(());}
        let now=native_framework::native_handler_runtime::uptime_millis() as i64;
        if self.last_pre_dump_time_ms.load(Ordering::SeqCst)>0
            &&now.wrapping_sub(self.last_pre_dump_time_ms.load(Ordering::SeqCst))<20_000{return Ok(());}
        native_framework::native_trace_client::trace_begin(1<<6,Some("preDumpIfLockTooSlow()"));
        let result:Result<(),CallbackFailure>=(||{
            let dump_sf=Arc::new(std::sync::atomic::AtomicBool::new(true));
            let mut monitors=native_framework::native_array_map::ArrayMap::try_with_capacity(2)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            let service=self.service()?;
            monitors.try_insert("WindowManager".to_owned(),PreDumpTarget::Window(service.clone()))
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            let am=service.activity_manager_internal_for_policy().map_err(CallbackFailure::new)?;
            monitors.try_insert("ActivityManager".to_owned(),PreDumpTarget::Activity(am))
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            let latch=Arc::new(CountDownLatch::new(monitors.len() as i32)
                .map_err(|failure|unsafe{CallbackFailure::from_uncaught(failure)})?);
            for (name,target) in monitors.iter(){
                let monitor=Arc::new(PreDumpMonitor{_service:service.clone(),target:target.clone(),
                    name:name.clone(),latch:latch.clone(),dump_sf:dump_sf.clone(),start:now});
                #[cfg(native_services_image)]
                let thread = unsafe { native_thread_client::Thread::from_construction(
                    native_framework::native_thread::create_unnamed_rust(monitor),
                ) }.map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
                #[cfg(not(native_services_image))]
                let thread = {
                    let body = native_thread_client::Run {
                        context: Box::into_raw(Box::new(monitor)).cast(),
                        invoke: pre_dump_run,
                        release: pre_dump_release,
                    };
                    unsafe { native_thread_client::Thread::create_unnamed(Some(body)) }.map_err(|error| {
                        unsafe { pre_dump_release(body.context) };
                        unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) }
                    })?
                };
                let started=unsafe{thread.start()};
                if started.code!=0{
                    return Err(match native_thread_client::start_failure_uncaught(&started){
                        Some(failure)=>unsafe{CallbackFailure::from_uncaught(failure)},
                        None=>CallbackFailure::new(PreDumpStartFailure(started)),
                    });
                }
            }
            match latch.await_nanos_interruptibly(1_000_000_000){
                Ok(true)=>return Ok(()),Ok(false)=>(),
                // Original catches InterruptedException only and does not restore the flag.
                Err(interrupted)=>drop(interrupted),
            }
            self.last_pre_dump_time_ms.store(now,Ordering::SeqCst);
            log(4,"Pre-dump for unresponsive")?;
            let native_pids=if dump_sf.load(Ordering::Relaxed){
                let command="/system/bin/surfaceflinger".to_utf16_vec();
                native_framework::native_process_name::get_pids_for_commands(Some(&[Some(&command)]))?
            }else{None};
            let critical=crate::native_critical_event_log::CriticalEventLog::process_shared().map_err(CallbackFailure::new)?
                .log_lines_for_system_server_trace_file();
            let trace=crate::native_stack_traces_dump_helper::dump_stack_traces(&[std::process::id() as i32],
                native_pids.as_deref(),Some("Pre-dump"),Some(&critical))?;
            if let Some(file)=trace.trace_file{
                // Reuse the File owner's same getParent algorithm and child resolver.
                // The temporary parent File is only Native carrying form: no outward
                // identity, I/O or authority is added. Null/empty parent keep the original
                // File(String,String) branches; neither path is split/rebuilt by WMS.
                let parent=file.parent_file().map_err(|error|crate::native_stack_traces_dump_helper::file_failure(error.into()))?;
                let mut name=file.name().to_vec();name.extend("_pre".encode_utf16());
                let target=match parent.as_ref(){Some(parent)=>parent.child(Some(&name)),
                    None=>native_file_path_client::FilePath::new(Some(&name))}
                    .map_err(|error|crate::native_stack_traces_dump_helper::file_failure(error.into()))?;
                // Original boolean rename result is ignored; an actual Throwable is not.
                file.rename_to(&target).map_err(|error|crate::native_stack_traces_dump_helper::file_failure(error.into()))?;
            }
            Ok(())
        })();
        native_framework::native_trace_client::trace_end(1<<6);
        result
    }
}
