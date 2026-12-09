// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! MyPackageMonitor's actual overrides. The base filters/events remain the
//! shared Framework PackageMonitor, including its original Background Handler.
use crate::wallpaper::{data::{WallpaperRecord,SYSTEM},service::WallpaperManagerService,
    binding::{scalar,component_trace},color_extraction};
use native_framework::{native_activity_thread_runtime::{NativeBroadcastReceiver,BroadcastDelivery,
    BroadcastPendingResult,ReceiverCallbackError},native_package_monitor::{PackageEvents,PackageCallbacks}};
use native_framework::native_intent::{Intent,Utf16ComponentName};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Weak};

pub(super) struct MonitorReceiver { owner:Weak<WallpaperManagerService>,events:PackageEvents }
impl MonitorReceiver { pub(super) fn new(owner:&Arc<WallpaperManagerService>)->Self {
    Self { owner:Arc::downgrade(owner),events:PackageEvents::new() }
} }
fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
impl NativeBroadcastReceiver for MonitorReceiver {
    fn on_receive(&mut self,delivery:&BroadcastDelivery,pending:&mut BroadcastPendingResult)
        ->Result<(),ReceiverCallbackError> {
        let owner=self.owner.upgrade().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"MyPackageMonitor original publication retired")))?;
        if let Some(code)=self.events.receive(&delivery.intent,&Callbacks(owner))? {
            let mut result=pending.result();result.code=code;pending.set_result(result)?;
        }
        Ok(())
    }
}
struct Callbacks(Arc<WallpaperManagerService>);
fn package(component:&Utf16ComponentName,name:&str)->bool {
    component.package_utf16().iter().copied().eq(name.encode_utf16())
}
impl Callbacks {
    fn current(&self,state:&PackageEvents)->Option<WallpaperRecord> {
        let fields=self.0.fields.lock().unwrap();
        if fields.current_user!=state.changing_user() { return None; }
        fields.system.get(&fields.current_user).cloned().flatten()
    }
    fn changed(&self,state:&PackageEvents,doit:bool,wallpaper:&WallpaperRecord)
        ->Result<bool,CallbackFailure> {
        let mut changed=false;
        let component=wallpaper.lock().unwrap().component.clone();
        if let Some(component)=component {
            let name=String::from_utf16(component.package_utf16()).map_err(CallbackFailure::new)?;
            if matches!(state.disappearing(&name),2|3) {
                changed=true;
                if doit {
                    color_extraction::log(5,&component_trace("Wallpaper uninstalled, removing: ",Some(&component))?)?;
                    let user=wallpaper.lock().unwrap().user_id;
                    self.0.clear_wallpaper(false,SYSTEM,user,None)?;
                }
            }
        }
        let next=wallpaper.lock().unwrap().next_component.clone();
        if let Some(next)=next {
            let name=String::from_utf16(next.package_utf16()).map_err(CallbackFailure::new)?;
            if matches!(state.disappearing(&name),2|3) { wallpaper.lock().unwrap().next_component=None; }
        }
        let component=wallpaper.lock().unwrap().component.clone();
        if let Some(component)=component {
            let name=String::from_utf16(component.package_utf16()).map_err(CallbackFailure::new)?;
            if state.modified(&name)&&!self.service_present(&component)? {
                color_extraction::log(5,&component_trace("Wallpaper component gone, removing: ",Some(&component))?)?;
                let user=wallpaper.lock().unwrap().user_id;
                self.0.clear_wallpaper(false,SYSTEM,user,None)?;
            }
        }
        let next=wallpaper.lock().unwrap().next_component.clone();
        if let Some(next)=next {
            let name=String::from_utf16(next.package_utf16()).map_err(CallbackFailure::new)?;
            if state.modified(&name)&&!self.service_present(&next)? {
                wallpaper.lock().unwrap().next_component=None;
            }
        }
        Ok(changed)
    }
    fn service_present(&self,component:&Utf16ComponentName)->Result<bool,CallbackFailure> {
        // Original same Context ApplicationPackageManager; its actual checked
        // NameNotFound constructor/catch is retained, not converted from a string.
        let manager=self.0.context.package_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(null)?;
        match manager.service_info_facts(&scalar(component)?,0x000c_0000) {
            Ok(_)=>Ok(true),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_text_abi::CatchMembership::NameNotFound)=>Ok(false),
            Err(original)=>Err(original),
        }
    }
}
impl PackageCallbacks for Callbacks {
    fn update_finished(&self,state:&PackageEvents,name:&str,_:i32)->Result<(),CallbackFailure> {
        let _monitor=self.0.monitor.enter();let Some(wallpaper)=self.current(state) else { return Ok(()); };
        let component=wallpaper.lock().unwrap().component.clone();
        if let Some(component)=component.filter(|component|package(component,name)) {
            color_extraction::log(4,&format!("{} update has finished",component_trace("Wallpaper ",Some(&component))?))?;
            wallpaper.lock().unwrap().updating=false;
            self.0.clear_component(&wallpaper)?;
            if !self.0.bind_component(Some(component.clone()),false,false,&wallpaper,None)? {
                color_extraction::log(5,&format!("{} no longer available; reverting to default",
                    component_trace("Wallpaper ",Some(&component))?))?;
                let user=wallpaper.lock().unwrap().user_id;
                self.0.clear_wallpaper(false,SYSTEM,user,None)?;
            }
        }
        Ok(())
    }
    fn update_started(&self,state:&PackageEvents,name:&str,_:i32)->Result<(),CallbackFailure> {
        let _monitor=self.0.monitor.enter();let Some(wallpaper)=self.current(state) else { return Ok(()); };
        let component=wallpaper.lock().unwrap().component.clone();
        if let Some(component)=component.filter(|component|package(component,name)) {
            color_extraction::log(4,&format!("{} is updating",component_trace("Wallpaper service ",Some(&component))?))?;
            wallpaper.lock().unwrap().updating=true;
            let connection=wallpaper.lock().unwrap().connection.clone();
            if let Some(connection)=connection {
                let handler=crate::native_fg_thread::FgThread::process_shared().map_err(CallbackFailure::new)?.handler();
                let _=handler.remove_callbacks(connection.reset,None);
            }
        }
        Ok(())
    }
    fn package_modified(&self,state:&PackageEvents,name:&str)->Result<(),CallbackFailure> {
        let _monitor=self.0.monitor.enter();let Some(wallpaper)=self.current(state) else { return Ok(()); };
        let component=wallpaper.lock().unwrap().component.clone();
        if component.as_ref().map_or(true,|component|!package(component,name)) { return Ok(()); }
        let _=self.changed(state,true,&wallpaper)?;Ok(())
    }
    fn force_stop(&self,state:&PackageEvents,_:&Intent,_:i32,doit:bool)->Result<bool,CallbackFailure> {
        let _monitor=self.0.monitor.enter();
        self.current(state).map_or(Ok(false),|wallpaper|self.changed(state,doit,&wallpaper))
    }
    fn some_changed(&self,state:&PackageEvents)->Result<(),CallbackFailure> {
        let _monitor=self.0.monitor.enter();
        if let Some(wallpaper)=self.current(state) { let _=self.changed(state,true,&wallpaper)?; }
        Ok(())
    }
}
