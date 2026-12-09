// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original constructor publication and synchronous LocalService delegates.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{data::WallpaperRecord,service::{WallpaperManagerService,callback_warning}};
use native_handler_runtime::CallbackFailure;
use native_framework::native_bundle_object_client;
use native_framework::native_local_services;
use std::sync::Arc;

const LOCAL_SERVICE: &str = "com.android.server.wallpaper.WallpaperManagerInternal";

fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
impl WallpaperManagerService {
    pub(super) fn publish_internal(self:&Arc<Self>)->Result<(),CallbackFailure> {
        if native_local_services::add_typed_service(LOCAL_SERVICE, self.clone()) != 0 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Overriding service registration".to_utf16_vec(),
            )));
        }
        Ok(())
    }

    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("WallpaperManagerInternal provider type"))
    }
    fn active_wallpapers(&self)->Vec<WallpaperRecord> {
        let (system,lock)={ let fields=self.fields.lock().unwrap();
            (fields.system.get(&fields.current_user).cloned().flatten(),fields.lock.get(&fields.current_user).cloned().flatten()) };
        // Preserve original SYSTEM then LOCK order, and the connection-null
        // tests before assembling the original method's result array.
        [system,lock].into_iter().flatten()
            .filter(|wallpaper|wallpaper.lock().unwrap().connection.is_some()).collect()
    }
    pub(crate) fn screen_event(&self, id: i32, turning: bool) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        let wallpapers=if self.lockscreen_live.load(std::sync::atomic::Ordering::Relaxed) {
            self.active_wallpapers()
        } else {
            let fields=self.fields.lock().unwrap();fields.system.get(&fields.current_user).cloned().flatten().into_iter().collect()
        };
        for wallpaper in wallpapers {
            let connection=wallpaper.lock().unwrap().connection.clone();
            let Some(connection)=connection else { continue; };
            if !connection.contains_display(id) { continue; }
            let connector=connection.get_or_create(self,id)?.ok_or_else(null)?;
            let engine=connector.engine.lock().unwrap().clone();
            if let Some(engine)=engine {
                let result=if turning { engine.on_screen_turning_on() } else { engine.on_screen_turned_on() };
                match result {
                    Ok(())=>{},Err(error) if error.remote_exception=>callback_warning(
                        if turning { "Failed to notify that the screen is turning on" }
                        else { "Failed to notify that the screen turned on" },&error.original)?,
                    Err(error)=>return Err(error.original),
                }
            }
        }
        Ok(())
    }
    pub(crate) fn on_keyguard_going_away(&self) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        let wallpapers=if self.lockscreen_live.load(std::sync::atomic::Ordering::Relaxed) {
            self.active_wallpapers()
        } else {
            let fields=self.fields.lock().unwrap();fields.system.get(&fields.current_user).cloned().flatten().into_iter().collect()
        };
        for wallpaper in wallpapers {
            let Some(connection)=wallpaper.lock().unwrap().connection.clone() else { continue; };
            connection.for_each_display(|connector| {
                let Some(engine)=connector.engine.lock().unwrap().clone() else { return Ok(()); };
                // Original new Bundle is allocated separately for each engine
                // after its null check; all local readers see this same object.
                let extras=native_bundle_object_client::Bundle::new();
                match engine.dispatch_wallpaper_command(Some("android.wallpaper.keyguardgoingaway"
                    .to_utf16_vec()),-1,-1,-1,Some(extras)) {
                    Ok(())=>Ok(()),Err(error) if error.remote_exception=>callback_warning(
                        "Failed to notify that the keyguard is going away",&error.original),
                    Err(error)=>Err(error.original),
                }
            })?;
        }
        Ok(())
    }
    #[allow(dead_code)] // The existing display-ready path has no current consumer.
    pub(crate) fn on_display_ready(&self, id: i32) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        let last=self.fields.lock().unwrap().last.clone();
        let Some(last)=last else { return Ok(()); };
        let connection=last.lock().unwrap().connection.clone();
        if let Some(connection)=connection {
            // Selected Image connection has original mInfo == null and thus
            // supportsMultiDisplay. Other service metadata is not fabricated.
            if let Some(connector)=connection.get_or_create(self,id)? {
                connector.connect(&connection,self,&last)?;
            }
            return Ok(());
        }
        let fallback=self.fields.lock().unwrap().fallback.clone();
        if let Some(fallback)=fallback {
            let connection=fallback.lock().unwrap().connection.clone().ok_or_else(null)?;
            if let Some(connector)=connection.get_or_create(self,id)? {
                connector.connect(&connection,self,&fallback)?;
            }
        } else { crate::wallpaper::color_extraction::log(5,"No wallpaper can be added to the new display")?; }
        Ok(())
    }
}
