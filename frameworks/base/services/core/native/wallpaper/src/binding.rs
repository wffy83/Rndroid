// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WallpaperManagerService's actual Context binding prelude. No chooser UI or
//! PendingIntent send is executed by creation; its original security state and
//! nested Intent/title nevertheless belong to the real AMS record.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::service::WallpaperManagerService;
use native_framework::{native_activity_options::{self,ActivityOptionsReference},
    native_pending_intent_client,native_intent::{Intent,ParcelledIntent}};
use native_handler_runtime::CallbackFailure;
use binder::SpIBinder;
use crate::wallpaper::{data::{WallpaperRecord,SYSTEM,LOCK},connection::WallpaperConnection,color_extraction};
use native_framework::{native_intent::{ComponentName,Utf16ComponentName},native_package_client::NativePackageClient};
use std::sync::{Arc,atomic::Ordering};

fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
fn boundary(message:&'static str)->CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message))
}
pub(super) fn component_trace(prefix:&str,component:Option<&Utf16ComponentName>)
    ->Result<String,CallbackFailure> {
    let mut units=prefix.to_utf16_vec();
    match component { Some(value)=>units.extend(value.java_to_string_utf16()),
        None=>units.extend("null".encode_utf16()) }
    String::from_utf16(&units).map_err(|_|boundary("Wallpaper trace UTF-16 writer is unpaired"))
}
pub(super) fn scalar(component:&Utf16ComponentName)->Result<ComponentName,CallbackFailure> {
    Ok(ComponentName::new(String::from_utf16(component.package_utf16())
        .map_err(|_|boundary("Wallpaper Package query non-scalar package is unpaired"))?,
        String::from_utf16(component.class_utf16())
            .map_err(|_|boundary("Wallpaper Package query non-scalar class is unpaired"))?))
}

impl WallpaperManagerService {
    pub(super) fn package(&self)->Result<NativePackageClient,CallbackFailure> {
        let binder=self.ipackage.get().and_then(Option::as_ref).ok_or_else(null)?.clone();
        // Original captured AppGlobals.mIPackageManager endpoint; no fresh
        // ServiceManager/Context manager lookup or ApplicationPackageManager cache.
        let original=native_framework::native_package_uid_abi::from_original_binder(binder)
            .map_err(|error|native_framework::native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        Ok(NativePackageClient::new(original))
    }
    pub(super) fn make_client_intent(&self,user_id:i32)->Result<Option<SpIBinder>,CallbackFailure> {
        let options=ActivityOptionsReference::make_basic();
        options.set_pending_intent_creator_background_activity_start_mode(2);
        let target=ParcelledIntent::from(Intent::with_action("android.intent.action.SET_WALLPAPER"));
        let title=self.context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text(crate::wallpaper::resources::CHOOSER_WALLPAPER).map_err(|error|error.into_callback_failure())?;
        let chooser=ParcelledIntent::create_chooser(target,Some(&title))?;
        let bundle=native_activity_options::to_launch_bundle(&options)?;
        let context=self.context.for_application_attach();
        native_pending_intent_client::get_activity_as_user(&context,0,&chooser,1<<26,Some(&bundle),user_id)
            .map(|pending|pending.map(|pending|pending.as_binder()))
    }
    pub(super) fn bind_component(self:&Arc<Self>,requested:Option<Utf16ComponentName>,force:bool,
        from_user:bool,wallpaper:&WallpaperRecord,reply:Option<crate::wallpaper::reply::Reply>)->Result<bool,CallbackFailure> {
        if !force {
            let data=wallpaper.lock().unwrap();
            if data.connection.is_some()&&data.component==requested { return Ok(true); }
        }
        let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
        trace.trace_begin(&component_trace("WPMS.bindWallpaperComponentLocked-",requested.as_ref())?)?;
        let mut component=requested;
        let bound=(|| {
            if component.is_none() { component=self.default_component.get().ok_or_else(null)?.clone(); }
            if component.is_none() { component=self.image.get().ok_or_else(null)?.clone(); }
            let component=component.as_ref().ok_or_else(null)?;
            let user=wallpaper.lock().unwrap().user_id;
            let info=self.package()?.service_info(&scalar(component)?,0x80|0x1000,user)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let Some(info)=info else {
                color_extraction::log(5,&format!("{} is unavailable",
                    component_trace("Attempted wallpaper ",Some(component))?))?;
                return Ok(false);
            };
            if info.permission.as_deref()!=Some("android.permission.BIND_WALLPAPER") {
                let message=component_trace("Selected service does not have android.permission.BIND_WALLPAPER: ",Some(component))?;
                if from_user { return Err(native_throwable_sdk::security_message(Some(&message.to_utf16_vec() ))); }
                color_extraction::log(5,&message)?;return Ok(false);
            }
            let mut intent=Intent::with_action("android.service.wallpaper.WallpaperService");
            if Some(component)!=self.image.get().ok_or_else(null)?.as_ref() {
                return Err(boundary("Wallpaper non-Image queryIntentServices/WallpaperInfo consumer is not implemented"));
            }
            // Original DENIED options/chooser/PendingIntent prelude precedes UID
            // lookup and connection construction, even though it is not sent.
            let client_intent=self.make_client_intent(user)?;
            let name=String::from_utf16(component.package_utf16())
                .map_err(|_|boundary("Wallpaper component Package UID input is unpaired"))?;
            // MATCH_DIRECT_BOOT_AUTO is the original documented sentinel. In
            // Computer.getPackageUid/updateFlags it has exactly the zero-flags
            // query path, including live unlock and cross-user checks; it is
            // not replaced by a cached or unchecked ApplicationInfo.uid.
            let uid_user=wallpaper.lock().unwrap().user_id;
            let uid=self.package()?.package_uid_zero_flags(&name,uid_user)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
            let (connection,stub)=WallpaperConnection::new_image(self,wallpaper,uid)?;
            intent.component=Some(scalar(component)?);
            intent.client_label=Some(crate::wallpaper::resources::WALLPAPER_BINDING_LABEL as i32);
            intent.client_intent=client_intent;
            let registration=crate::wallpaper::registered_connection::new_registration(self,wallpaper,&connection,stub)?;
            let success=self.activity_thread.bind_service_from_context(&self.context,&registration,
                native_framework::native_activity_thread_runtime::BindServiceRequest {
                    intent,user_id:user,flags:1|0x2000_0000|0x0200_0000|0x1000,instance_name:None,
                }).map_err(|error|error.into_callback_failure())?;
            if !success {
                let message=component_trace("Unable to bind service: ",Some(component))?;
                if from_user { return Err(native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec() ))); }
                color_extraction::log(5,&message)?;return Ok(false);
            }
            self.detach_previous(wallpaper)?;
            wallpaper.lock().unwrap().component=Some(component.clone());
            let old=wallpaper.lock().unwrap().connection.replace(connection.clone());drop(old);
            let old=std::mem::replace(&mut connection.fields.lock().unwrap().reply,reply);drop(old);
            self.update_current(wallpaper);
            self.update_fallback()?;
            Ok(true)
        })();
        let result=(|| { match bound {
            Err(original) if native_framework::native_binder_death::is_remote_callback_failure(&original)=> {
                let mut units=component_trace("Remote exception for ",component.as_ref())?.to_utf16_vec();
                units.push(10);units.extend(native_throwable_sdk::callback_failure_to_string(&original)?);
                let message=String::from_utf16(&units).map_err(|_|boundary("Wallpaper remote diagnostic UTF-16 writer is unpaired"))?;
                if from_user { Err(native_throwable_sdk::illegal_argument_message(Some(&units))) }
                else { color_extraction::log(5,&message).map(|_|false) }
            },other=>other,
        } })();
        // Original finally includes all early false returns and caught/unchecked
        // failures. End failure supersedes the prior result, without undoing bind.
        trace.trace_end()?;result
    }
    fn is_current_nonfallback(&self,wallpaper:&WallpaperRecord)->bool {
        let user=wallpaper.lock().unwrap().user_id;
        let fields=self.fields.lock().unwrap();
        user==fields.current_user&&!fields.fallback.as_ref().map_or(false,|value|Arc::ptr_eq(value,wallpaper))
    }
    fn detach_previous(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        if !self.is_current_nonfallback(wallpaper) { return Ok(()); }
        let live=self.lockscreen_live.load(Ordering::Relaxed);
        let (which,both)={ let data=wallpaper.lock().unwrap();(data.which,data.system_was_both) };
        let (last,lock)={ let fields=self.fields.lock().unwrap();(fields.last.clone(),fields.last_lock.clone()) };
        if !live||which&SYSTEM!=0&&!(both&&which&LOCK==0) {
            if let Some(last)=last { self.detach_wallpaper(&last)?; }
        }
        if live&&which&LOCK!=0 { if let Some(lock)=lock { self.detach_wallpaper(&lock)?; } }
        Ok(())
    }
    fn update_current(&self,wallpaper:&WallpaperRecord) {
        if !self.is_current_nonfallback(wallpaper) { return; }
        let which=wallpaper.lock().unwrap().which;
        let old={ let mut fields=self.fields.lock().unwrap();
            if self.lockscreen_live.load(Ordering::Relaxed)&&which==LOCK {
                fields.last_lock.replace(wallpaper.clone())
            } else if !self.lockscreen_live.load(Ordering::Relaxed)||which==SYSTEM||which==(SYSTEM|LOCK) {
                fields.last.replace(wallpaper.clone())
            } else { None } };
        drop(old);
    }
    pub(super) fn detach_wallpaper(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        let connection=wallpaper.lock().unwrap().connection.clone();
        let Some(connection)=connection else { return Ok(()); };
        connection.finish_reply("Error sending reply to wallpaper before disconnect")?;
        connection.for_each_display(|connector|connector.disconnect(&connection,self))?;
        let (service,displays)={ let mut fields=connection.fields.lock().unwrap();
            (fields.service.take(),std::mem::take(&mut fields.displays)) };
        drop((service,displays));
        connection.remove_tasks(self,false)?;
        self.activity_thread.unbind_service_from_context(&self.context,&connection.service_connection()?)
            .map_err(|error|error.into_callback_failure())?;
        let old=wallpaper.lock().unwrap().connection.take();drop(old);
        let (last,lock)={ let mut fields=self.fields.lock().unwrap();
            let last=if fields.last.as_ref().map_or(false,|value|Arc::ptr_eq(value,wallpaper)) { fields.last.take() } else { None };
            let lock=if fields.last_lock.as_ref().map_or(false,|value|Arc::ptr_eq(value,wallpaper)) { fields.last_lock.take() } else { None };
            (last,lock) };
        drop((last,lock));Ok(())
    }
    fn update_fallback(&self)->Result<(),CallbackFailure> {
        let (last,fallback)={ let fields=self.fields.lock().unwrap();(fields.last.clone(),fields.fallback.clone()) };
        let (Some(last),Some(fallback))=(last,fallback) else { return Ok(()); };
        let connection=last.lock().unwrap().connection.clone();
        let fallback_connection=fallback.lock().unwrap().connection.clone();
        let Some(fallback_connection)=fallback_connection else {
            return color_extraction::log(5,"Fallback wallpaper connection has not been created yet!!");
        };
        // This selected connection constructor's WallpaperInfo is null, so
        // supportsMultiDisplay()==true only when that connection is nonnull.
        if connection.is_some() {
            if !fallback_connection.fields.lock().unwrap().displays.is_empty() {
                fallback_connection.for_each_display(|connector| {
                    if connector.engine.lock().unwrap().is_some() { connector.disconnect(&fallback_connection,self)?; }
                    Ok(())
                })?;
                let old=std::mem::take(&mut fallback_connection.fields.lock().unwrap().displays);drop(old);
            }
        } else {
            let helper=self.display.get().ok_or_else(null)?;
            for display in helper.displays()? {
                if helper.is_usable_display(Some(&display),fallback_connection.client_uid)?
                    &&display.id()!=0&&!fallback_connection.contains_display(display.id()) {
                    let _=fallback_connection.get_or_create(self,display.id())?;
                }
            }
            fallback_connection.for_each_display(|connector| {
                if connector.engine.lock().unwrap().is_none() { connector.connect(&fallback_connection,self,&fallback)?; }
                Ok(())
            })?;
        }
        Ok(())
    }
}
