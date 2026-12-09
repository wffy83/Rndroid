// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.graphics.GraphicsStatsService, in its original Framework owner.
//! SystemServer publishes this actual Binder after the complete constructor.
//! HWUI, Core collections, shared memory, AlarmManager and the original Handler
//! own their existing state; this service supplies no parallel transport/table.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_environment_root;
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{Interface,SpIBinder,Strong};
use native_application_abi::SourceLease;
use crate::native_context_impl::{NativeApplicationContext,NativeContextAppOpsManager,
    NativeContextAlarmManager,NativeAppOpsConstructionError};
use native_handler_runtime::{CallbackFailure,Handler,HandlerThread,message_abi::HandlerCallbackReference};
use native_array_list_client::{ResidentArrayList,ResidentObjectValue};
use native_file_path_client::FilePath;
use crate::native_graphics_stats::{IGraphicsStats,IGraphicsStatsCallback,BnGraphicsStats};
use native_monitor_client::Monitor;
use crate::native_parcel_file_descriptor::ParcelFileDescriptor;
use std::{ffi::c_void,sync::{Arc,Mutex,MutexGuard,Weak,atomic::{AtomicBool,Ordering}}};
mod buffers;
mod history;
mod hwui;
use buffers::{ActiveBuffer,HistoricalBuffer};
type Result<T>=std::result::Result<T,CallbackFailure>;
const TAG:&str="GraphicsStatsService";
const SAVE_BUFFER:i32=1;
const DELETE_OLD:i32=2;
// Same original toArray result. Its entire old array survives every callback
// and any escaping failure. Values retire before the enclosing service guard.
struct RotationSnapshot{
    values:Vec<Option<ResidentObjectValue>>,
    _owner:Arc<GraphicsStatsService>,
}
/// Original class's same allocation. Its only process-global strong reference
/// is the original nativeInit global receiver, in hwui.cpp.
pub struct GraphicsStatsService{
    ashmem_size:i32,
    zero_data:Arc<[u8]>,
    context:NativeApplicationContext,
    app_ops:Option<NativeContextAppOpsManager>,
    alarm:Option<NativeContextAlarmManager>,
    lock:Monitor,
    active:ResidentArrayList,
    directory:FilePath,
    file_lock:Monitor,
    handler:Mutex<Option<Handler>>,
    rotate_is_scheduled:AtomicBool,
    same:Weak<Self>,
}
impl GraphicsStatsService{
    /// Executes the original constructor, including its one disk HandlerThread
    /// and unconditional stats pull registration. Drop never quits the thread.
    fn construct(context:NativeApplicationContext)->Result<Arc<Self>>{
        let ashmem_size=hwui::ashmem_size();
        let mut zero=Vec::new();zero.try_reserve_exact(ashmem_size as usize)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        zero.resize(ashmem_size as usize,0);
        let monitor=Monitor::new();
        let active=ResidentArrayList::new()?;
        let file_lock=Monitor::new();
        let app_ops=context.appops_manager().map_err(|error|match error{
            NativeAppOpsConstructionError::Framework(status)=>status_failure(status),
            error=>CallbackFailure::new(error),
        })?;
        let alarm=context.alarm_manager().map_err(status_failure)?;
        let root=native_environment_root::data_path().map_err(|error|match error.into_uncaught(){
            Ok(original)=>unsafe{CallbackFailure::from_uncaught(original)},Err(error)=>CallbackFailure::new(error)})?;
        let system=FilePath::new(Some(root)).map_err(file_error)?
            .child(Some(&units("system"))).map_err(file_error)?;
        let directory=system.child(Some(&units("graphicsstats"))).map_err(file_error)?;
        let _=directory.mkdirs().map_err(file_error)?;
        if !directory.exists().map_err(file_error)?{
            return Err(native_throwable_sdk::illegal_state_message(Some(&units(&format!(
                "Graphics stats directory does not exist: {}",display_path(&directory)?)))));
        }
        let service=Arc::new_cyclic(|same|Self{ashmem_size,zero_data:zero.into(),context,
            app_ops,alarm,lock:monitor,active,directory,file_lock,handler:Mutex::new(None),
            rotate_is_scheduled:AtomicBool::new(false),same:same.clone()});
        let bgthread=HandlerThread::start("GraphicsStats-disk",10)
            .map_err(native_handler_runtime::callback_failure_from_io)?;
        let callback=Arc::new(WriteOutCallback{owner:Arc::downgrade(&service)});
        let descriptor=HandlerCallbackReference{context:Arc::as_ptr(&callback).cast(),
            retain:retain_callback,release:release_callback,handle_message};
        let handler=unsafe{Handler::new_callback_on_queue(bgthread.looper_queue().as_ref(),Some(&descriptor),None)}?;
        *lock(&service.handler)=Some(handler);
        // The original native global reference is published only after the
        // complete Handler assignment. It retains this actual service Arc.
        unsafe{hwui::init(service.clone());}
        Ok(service)
    }
    fn strong(&self)->Result<Arc<Self>>{
        self.same.upgrade().ok_or_else(||boundary("expired nonnull GraphicsStatsService"))
    }
    fn handler(&self)->Handler{lock(&self.handler).as_ref().expect("constructed mWriteOutHandler").clone()}
    fn schedule_rotate_locked(self:&Arc<Self>)->Result<()>{
        if self.rotate_is_scheduled.load(Ordering::Relaxed){return Ok(());}
        self.rotate_is_scheduled.store(true,Ordering::Relaxed);
        let mut calendar=normalize_date(now())?;
        calendar.add_days(1);
        let listener=crate::native_alarm_manager_client::OnAlarmListener::for_owner(self,|same|same.on_alarm());
        self.alarm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_listener(1,calendar.time_in_millis(),0,0,Some(TAG),&listener,Some(&self.handler()),None)
            .map_err(status_failure)
    }
    fn on_alarm(self:Arc<Self>)->Result<()>{
        let active={
            let _guard=self.lock.enter();
            self.rotate_is_scheduled.store(false,Ordering::Relaxed);
            self.schedule_rotate_locked()?;
            // Real Core toArray snapshot, before the first potentially local
            // callback; reentrant remove/add affects only the new live list.
            unsafe{self.active.to_array_resident()?}
        };
        let snapshot=Arc::new(RotationSnapshot{values:active,_owner:self.clone()});
        let result=(||{
        for active in &snapshot.values{
            let active=unsafe{buffers::active_from_reference(active.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_reference())?};
            if let Err(status)=active.callback.on_rotate_graphics_stats_buffer(){
                let error=status_failure(status);
                if !native_binder_death::is_remote_callback_failure(&error){return Err(error);}
                let message=native_core_oj::native_formatter_string_argument::format_default_values(
                    &units("Failed to notify '%s' (pid=%d) to rotate buffers"),&[
                        native_core_oj::native_formatter_string_argument::Value::String(Some(&active.info.package)),
                        native_core_oj::native_formatter_string_argument::Value::Integer(Some(active.pid))])?;
                warn_units(&message,Some(&error))?;
            }
        }
        self.send_message(DELETE_OLD,None,10000)?;
        Ok(())
        })();
        // Resident Frame guard release occurs only after the original error's
        // readout and release return; no earlier callback retires old elements.
        result
    }
    fn request(self:&Arc<Self>,package:Option<&[u16]>,token:Option<Strong<dyn IGraphicsStatsCallback>>)
        ->Result<Arc<ParcelFileDescriptor>>{
        let uid=binder::ThreadState::get_calling_uid() as i32;
        let pid=binder::ThreadState::get_calling_pid();
        let _identity=native_binder_process::BinderCallingIdentity::clear();
        let scalar=package.map(String::from_utf16).transpose()
            .map_err(|_|boundary("GraphicsStats AppOps malformed UTF-16 package lowering is unpaired"))?;
        self.app_ops.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .check_package_string(uid,scalar.as_deref()).map_err(|error|status_failure(error.into_status()))?;
        let manager=self.context.package_manager().map_err(status_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info=manager.package_info_original_as_user(package,0,uid/100_000).map_err(status_failure)?;
        let Some(info)=info else{return Err(native_binder_death::remote_exception::new_exception(
            &format!("Unable to find package: '{}'",scalar.as_deref().unwrap_or("null"))));};
        let _guard=self.lock.enter();
        let buffer=self.fetch_active_locked(token,uid,pid,package,info.versionCode)?;
        self.schedule_rotate_locked()?;
        buffer.pfd()
    }
    fn fetch_active_locked(self:&Arc<Self>,token:Option<Strong<dyn IGraphicsStatsCallback>>,
        uid:i32,pid:i32,package:Option<&[u16]>,version:i64)->Result<Arc<ActiveBuffer>>{
        let size=self.active.size()?;
        let today=normalize_date(now())?.time_in_millis();
        for index in 0..size{
            let value=unsafe{self.active.get_resident(index)?}
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let buffer=unsafe{buffers::active_from_reference(value.as_reference())?};
            if buffer.pid==pid&&buffer.uid==uid{
                if buffer.start_time()<today{buffer.binder_died()?;break;}
                return Ok(buffer);
            }
        }
        let buffer=match ActiveBuffer::new(self,token,uid,pid,package,version){
            Ok(value)=>value,Err(error)if is_io(&error)=>return Err(
                native_binder_death::remote_exception::new_exception("Failed to allocate space")),
            Err(error)=>return Err(error),
        };
        let original=buffers::active_reference(&buffer);
        unsafe{self.active.add_resident(Some(&original),buffer.object_token().as_raw())?;}
        Ok(buffer)
    }
    fn process_died(self:&Arc<Self>,buffer:&Arc<ActiveBuffer>)->Result<()>{
        {
            let _guard=self.lock.enter();
            let index=unsafe{self.active.index_of_identity(Some(buffer.object_token().as_raw()))?};
            if index>=0{let _retired=unsafe{self.active.remove_resident(index)?};}
        }
        // Copy/read/send errors precede close, except the original IOException
        // catch which logs then continues to closeAllBuffers.
        match HistoricalBuffer::new(self,buffer){
            Ok(data)=>self.send_message(SAVE_BUFFER,Some(data),0)?,
            Err(error)if is_io(&error)=>warn(&format!("Failed to copy graphicsstats from {}",
                buffer.package()),Some(&error))?,
            Err(error)=>return Err(error),
        }
        buffer.close_all()
    }
    fn send_message(self:&Arc<Self>,what:i32,data:Option<Arc<HistoricalBuffer>>,delay:i64)->Result<()>{
        let message = crate::native_message::ObtainedMessage::obtain();
        message.set_what(what);
        message.set_rust_object(data.map(|value| value as Arc<dyn crate::native_message::RustMessageObject>));
        let target = unsafe {
            Handler::from_owned_native_handle(crate::native_handler_runtime_owner::handler_with_source_lease(
                self.handler().into_owned_native_handle(), SourceLease::Rust(self.clone())))
        };
        message.send_delayed(target, delay)?;
        Ok(())
    }
}
/// Original SystemServer constructor result. Exactly ONE Stub/Binder is
/// created for this service, after its constructor. A repeated asBinder call
/// uses that returned SpIBinder; this function is never a Binder getter.
pub fn new_service(context:NativeApplicationContext)->Result<SpIBinder>{
    let service=GraphicsStatsService::construct(context)?;
    Ok(BnGraphicsStats::new_binder(ServiceBinder(service),binder::BinderFeatures::default()).as_binder())
}
struct ServiceBinder(Arc<GraphicsStatsService>);
impl Interface for ServiceBinder{
    fn dump(&self,_file:&std::fs::File,_args:&[&std::ffi::CStr])->std::result::Result<(),binder::StatusCode>{
        // Shell dumpsys is not part of the selected constructor/request/pull
        // path. Do not inherit Interface's empty successful dump response.
        Err(binder::StatusCode::UNKNOWN_TRANSACTION)
    }
}
impl IGraphicsStats for ServiceBinder{
    fn request_buffer_for_process(&self,package:Option<&[u16]>,token:Option<Strong<dyn IGraphicsStatsCallback>>)
        ->binder::Result<Option<Arc<ParcelFileDescriptor>>>{
        self.0.request(package,token).map(Some).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
struct WriteOutCallback{owner:Weak<GraphicsStatsService>}
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
unsafe extern "C" fn retain_callback(data:*const c_void){Arc::increment_strong_count(data.cast::<WriteOutCallback>());}
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
unsafe extern "C" fn release_callback(data:*const c_void){drop(Arc::from_raw(data.cast::<WriteOutCallback>()));}
// API: M:android.os.Handler.Callback#handleMessage(android.os.Message)
unsafe extern "C" fn handle_message(data:*const c_void,message:*const c_void,handled:*mut bool)->*mut c_void{
    let result=(||{let owner=(*data.cast::<WriteOutCallback>()).owner.upgrade()
        .ok_or_else(||boundary("non-null GraphicsStats Handler.Callback outer retired"))?;
        let what=crate::native_message::native_message_scalars(message).what;
        match what{
            SAVE_BUFFER=>{let value=crate::native_message::rust_object(message).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let historical=value.as_any().downcast_ref::<HistoricalBuffer>()
                    .ok_or_else(||boundary("Message.obj is not original HistoricalBuffer"))?;
                owner.save_buffer(historical)?;},
            DELETE_OLD=>owner.delete_old_buffers()?,_=>{},
        }
        handled.write(true);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
fn units(text:&str)->Vec<u16>{text.to_utf16_vec()}
fn now()->i64{native_system_time::current_time_millis()}
#[cfg(native_framework_libcore)]
fn normalize_date(timestamp: i64) -> Result<crate::native_core_oj::native_calendar::SelectedCalendar> {
    use crate::native_core_oj::{native_calendar, native_time_zone};
    let zone = native_time_zone::TimeZone::get(&units("UTC"))
        .map_err(native_time_zone_client::into_callback_failure)?;
    let mut calendar = native_calendar::get_instance_for_zone_owned(&zone)
        .map_err(native_calendar::SelectedError::into_callback_failure)?;
    calendar.set_time_in_millis(timestamp);
    calendar.set_clock_fields([0, 0, 0, 0]);
    Ok(calendar)
}
#[cfg(not(native_framework_libcore))]
fn normalize_date(timestamp:i64)->Result<native_calendar_client::Calendar>{
    let zone=native_time_zone_client::TimeZone::get(&units("UTC"))
        .map_err(native_time_zone_client::into_callback_failure)?;
    let mut calendar=native_calendar_client::Calendar::get_instance_for_zone(&zone).map_err(calendar_failure)?;
    calendar.set_time_in_millis(timestamp);calendar.set_clock_fields([0,0,0,0]);Ok(calendar)
}
#[cfg(not(native_framework_libcore))]
fn calendar_failure(error:native_calendar_client::Error)->CallbackFailure{
    // Core alone interprets its original Outcome. The SDK Error retains that
    // immutable same result and all actual nested failure/source owners.
    let readout=error.view().original;
    if readout.context.is_null(){return CallbackFailure::new(error);}
    // API: M:java.util.Calendar#getInstance(java.util.TimeZone)
    unsafe extern "C" fn release(payload:*mut c_void){drop(Box::from_raw(payload.cast::<native_calendar_client::Error>()));}
    // API: M:java.util.Calendar#getInstance(java.util.TimeZone)
    unsafe extern "C" fn describe(payload:*const c_void,output:*mut c_void,text:native_thread_abi::Text){
        let message=(*payload.cast::<native_calendar_client::Error>()).to_string();
        text(output,message.as_ptr(),message.len());
    }
    unsafe{CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure{
        error:native_thread_abi::Failure{payload:Box::into_raw(Box::new(error)).cast(),destroy:Some(release),describe:Some(describe)},
        thread_death:readout.operations.thread_death,
        // Runtime prints through the actual readout context, not our Error box.
        print_stack:None,readout,
    })}
}
fn file_error(error:impl Into<native_file_path_client::OperationError>)->CallbackFailure{
    match error.into().into_uncaught(){Ok(original)=>unsafe{CallbackFailure::from_uncaught(original)},
        Err(error)=>CallbackFailure::new(error)}
}
fn display_path(file:&FilePath)->Result<String>{
    String::from_utf16(file.absolute_file().map_err(file_error)?.as_utf16())
        .map_err(|_|boundary("GraphicsStats diagnostic File path UTF-16 is unpaired"))
}
fn is_io(error:&CallbackFailure)->bool{
    native_throwable_sdk::has_catch_membership(error,native_throwable_sdk::CatchMembership::IOException)
}
fn status_failure(error:binder::Status)->CallbackFailure{
    native_binder_failure_sdk::status_to_callback_failure(error)
}
fn warn(message:&str,error:Option<&CallbackFailure>)->Result<()>{
    warn_units(&units(message),error)
}
fn warn_units(message:&[u16],error:Option<&CallbackFailure>)->Result<()>{
    match error{
        Some(error)=>{let readout=native_throwable_sdk::borrowed_readout(error).ok_or_else(||error.clone())?;
            // Original Log.w uses MAIN/WARN printlns, sharing one line writer
            // for the UTF-16 message and this same Throwable (not Slog's single record).
            unsafe{crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN,5,
                &units(TAG),message,readout)}.map_err(|completion|crate::native_log_output::LogPrintFailure::into_callback_failure(completion))?;},
        None=>{crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,Some(&units(TAG)),Some(message))?;},
    }Ok(())
}
fn boundary(message:&'static str)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
