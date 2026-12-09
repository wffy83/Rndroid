// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original phase/user callbacks, registration, error recovery and color work.

use crate::wallpaper::{data::{self,WallpaperData,WallpaperRecord,SYSTEM,LOCK},service::WallpaperManagerService,
    reply::Reply,observer::WallpaperObserver};
use binder::{BinderFeatures,Interface,Strong};
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::{
    INativeUserSwitchObserver::{BnNativeUserSwitchObserver,INativeUserSwitchObserver},
    INativeUserSwitchReply::INativeUserSwitchReply};
use native_framework::{native_activity_thread_runtime::{BroadcastDelivery,BroadcastPendingResult,
    NativeBroadcastReceiver,NativeBroadcastReceiverObject,ReceiverCallbackError,ReceiverRegistrationSpec},
    native_package_monitor::PackageMonitorContext,native_intent::IntentFilter};
use native_handler_runtime::{CallbackFailure,Handler,HandlerError,MessageOptions,TypedEventDispatcher};
use std::sync::{Arc,Weak,atomic::Ordering};

fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
fn retired()->CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Other,"Wallpaper original authority publication is retired")) }
fn background()->Result<Handler,CallbackFailure> {
    native_framework::native_background_thread::BackgroundThread::process_shared()
        .map(|thread|thread.handler()).map_err(CallbackFailure::new)
}
fn files(user:i32)->Result<Vec<native_file_path_client::FilePath>,CallbackFailure> {
    let directory=data::directory(user)?;
    [data::SOURCE,data::CROP,data::LOCK_SOURCE,data::LOCK_CROP,data::INFO].iter()
        .map(|name|data::child(&directory,name)).collect()
}
enum Event {
    Colors { owner:Arc<WallpaperManagerService>,system:WallpaperRecord,lock:WallpaperRecord },
    Relabel { owner:Arc<WallpaperManagerService>,user:i32 },
}
struct Dispatch;
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self,event:Event) {
        if let Err(original)=self.try_dispatch(event) { std::panic::panic_any(original); }
    }
    fn try_dispatch(&self,event:Event)->Result<(),CallbackFailure> {
        match event {
            Event::Colors { owner,system,lock }=> {
                owner.notify_colors(&system,SYSTEM)?;
                owner.notify_colors(&lock,LOCK)?;
                // The original lambda reads mFallbackWallpaper when executed,
                // not when queued; the two explicit record captures stay live.
                let fallback=owner.fields.lock().unwrap().fallback.clone().ok_or_else(null)?;
                owner.notify_colors(&fallback,SYSTEM)
            },
            Event::Relabel { owner,user }=> {
                let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
                trace.trace_begin(&format!("Wallpaper_selinux_restorecon-{user}"))?;
                let result=(|| {
                    for file in files(user)? {
                        if file.exists().map_err(data::query_failure)? {
                            let _=native_framework::native_selinux::restorecon_file(Some(&file))?;
                        }
                    }
                    Ok(())
                })();
                let end=trace.trace_end();
                // Keep the enclosing original object through callback/trace
                // completion, including failure, rather than a detached user id.
                drop(owner);end?;result
            },
        }
    }
}
fn post(handler:&Handler,event:Event)->Result<(),CallbackFailure> {
    // The original Runnable captures are already strong BEFORE admission.
    // Pending owns them through rejection, queue discard, dispatch and release.
    match handler.typed(Arc::new(Dispatch)).send(event,MessageOptions::default()) {
        Ok(())|Err(HandlerError::QueueClosed)=>Ok(()),
        Err(HandlerError::CallbackFailed(original))=>Err(original),
        Err(error)=>Err(CallbackFailure::new(error)),
    }
}
enum ReceiverKind { UserRemoved,Shutdown }
struct Receiver { owner:Weak<WallpaperManagerService>,kind:ReceiverKind }
impl NativeBroadcastReceiver for Receiver {
    fn on_receive(&mut self,delivery:&BroadcastDelivery,_:&mut BroadcastPendingResult)
        ->Result<(),ReceiverCallbackError> {
        // The actual LocalServices/Lifecycle/Binder publications keep this
        // process authority live. The Context registration is an inward edge;
        // synchronous work retains the same object throughout every callback.
        let owner=self.owner.upgrade().ok_or_else(retired)?;
        match self.kind {
            ReceiverKind::UserRemoved if delivery.intent.action.as_deref()==Some("android.intent.action.USER_REMOVED")=>
                owner.remove_user(delivery.intent.extra_user_handle.unwrap_or(-10000))?,
            ReceiverKind::Shutdown if delivery.intent.action.as_deref()==Some("android.intent.action.ACTION_SHUTDOWN")=> {
                let _monitor=owner.monitor.enter();owner.fields.lock().unwrap().shutting_down=true;
            },_=>{},
        }
        Ok(())
    }
}
struct UserObserver(Arc<WallpaperManagerService>);
impl Interface for UserObserver {}
impl INativeUserSwitchObserver for UserObserver {
    fn r#onBeforeUserSwitching(&self,_:i32)->binder::Result<()> { Ok(()) }
    fn r#onUserSwitching(&self,user:i32,reply:Option<&Strong<dyn INativeUserSwitchReply>>)->binder::Result<()> {
        self.0.error_check(user).and_then(|_|self.0.switch_user(user,reply.cloned().map(Reply::UserSwitch)))
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn r#onUserSwitchComplete(&self,_:i32)->binder::Result<()> { Ok(()) }
    fn r#onForegroundProfileSwitch(&self,_:i32)->binder::Result<()> { Ok(()) }
    fn r#onLockedBootComplete(&self,_:i32)->binder::Result<()> { Ok(()) }
}
impl WallpaperManagerService {
    fn initialize(self:&Arc<Self>)->Result<(),CallbackFailure> {
        let context=PackageMonitorContext { application_context:self.context.as_ref().clone(),
            package_name:self.context.package_name(),feature_id:self.context.attribution_tag().map(str::to_owned),
            user_id:self.context.registration_user_id() };
        let handler=background()?;
        self.package_monitor.get().ok_or_else(null)?.register_in_context(&context,
            "com.android.server.wallpaper.WallpaperManagerService$MyPackageMonitor",
            Box::new(crate::wallpaper::package_monitor::MonitorReceiver::new(self)),&handler,Some(-1),true)?;
        let _=data::directory(0)?.mkdirs().map_err(data::file_failure)?;
        self.load_settings(0,false,SYSTEM|LOCK)?;
        let _=self.wallpaper_safe(0,SYSTEM)?;
        Ok(())
    }
    fn register_receiver(self:&Arc<Self>,kind:ReceiverKind,action:&str,class:&str)->Result<(),CallbackFailure> {
        let receiver=NativeBroadcastReceiverObject::new_with_class(class,
            Box::new(Receiver { owner:Arc::downgrade(self),kind }));
        let registered=native_framework::native_activity_thread_runtime::platform_receiver_in_context(
            &self.context,&receiver,None)?;
        let mut filter=IntentFilter::default();filter.add_action(action);
        let _=registered.register_filter(ReceiverRegistrationSpec {
            filter,package_name:self.context.package_name(),
            feature_id:self.context.attribution_tag().map(str::to_owned),
            receiver_id:Some(format!("{class}@{}",receiver.identity_hash_code())),
            required_permission:None,user_id:self.context.registration_user_id(),flags:0,
        }).map_err(|error|error.into_callback_failure())?;
        // LoadedApk's same Context registry retains the original dispatcher.
        Ok(())
    }
    fn system_ready(self:&Arc<Self>)->Result<(),CallbackFailure> {
        self.initialize()?;
        let wallpaper=self.fields.lock().unwrap().system.get(&0).cloned().flatten().ok_or_else(null)?;
        let image=self.image.get().ok_or_else(null)?.as_ref().ok_or_else(null)?;
        if wallpaper.lock().unwrap().next_component.as_ref()==Some(image) {
            let crop=wallpaper.lock().unwrap().crop.clone();
            if !crop.exists().map_err(data::query_failure)? {
                crate::wallpaper::data_parser::WallpaperCropper::generate_crop(self.cropper.get().ok_or_else(null)?.as_ref(),&wallpaper)?;
            }
            let crop=wallpaper.lock().unwrap().crop.clone();
            if !crop.exists().map_err(data::query_failure)? { self.clear_wallpaper(false,SYSTEM,0,None)?; }
        }
        self.register_receiver(ReceiverKind::UserRemoved,"android.intent.action.USER_REMOVED",
            "com.android.server.wallpaper.WallpaperManagerService$2")?;
        self.register_receiver(ReceiverKind::Shutdown,"android.intent.action.ACTION_SHUTDOWN",
            "com.android.server.wallpaper.WallpaperManagerService$3")?;
        let observer=BnNativeUserSwitchObserver::new_binder(UserObserver(self.clone()),BinderFeatures::default());
        match native_framework::native_activity_manager_framework_client::register_user_switch_observer(
            Some(&observer.as_binder()),Some("WallpaperManagerService")) {
            Ok(())=>Ok(()),
            Err(status)=> {
                let original=native_framework::native_binder_failure_sdk::status_to_callback_failure(status);
                if native_framework::native_binder_death::is_remote_callback_failure(&original) {
                    let cause=native_throwable_sdk::retained_cause(&original).ok_or_else(||original.clone())?;
                    Err(native_throwable_sdk::runtime_exception_cause(cause))
                } else { Err(original) }
            },
        }
    }
    pub(super) fn error_check(&self,user:i32)->Result<(),CallbackFailure> {
        for (which,name) in [(SYSTEM,"decode_record"),(LOCK,"decode_lock_record")] {
            let marker=data::child(&data::directory(user)?,name)?;
            if marker.exists().map_err(data::query_failure)? {
                crate::wallpaper::color_extraction::log(5,&format!("User:{user}, wallpaper tyep = {which}, wallpaper fail detect!! reset to default wallpaper"))?;
                let wallpaper=WallpaperData::new(user,which)?;
                if wallpaper.source_exists()? { let _=wallpaper.source.delete().map_err(data::query_failure)?; }
                if wallpaper.crop_exists()? { let _=wallpaper.crop.delete().map_err(data::query_failure)?; }
                let _=marker.delete().map_err(data::query_failure)?;
            }
        }
        Ok(())
    }
    pub(super) fn on_boot_phase(self:&Arc<Self>,phase:i32)->Result<(),CallbackFailure> {
        self.error_check(0)?;
        if phase==550 { self.system_ready()?; }
        else if phase==600 { self.switch_user(0,None)?; }
        Ok(())
    }
    pub(super) fn switch_user(self:&Arc<Self>,user:i32,reply:Option<Reply>)->Result<(),CallbackFailure> {
        let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
        trace.trace_begin(&format!("Wallpaper_switch-user-{user}"))?;
        let result=(|| {
            let (system,lock)={
                let _monitor=self.monitor.enter();
                if self.fields.lock().unwrap().current_user==user { return Ok(()); }
                self.fields.lock().unwrap().current_user=user;
                let system=self.wallpaper_safe(user,SYSTEM)?;
                let live=self.lockscreen_live.load(Ordering::Relaxed);
                let lock=if live {
                    if system.lock().unwrap().which==(SYSTEM|LOCK) { system.clone() } else { self.wallpaper_safe(user,LOCK)? }
                } else { self.fields.lock().unwrap().lock.get(&user).cloned().flatten().unwrap_or_else(||system.clone()) };
                if system.lock().unwrap().observer.is_none() {
                    let observer=WallpaperObserver::new(self,&system)?;
                    system.lock().unwrap().observer=Some(observer.clone());
                    observer.start_watching()?;
                }
                if live&&!Arc::ptr_eq(&lock,&system) { self.switch_wallpaper(&lock,None)?; }
                self.switch_wallpaper(&system,reply)?;
                (system,lock)
            };
            let handler=crate::native_fg_thread::FgThread::process_shared().map_err(CallbackFailure::new)?.handler();
            post(&handler,Event::Colors { owner:self.clone(),system,lock })
        })();
        trace.trace_end()?;result
    }
    pub(super) fn on_unlock_user(self:&Arc<Self>,user:i32)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter();
        if self.fields.lock().unwrap().current_user!=user { return Ok(()); }
        if self.lockscreen_live.load(Ordering::Relaxed) {
            // Read each flag at its original statement: switching the home
            // wallpaper may synchronously change the later lock flag.
            for which in [SYSTEM,LOCK] {
                let waiting={ let fields=self.fields.lock().unwrap();
                    if which==SYSTEM { fields.home_waiting_unlock } else { fields.lock_waiting_unlock } };
                if waiting { let wallpaper=self.wallpaper_safe(user,which)?;
                    self.switch_wallpaper(&wallpaper,None)?;self.notify_callbacks(&wallpaper)?; }
            }
        }
        if self.fields.lock().unwrap().waiting_unlock&&!self.lockscreen_live.load(Ordering::Relaxed) {
            let wallpaper=self.wallpaper_safe(user,SYSTEM)?;
            self.switch_wallpaper(&wallpaper,None)?;self.notify_callbacks(&wallpaper)?;
        }
        if !self.fields.lock().unwrap().restorecon.get(&user).copied().unwrap_or(false) {
            self.fields.lock().unwrap().restorecon.insert(user,true);
            post(&background()?,Event::Relabel { owner:self.clone(),user })?;
        }
        Ok(())
    }
    fn stop_observer(&self,wallpaper:Option<WallpaperRecord>) {
        if let Some(wallpaper)=wallpaper {
            let observer=wallpaper.lock().unwrap().observer.clone();
            if let Some(observer)=observer {
                observer.stop_watching();
                let old=wallpaper.lock().unwrap().observer.take();drop(old);
            }
        }
    }
    fn remove_user(&self,user:i32)->Result<(),CallbackFailure> {
        if user<1 { return Ok(()); }
        let _monitor=self.monitor.enter();
        let (system,lock)={ let fields=self.fields.lock().unwrap();
            (fields.system.get(&user).cloned().flatten(),fields.lock.get(&user).cloned().flatten()) };
        self.stop_observer(system);self.stop_observer(lock);
        let removed={ let mut fields=self.fields.lock().unwrap();
            (fields.system.remove(&user),fields.lock.remove(&user)) };drop(removed);
        for file in files(user)? { let _=file.delete().map_err(data::query_failure)?; }
        self.fields.lock().unwrap().restorecon.remove(&user);
        Ok(())
    }
}
