// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WallpaperManagerService's original per-wallpaper connection/connector state.
//! Framework WallpaperService/Engine remains a separate shared owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{data::{WallpaperData,WallpaperRecord,LOCK,SYSTEM},service::{WallpaperManagerService,callback_warning,callback_debug}};
use binder::{BinderFeatures,Interface,SpIBinder,Strong};
use native_framework::native_wallpaper_service::{engine::IWallpaperEngine,service::IWallpaperService,
    connection::{BnWallpaperConnection,IWallpaperConnection},CallFailure};
use native_handler_runtime::{CallbackFailure,CallbackToken};
use native_framework::native_wallpaper_colors;
use native_framework::native_context_impl::{NativeServiceConnection,NativeServiceConnectionCallbacks};
use once_cell::sync::OnceCell;
use std::{collections::BTreeMap,sync::{Arc,Mutex,Weak}};

pub(super) struct DisplayConnector {
    pub display_id:i32,
    pub token:SpIBinder,
    pub engine:Mutex<Option<Strong<dyn IWallpaperEngine>>>,
    pub dimensions_changed:Mutex<bool>,
    pub padding_changed:Mutex<bool>,
}
pub(super) struct ConnectionFields {
    pub service:Option<Strong<dyn IWallpaperService>>,
    pub reply:Option<crate::wallpaper::reply::Reply>,
    pub displays:BTreeMap<i32,Arc<DisplayConnector>>,
}
pub(super) struct WallpaperConnection {
    // Stored inward edges only. Actual bound ServiceConnection and issued
    // Connection Stub retain same owner/record roots for every outward call.
    pub owner:Weak<WallpaperManagerService>,
    pub wallpaper:Weak<Mutex<WallpaperData>>,
    pub client_uid:i32,
    pub fields:Mutex<ConnectionFields>,
    // The actual outward Stub is retained by the bound ServiceConnection and
    // each foreign recipient, not by the connection's inward state itself.
    pub issuer:OnceCell<binder::Weak<dyn IWallpaperConnection>>,
    pub registration:OnceCell<Weak<dyn NativeServiceConnectionCallbacks>>,
    pub reset:CallbackToken,
    pub rebind:CallbackToken,
    pub disconnect:CallbackToken,
}
fn null()->CallbackFailure { native_throwable_sdk::null_pointer_failure() }
fn retired()->CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Other,"WallpaperConnection outward issuer is retired")) }
fn remote_only(result:Result<(),CallFailure>,message:&str)->Result<(),CallbackFailure> {
    match result {
        Ok(())=>Ok(()),
        Err(error) if error.remote_exception=>callback_warning(message,&error.original),
        Err(error)=>Err(error.original),
    }
}
impl DisplayConnector {
    fn new(display_id:i32)->Result<Arc<Self>,CallbackFailure> {
        let token=native_framework::native_framework_binder_client::new_binder_token()
            .map_err(|error|native_framework::native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        Ok(Arc::new(Self { display_id,token,engine:Mutex::new(None),
            dimensions_changed:Mutex::new(false),padding_changed:Mutex::new(false) }))
    }
    pub(super) fn connect(&self,connection:&WallpaperConnection,owner:&WallpaperManagerService,
        wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        let service=connection.fields.lock().unwrap().service.clone();
        let Some(service)=service else {
            return crate::wallpaper::color_extraction::log(5,"WallpaperService is not connected yet");
        };
        let component=wallpaper.lock().unwrap().component.clone();
        let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
        trace.trace_begin(&crate::wallpaper::binding::component_trace("WPMS.connectLocked-",component.as_ref())?)?;
        let window=owner.wm_internal.get().and_then(Option::as_ref).ok_or_else(null)?;
        window.add_window_token(&self.token,2013,self.display_id,None)?;
        let which=wallpaper.lock().unwrap().which;
        window.set_wallpaper_show_when_locked(&self.token,which&LOCK!=0)?;
        let display=owner.display.get().ok_or_else(null)?.get_or_create(self.display_id)?;
        let (width,height,padding)={ let data=display.lock().unwrap();
            (data.width,data.height,data.padding.clone()) };
        let which=wallpaper.lock().unwrap().which;
        match service.attach(Some(connection.issuer()?),Some(self.token.clone()),2013,false,
            width,height,Some(padding),self.display_id,which) {
            Ok(())=>{},
            Err(error) if error.remote_exception=> {
                callback_warning("Failed attaching wallpaper on display",&error.original)?;
                if !wallpaper.lock().unwrap().updating&&connection.connected_engine_size()?==0 {
                    let _=owner.source()?.bind_component(None,false,false,wallpaper,None)?;
                }
            },
            Err(error)=>return Err(error.original),
        }
        // Original has no finally here: unchecked attach/token errors preserve
        // their partial commits and leave this timing stack unended.
        trace.trace_end()
    }
    fn ensure_status(&self,owner:&WallpaperManagerService)->Result<(),CallbackFailure> {
        // Even with both flags false, original ensureStatusHandled first gets
        // the same DisplayData. Engine null is read only for an enabled flag.
        let display=owner.display.get().ok_or_else(null)?.get_or_create(self.display_id)?;
        if *self.dimensions_changed.lock().unwrap() {
            let engine=self.engine.lock().unwrap().clone().ok_or_else(null)?;
            let (width,height)={ let display=display.lock().unwrap();(display.width,display.height) };
            remote_only(engine.set_desired_size(width,height),"Failed to set wallpaper dimensions")?;
            *self.dimensions_changed.lock().unwrap()=false;
        }
        if *self.padding_changed.lock().unwrap() {
            let engine=self.engine.lock().unwrap().clone().ok_or_else(null)?;
            let padding=display.lock().unwrap().padding.clone();
            remote_only(engine.set_display_padding(Some(padding)),"Failed to set wallpaper padding")?;
            *self.padding_changed.lock().unwrap()=false;
        }
        Ok(())
    }
    pub(super) fn disconnect(&self,connection:&WallpaperConnection,owner:&WallpaperManagerService)
        ->Result<(),CallbackFailure> {
        owner.wm_internal.get().and_then(Option::as_ref).ok_or_else(null)?
            .remove_window_token(&self.token,false,true,self.display_id)?;
        let service=connection.fields.lock().unwrap().service.clone();
        if let Some(service)=service {
            remote_only(service.detach(Some(self.token.clone())),
                "connection.mService.destroy() threw a RemoteException")?;
        }
        // This is the original detach statement, NOT engine.destroy(). A local
        // unchecked failure above leaves mEngine intact; Remote catch clears it.
        let previous=self.engine.lock().unwrap().take();drop(previous);Ok(())
    }
}
struct ConnectionStub {
    // Original LocalServices and Lifecycle Binder publication retain this SS
    // authority. The stored projection avoids Context.mServices -> callback ->
    // authority -> Context.mServices; every synchronous dispatch upgrades it.
    owner:Weak<WallpaperManagerService>,
    wallpaper:WallpaperRecord,
    connection:Arc<WallpaperConnection>,
}
impl Interface for ConnectionStub {}
impl ConnectionStub {
    fn owner(&self)->Result<Arc<WallpaperManagerService>,CallbackFailure> {
        self.owner.upgrade().ok_or_else(retired)
    }
}
impl IWallpaperConnection for ConnectionStub {
    fn attach_engine(&self,engine:Option<Strong<dyn IWallpaperEngine>>,display:i32)->Result<(),CallFailure> {
        let owner=self.owner().map_err(CallFailure::local)?;
        self.connection.attach_engine(&owner,&self.wallpaper,engine,display)
            .map_err(CallFailure::local)
    }
    fn engine_shown(&self,_:Option<Strong<dyn IWallpaperEngine>>)->Result<(),CallFailure> {
        let owner=self.owner().map_err(CallFailure::local)?;
        self.connection.engine_shown(&owner).map_err(CallFailure::local)
    }
    fn on_wallpaper_colors_changed(&self,colors:Option<Arc<native_wallpaper_colors::WallpaperColors>>,display:i32)
        ->Result<(),CallFailure> {
        let owner=self.owner().map_err(CallFailure::local)?;
        self.connection.colors_changed(&owner,&self.wallpaper,colors,display)
            .map_err(CallFailure::local)
    }
}
impl WallpaperConnection {
    /// Selected original WallpaperConnection(null WallpaperInfo,...) constructor
    /// for the real built-in Image component. The caller keeps the returned SAME
    /// Stub in the actual ServiceConnection registration, covering async attach.
    pub fn new_image(owner:&Arc<WallpaperManagerService>,wallpaper:&WallpaperRecord,client_uid:i32)
        ->Result<(Arc<Self>,Strong<dyn IWallpaperConnection>),CallbackFailure> {
        let connection=Arc::new(Self { owner:Arc::downgrade(owner),wallpaper:Arc::downgrade(wallpaper),
            client_uid,fields:Mutex::new(ConnectionFields { service:None,reply:None,displays:BTreeMap::new() }),
            issuer:OnceCell::new(),registration:OnceCell::new(),reset:CallbackToken::new(),
            rebind:CallbackToken::new(),disconnect:CallbackToken::new() });
        let fallback=owner.fields.lock().unwrap().fallback.clone();
        if !fallback.as_ref().map_or(false,|fallback|Arc::ptr_eq(fallback,wallpaper)) {
            let helper=owner.display.get().ok_or_else(null)?;
            for display in helper.displays()? {
                if helper.is_usable_display(Some(&display),client_uid)? {
                    let id=display.id();
                    if !connection.contains_display(id) {
                        let connector=DisplayConnector::new(id)?;
                        connection.fields.lock().unwrap().displays.insert(id,connector);
                    }
                }
            }
        }
        let stub=BnWallpaperConnection::new_binder(ConnectionStub { owner:Arc::downgrade(owner),
            wallpaper:wallpaper.clone(),connection:connection.clone() },BinderFeatures::default());
        connection.issuer.set(Strong::downgrade(&stub)).unwrap_or_else(|retired| {
            drop(retired);panic!("one original Stub constructor");
        });
        Ok((connection,stub))
    }
    pub fn issuer(&self)->Result<Strong<dyn IWallpaperConnection>,CallbackFailure> {
        self.issuer.get().ok_or_else(retired)?.upgrade()
            .map_err(|_|retired())
    }
    pub fn service_connection(&self)->Result<NativeServiceConnection,CallbackFailure> {
        self.registration.get().and_then(Weak::upgrade)
            .map(NativeServiceConnection::new).ok_or_else(retired)
    }
    pub fn contains_display(&self,id:i32)->bool {
        self.fields.lock().unwrap().displays.contains_key(&id)
    }
    pub fn for_each_display(&self,mut action:impl FnMut(&Arc<DisplayConnector>)->Result<(),CallbackFailure>)
        ->Result<(),CallbackFailure> {
        // Original SparseArray reverse valueAt loop observes the live map on
        // every iteration. Do not snapshot the list before a synchronous call
        // which can reenter the same original authority monitor.
        let mut index=self.fields.lock().unwrap().displays.len();
        while index!=0 {
            index-=1;
            let connector=self.fields.lock().unwrap().displays.values().nth(index).cloned();
            let connector=connector.ok_or_else(||native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&format!("Array index out of range: {index}").to_utf16_vec())))?;
            action(&connector)?;
        }
        Ok(())
    }
    pub fn connected_engine_size(&self)->Result<usize,CallbackFailure> {
        let mut count=0;
        self.for_each_display(|connector| {
            if connector.engine.lock().unwrap().is_some() { count+=1; }
            Ok(())
        })?;
        Ok(count)
    }
    pub fn connector(&self,id:i32)->Option<Arc<DisplayConnector>> {
        self.fields.lock().unwrap().displays.get(&id).cloned()
    }
    pub fn get_or_create(&self,owner:&WallpaperManagerService,id:i32)
        ->Result<Option<Arc<DisplayConnector>>,CallbackFailure> {
        if let Some(connector)=self.connector(id) { return Ok(Some(connector)); }
        if !owner.display.get().ok_or_else(null)?.is_usable(id,self.client_uid)? { return Ok(None); }
        let connector=DisplayConnector::new(id)?;
        self.fields.lock().unwrap().displays.insert(id,connector.clone());Ok(Some(connector))
    }
    pub fn disconnect_display(&self,id:i32)->Result<bool,CallbackFailure> {
        let Some(connector)=self.connector(id) else { return Ok(false); };
        let owner=self.owner.upgrade().ok_or_else(retired)?;
        connector.disconnect(self,&owner)?;
        let removed=self.fields.lock().unwrap().displays.remove(&id);drop(removed);Ok(true)
    }
    fn attach_engine(&self,owner:&WallpaperManagerService,wallpaper:&WallpaperRecord,
        engine:Option<Strong<dyn IWallpaperEngine>>,display:i32)->Result<(),CallbackFailure> {
        let _monitor=owner.monitor.enter();
        let connector=self.get_or_create(owner,display)?.ok_or_else(||native_throwable_sdk::illegal_state_message(
            Some(&"Connector has already been destroyed".to_utf16_vec())))?;
        let previous=std::mem::replace(&mut *connector.engine.lock().unwrap(),engine);drop(previous);
        connector.ensure_status(owner)?;
        // This constructor's original mInfo is null (Image). Ambient metadata
        // and local-color registration are not fabricated for other components.
        let engine=connector.engine.lock().unwrap().clone().ok_or_else(null)?;
        remote_only(engine.request_wallpaper_colors(),"Failed to request wallpaper colors")?;
        let dim=wallpaper.lock().unwrap().dim_amount;
        if dim!=0.0 { remote_only(engine.apply_dimming(dim),"Failed to dim wallpaper")?; }
        Ok(())
    }
    fn engine_shown(&self,owner:&WallpaperManagerService)->Result<(),CallbackFailure> {
        let _monitor=owner.monitor.enter();
        let reply=self.fields.lock().unwrap().reply.clone();
        if let Some(reply)=reply {
            let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
            trace.trace_begin("WPMS.mReply.sendResult")?;
            let sent={
                let _identity=native_framework::native_binder_process::BinderCallingIdentity::clear();
                match reply.send() {
                    Ok(())=>Ok(()),Err(original)=> {
                        let remote_exception=native_framework::native_binder_death::is_remote_callback_failure(&original);
                        if remote_exception { callback_debug("Failed to send callback!",&original) } else { Err(original) }
                    },
                }
            };
            sent?;trace.trace_end()?;
            let previous=self.fields.lock().unwrap().reply.take();drop(previous);
        }
        Ok(())
    }
    fn colors_changed(&self,owner:&WallpaperManagerService,wallpaper:&WallpaperRecord,
        colors:Option<Arc<native_wallpaper_colors::WallpaperColors>>,display:i32)->Result<(),CallbackFailure> {
        let which={
            let _monitor=owner.monitor.enter();
            let image=owner.image.get().and_then(Option::as_ref).ok_or_else(null)?;
            let component=wallpaper.lock().unwrap().component.clone();
            if component.as_ref()==Some(image) { return Ok(()); }
            let mut which=if owner.lockscreen_live.load(std::sync::atomic::Ordering::Relaxed) {
                wallpaper.lock().unwrap().which
            } else { SYSTEM };
            let (previous,user)={ let mut data=wallpaper.lock().unwrap();
                (std::mem::replace(&mut data.colors,colors),data.user_id) };
            drop(previous);
            if display==0&&owner.fields.lock().unwrap().lock.get(&user).and_then(Option::as_ref).is_none() { which|=LOCK; }
            which
        };
        if which!=0 { owner.notify_colors_on_display(wallpaper,which,display)?; }Ok(())
    }
}
