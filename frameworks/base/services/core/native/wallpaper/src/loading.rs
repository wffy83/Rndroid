// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WallpaperManagerService's original lazy map loading and fallback publication.
//! Caller owns mLock when the original caller did; no representation lock spans
//! bind/parse calls or destruction of replaced records.
use crate::wallpaper::{data::{self,WallpaperData,WallpaperRecord,SYSTEM,LOCK},service::WallpaperManagerService};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex,atomic::Ordering};

fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
impl WallpaperManagerService {
    fn initialize_fallback(self:&Arc<Self>)->Result<(),CallbackFailure> {
        if self.fields.lock().unwrap().fallback.is_none() {
            let fallback=Arc::new(Mutex::new(WallpaperData::new(0,SYSTEM)?));
            self.fields.lock().unwrap().fallback=Some(fallback.clone());
            fallback.lock().unwrap().allow_backup=false;
            fallback.lock().unwrap().id=data::make_id();
            // Commit the same fallback before binding, including synchronous
            // callbacks and failed binds. No fake default connection is issued.
            let image=self.image.get().ok_or_else(null)?.clone();
            let _=self.bind_component(image,true,false,&fallback,None)?;
        }
        Ok(())
    }
    pub(super) fn load_settings(self:&Arc<Self>,user:i32,keep_dimensions:bool,which:i32)
        ->Result<(),CallbackFailure> {
        self.initialize_fallback()?;
        let (system,lock)={ let fields=self.fields.lock().unwrap();
            (fields.system.get(&user).cloned().flatten(),fields.lock.get(&user).cloned().flatten()) };
        let result=self.parser.get().ok_or_else(null)?.load(user,keep_dimensions,system,lock,which)?;
        let separate=self.lockscreen_live.load(Ordering::Relaxed);
        if !separate||which&SYSTEM!=0 {
            let old=self.fields.lock().unwrap().system.insert(user,result.system);drop(old);
        }
        if !separate||which&LOCK!=0 {
            let old=if result.success { self.fields.lock().unwrap().lock.insert(user,result.lock) }
                else { self.fields.lock().unwrap().lock.remove(&user) };
            drop(old);
        }
        Ok(())
    }
    pub(super) fn wallpaper_safe(self:&Arc<Self>,user:i32,which:i32)
        ->Result<WallpaperRecord,CallbackFailure> {
        let get=|| { let fields=self.fields.lock().unwrap();
            if which==LOCK { fields.lock.get(&user).cloned().flatten() }
            else { fields.system.get(&user).cloned().flatten() } };
        if let Some(wallpaper)=get() { return Ok(wallpaper); }
        self.load_settings(user,false,if which==LOCK { LOCK } else { SYSTEM })?;
        if let Some(wallpaper)=get() { return Ok(wallpaper); }
        if which!=LOCK {
            native_framework::native_log_wtf::wtf_message(
                native_framework::native_log_output::SYSTEM,"WallpaperManagerService",
                "Didn't find wallpaper in non-lock case!")
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        }
        let wallpaper=Arc::new(Mutex::new(WallpaperData::new(user,if which==LOCK { LOCK } else { SYSTEM })?));
        let old={ let mut fields=self.fields.lock().unwrap();
            if which==LOCK { fields.lock.insert(user,Some(wallpaper.clone())) }
            else { fields.system.insert(user,Some(wallpaper.clone())) } };
        drop(old);Ok(wallpaper)
    }
}
