// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original clearWallpaperLocked fallback and callback/error ordering.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{data::{self,WallpaperRecord,SYSTEM,LOCK},service::{WallpaperManagerService,callback_warning},
    color_extraction};
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
pub(super) fn send_reply(reply:crate::wallpaper::reply::Reply,message:&str)->Result<(),CallbackFailure> {
    match reply.send() {
        Ok(())=>Ok(()),
        Err(original)=> {
            if native_framework::native_binder_death::is_remote_callback_failure(&original) {
                callback_warning(message,&original)
            } else { Err(original) }
        },
    }
}
pub(super) fn changed(callback:SpIBinder,message:&str)->Result<(),CallbackFailure> {
    match native_framework::native_wallpaper_manager::send_changed_callback(&callback) {
        Ok(())=>Ok(()),
        Err(error) if error.remote_exception=>callback_warning(message,&error.failure),
        Err(error)=>Err(error.failure),
    }
}
impl WallpaperManagerService {
    pub(super) fn clear_component(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        wallpaper.lock().unwrap().component=None;
        self.detach_wallpaper(wallpaper)
    }
    pub(super) fn notify_wallpaper_changed(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        let complete=wallpaper.lock().unwrap().set_complete.clone();
        if let Some(complete)=complete { changed(complete,"onWallpaperChanged threw an exception")?; }
        Ok(())
    }
    pub(super) fn notify_lock_changed(&self)->Result<(),CallbackFailure> {
        let keyguard=self.fields.lock().unwrap().keyguard.clone();
        if let Some(keyguard)=keyguard { changed(keyguard,
            "Failed to notify keyguard callback about wallpaper changes")?; }
        Ok(())
    }
    pub(super) fn clear_wallpaper(&self,default_failed:bool,which:i32,user:i32,reply:Option<crate::wallpaper::reply::Reply>)
        ->Result<(),CallbackFailure> {
        if which!=SYSTEM&&which!=LOCK { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Must specify exactly one kind of wallpaper to clear".to_utf16_vec()))); }
        let mut wallpaper={ let fields=self.fields.lock().unwrap();
            if which==LOCK { fields.lock.get(&user).cloned().flatten() }
            else { fields.system.get(&user).cloned().flatten() } };
        if wallpaper.is_none() {
            if which==LOCK { return Ok(()); }
            self.source()?.load_settings(user,false,SYSTEM)?;
            wallpaper=self.fields.lock().unwrap().system.get(&user).cloned().flatten();
        }
        let Some(wallpaper)=wallpaper else { return Ok(()); };
        // Original identity finally includes early returns and every failed IPC.
        let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
        let (source,crop)={ let data=wallpaper.lock().unwrap();(data.source.clone(),data.crop.clone()) };
        if source.exists().map_err(data::query_failure)? {
            let _=source.delete().map_err(data::query_failure)?;
            let _=crop.delete().map_err(data::query_failure)?;
            if which==LOCK {
                let old=self.fields.lock().unwrap().lock.remove(&user);drop(old);
                let keyguard=self.fields.lock().unwrap().keyguard.clone();
                if let Some(keyguard)=keyguard { changed(keyguard,"Failed to notify keyguard after wallpaper clear")?; }
                self.save_settings(user)?;
                return Ok(());
            }
        }
        let bound=(|| {
            let old={ let mut data=wallpaper.lock().unwrap();data.image_pending=false;data.colors.take() };drop(old);
            if user!=self.fields.lock().unwrap().current_user { return Ok(true); }
            let component=if default_failed { self.image.get().ok_or_else(null)?.clone() } else { None };
            self.source()?.bind_component(component,true,false,&wallpaper,reply.clone())
        })();
        let caught=match bound {
            Ok(true)=>return Ok(()),Ok(false)=>None,
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_text_abi::CatchMembership::IllegalArgument)=>Some(original),
            Err(original)=>return Err(original),
        };
        if let Some(original)=caught {
            let readout=native_throwable_sdk::borrowed_readout(&original).ok_or_else(||original.clone())?;
            unsafe { native_framework::native_log_output::write_exception_utf16(3,6,
                &"WallpaperManagerService".to_utf16_vec(),
                &"Default wallpaper component not found!".to_utf16_vec(),readout) }
                .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        } else { color_extraction::log(6,"Default wallpaper component not found!")?; }
        self.clear_component(&wallpaper)?;
        if let Some(reply)=reply { send_reply(reply,"Failed to notify callback after wallpaper clear")?; }
        Ok(())
    }
    pub(super) fn switch_wallpaper(self:&Arc<Self>,wallpaper:&WallpaperRecord,reply:Option<crate::wallpaper::reply::Reply>)
        ->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter();
        let which=wallpaper.lock().unwrap().which;
        let live=self.lockscreen_live.load(std::sync::atomic::Ordering::Relaxed);
        {
            let mut fields=self.fields.lock().unwrap();fields.waiting_unlock=false;
            if live {
                if which&SYSTEM!=0 { fields.home_waiting_unlock=false; }
                if which&LOCK!=0 { fields.lock_waiting_unlock=false; }
            }
        }
        let (component,user)={ let data=wallpaper.lock().unwrap();
            (data.component.clone().or_else(||data.next_component.clone()),data.user_id) };
        if self.bind_component(component.clone(),true,false,wallpaper,reply.clone())? { return Ok(()); }
        let info=(|| {
            let component=component.as_ref().ok_or_else(null)?;
            let component=super::binding::scalar(component)?;
            self.package()?.service_info(&component,0x0004_0000,user)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
        })();
        let info=match info {
            Ok(info)=>info,
            Err(original) if native_framework::native_binder_death::is_remote_callback_failure(&original)=> {
                callback_warning("Failure starting previous wallpaper; clearing",&original)?;None
            },Err(original)=>return Err(original),
        };
        if info.is_none() {
            if live&&which==(SYSTEM|LOCK) {
                self.clear_wallpaper(false,SYSTEM,user,None)?;
                self.clear_wallpaper(false,LOCK,user,reply)
            } else { self.clear_wallpaper(false,if live { which } else { SYSTEM },user,reply) }
        } else {
            color_extraction::log(5,"Wallpaper isn't direct boot aware; using fallback until unlocked")?;
            { let mut data=wallpaper.lock().unwrap();data.component=data.next_component.clone(); }
            let fallback=Arc::new(std::sync::Mutex::new(data::WallpaperData::new(user,
                if live { which } else { LOCK })?));
            if live {
                let (source,crop)={ let data=wallpaper.lock().unwrap();(data.source.clone(),data.crop.clone()) };
                if source.exists().map_err(data::query_failure)? {
                    let _=source.delete().map_err(data::query_failure)?;
                    let _=crop.delete().map_err(data::query_failure)?;
                }
            }
            let _=self.bind_component(self.image.get().ok_or_else(null)?.clone(),true,false,&fallback,reply)?;
            let mut fields=self.fields.lock().unwrap();
            if live {
                if which&SYSTEM!=0 { fields.home_waiting_unlock=true; }
                if which&LOCK!=0 { fields.lock_waiting_unlock=true; }
            } else { fields.waiting_unlock=true; }
            Ok(())
        }
    }
}
