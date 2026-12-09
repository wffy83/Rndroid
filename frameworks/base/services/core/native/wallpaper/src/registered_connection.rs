// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperConnection ServiceConnection/Runnables on LoadedApk's
//! original dispatch and main/Fg Handlers, never a replacement worker queue.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{binding::component_trace,color_extraction,connection::WallpaperConnection,
    data::WallpaperRecord,service::{WallpaperManagerService,callback_warning}};
use binder::{SpIBinder,Strong};
use native_framework::native_context_impl::{NativeServiceConnection,NativeServiceConnectionCallbacks};
use native_framework::native_intent::ComponentName;
use native_framework::native_wallpaper_service::connection::IWallpaperConnection;
use native_handler_runtime::{CallbackFailure,Handler,HandlerError,MessageOptions,TypedEventDispatcher};
use std::{any::Any,sync::{Arc,Weak}};

fn retired()->CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Other,"WallpaperConnection actual enclosing publication is retired")) }
fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
struct Registration {
    owner:Weak<WallpaperManagerService>,wallpaper:WallpaperRecord,
    connection:Arc<WallpaperConnection>,stub:Strong<dyn IWallpaperConnection>,
}
struct Source {
    owner:Arc<WallpaperManagerService>,wallpaper:WallpaperRecord,
    connection:Arc<WallpaperConnection>,_stub:Strong<dyn IWallpaperConnection>,
}
impl Registration {
    fn source(&self)->Result<Arc<Source>,CallbackFailure> {
        Ok(Arc::new(Source { owner:self.owner.upgrade().ok_or_else(retired)?,
            wallpaper:self.wallpaper.clone(),connection:self.connection.clone(),_stub:self.stub.clone() }))
    }
}
pub(super) fn new_registration(owner:&Arc<WallpaperManagerService>,wallpaper:&WallpaperRecord,
    connection:&Arc<WallpaperConnection>,stub:Strong<dyn IWallpaperConnection>)
    ->Result<NativeServiceConnection,CallbackFailure> {
    let registration:Arc<dyn NativeServiceConnectionCallbacks>=Arc::new(Registration {
        owner:Arc::downgrade(owner),wallpaper:wallpaper.clone(),connection:connection.clone(),stub });
    connection.registration.set(Arc::downgrade(&registration)).unwrap_or_else(|retired| {
        drop(retired);panic!("same original ServiceConnection issuer");
    });
    Ok(owner.activity_thread.service_connection(registration))
}
impl NativeServiceConnectionCallbacks for Registration {
    fn retain_owner_for_dispatch(&self)->Result<Option<Arc<dyn Any+Send+Sync>>,CallbackFailure> {
        // Runtime calls this BEFORE enqueue/admission, not at dequeue. Its
        // Pending payload owns all original objects through rejection/cancel,
        // callback unwind, and foreign release returning to resident Runtime.
        Ok(Some(self.source()?))
    }
    fn on_service_connected(&self,name:&ComponentName,endpoint:&SpIBinder)->Result<(),String> {
        self.on_service_connected_typed(name,endpoint).map_err(|error|error.to_string())
    }
    fn on_service_disconnected(&self,name:&ComponentName)->Result<(),String> {
        self.on_service_disconnected_typed(name).map_err(|error|error.to_string())
    }
    fn on_binding_died(&self,_:&ComponentName)->Result<(),String> { Ok(()) }
    fn on_null_binding(&self,_:&ComponentName)->Result<(),String> { Ok(()) }
    fn on_service_connected_typed(&self,name:&ComponentName,endpoint:&SpIBinder)->Result<(),CallbackFailure> {
        let source=self.source()?;
        source.connection.connected(&source.owner,&source.wallpaper,name,endpoint)
    }
    fn on_service_disconnected_typed(&self,name:&ComponentName)->Result<(),CallbackFailure> {
        let source=self.source()?;
        source.connection.disconnected(&source.owner,&source.wallpaper,name)
    }
}
#[derive(Clone,Copy)]
enum TaskKind { Reset,Rebind,Disconnect }
struct Task { source:Arc<Source>,kind:TaskKind }
struct Dispatch;
impl TypedEventDispatcher<Task> for Dispatch {
    fn dispatch(&self,event:Task) {
        if let Err(original)=self.try_dispatch(event) { std::panic::panic_any(original); }
    }
    fn try_dispatch(&self,event:Task)->Result<(),CallbackFailure> {
        let source=&event.source;
        match event.kind {
            TaskKind::Disconnect=>source.connection.disconnect_task(&source.owner,&source.wallpaper),
            TaskKind::Reset=> {
                let _monitor=source.owner.monitor.enter();
                if source.owner.fields.lock().unwrap().shutting_down {
                    color_extraction::log(4,"Ignoring relaunch timeout during shutdown")?;
                    return Ok(());
                }
                let (updating,user)={ let data=source.wallpaper.lock().unwrap();(data.updating,data.user_id) };
                if !updating&&user==source.owner.fields.lock().unwrap().current_user {
                    let component=source.wallpaper.lock().unwrap().component.clone();
                    color_extraction::log(5,&format!("{}, reverting to built-in wallpaper!",
                        component_trace("Wallpaper reconnect timed out for ",component.as_ref())?))?;
                    source.owner.clear_wallpaper(true,crate::wallpaper::data::SYSTEM,user,None)?;
                }
                Ok(())
            },
            TaskKind::Rebind=>source.connection.try_rebind(&source.owner,&source.wallpaper),
        }
    }
}
fn post(source:Arc<Source>,kind:TaskKind,handler:&Handler,delay:u64)->Result<(),CallbackFailure> {
    let token=match kind { TaskKind::Reset=>source.connection.reset,
        TaskKind::Rebind=>source.connection.rebind,TaskKind::Disconnect=>source.connection.disconnect };
    let result=handler.typed(Arc::new(Dispatch)).send_delayed(Task { source,kind },delay,
        MessageOptions { callback_token:Some(token),..MessageOptions::default() });
    match result {
        Ok(())|Err(HandlerError::QueueClosed)=>Ok(()),
        Err(HandlerError::CallbackFailed(original))=>Err(original),
        Err(error)=>Err(CallbackFailure::new(error)),
    }
}
fn fg()->Result<Handler,CallbackFailure> {
    crate::native_fg_thread::FgThread::process_shared().map(|fg|fg.handler()).map_err(CallbackFailure::new)
}
impl WallpaperConnection {
    fn source(&self)->Result<Arc<Source>,CallbackFailure> {
        let owner=self.owner.upgrade().ok_or_else(retired)?;
        let wallpaper=self.wallpaper.upgrade().ok_or_else(retired)?;
        let callbacks=self.registration.get().and_then(Weak::upgrade).ok_or_else(retired)?;
        // The actual registered object owns the same connection. Recovering
        // it through its typed constructor is not an opaque layout cast.
        let retained=callbacks.retain_owner_for_dispatch()?.ok_or_else(retired)?;
        let source=retained.downcast::<Source>().map_err(|_|retired())?;
        if !Arc::ptr_eq(&source.owner,&owner)||!Arc::ptr_eq(&source.wallpaper,&wallpaper) {
            return Err(retired());
        }
        Ok(source)
    }
    fn connected(&self,owner:&WallpaperManagerService,wallpaper:&WallpaperRecord,
        name:&ComponentName,endpoint:&SpIBinder)->Result<(),CallbackFailure> {
        let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
        trace.trace_begin(&format!("WPMS.onServiceConnected-{name}"))?;
        {
            let _monitor=owner.monitor.enter();
            if wallpaper.lock().unwrap().connection.as_ref().map_or(false,|value|
                std::ptr::eq(Arc::as_ptr(value),self)) {
                let service=native_framework::native_wallpaper_service::service::from_binder(endpoint.clone())
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
                let old=self.fields.lock().unwrap().service.replace(service);drop(old);
                let attached=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
                attached.trace_begin("WPMS.attachServiceLocked")?;
                self.for_each_display(|connector|connector.connect(self,owner,wallpaper))?;
                attached.trace_end()?;
                if !owner.fields.lock().unwrap().fallback.as_ref().map_or(false,|value|Arc::ptr_eq(value,wallpaper)) {
                    let user=wallpaper.lock().unwrap().user_id;
                    owner.save_settings(user)?;
                }
                self.remove_tasks(owner,true)?;
            }
        }
        trace.trace_end()
    }
    fn disconnected(&self,owner:&WallpaperManagerService,wallpaper:&WallpaperRecord,name:&ComponentName)
        ->Result<(),CallbackFailure> {
        let _monitor=owner.monitor.enter();
        color_extraction::log(5,&format!("Wallpaper service gone: {name}"))?;
        let component=wallpaper.lock().unwrap().component.clone();
        if component.as_ref().map(|value|value.package_utf16())!=Some(name.package_name().to_utf16_vec().as_slice())
            ||component.as_ref().map(|value|value.class_utf16())!=Some(name.class_name().to_utf16_vec().as_slice()) {
            color_extraction::log(6,&component_trace("Does not match expected wallpaper component ",component.as_ref())?)?;
        }
        let old=self.fields.lock().unwrap().service.take();drop(old);
        self.for_each_display(|connector| { let old=connector.engine.lock().unwrap().take();drop(old);Ok(()) })?;
        if wallpaper.lock().unwrap().connection.as_ref().map_or(false,|value|
            std::ptr::eq(Arc::as_ptr(value),self))&&!wallpaper.lock().unwrap().updating {
            let handler=owner.context.main_thread_handler()
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            post(self.source()?,TaskKind::Disconnect,&handler,1000)?;
        }
        Ok(())
    }
    pub(super) fn remove_tasks(&self,owner:&WallpaperManagerService,connected:bool)->Result<(),CallbackFailure> {
        let _=fg()?.remove_callbacks(self.reset,None);
        if connected {
            let handler=owner.context.main_thread_handler().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let _=handler.remove_callbacks(self.rebind,None);
            let handler=owner.context.main_thread_handler().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let _=handler.remove_callbacks(self.disconnect,None);
        } else {
            let handler=owner.context.main_thread_handler().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let _=handler.remove_callbacks(self.disconnect,None);
            let handler=owner.context.main_thread_handler().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let _=handler.remove_callbacks(self.rebind,None);
        }
        Ok(())
    }
    pub(super) fn finish_reply(&self,message:&str)->Result<(),CallbackFailure> {
        let reply=self.fields.lock().unwrap().reply.clone();
        if let Some(reply)=reply {
            if let Err(original)=reply.send() {
                if native_framework::native_binder_death::is_remote_callback_failure(&original) {
                    callback_warning(message,&original)?;
                } else { return Err(original); }
            }
            let old=self.fields.lock().unwrap().reply.take();drop(old);
        }
        Ok(())
    }
    fn disconnect_task(&self,owner:&WallpaperManagerService,wallpaper:&WallpaperRecord)
        ->Result<(),CallbackFailure> {
        let _monitor=owner.monitor.enter();
        if !wallpaper.lock().unwrap().connection.as_ref().map_or(false,|value|
            std::ptr::eq(Arc::as_ptr(value),self)) {
            color_extraction::log(4,"Wallpaper changed during disconnect tracking; ignoring")?;
            return Ok(());
        }
        let (component,updating,user,last_died)={ let data=wallpaper.lock().unwrap();
            (data.component.clone(),data.updating,data.user_id,data.last_died) };
        if !updating&&user==owner.fields.lock().unwrap().current_user
            &&component!=*owner.default_component.get().ok_or_else(null)?
            &&component!=*owner.image.get().ok_or_else(null)? {
            let now=native_handler_runtime::uptime_millis() as i64;
            if last_died!=0&&last_died.wrapping_add(10000)>now {
                color_extraction::log(5,"Reverting to built-in wallpaper!")?;
                owner.clear_wallpaper(true,crate::wallpaper::data::SYSTEM,user,None)?;
            } else {
                wallpaper.lock().unwrap().last_died=now;
                self.try_rebind(owner,wallpaper)?;
            }
        }
        Ok(())
    }
    fn try_rebind(&self,owner:&WallpaperManagerService,wallpaper:&WallpaperRecord)
        ->Result<(),CallbackFailure> {
        let _monitor=owner.monitor.enter();
        if wallpaper.lock().unwrap().updating { return Ok(()); }
        let component=wallpaper.lock().unwrap().component.clone();
        if owner.source()?.bind_component(component,true,false,wallpaper,None)? {
            let connection=wallpaper.lock().unwrap().connection.clone().ok_or_else(null)?;
            let handler=fg()?;
            let _=handler.remove_callbacks(connection.reset,None);
            post(connection.source()?,TaskKind::Reset,&handler,10000)?;
            color_extraction::log(4,&component_trace("Started wallpaper reconnect timeout for ",
                wallpaper.lock().unwrap().component.as_ref())?)?;
        } else if (native_handler_runtime::uptime_millis() as i64)
            .wrapping_sub(wallpaper.lock().unwrap().last_died)<10000 {
            color_extraction::log(5,"Rebind fail! Try again later")?;
            let handler=owner.context.main_thread_handler().map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            post(self.source()?,TaskKind::Rebind,&handler,1000)?;
        } else {
            color_extraction::log(5,"Reverting to built-in wallpaper!")?;
            let user=wallpaper.lock().unwrap().user_id;
            owner.clear_wallpaper(true,crate::wallpaper::data::SYSTEM,user,None)?;
            // This original EventLog branch is never reached for selected Image
            // or system-default components. It remains explicit, not a fake log.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Wallpaper custom component crash EventLog writer is not implemented")));
        }
        Ok(())
    }
}
